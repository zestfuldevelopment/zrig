//! RIG-PRIV-001, observed from the operating system: a whole run of the host with a
//! provider process, two views, a tool call and a decision, from its start to its stop.
//!
//! The host and its views run in a process of their own, which is watched in two ways:
//!
//! - On every system, the sockets of both processes are listed again and again. A
//!   connection that opens and closes between two lists is missed.
//! - On Linux, both are also followed at every system call, so nothing is missed. A
//!   process can be followed by one other only. These tests are therefore left out where
//!   the whole build is traced, and CI runs them in a step of its own.

mod support;

use std::io::Read;
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, Stdio};
use std::time::Duration;

use support::running::{KEY, Remote, random_ids};
use support::{actor, decide, is_ready, within};
use zrig_bridge::Bridge;
use zrig_client::connect::Target;
use zrig_core::Session;
use zrig_host::demo::{self, Scripted};
use zrig_host::host::{Host, Input, Limits};
use zrig_host::process::{Hosted, Setup};
use zrig_host::run;
use zrig_proto::*;
use zrig_provider::{ApprovalPosture, OpenSession};
use zrig_store::FsDisk;

#[cfg(target_os = "linux")]
#[path = "support/trace.rs"]
mod trace;

/// The directory of the run.
const ROOT: &str = "ZRIG_TEST_ROOT";
/// Set if the second view comes over loopback, as the phone's simulator does.
const LOOPBACK: &str = "ZRIG_TEST_LOOPBACK";
/// Where a process connects to although it must not.
const HOST_LEAKS_TO: &str = "ZRIG_TEST_HOST_LEAKS_TO";
const PROVIDER_LEAKS_TO: &str = "ZRIG_TEST_PROVIDER_LEAKS_TO";
/// Set if that connection closes at once, so that a list would hardly show it.
const BRIEFLY: &str = "ZRIG_TEST_BRIEFLY";

fn helper(name: &str) -> [String; 4] {
    ["--ignored", "--exact", "--nocapture", name].map(Into::into)
}

/// Makes the planted connection, if there is one. It stays until the process ends, or
/// closes at once.
fn leak(variable: &str) {
    if let Ok(port) = std::env::var(variable) {
        let port: u16 = port.parse().unwrap();
        let connection = TcpStream::connect(("127.0.0.1", port)).unwrap();
        if std::env::var_os(BRIEFLY).is_none() {
            std::mem::forget(connection);
        }
    }
}

/// Not a test of its own. The run starts it as the provider.
#[test]
#[ignore = "helper process"]
fn the_provider() {
    let root = PathBuf::from(std::env::var_os(ROOT).unwrap());
    std::fs::write(root.join("provider"), std::process::id().to_string()).unwrap();
    leak(PROVIDER_LEAKS_TO);
    let plan = demo::plan(Duration::from_millis(60));
    let code = demo::play(plan, Some(root.join("record"))).unwrap();
    std::process::exit(code);
}

/// Not a test of its own. Each of its threads starts the next one and ends, so there is
/// always one on its way while they are taken. The last one makes a socket once it is
/// watched.
#[test]
#[ignore = "helper process"]
fn threads_that_keep_coming() {
    fn start(left: usize, done: std::sync::mpsc::Sender<()>) {
        std::thread::spawn(move || {
            if left > 0 {
                return start(left - 1, done);
            }
            std::io::stdin().read_exact(&mut [0]).unwrap();
            drop(std::net::UdpSocket::bind("127.0.0.1:0").unwrap());
            done.send(()).unwrap();
        });
    }
    let (done, is_done) = std::sync::mpsc::channel();
    start(300, done);
    is_done.recv().unwrap();
}

/// Not a test of its own. The others start it and look at what it does.
#[tokio::test]
#[ignore = "helper process"]
async fn a_whole_run() {
    // Until it is watched.
    std::io::stdin().read_exact(&mut [0]).unwrap();
    leak(HOST_LEAKS_TO);
    let root = PathBuf::from(std::env::var_os(ROOT).unwrap());
    let loopback = std::env::var_os(LOOPBACK).is_some();
    let directory = root.join("s");
    let project = root.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let disk = FsDisk::open(&directory).unwrap();
    let mut host: Host<Session, _> =
        Host::open(disk, random_ids(), Limits::default(), 1000).unwrap();
    let admit = Input::Admit {
        actor: actor("phone"),
        label: "Phone".into(),
        can: demo::PHONE_CAN.to_vec(),
        key: Some(KEY),
    };
    host.input(1000, admit).unwrap();
    host.commit().unwrap();
    let session = host.session().clone();

    let passed_on = [ROOT, PROVIDER_LEAKS_TO, BRIEFLY];
    let env = passed_on.map(|name| Some((name.to_owned(), std::env::var(name).ok()?)));
    let setup = Setup {
        provider: Scripted {
            program: std::env::current_exe().unwrap(),
            args: helper("the_provider").map(Into::into).to_vec(),
            env: env.into_iter().flatten().collect(),
            confirms: true,
        },
        bridge: Bridge::new,
        open: OpenSession {
            cwd: project,
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        },
        label: "Scripted provider".into(),
        directory: None,
        limits: run::Limits::default(),
    };
    let hosted = Hosted::start(host, &directory, loopback, setup)
        .await
        .unwrap();
    let port = hosted.server().port();
    assert_eq!(port.is_some(), loopback);
    if let Some(port) = port {
        std::fs::write(root.join("port"), port.to_string()).unwrap();
    }

    let local = || Target::local(&directory).unwrap();
    let second = match port {
        Some(port) => Target::Loopback {
            port,
            device: actor("phone"),
            key: KEY,
        },
        None => local(),
    };
    let mut first = Remote::attach(local(), session.clone());
    let mut second = Remote::attach(second, session);
    for view in [&mut first, &mut second] {
        view.until("a run", |replica, _| is_ready(replica.state(), 1))
            .await;
    }
    first.submit("c1", "Please install it.");
    second
        .until("a request", |replica, _| {
            !replica.state().requests.is_empty()
        })
        .await;
    let answer = decide(second.replica.as_ref().unwrap().state(), Effect::Allow);
    second.commands.send(second.command("c2", answer)).unwrap();
    for view in [&mut first, &mut second] {
        view.until("the end of the turn", |replica, _| {
            let turn = replica.state().turns.last();
            turn.is_some_and(|turn| turn.outcome == Some(TurnOutcome::Completed))
        })
        .await;
    }
    hosted.stop().await.unwrap();
}

/// What was seen of one whole run.
struct Watched {
    /// Every use of the internet that a run must not make, in words.
    forbidden: Vec<String>,
    /// How much was seen of what it may do, to show that somebody looked.
    allowed: usize,
}

/// One of the two ways to watch it.
#[derive(Clone, Copy)]
struct Look {
    at: fn(Child, &Path) -> Watched,
    /// Whether it sees a connection that closes at once.
    briefly: bool,
}

const LISTED: Look = Look {
    at: list,
    briefly: false,
};

/// Runs it once, and checks that the run itself was as it should be.
fn watch(look: Look, loopback: bool, leak: Option<(&str, u16)>) -> Watched {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let mut program = Program::new(std::env::current_exe().unwrap());
    program
        .args(helper("a_whole_run"))
        .env(ROOT, root)
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    if loopback {
        program.env(LOOPBACK, "yes");
    }
    if let Some((who, port)) = leak {
        program.env(who, port.to_string());
    }
    if look.briefly {
        program.env(BRIEFLY, "yes");
    }
    let watched = (look.at)(program.spawn().unwrap(), root);
    let record = std::fs::read_to_string(root.join("record")).unwrap();
    let count = |what| record.lines().filter(|line| line.starts_with(what)).count();
    assert_eq!((count("started"), count("received ")), (1, 2), "{record}");
    assert_eq!((count("ran make test"), count("ran make install")), (1, 1));
    watched
}

/// A number that a process of the run has written down.
fn noted(root: &Path, name: &str) -> Option<u32> {
    let text = std::fs::read_to_string(root.join(name)).ok()?;
    text.parse().ok()
}

fn list(mut child: Child, root: &Path) -> Watched {
    use std::collections::BTreeSet;
    let mut seen = BTreeSet::new();
    let mut lists_with_both = 0;
    drop(std::io::Write::write_all(
        &mut child.stdin.take().unwrap(),
        b"\n",
    ));
    let exit = loop {
        let provider = noted(root, "provider");
        let processes: Vec<u32> = [Some(child.id()), provider].into_iter().flatten().collect();
        let found = internet_sockets(&processes);
        if let Some(exit) = child.try_wait().unwrap() {
            break exit;
        }
        lists_with_both += usize::from(provider.is_some());
        seen.extend(found);
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(exit.success(), "{exit}");
    let port = noted(root, "port");
    let is_allowed = |line: &String| {
        let Some(port) = port else { return false };
        let own = format!("127.0.0.1:{port}");
        let ends: Vec<&str> = line
            .split_whitespace()
            .flat_map(|word| word.split("->"))
            .filter(|word| word.contains(':'))
            .collect();
        let is_local = |end: &&str| end.starts_with("127.0.0.1:") || *end == "0.0.0.0:0";
        ends.contains(&own.as_str()) && ends.iter().all(is_local)
    };
    println!("{lists_with_both} lists with both processes: {seen:?}");
    let (allowed, forbidden): (Vec<_>, Vec<_>) = seen.into_iter().partition(is_allowed);
    Watched {
        forbidden,
        // Without the listener there is nothing to see, so the lists count.
        allowed: lists_with_both.min(if port.is_some() {
            allowed.len()
        } else {
            usize::MAX
        }),
    }
}

/// Every internet socket of these processes, one line each.
#[cfg(target_os = "linux")]
fn internet_sockets(processes: &[u32]) -> Vec<String> {
    let mut found = Vec::new();
    for id in processes {
        // It may end at any time.
        let Ok(files) = std::fs::read_dir(format!("/proc/{id}/fd")) else {
            continue;
        };
        let targets = files.filter_map(|file| std::fs::read_link(file.ok()?.path()).ok());
        let sockets: Vec<String> = targets
            .filter_map(|target| {
                let inode = target.to_str()?.strip_prefix("socket:[")?;
                Some(inode.strip_suffix(']')?.to_owned())
            })
            .collect();
        for table in ["tcp", "tcp6", "udp", "udp6"] {
            let lines = std::fs::read_to_string(format!("/proc/{id}/net/{table}"));
            for line in lines.unwrap_or_default().lines().skip(1) {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if sockets.iter().any(|inode| inode == fields[9]) {
                    let (own, other) = (in_words(fields[1]), in_words(fields[2]));
                    found.push(format!("{table} {own} {other}"));
                }
            }
        }
    }
    found
}

/// An IPv4 address as the kernel lists it, in hexadecimal. A longer one stays as it is.
#[cfg(target_os = "linux")]
fn in_words(listed: &str) -> String {
    let (ip, port) = listed.split_once(':').unwrap();
    let port = u16::from_str_radix(port, 16).unwrap();
    let ip = u32::from_str_radix(ip, 16)
        .map(|raw| std::net::Ipv4Addr::from(raw.to_ne_bytes()).to_string());
    format!("{}:{port}", ip.unwrap_or_else(|_| listed.to_owned()))
}

#[cfg(target_os = "macos")]
fn internet_sockets(processes: &[u32]) -> Vec<String> {
    let ids: Vec<String> = processes.iter().map(ToString::to_string).collect();
    let output = Program::new("/usr/sbin/lsof")
        .args(["-nP", "-a", "-i", "-p", &ids.join(",")])
        .output()
        .unwrap();
    let lines = String::from_utf8(output.stdout).unwrap();
    lines.lines().skip(1).map(str::to_owned).collect()
}

#[cfg(windows)]
fn internet_sockets(processes: &[u32]) -> Vec<String> {
    let output = Program::new("netstat").arg("-ano").output().unwrap();
    let is_theirs = |line: &&str| {
        let last = line.split_whitespace().last().unwrap_or_default();
        processes.iter().any(|id| id.to_string() == last)
    };
    let lines = String::from_utf8_lossy(&output.stdout);
    lines.lines().filter(is_theirs).map(str::to_owned).collect()
}

const LIMIT: Duration = Duration::from_secs(60);

fn nothing_leaves(look: Look, loopback: bool) {
    within(LIMIT, move || {
        let watched = watch(look, loopback, None);
        assert_eq!(watched.forbidden, [""; 0]);
        assert!(watched.allowed > 0);
    });
}

/// The other tests would fail for a connection that somebody makes. It goes to this one
/// and not to the internet, which they don't tell apart.
fn a_planted_connection_is_seen(look: Look, who: &'static str) {
    within(LIMIT, move || {
        for loopback in [false, true] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let forbidden = watch(look, loopback, Some((who, port))).forbidden;
            let planted = format!("127.0.0.1:{port}");
            let is_seen = forbidden.iter().any(|line| line.contains(&planted));
            assert!(is_seen, "loopback {loopback}: {forbidden:?}");
        }
    });
}

#[test]
fn rig_priv_001_a_whole_run_shows_no_internet_connection() {
    nothing_leaves(LISTED, false);
}

/// The listener for the phone's simulator is on 127.0.0.1, and nothing else is used.
#[test]
fn rig_priv_001_a_whole_run_over_loopback_shows_only_this_computer() {
    nothing_leaves(LISTED, true);
}

#[test]
fn a_lasting_connection_of_the_host_is_seen() {
    a_planted_connection_is_seen(LISTED, HOST_LEAKS_TO);
}

#[test]
fn a_lasting_connection_of_the_provider_is_seen() {
    a_planted_connection_is_seen(LISTED, PROVIDER_LEAKS_TO);
}

/// CI runs these in a step of its own and counts them. They fail where nothing can be
/// traced, and never leave themselves out.
#[cfg(target_os = "linux")]
mod traced {
    use super::*;

    const TRACED: Look = Look {
        at: look,
        briefly: true,
    };

    fn look(mut child: Child, root: &Path) -> Watched {
        use trace::{Address, Use};
        let seen = trace::follow(&mut child);
        assert_eq!(seen.exit, Some(0));
        let provider = i32::try_from(noted(root, "provider").unwrap()).unwrap();
        assert!(seen.processes.contains(&provider), "{:?}", seen.processes);
        let port = noted(root, "port").map(|port| u16::try_from(port).unwrap());
        let is_allowed = |is: &Use| match is {
            Use::Bind(Address::Unix) | Use::Connect(Address::Unix) | Use::Send(Address::Unix) => {
                true
            }
            // Only for the listener of the phone's simulator, and for that view itself.
            Use::Socket { family, kind } => {
                use nix::libc::{AF_INET, SOCK_STREAM};
                port.is_some() && (*family, *kind) == (AF_INET as u64, SOCK_STREAM as u64)
            }
            Use::Bind(Address::Internet(at)) => port.is_some() && at.to_string() == "127.0.0.1:0",
            Use::Connect(Address::Internet(at)) => {
                port.is_some_and(|port| at.to_string() == format!("127.0.0.1:{port}"))
            }
            _ => false,
        };
        let (allowed, forbidden): (Vec<_>, Vec<_>) = seen.uses.into_iter().partition(is_allowed);
        println!("allowed: {allowed:?}");
        Watched {
            forbidden: forbidden.iter().map(ToString::to_string).collect(),
            allowed: allowed.len(),
        }
    }

    /// A thread can be on its way while the one that starts it is taken. It must not be
    /// left out: whatever it does and starts would go unseen.
    #[test]
    #[ignore = "traces, which a build that is traced itself does not allow"]
    fn a_thread_that_starts_while_the_others_are_taken_is_followed() {
        within(LIMIT, || {
            for round in 0..40 {
                let mut child = Program::new(std::env::current_exe().unwrap())
                    .args(helper("threads_that_keep_coming"))
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .spawn()
                    .unwrap();
                std::thread::sleep(Duration::from_millis(1 + round % 5));
                let seen = trace::follow(&mut child);
                assert_eq!(seen.exit, Some(0));
                let is_socket = |seen: &&trace::Use| matches!(seen, trace::Use::Socket { .. });
                let sockets = seen.uses.iter().filter(is_socket).count();
                assert_eq!(sockets, 1, "round {round}");
            }
        });
    }

    #[test]
    #[ignore = "traces, which a build that is traced itself does not allow"]
    fn rig_priv_001_a_whole_run_makes_no_internet_connection() {
        nothing_leaves(TRACED, false);
    }

    #[test]
    #[ignore = "traces, which a build that is traced itself does not allow"]
    fn rig_priv_001_a_whole_run_over_loopback_stays_on_this_computer() {
        nothing_leaves(TRACED, true);
    }

    #[test]
    #[ignore = "traces, which a build that is traced itself does not allow"]
    fn a_brief_connection_of_the_host_is_seen() {
        a_planted_connection_is_seen(TRACED, HOST_LEAKS_TO);
    }

    #[test]
    #[ignore = "traces, which a build that is traced itself does not allow"]
    fn a_brief_connection_of_the_provider_is_seen() {
        a_planted_connection_is_seen(TRACED, PROVIDER_LEAKS_TO);
    }
}
