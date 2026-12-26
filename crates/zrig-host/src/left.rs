//! Ends what a provider has started and left behind, on Unix (RIG-LIFE-001, RIG-AUTH-003).
//!
//! Which processes those are is in `tree.rs`: what is in the provider's session, and what
//! hangs on the provider by its parents. zrig looks while the provider runs, because once
//! the provider is gone its children have other parents, and then the last look counts.
//!
//! Each run also has a name, which everything that the provider starts inherits. **It ends
//! nothing**, because what a person starts inside a program of the run inherits it too. By
//! it, zrig notices what it has left, and says that this may still be running.
//!
//! If the host itself is killed, nobody is left to look. So a program that starts providers
//! can keep a [`Guard`] beside it, which is a process of its own. The host tells it what
//! its looks have found.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{self, BufRead, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal};

use crate::tree::{Look, Process, Record, Under};

const NAME: &str = "ZRIG_RUN";

/// How long to go on looking. A process that is killed is gone within milliseconds, unless
/// the system holds it, for example for a disk that does not answer.
const LONGEST: Duration = Duration::from_secs(2);

/// What is closing down when its provider has exited by itself may take this long.
const GRACE: Duration = Duration::from_secs(1);

/// What is asked to end may take this long before it is made to, in the provider's session.
const ASKED: Duration = Duration::from_secs(1);

/// The same for what is apart from it, such as an editor or a browser that a command has
/// opened. That can be the person's to see, and may have something to save.
const ASKED_APART: Duration = Duration::from_secs(5);

/// Between two looks while something ends.
const PAUSE: Duration = Duration::from_millis(10);

/// How often the host looks while it has a reason to. On macOS, each look starts `ps`,
/// which took 17 to 18 ms with 560 processes.
pub(crate) const EVERY: Duration = Duration::from_secs(1);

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

/// What became of what a run had started, with the names of the programs as far as zrig
/// has them.
pub(crate) struct Ended {
    /// There is something here if zrig has ended anything outside the provider's session.
    pub apart: Option<Vec<String>>,
    /// An error if something may still be running.
    pub left: Result<(), Vec<String>>,
}

/// Everything that one run has started.
pub(crate) struct Whole {
    mark: Mark,
    leader: Pid,
    /// When the provider was started, as the system counts.
    since: u64,
    record: Record,
}

/// The name of one run. Nobody else has it.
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
        let number = leader.as_raw_nonzero().get();
        // It can have exited already. Until its status is collected, this can still be read.
        let since = system::start_of(number).unwrap_or_default();
        let mut watched = watched();
        watched.runs.insert(number, (since, Vec::new()));
        watched.tell(&started(number, since));
        Whole {
            mark: self,
            leader,
            since,
            record: Record::default(),
        }
    }
}

impl Whole {
    fn number(&self) -> i32 {
        self.leader.as_raw_nonzero().get()
    }

    /// Looks at what hangs on the provider now. True if something does that is not in the
    /// provider's session, so that another look is soon due.
    pub fn look(&mut self) -> bool {
        let number = self.number();
        if let Ok(look) = system::look() {
            self.record.note(&look, number);
            let mut watched = watched();
            let changed = watched.runs.get_mut(&number).is_some_and(|(_, last)| {
                let changed = *last != self.record.last;
                last.clone_from(&self.record.last);
                changed
            });
            if changed {
                watched.tell(&under(number, &self.record.last));
            }
        }
        !self.record.last.is_empty()
    }

    /// Ends what the run takes with it. It blocks for as long as that takes. With
    /// `gently`, the processes first get a moment to end by themselves.
    pub fn end_all(&mut self, gently: bool) -> Ended {
        let number = self.number();
        let apart = end(number, &mut self.record, gently);
        let variable = Variable::Is(format!("{NAME}={}", self.mark.0));
        let left = left(Some((number, self.since, &self.record)), &variable);
        Ended { apart, left }
    }
}

impl Drop for Whole {
    /// From now on, the number of the session can become somebody else's.
    fn drop(&mut self) {
        let number = self.number();
        let mut watched = watched();
        watched.runs.remove(&number);
        watched.tell(&format!("-{number}\n"));
    }
}

/// Ends what the run takes with it. Each is first asked to end, so that for example an
/// editor can save what it holds, and then made to. Returns the names of what it ended
/// outside the provider's session, if there was any.
fn end(leader: i32, record: &mut Record, gently: bool) -> Option<Vec<String>> {
    // Who is chosen stays chosen, also when the parent that it hung on has ended.
    let mut chosen = HashSet::new();
    let mut until_gone = |longest: Duration, act: &mut dyn FnMut(&[&Process])| {
        let until = Instant::now() + longest;
        loop {
            let Ok(look) = system::look() else { return };
            record.note(&look, leader);
            chosen.extend(record.found(&look, leader).ended.iter().map(Process::key));
            let still = look.all().filter(|one| chosen.contains(&one.key()));
            let still: Vec<&Process> = still.collect();
            if still.is_empty() {
                return;
            }
            act(&still);
            if Instant::now() > until {
                return;
            }
            std::thread::sleep(PAUSE);
        }
    };
    if gently {
        until_gone(GRACE, &mut |_| {});
    }
    let asked_at = Instant::now();
    let mut asked = HashSet::new();
    // What was told to end outside the provider's session, with the names.
    let mut apart = Vec::new();
    let mut names = HashMap::new();
    until_gone(ASKED_APART + LONGEST, &mut |still| {
        let new = still.iter().filter(|one| !asked.contains(&one.key()));
        let new = new.filter(|one| one.session != leader);
        let new: Vec<_> = new.map(|one| one.key()).collect();
        if !new.is_empty() {
            // Before they are told to end: afterwards nobody can say what they were.
            let ids: Vec<i32> = new.iter().map(|(id, _)| *id).collect();
            names.extend(system::names(&ids));
            apart.extend(new);
        }
        for one in still {
            let has_to = if one.session == leader {
                ASKED
            } else {
                ASKED_APART
            };
            let is_new = asked.insert(one.key());
            if asked_at.elapsed() >= has_to {
                system::signal(one, Signal::KILL);
            } else if is_new {
                system::signal(one, Signal::TERM);
            }
        }
    });
    ended_of(&system::look().ok()?, &apart, names)
}

/// The names of those that are gone, if any is. One that may not be signalled, or that the
/// system holds, has not ended.
fn ended_of(
    look: &Look,
    told: &[(i32, u64)],
    mut names: HashMap<i32, String>,
) -> Option<Vec<String>> {
    let is_gone = |id, start| look.get(id).is_none_or(|now| now.start != start);
    let gone = told.iter().filter(|(id, start)| is_gone(*id, *start));
    let gone: Vec<i32> = gone.map(|(id, _)| *id).collect();
    if gone.is_empty() {
        return None;
    }
    let names = gone.iter().filter_map(|id| names.remove(id));
    Some(shown(names.collect()))
}

/// What may still be running of a run, or of all runs if only their names are known. `Ok`
/// if zrig can tell that nothing is.
fn left(run: Option<(i32, u64, &Record)>, variable: &Variable) -> Result<(), Vec<String>> {
    // What has just been ended is gone within milliseconds. A look can take longer than that
    // by itself, as under a tracer, and what it saw can be gone by its end. So the time
    // counts from the end of the first look, and there is always a second one.
    let mut until = None;
    loop {
        let unknown = |_| Vec::new();
        let look = system::look().map_err(unknown)?;
        let named = system::named(variable).map_err(unknown)?;
        let may_be = |one: &&Process| {
            named.contains(&one.id)
                || run.is_some_and(|(leader, since, record)| {
                    record.ever.contains(&one.key())
                        || one.session == leader
                        || system::is_hidden(one, &look, since)
                })
        };
        let left: Vec<i32> = look.all().filter(may_be).map(|one| one.id).collect();
        if left.is_empty() {
            return Ok(());
        }
        let until = *until.get_or_insert_with(|| Instant::now() + Duration::from_millis(200));
        if Instant::now() > until {
            let names = system::names(&left).into_iter().map(|(_, name)| name);
            return Err(shown(names.collect()));
        }
        std::thread::sleep(PAUSE);
    }
}

/// A few names of programs, fit to be shown. They can be anything.
fn shown(names: Vec<String>) -> Vec<String> {
    let clean = |name: String| {
        let fits = |it: &char| it.is_ascii_graphic() || *it == ' ';
        name.chars().filter(fits).take(30).collect::<String>()
    };
    let names: BTreeSet<_> = names.into_iter().map(clean).collect();
    names
        .into_iter()
        .filter(|name| !name.is_empty())
        .take(3)
        .collect()
}

/// Whether a process still has this variable after a moment, or nobody can say. It ends
/// none, and blocks for as long as it looks.
pub(crate) fn is_left((name, value): &(String, String)) -> bool {
    let variable = Variable::Is(format!("{name}={value}"));
    let until = Instant::now() + LONGEST;
    loop {
        match system::named(&variable) {
            Ok(found) if found.is_empty() => return false,
            Ok(_) if Instant::now() <= until => std::thread::sleep(PAUSE),
            _ => return true,
        }
    }
}

enum Variable {
    Is(String),
    Begins(String),
}

impl Variable {
    fn is_named(&self, variable: &[u8]) -> bool {
        match self {
            Variable::Is(name) => variable == name.as_bytes(),
            Variable::Begins(name) => variable.starts_with(name.as_bytes()),
        }
    }
}

/// What the guard of this process has to know.
#[derive(Default)]
struct Watched {
    /// By the session of each run that is not over: when it began, and what the last look
    /// has found under its provider.
    runs: BTreeMap<i32, (u64, Vec<Under>)>,
    /// The guard's process, and its input. That closes with this process, and nobody else
    /// has it.
    guard: Option<(u32, ChildStdin)>,
}

impl Watched {
    fn tell(&mut self, line: &str) {
        if let Some((_, guard)) = &mut self.guard {
            // If the guard is gone, the next one hears it at its start.
            let _ = guard.write_all(line.as_bytes());
        }
    }
}

fn started(session: i32, since: u64) -> String {
    format!("+{session} {since}\n")
}

fn under(session: i32, all: &[Under]) -> String {
    let mut line = format!("={session}");
    for it in all {
        let (own, leads) = (u8::from(it.parents_own), u8::from(it.leads));
        let (id, start, parent, parent_start) = (it.id, it.start, it.parent, it.parent_start);
        line += &format!(" {id}:{start}:{parent}:{parent_start}:{own}:{leads}");
    }
    line + "\n"
}

fn watched() -> MutexGuard<'static, Watched> {
    static WATCHED: OnceLock<Mutex<Watched>> = OnceLock::new();
    let watched = WATCHED.get_or_init(Mutex::default).lock();
    watched.unwrap_or_else(PoisonError::into_inner)
}

/// A process that ends what the providers of this process have started, once this process
/// is gone, however it went. It ends by itself then, and also when this is dropped. Only
/// the last one that was started counts.
pub struct Guard(Child);

impl Guard {
    /// `command` has to start a process that calls [`stand_guard`].
    pub fn start(mut command: Command) -> io::Result<Self> {
        // If a provider of another host has started this one, that host has to know it as
        // one of its own.
        command.env_remove(NAME);
        // First, so that no run is missed.
        let mut watched = watched();
        let mut process = command.stdin(Stdio::piped()).spawn()?;
        let mut alive = process.stdin.take().expect("it is piped");
        let mut told = format!("{}\n", of_this_process()?);
        for (session, (since, last)) in &watched.runs {
            told += &started(*session, *since);
            told += &under(*session, last);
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

/// What the process of a [`Guard`] does. `None` if it was left with no run to end, and
/// otherwise whether it can tell that nothing of the runs may go on.
pub fn stand_guard() -> Option<bool> {
    // Works because it leads no group yet.
    let _ = rustix::process::setsid();
    let Some((name, runs)) = hear(io::stdin().lock()) else {
        // It went before it could start anything.
        return None;
    };
    if runs.is_empty() {
        return None;
    }
    let variable = Variable::Begins(format!("{NAME}={name}-"));
    let mut is_all = true;
    for (leader, (since, mut record)) in runs {
        // The provider has seen that its input closed, and may be closing down.
        end(leader, &mut record, true);
        is_all &= left(Some((leader, since, &record)), &variable).is_ok();
    }
    // Runs that are over can have left something too.
    Some(left(None, &variable).is_ok() && is_all)
}

/// By the session of each run that is not over: when it began, and what has been seen.
type Runs = BTreeMap<i32, (u64, Record)>;

/// Comes back when the other process has ended, with what its runs are called and with
/// those that were not over.
fn hear(mut input: impl BufRead) -> Option<(String, Runs)> {
    let mut name = None;
    let mut runs = Runs::new();
    let mut line = String::new();
    while matches!(input.read_line(&mut line), Ok(1..)) {
        // Without its end, the other one was killed in the middle of the line.
        let Some(said) = line.strip_suffix('\n') else {
            break;
        };
        if let Some(said) = said.strip_prefix('+') {
            let mut words = said.split(' ').map(str::parse::<i64>);
            if let (Some(Ok(session)), Some(since)) = (words.next(), said.split(' ').nth(1))
                && let (Ok(session), Ok(since)) = (i32::try_from(session), since.parse())
            {
                runs.insert(session, (since, Record::default()));
            }
        } else if let Some(session) = said.strip_prefix('-').and_then(|it| it.parse().ok()) {
            runs.remove(&session);
        } else if let Some(said) = said.strip_prefix('=') {
            let mut words = said.split(' ');
            let session = words.next().and_then(|it| it.parse().ok());
            if let Some((_, record)) = session.and_then(|it: i32| runs.get_mut(&it)) {
                record.last = words.filter_map(heard).collect();
                let seen = record.last.iter().map(|it| (it.id, it.start));
                record.ever.extend(seen);
            }
        } else {
            name = Some(said.to_owned());
        }
        line.clear();
    }
    Some((name?, runs))
}

fn heard(word: &str) -> Option<Under> {
    let mut parts = word.split(':');
    let mut next = || parts.next();
    Some(Under {
        id: next()?.parse().ok()?,
        start: next()?.parse().ok()?,
        parent: next()?.parse().ok()?,
        parent_start: next()?.parse().ok()?,
        parents_own: next()? == "1",
        leads: next()? == "1",
    })
}

#[cfg(not(target_os = "macos"))]
mod system {
    use super::*;

    fn read(id: i32, file: &str) -> io::Result<Vec<u8>> {
        std::fs::read(format!("/proc/{id}/{file}"))
    }

    fn all_ids() -> io::Result<Vec<i32>> {
        let mut ids = Vec::new();
        for entry in std::fs::read_dir("/proc")? {
            let id = entry?.file_name();
            let id: Option<i32> = id.to_str().and_then(|id| id.parse().ok());
            ids.extend(id);
        }
        Ok(ids)
    }

    /// What `stat` says after the name of the program, which can have spaces and brackets.
    fn facts(id: i32) -> Option<Vec<String>> {
        let stat = read(id, "stat").ok()?;
        let stat = String::from_utf8_lossy(&stat);
        let facts = stat.rsplit(')').next()?.split_ascii_whitespace();
        Some(facts.map(str::to_owned).collect())
    }

    /// Also of one that has ended and is still listed.
    pub fn start_of(id: i32) -> Option<u64> {
        facts(id)?.get(19)?.parse().ok()
    }

    /// One that has ended and is still listed starts nothing any more, so it is not given.
    fn process(id: i32) -> Option<Process> {
        let facts = facts(id)?;
        let mut facts = facts.iter().map(String::as_str);
        if matches!(facts.next()?, "Z" | "X") {
            return None;
        }
        let parent = facts.next()?.parse().ok()?;
        let session = facts.nth(1)?.parse().ok()?;
        let terminal = facts.next()? != "0";
        let start = facts.nth(14)?.parse().ok()?;
        Some(Process {
            id,
            parent,
            session,
            start,
            terminal,
        })
    }

    pub fn look() -> io::Result<Look> {
        Ok(all_ids()?.into_iter().filter_map(process).collect())
    }

    /// Every process that has such a variable.
    pub fn named(variable: &Variable) -> io::Result<HashSet<i32>> {
        let has = |id: &i32| {
            let all = read(*id, "environ");
            all.is_ok_and(|all| all.split(|byte| *byte == 0).any(|it| variable.is_named(it)))
        };
        Ok(all_ids()?.into_iter().filter(has).collect())
    }

    /// Whether `one` could be of a run that began at `since` without anybody being able to
    /// tell: it was started since, its parents don't say where it came from, and the
    /// system doesn't show its environment. A run can't leave the group of the system
    /// (`cgroup`) in which this process is.
    pub fn is_hidden(one: &Process, look: &Look, since: u64) -> bool {
        if one.start < since {
            return false;
        }
        let Ok(me) = i32::try_from(std::process::id()) else {
            return true;
        };
        let group = |of: &str| std::fs::read(format!("/proc/{of}/cgroup")).ok();
        is_cut_off(one, look, me)
            && read(one.id, "environ")
                .is_err_and(|why| why.kind() == io::ErrorKind::PermissionDenied)
            && group(&one.id.to_string()) == group("self")
    }

    pub fn names(ids: &[i32]) -> Vec<(i32, String)> {
        let name = |id: &i32| {
            let name = read(*id, "comm").ok()?;
            Some((*id, String::from_utf8_lossy(&name).trim_end().to_owned()))
        };
        ids.iter().filter_map(name).collect()
    }

    /// Sends a signal, but only if it is still the process that was seen. Since then, it
    /// can have ended, and its number can have passed to another program.
    pub fn signal(one: &Process, signal: Signal) {
        use rustix::process::{PidfdFlags, pidfd_open, pidfd_send_signal};
        let Some(id) = Pid::from_raw(one.id) else {
            return;
        };
        // It stays with the process that has the number now, and never means another one.
        if let Ok(handle) = pidfd_open(id, PidfdFlags::empty())
            && process(one.id).is_some_and(|now| now.start == one.start)
        {
            let _ = pidfd_send_signal(handle, signal);
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;

    fn ps(arguments: &[&str]) -> io::Result<String> {
        let listed = Command::new("/bin/ps")
            .args(arguments)
            .env_clear()
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()?;
        if !listed.status.success() {
            return Err(io::Error::other("ps has failed"));
        }
        Ok(String::from_utf8_lossy(&listed.stdout).into_owned())
    }

    const FACTS: &str = "pid=,ppid=,stat=,tty=,lstart=";

    fn session(id: i32) -> i32 {
        let session = Pid::from_raw(id).and_then(|id| rustix::process::getsid(Some(id)).ok());
        session.map_or(0, |session| session.as_raw_nonzero().get())
    }

    pub fn look() -> io::Result<Look> {
        Ok(listed(&ps(&["-A", "-o", FACTS])?, session))
    }

    /// Every process that has such a variable. `ps` shows the environment behind the
    /// command, but not that of the system's own programs while System Integrity
    /// Protection is on.
    pub fn named(variable: &Variable) -> io::Result<HashSet<i32>> {
        let listed = ps(&["-A", "-E", "-ww", "-o", "pid=,stat=,command="])?;
        let lines = listed.lines().filter_map(|line| {
            let mut words = line.split_ascii_whitespace();
            let id = words.next()?.parse().ok()?;
            if words.next()?.starts_with('Z') {
                return None;
            }
            words
                .any(|word| variable.is_named(word.as_bytes()))
                .then_some(id)
        });
        Ok(lines.collect())
    }

    /// Only [`is_hidden`] asks for it, and that looks at nothing on macOS.
    pub fn start_of(_: i32) -> Option<u64> {
        None
    }

    /// The host says on macOS after every run that something may still be running.
    pub fn is_hidden(_: &Process, _: &Look, _: u64) -> bool {
        false
    }

    pub fn names(ids: &[i32]) -> Vec<(i32, String)> {
        let ids: Vec<_> = ids.iter().map(ToString::to_string).collect();
        let listed = ps(&["-p", &ids.join(","), "-o", "pid=,comm="]).unwrap_or_default();
        let name = |line: &str| {
            let (id, path) = line.trim_start().split_once(' ')?;
            let name = path.rsplit('/').next().unwrap_or(path).trim().to_owned();
            Some((id.parse().ok()?, name))
        };
        listed.lines().filter_map(name).collect()
    }

    /// Sends a signal, but only if it is still the process that was seen. macOS has no
    /// handle that stays with a process. It gives numbers out in order up to 99999, so
    /// between the look and the signal tens of thousands of processes would have to start.
    pub fn signal(one: &Process, signal: Signal) {
        let number = one.id.to_string();
        let now = ps(&["-p", &number, "-o", FACTS]).map(|it| listed(&it, session));
        if let (Some(id), Ok(now)) = (Pid::from_raw(one.id), now)
            && now.get(one.id).is_some_and(|now| now.start == one.start)
        {
            let _ = rustix::process::kill_process(id, signal);
        }
    }
}

/// What `ps` of macOS has printed with [`system`]'s columns. `session` gives the session of
/// a process.
#[cfg(any(test, target_os = "macos"))]
fn listed(all: &str, session: impl Fn(i32) -> i32) -> Look {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let line = |line: &str| {
        let mut words = line.split_ascii_whitespace();
        let id = words.next()?.parse().ok()?;
        let parent = words.next()?.parse().ok()?;
        if words.next()?.starts_with('Z') {
            return None;
        }
        let terminal = !matches!(words.next()?, "??" | "-");
        // The time of the start in words. It only has to be the same for the same process.
        let mut start = DefaultHasher::new();
        words.collect::<Vec<_>>().hash(&mut start);
        Some(Process {
            id,
            parent,
            session: session(id),
            start: start.finish(),
            terminal,
        })
    };
    all.lines().filter_map(line).collect()
}

/// Whether the parents of `one` don't say where it came from: it has been given to the
/// system, or to whoever stands in for the system above the process `me`.
#[cfg(any(test, not(target_os = "macos")))]
fn is_cut_off(one: &Process, look: &Look, me: i32) -> bool {
    let mut above = Some(me);
    while let Some(id) = above {
        if one.parent == id {
            return true;
        }
        above = look
            .get(id)
            .map(|one| one.parent)
            .filter(|parent| *parent > 1);
    }
    one.parent == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The number of a session that is over can be somebody else's by now.
    #[test]
    fn the_guard_knows_which_runs_are_not_over() {
        let hear = |said: &str| {
            let (name, runs) = hear(said.as_bytes())?;
            Some((name, runs.into_keys().collect::<Vec<_>>()))
        };
        let known = |sessions: &[i32]| Some(("run-a".to_owned(), sessions.to_vec()));
        let said = "run-a\n+7 1\n-7\n+8 2\n+9 3\n";
        assert_eq!(hear(said), known(&[8, 9]));
        assert_eq!(hear("run-a\n+7 1\n-7\n"), known(&[]));
        // The other one was killed in the middle of a word.
        assert_eq!(hear("run-a\n+7 1\n+88 2"), known(&[7]));
        assert_eq!(hear("run"), None);
    }

    #[test]
    fn the_guard_hears_what_the_last_look_has_found() {
        let found = [
            Under {
                id: 20,
                start: 200,
                parent: 11,
                parent_start: 110,
                parents_own: true,
                leads: true,
            },
            Under {
                id: 21,
                start: 210,
                parent: 20,
                parent_start: 200,
                parents_own: false,
                leads: false,
            },
        ];
        let said = format!(
            "run-a\n{}{}{}",
            started(7, 1),
            under(7, &found[..1]),
            under(7, &found)
        );
        let (_, runs) = hear(said.as_bytes()).unwrap();
        let (since, record) = &runs[&7];
        assert_eq!((*since, &record.last[..]), (1, &found[..]));
        assert!(record.ever.contains(&(20, 200)) && record.ever.contains(&(21, 210)));
    }

    #[test]
    fn a_process_is_cut_off_if_its_parents_do_not_say_where_it_came_from() {
        let process = |id, parent| Process {
            id,
            parent,
            session: id,
            start: 0,
            terminal: false,
        };
        // This process, 30, is under 20, which is under the system.
        let all = [process(20, 1), process(30, 20), process(40, 30)];
        let look: Look = all.into_iter().collect();
        for (parent, cut_off) in [(1, true), (20, true), (30, true), (40, false), (50, false)] {
            assert_eq!(
                is_cut_off(&process(60, parent), &look, 30),
                cut_off,
                "{parent}"
            );
        }
    }

    /// The columns that `ps` of macOS gives.
    #[test]
    fn it_reads_what_ps_of_macos_prints() {
        let printed = "  10     1 Ss   ??       Thu Dec 24 21:00:00 2026    \n\
                       \x20 11    10 S+   ttys003  Thu Dec 24 21:00:01 2026\n\
                       \x20 12    10 Z    ??       Thu Dec 24 21:00:02 2026\n";
        let look = listed(printed, |id| id + 100);
        let (first, second) = (look.get(10).unwrap(), look.get(11).unwrap());
        assert_eq!(
            (first.parent, first.session, first.terminal),
            (1, 110, false)
        );
        assert_eq!((second.parent, second.terminal), (10, true));
        assert_ne!(first.start, second.start);
        assert!(look.get(12).is_none());
        assert_eq!(listed(printed, |_| 0).get(10).unwrap().start, first.start);
    }

    #[test]
    fn a_few_names_are_shown_and_nothing_else_of_them() {
        let names = ["b\u{1b}[2Jsh", "node", "node", "\n", "a", "z"].map(String::from);
        assert_eq!(shown(names.to_vec()), ["a", "b[2Jsh", "node"]);
    }

    /// RIG-AUTH-003: what zrig may not signal, such as a program of another user, goes on.
    #[test]
    fn only_what_is_gone_is_said_to_have_been_ended() {
        let running = Process {
            id: 7,
            parent: 1,
            session: 7,
            start: 70,
            terminal: false,
        };
        let look: Look = [running].into_iter().collect();
        let names = || HashMap::from([(7, "sudo".to_owned()), (8, "sh".to_owned())]);
        assert_eq!(ended_of(&look, &[(7, 70)], names()), None);
        let some = ended_of(&look, &[(7, 70), (8, 80)], names());
        assert_eq!(some, Some(vec!["sh".to_owned()]));
        // Another process has the number by now.
        let reused = ended_of(&look, &[(7, 60)], names());
        assert_eq!(reused, Some(vec!["sudo".to_owned()]));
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

    fn end_and_collect(mut child: Child) {
        let _ = child.kill();
        child.wait().unwrap();
    }

    /// RIG-LIFE-001: the name of a run ends nothing, and what has it is named. One of
    /// another run has another name, even if it begins with this one's.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn what_only_has_the_name_goes_on_and_is_named() {
        let mark = Mark::new().unwrap();
        let mut its_own = sleeper(Some(&mark.0));
        let another = sleeper(Some(&format!("{}1", mark.0)));
        assert!(goes_on(&mut its_own));
        let variable = Variable::Is(format!("{NAME}={}", mark.0));
        let said = left(None, &variable);
        let own_goes_on = goes_on(&mut its_own);
        end_and_collect(its_own);
        let after = left(None, &variable);
        end_and_collect(another);
        assert_eq!(said, Err(vec!["sleep".to_owned()]));
        assert_eq!(after, Ok(()));
        assert!(own_goes_on);
    }

    /// A shell that does `on_term` when it is asked to end, as the end of a run finds it
    /// once its provider is gone. With `in_the_session`, it is in the provider's. Returns
    /// what it has said, what zrig says it has ended, and how long that took.
    fn end_one_that(
        on_term: &str,
        in_the_session: bool,
    ) -> (String, Option<Vec<String>>, Duration) {
        let directory = tempfile::tempdir().unwrap();
        let said = directory.path().join("said");
        let script = format!(
            "trap '{on_term}' TERM; echo ready >> \"$0\"; while :; do /bin/sleep 0.05; done"
        );
        // In a session of its own, which then counts as the provider's.
        let mut command = if in_the_session {
            let mut command = Command::new(std::env::current_exe().unwrap());
            let helper = "left::tests::a_shell_that_leads_a_session";
            command.args([helper, "--exact", "--nocapture"]);
            command.env("ZRIG_TEST_SCRIPT", &script);
            command.env("ZRIG_TEST_SAID", &said);
            command.stdout(Stdio::null());
            command
        } else {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", &script]).arg(&said);
            command
        };
        let mut child = command.spawn().unwrap();
        while !said.exists() {
            std::thread::sleep(PAUSE);
        }
        let id = i32::try_from(child.id()).unwrap();
        let start = system::look().unwrap().get(id).unwrap().start;
        let mut record = Record::default();
        record.last.push(Under {
            id,
            start,
            parent: 0,
            parent_start: 0,
            parents_own: true,
            leads: false,
        });
        // No session has the other number.
        let leader = if in_the_session { id } else { i32::MAX };
        let at = Instant::now();
        let apart = end(leader, &mut record, false);
        let took = at.elapsed();
        let status = child.wait().unwrap();
        assert!(!status.success() || on_term.contains("exit 0"), "{status}");
        (std::fs::read_to_string(&said).unwrap(), apart, took)
    }

    /// The process of [`end_one_that`] that leads a session. It becomes the shell. Among
    /// the other tests, it does nothing.
    #[test]
    fn a_shell_that_leads_a_session() {
        use std::os::unix::process::CommandExt;
        let Some(script) = std::env::var_os("ZRIG_TEST_SCRIPT") else {
            return;
        };
        rustix::process::setsid().unwrap();
        let said = std::env::var_os("ZRIG_TEST_SAID").unwrap();
        let mut shell = Command::new("/bin/sh");
        let failed = shell.arg("-c").arg(script).arg(said).exec();
        panic!("{failed}");
    }

    #[test]
    fn what_ends_is_asked_first_and_then_made_to() {
        let (said, apart, _) = end_one_that("echo saved >> \"$0\"; exit 0", false);
        assert_eq!(said, "ready\nsaved\n");
        assert!(apart.is_some_and(|names| names.contains(&"sh".to_owned())));
        // It goes on after being asked, and gets five seconds.
        let (said, _, took) = end_one_that("echo asked >> \"$0\"", false);
        assert_eq!(said, "ready\nasked\n");
        assert!(took >= ASKED_APART, "{took:?}");
    }

    /// What is in the provider's session gets one second, and zrig says nothing of it.
    #[cfg(target_os = "linux")]
    #[test]
    fn what_is_in_the_providers_session_is_ended_sooner() {
        let (said, apart, took) = end_one_that("echo asked >> \"$0\"", true);
        assert_eq!((&said[..], apart), ("ready\nasked\n", None));
        assert!(took >= ASKED && took < ASKED_APART, "{took:?}");
    }

    /// A provider can exit before the host has had a look at it.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn it_reads_when_a_process_was_started_that_has_just_ended() {
        use rustix::process::{WaitId, WaitIdOptions, waitid};
        let mut child = Command::new("/bin/true").spawn().unwrap();
        let id = Pid::from_child(&child);
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        waitid(WaitId::Pid(id), options).unwrap();
        let start = system::start_of(id.as_raw_nonzero().get());
        assert!(
            system::look()
                .unwrap()
                .get(id.as_raw_nonzero().get())
                .is_none()
        );
        child.wait().unwrap();
        assert!(start.is_some_and(|start| start > 0));
    }

    #[test]
    fn a_number_that_another_process_has_by_now_gets_no_signal() {
        let mut child = sleeper(None);
        assert!(goes_on(&mut child));
        let id = i32::try_from(child.id()).unwrap();
        let seen = *system::look().unwrap().get(id).unwrap();
        let other = Process {
            start: seen.start.wrapping_add(1),
            ..seen
        };
        system::signal(&other, Signal::KILL);
        let after_the_other = goes_on(&mut child);
        system::signal(&seen, Signal::KILL);
        let after_its_own = goes_on(&mut child);
        end_and_collect(child);
        assert!(after_the_other && !after_its_own);
    }
}
