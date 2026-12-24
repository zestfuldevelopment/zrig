//! Ends what a provider has started and left behind, on Unix (RIG-LIFE-001, RIG-AUTH-003).
//!
//! A provider can start a command in a process group or a session of its own. Once the
//! provider is gone, nothing else ties that command to it: its parent is another one then.
//! So the host gives each run a name in an environment variable, which everything that the
//! provider starts inherits, and which the system shows for as long as a process runs.
//!
//! What this doesn't end is a process that was started without that variable, or that has
//! written over its own environment. Some providers give their commands a variable of their
//! own, and by that the host notices some of these and says so.
//!
//! If the host itself is killed, nobody is left to look. So a program that starts providers
//! can keep a [`Guard`] beside it, which is a process of its own.

use std::io::{self, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal};

const NAME: &str = "ZRIG_RUN";

/// How long to go on looking. A process that is killed is gone within milliseconds, unless
/// the system holds it, for example for a disk that does not answer.
const LONGEST: Duration = Duration::from_secs(2);

/// What the names of all runs of this process begin with.
fn of_this_process() -> io::Result<&'static str> {
    static NAME: OnceLock<String> = OnceLock::new();
    if let Some(name) = NAME.get() {
        return Ok(name);
    }
    let random = String::from(crate::listen::random()?);
    // With a word in front, so that nobody takes it for a number.
    Ok(NAME.get_or_init(|| format!("run-{}", &random[..32])))
}

/// The name of one run. Nobody else has it, so nobody else's processes are ended.
pub(crate) struct Mark(String);

impl Mark {
    pub fn new() -> io::Result<Self> {
        static RUNS: AtomicU64 = AtomicU64::new(1);
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        Ok(Self(format!("{}-{run}", of_this_process()?)))
    }

    /// For the provider's environment.
    pub fn variable(&self) -> (&str, &str) {
        (NAME, &self.0)
    }

    /// Ends every process of the run that is still there. False if one may go on. It
    /// blocks for as long as that takes.
    pub fn end_all(&self) -> bool {
        let marked = format!("{NAME}={}", self.0);
        end(&|variable| variable == marked.as_bytes())
    }
}

/// Whether a process still has this variable after a moment, or nobody can say. It ends
/// none, and blocks for as long as it looks.
pub(crate) fn is_left((name, value): &(String, String)) -> bool {
    let sign = format!("{name}={value}");
    let find = || find(&|variable| variable == sign.as_bytes());
    !until_none(find, |_| {}, LONGEST)
}

/// A process that ends everything that the providers of this process have started, once this
/// process is gone, however it went. It ends by itself then, and also when this is dropped.
pub struct Guard {
    process: Child,
    /// Closes with this process. Nobody else has it.
    _alive: ChildStdin,
}

impl Guard {
    /// `command` has to start a process that calls [`stand_guard`].
    pub fn start(mut command: Command) -> io::Result<Self> {
        // If a provider of another host has started this one, that host ends it with all
        // else that has the name. The guard has to outlive that.
        command.env_remove(NAME);
        let mut process = command.stdin(Stdio::piped()).spawn()?;
        let mut alive = process.stdin.take().expect("it is piped");
        alive.write_all(format!("{}\n", of_this_process()?).as_bytes())?;
        Ok(Self {
            process,
            _alive: alive,
        })
    }

    /// False once it has ended. Then another one is needed.
    pub fn stands(&mut self) -> bool {
        matches!(self.process.try_wait(), Ok(None))
    }
}

/// What the process of a [`Guard`] does. False if something may go on.
pub fn stand_guard() -> bool {
    let mut said = String::new();
    // It ends when the other process does. Nobody writes there after the first line.
    let _ = io::stdin().read_to_string(&mut said);
    let Some(name) = said.strip_suffix('\n').filter(|name| !name.is_empty()) else {
        // It went before it could start anything.
        return true;
    };
    let marked = format!("{NAME}={name}-");
    end(&|variable| variable.starts_with(marked.as_bytes()))
}

/// Again and again, because one that is just starting another is not alone.
fn end(is_marked: &impl Fn(&[u8]) -> bool) -> bool {
    until_none(|| find(is_marked), |id| end_one(id, is_marked), LONGEST)
}

/// Ends this process, but only if it has the mark itself. Since it was found, it can have
/// ended, and its number can have passed to another program.
#[cfg(not(target_os = "macos"))]
fn end_one(id: Pid, is_marked: &impl Fn(&[u8]) -> bool) {
    use rustix::process::{PidfdFlags, pidfd_open, pidfd_send_signal};
    // It stays with the process that has the number now, and never means another one.
    if let Ok(process) = pidfd_open(id, PidfdFlags::empty())
        && has_mark(id, is_marked)
    {
        let _ = pidfd_send_signal(process, Signal::KILL);
    }
}

/// macOS has no such handle. It gives numbers out in order up to 99999, so between the look
/// and the signal tens of thousands of processes would have to start.
#[cfg(target_os = "macos")]
fn end_one(id: Pid, is_marked: &impl Fn(&[u8]) -> bool) {
    let number = id.as_raw_nonzero().to_string();
    if list(&["-p", &number], is_marked).is_ok_and(|found| found == [id]) {
        let _ = rustix::process::kill_process(id, Signal::KILL);
    }
}

fn until_none(
    find: impl Fn() -> io::Result<Vec<Pid>>,
    act: impl Fn(Pid),
    longest: Duration,
) -> bool {
    let until = Instant::now() + longest;
    loop {
        match find() {
            Ok(found) if found.is_empty() => return true,
            Ok(found) => found.into_iter().for_each(&act),
            Err(_) => return false,
        }
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Every process that has such a variable in its environment. One that has ended and is
/// still listed has none any more.
#[cfg(not(target_os = "macos"))]
fn find(is_marked: &impl Fn(&[u8]) -> bool) -> io::Result<Vec<Pid>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let id = entry?.file_name().to_str().and_then(|id| id.parse().ok());
        if let Some(id) = id.and_then(Pid::from_raw)
            && has_mark(id, is_marked)
        {
            found.push(id);
        }
    }
    Ok(found)
}

/// False for a process of another user, whose environment cannot be read.
#[cfg(not(target_os = "macos"))]
fn has_mark(id: Pid, is_marked: &impl Fn(&[u8]) -> bool) -> bool {
    let environment = std::fs::read(format!("/proc/{}/environ", id.as_raw_nonzero()));
    environment.is_ok_and(|all| all.split(|byte| *byte == 0).any(is_marked))
}

#[cfg(target_os = "macos")]
fn find(is_marked: &impl Fn(&[u8]) -> bool) -> io::Result<Vec<Pid>> {
    list(&["-A"], is_marked)
}

/// macOS has no such files, and `ps` shows the environment behind the command.
#[cfg(target_os = "macos")]
fn list(which: &[&str], is_marked: &impl Fn(&[u8]) -> bool) -> io::Result<Vec<Pid>> {
    let listed = Command::new("/bin/ps")
        .args(which)
        .args(["-E", "-ww", "-o", "pid=,command="])
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()?;
    if !listed.status.success() {
        return Err(io::Error::other("ps has failed"));
    }
    let listed = String::from_utf8_lossy(&listed.stdout);
    let lines = listed.lines().filter_map(|line| {
        let mut words = line.split_ascii_whitespace();
        let id = words.next()?.parse().ok()?;
        words.any(|word| is_marked(word.as_bytes())).then_some(id)
    });
    Ok(lines.filter_map(Pid::from_raw).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_so_when_something_may_go_on() {
        let short = Duration::from_millis(20);
        assert!(until_none(|| Ok(Vec::new()), |_| {}, Duration::ZERO));
        let unreadable = || Err(io::Error::other("unreadable"));
        assert!(!until_none(unreadable, |_| {}, LONGEST));
        // One that is always there, whatever is done to it.
        let id = Pid::from_raw(1).unwrap();
        assert!(!until_none(|| Ok(vec![id]), |_| {}, short));
    }

    fn sleeper(mark: Option<&str>) -> Child {
        let mut command = Command::new("/bin/sleep");
        command.arg("60").env_remove(NAME);
        command.envs(mark.map(|mark| (NAME, mark)));
        command.spawn().unwrap()
    }

    fn goes_on(child: &mut Child) -> bool {
        std::thread::sleep(Duration::from_millis(100));
        child.try_wait().unwrap().is_none()
    }

    /// RIG-LIFE-001: the process that has the number of a marked one by now, and one of
    /// another run, even if its name begins with this one's, are left alone.
    #[test]
    fn it_ends_nothing_but_what_belongs_to_the_run() {
        let mark = Mark::new().unwrap();
        let mut its_own = sleeper(Some(&mark.0));
        let others = [
            Some(format!("{}1", mark.0)),
            Some(mark.0.to_uppercase()),
            None,
        ];
        let mut others = others.map(|name| sleeper(name.as_deref()));
        assert!(goes_on(&mut its_own));

        let marked = format!("{NAME}={}", mark.0);
        let is_marked = |variable: &[u8]| variable == marked.as_bytes();
        for other in &others {
            end_one(Pid::from_child(other), &is_marked);
        }
        let ended = mark.end_all();
        let left = others.each_mut().map(goes_on);
        let own_goes_on = goes_on(&mut its_own);
        for child in others.iter_mut().chain([&mut its_own]) {
            let _ = child.kill();
            child.wait().unwrap();
        }
        assert!(ended && !own_goes_on);
        assert_eq!(left, [true; 3]);
    }
}
