//! Follows a process and everything it starts, and notes what each of them does with
//! sockets. The kernel stops a thread at every system call, so nothing is missed
//! between two looks. This is how `strace` works.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::fmt;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::process::Child;

use nix::errno::Errno;
use nix::libc;
use nix::sys::ptrace::{self, Options};
use nix::sys::signal::Signal;
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;

/// One use of a socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Use {
    /// Made a socket that is not a Unix socket.
    Socket {
        family: u64,
        kind: u64,
    },
    Bind(Address),
    Connect(Address),
    /// Sent something to an address, without a connection.
    Send(Address),
    /// Did what cannot be followed here, so it counts as the worst.
    Hidden(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Address {
    Unix,
    Internet(SocketAddr),
    Other(u16),
}

impl fmt::Display for Use {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

#[derive(Debug, Default)]
pub struct Seen {
    pub exit: Option<i32>,
    /// Every process that ran, by its ID.
    pub processes: BTreeSet<i32>,
    pub uses: Vec<Use>,
}

/// Only what this thread follows. Another test may follow something else.
const OURS: WaitPidFlag = WaitPidFlag::__WALL.union(WaitPidFlag::__WNOTHREAD);

/// Follows `child` to its end. It has to wait for a byte on its input before it does
/// anything, so that all of it is seen.
pub fn follow(child: &mut Child) -> Seen {
    let leader = i32::try_from(child.id()).unwrap();
    let mut seen = Seen::default();
    seen.processes.insert(leader);
    let held = take(leader);
    child.stdin.take().unwrap().write_all(b"\n").unwrap();
    for (id, signal) in held {
        resume(id, signal);
    }
    loop {
        let status = match waitpid(Pid::from_raw(-1), Some(OURS)) {
            Ok(status) => status,
            Err(Errno::ECHILD) => return seen,
            Err(Errno::EINTR) => continue,
            Err(error) => panic!("{error}"),
        };
        let pass_on = match status {
            WaitStatus::Exited(id, code) => {
                if id.as_raw() == leader {
                    seen.exit = Some(code);
                }
                continue;
            }
            WaitStatus::Signaled(..) => continue,
            WaitStatus::PtraceSyscall(id) => {
                if let Some(call) = entered(id) {
                    seen.uses.extend(used(id, &call));
                }
                None
            }
            WaitStatus::PtraceEvent(id, _, event) => {
                let event = event as libc::c_int;
                if event == libc::PTRACE_EVENT_FORK || event == libc::PTRACE_EVENT_VFORK {
                    let new = ptrace::getevent(id).unwrap_or(0);
                    seen.processes.insert(i32::try_from(new).unwrap());
                }
                None
            }
            WaitStatus::Stopped(_, signal) => Some(signal),
            other => panic!("{other:?}"),
        };
        resume(status.pid().unwrap(), pass_on);
    }
}

/// Takes every thread of `leader` and holds it, with the signal that it was about to get.
///
/// A thread can be on its way while the one that starts it is taken, and is then not
/// followed by itself. And the list of threads can break off, without a sign, where one
/// of them ends. So this looks again until the kernel counts as many threads as are held.
/// Held threads start none, so then there is no other. What they start later is followed
/// from its start.
fn take(leader: i32) -> BTreeMap<Pid, Option<Signal>> {
    let options = Options::PTRACE_O_TRACESYSGOOD
        | Options::PTRACE_O_TRACECLONE
        | Options::PTRACE_O_TRACEFORK
        | Options::PTRACE_O_TRACEVFORK
        | Options::PTRACE_O_TRACEEXEC
        | Options::PTRACE_O_EXITKILL;
    let mut held = BTreeMap::new();
    while held.len() != count(leader) {
        let threads = std::fs::read_dir(format!("/proc/{leader}/task")).unwrap();
        let names = threads.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let new: Vec<Pid> = names
            .map(|name| Pid::from_raw(name.parse().unwrap()))
            .filter(|id| !held.contains_key(id))
            .collect();
        for id in new {
            match ptrace::seize(id, options) {
                Ok(()) => match ptrace::interrupt(id) {
                    Ok(()) | Err(Errno::ESRCH) => {}
                    Err(error) => panic!("{error}"),
                },
                // Followed since its start, or it is ending.
                Err(Errno::EPERM) if !held.is_empty() => {}
                // It has ended.
                Err(Errno::ESRCH) => {}
                Err(error) => panic!(
                    "cannot trace {id}: {error}. A process has one tracer at most, so this \
                     fails under strace and in a debugger"
                ),
            }
            match waitpid(id, Some(OURS)) {
                Ok(WaitStatus::PtraceEvent(..)) => held.insert(id, None),
                Ok(WaitStatus::Stopped(_, signal)) => held.insert(id, Some(signal)),
                // It has ended.
                Ok(WaitStatus::Exited(..)) | Err(Errno::ECHILD) => None,
                other => panic!("{other:?}"),
            };
        }
    }
    held
}

/// How many threads the process has.
fn count(leader: i32) -> usize {
    let status = std::fs::read_to_string(format!("/proc/{leader}/status")).unwrap();
    let mut lines = status.lines();
    let threads = lines.find_map(|line| line.strip_prefix("Threads:"));
    threads.unwrap().trim().parse().unwrap()
}

fn resume(id: Pid, signal: Option<Signal>) {
    match ptrace::syscall(id, signal) {
        // It was killed meanwhile.
        Ok(()) | Err(Errno::ESRCH) => {}
        Err(error) => panic!("{error}"),
    }
}

struct Call {
    number: i64,
    args: [u64; 6],
}

/// The system call that the thread is about to make, or `None` if it returns from one.
fn entered(id: Pid) -> Option<Call> {
    let info = ptrace::syscall_info(id).ok()?;
    if info.op != libc::PTRACE_SYSCALL_INFO_ENTRY {
        return None;
    }
    let is = ptrace::getregs(id).ok()?;
    #[cfg(target_arch = "aarch64")]
    let call = Call {
        number: is.regs[8].cast_signed(),
        args: is.regs[..6].try_into().unwrap(),
    };
    #[cfg(target_arch = "x86_64")]
    let call = Call {
        number: is.orig_rax.cast_signed(),
        args: [is.rdi, is.rsi, is.rdx, is.r10, is.r8, is.r9],
    };
    Some(call)
}

fn used(id: Pid, call: &Call) -> Option<Use> {
    let args = &call.args;
    match call.number {
        libc::SYS_socket if args[0] != libc::AF_UNIX as u64 => Some(Use::Socket {
            family: args[0],
            kind: args[1] & 0xf,
        }),
        libc::SYS_bind => Some(Use::Bind(address(id, args[1]))),
        libc::SYS_connect => Some(Use::Connect(address(id, args[1]))),
        libc::SYS_sendto if args[4] != 0 => Some(Use::Send(address(id, args[4]))),
        // The message begins with where its address is.
        libc::SYS_sendmsg => match word(id, args[1]) {
            0 => None,
            at => Some(Use::Send(address(id, at))),
        },
        libc::SYS_sendmmsg => Some(Use::Hidden("sendmmsg")),
        libc::SYS_io_uring_setup => Some(Use::Hidden("io_uring")),
        _ => None,
    }
}

fn word(id: Pid, at: u64) -> u64 {
    let word = ptrace::read(id, at as *mut c_void);
    word.expect("it points to its own memory").cast_unsigned()
}

fn address(id: Pid, at: u64) -> Address {
    let first = word(id, at).to_ne_bytes();
    let family = u16::from_ne_bytes([first[0], first[1]]);
    let port = u16::from_be_bytes([first[2], first[3]]);
    let ip: IpAddr = match i32::from(family) {
        libc::AF_UNIX => return Address::Unix,
        libc::AF_INET => Ipv4Addr::new(first[4], first[5], first[6], first[7]).into(),
        libc::AF_INET6 => {
            let halves = [word(id, at + 8), word(id, at + 16)].map(u64::to_ne_bytes);
            Ipv6Addr::from(<[u8; 16]>::try_from(halves.concat()).unwrap()).into()
        }
        _ => return Address::Other(family),
    };
    Address::Internet(SocketAddr::new(ip, port))
}
