//! Ends what a provider has started and left behind, on Unix (RIG-LIFE-001, RIG-AUTH-003).
//!
//! A provider can start a command in a process group of its own. Once the provider is gone,
//! nothing else ties that command to it: its parent is another one then. Two things stay:
//!
//! - **The session.** The host starts each provider as the leader of a session of its own, and
//!   whatever it starts belongs to that until it makes another one. As long as one of them is
//!   there, the system gives the number of the session to nobody else.
//! - **A name in the environment,** for what has made a session of its own. Each run has one,
//!   which everything that the provider starts inherits.
//!
//! What this doesn't end is a process that has neither. Some providers give their commands a
//! variable of their own, and by that the host notices some of these and says so.
//!
//! If the host itself is killed, nobody is left to look. So a program that starts providers
//! can keep a [`Guard`] beside it, which is a process of its own.

use std::collections::BTreeSet;
use std::io::{self, BufRead, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal};

const NAME: &str = "ZRIG_RUN";

/// How long to go on looking. A process that is killed is gone within milliseconds, unless
/// the system holds it, for example for a disk that does not answer.
const LONGEST: Duration = Duration::from_secs(2);

/// What is closing down when its provider has exited by itself may take this long.
const GRACE: Duration = Duration::from_secs(1);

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

/// Everything that one run has started.
pub(crate) struct Whole {
    mark: Mark,
    session: Pid,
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

    /// `leader` was started with this name, and leads a session of its own. Until the
    /// result is dropped, its exit status must not be collected.
    pub fn started(self, leader: Pid) -> Whole {
        let mut watched = watched();
        watched.sessions.insert(leader.as_raw_nonzero().get());
        watched.tell('+', leader);
        Whole {
            mark: self,
            session: leader,
        }
    }
}

impl Whole {
    /// Ends every process of the run that is still there. False if one may go on. It
    /// blocks for as long as that takes. With `gently`, they first get a moment to end by
    /// themselves.
    pub fn end_all(&self, gently: bool) -> bool {
        let sought = Sought {
            variable: Variable::Is(format!("{NAME}={}", self.mark.0)),
            sessions: [self.session.as_raw_nonzero().get()].into(),
        };
        sought.end(gently)
    }
}

impl Drop for Whole {
    /// From now on, the number of the session can become somebody else's.
    fn drop(&mut self) {
        let mut watched = watched();
        watched
            .sessions
            .remove(&self.session.as_raw_nonzero().get());
        watched.tell('-', self.session);
    }
}

/// Whether a process still has this variable after a moment, or nobody can say. It ends
/// none, and blocks for as long as it looks.
pub(crate) fn is_left((name, value): &(String, String)) -> bool {
    let sought = Sought {
        variable: Variable::Is(format!("{name}={value}")),
        sessions: BTreeSet::new(),
    };
    !until_none(|| sought.find(), |_| {}, LONGEST)
}

/// What the guard of this process has to know.
#[derive(Default)]
struct Watched {
    sessions: BTreeSet<i32>,
    /// The guard's process, and its input. That closes with this process, and nobody else
    /// has it.
    guard: Option<(u32, ChildStdin)>,
}

impl Watched {
    fn tell(&mut self, what: char, session: Pid) {
        if let Some((_, guard)) = &mut self.guard {
            // If the guard is gone, the next one hears it at its start.
            let _ = guard.write_all(format!("{what}{}\n", session.as_raw_nonzero()).as_bytes());
        }
    }
}

fn watched() -> MutexGuard<'static, Watched> {
    static WATCHED: OnceLock<Mutex<Watched>> = OnceLock::new();
    let watched = WATCHED.get_or_init(Mutex::default).lock();
    watched.unwrap_or_else(PoisonError::into_inner)
}

/// A process that ends everything that the providers of this process have started, once this
/// process is gone, however it went. It ends by itself then, and also when this is dropped.
/// Only the last one that was started counts.
pub struct Guard(Child);

impl Guard {
    /// `command` has to start a process that calls [`stand_guard`].
    pub fn start(mut command: Command) -> io::Result<Self> {
        // If a provider of another host has started this one, that host ends it with all
        // else of its run. The guard has to outlive that, so it leaves that run.
        command.env_remove(NAME);
        // First, so that no run is missed.
        let mut watched = watched();
        let mut process = command.stdin(Stdio::piped()).spawn()?;
        let mut alive = process.stdin.take().expect("it is piped");
        let mut told = format!("{}\n", of_this_process()?);
        for session in &watched.sessions {
            told += &format!("+{session}\n");
        }
        alive.write_all(told.as_bytes())?;
        watched.guard = Some((process.id(), alive));
        Ok(Self(process))
    }

    /// False once it has ended. Then another one is needed.
    pub fn stands(&mut self) -> bool {
        matches!(self.0.try_wait(), Ok(None))
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut watched = watched();
        watched.guard.take_if(|(id, _)| *id == self.0.id());
    }
}

/// What the process of a [`Guard`] does. False if something may go on.
pub fn stand_guard() -> bool {
    // Works because it leads no group yet.
    let _ = rustix::process::setsid();
    let Some((name, sessions)) = hear(io::stdin().lock()) else {
        // It went before it could start anything.
        return true;
    };
    let variable = Variable::Begins(format!("{NAME}={name}-"));
    // The provider has seen that its input closed, and may be closing down.
    Sought { variable, sessions }.end(true)
}

/// Comes back when the other process has ended, with what its runs are called and with the
/// sessions of those that were not over.
fn hear(mut input: impl BufRead) -> Option<(String, BTreeSet<i32>)> {
    let mut name = None;
    let mut sessions = BTreeSet::new();
    let mut line = String::new();
    while matches!(input.read_line(&mut line), Ok(1..)) {
        let Some(said) = line.strip_suffix('\n') else {
            break;
        };
        let session = |number: &str| number.parse::<i32>().ok();
        if let Some(session) = said.strip_prefix('+').and_then(session) {
            sessions.insert(session);
        } else if let Some(session) = said.strip_prefix('-').and_then(session) {
            sessions.remove(&session);
        } else {
            name = Some(said.to_owned());
        }
        line.clear();
    }
    Some((name?, sessions))
}

enum Variable {
    Is(String),
    Begins(String),
}

/// Every process that is in one of these sessions, or has such a variable.
struct Sought {
    variable: Variable,
    sessions: BTreeSet<i32>,
}

impl Sought {
    /// Again and again, because one that is just starting another is not alone.
    fn end(&self, gently: bool) -> bool {
        gently && until_none(|| self.find(), |_| {}, GRACE)
            || until_none(|| self.find(), |id| self.end_one(id), LONGEST)
    }

    fn is_named(&self, variable: &[u8]) -> bool {
        match &self.variable {
            Variable::Is(name) => variable == name.as_bytes(),
            Variable::Begins(name) => variable.starts_with(name.as_bytes()),
        }
    }
}

#[cfg(not(target_os = "macos"))]
impl Sought {
    fn find(&self) -> io::Result<Vec<Pid>> {
        let mut found = Vec::new();
        for entry in std::fs::read_dir("/proc")? {
            let id = entry?.file_name().to_str().and_then(|id| id.parse().ok());
            if let Some(id) = id.and_then(Pid::from_raw)
                && self.has(id)
            {
                found.push(id);
            }
        }
        Ok(found)
    }

    /// The environment of another user's process cannot be read, but its session can.
    fn has(&self, id: Pid) -> bool {
        let read = |file| std::fs::read(format!("/proc/{}/{file}", id.as_raw_nonzero()));
        // The name of the program can have spaces and brackets in it.
        let Ok(stat) = read("stat") else { return false };
        let stat = String::from_utf8_lossy(&stat);
        let mut facts = stat
            .rsplit(')')
            .next()
            .unwrap_or_default()
            .split(' ')
            .skip(1);
        // One that has ended and is still listed starts nothing any more.
        if matches!(facts.next(), None | Some("Z" | "X")) {
            return false;
        }
        let session = facts.nth(2).and_then(|session| session.parse().ok());
        session.is_some_and(|session| self.sessions.contains(&session))
            || read("environ")
                .is_ok_and(|all| all.split(|byte| *byte == 0).any(|it| self.is_named(it)))
    }

    /// Ends this process, but only if it belongs to the run itself. Since it was found, it
    /// can have ended, and its number can have passed to another program.
    fn end_one(&self, id: Pid) {
        use rustix::process::{PidfdFlags, pidfd_open, pidfd_send_signal};
        // It stays with the process that has the number now, and never means another one.
        if let Ok(process) = pidfd_open(id, PidfdFlags::empty())
            && self.has(id)
        {
            let _ = pidfd_send_signal(process, Signal::KILL);
        }
    }
}

#[cfg(target_os = "macos")]
impl Sought {
    fn find(&self) -> io::Result<Vec<Pid>> {
        self.list(&["-A"])
    }

    /// macOS has no files for this, and `ps` shows the environment behind the command.
    fn list(&self, which: &[&str]) -> io::Result<Vec<Pid>> {
        let listed = Command::new("/bin/ps")
            .args(which)
            .args(["-E", "-ww", "-o", "pid=,stat=,command="])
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
            let id = Pid::from_raw(words.next()?.parse().ok()?)?;
            // One that has ended and is still listed starts nothing any more.
            if words.next()?.starts_with('Z') {
                return None;
            }
            let session = rustix::process::getsid(Some(id)).ok();
            let session = session.map(|session| session.as_raw_nonzero().get());
            let is_one = session.is_some_and(|session| self.sessions.contains(&session))
                || words.any(|word| self.is_named(word.as_bytes()));
            is_one.then_some(id)
        });
        Ok(lines.collect())
    }

    /// Ends this process, but only if it belongs to the run itself. macOS has no handle
    /// that stays with a process. It gives numbers out in order up to 99999, so between the
    /// look and the signal tens of thousands of processes would have to start.
    fn end_one(&self, id: Pid) {
        let number = id.as_raw_nonzero().to_string();
        if self.list(&["-p", &number]).is_ok_and(|found| found == [id]) {
            let _ = rustix::process::kill_process(id, Signal::KILL);
        }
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

    /// The number of a session that is over can be somebody else's by now.
    #[test]
    fn the_guard_knows_which_runs_are_not_over() {
        let hear = |said: &str| hear(said.as_bytes());
        let known =
            |sessions: &[i32]| Some(("run-a".to_owned(), sessions.iter().copied().collect()));
        assert_eq!(hear("run-a\n+7\n-7\n+8\n+9\n"), known(&[8, 9]));
        assert_eq!(hear("run-a\n+7\n-7\n"), known(&[]));
        // The other one was killed in the middle of a word.
        assert_eq!(hear("run-a\n+7\n+88"), known(&[7]));
        assert_eq!(hear("run"), None);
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

        let sought = Sought {
            variable: Variable::Is(format!("{NAME}={}", mark.0)),
            sessions: BTreeSet::new(),
        };
        for other in &others {
            sought.end_one(Pid::from_child(other));
        }
        let ended = sought.end(false);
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
