//! Which host has a session's directory, and what it says about itself.
//!
//! A host keeps `<name>.alive` locked for as long as it lives, so a killed one is never
//! taken for a running one. What it says is in `<name>.host`, which is read and written
//! only while `<name>.host.lock` is held. A host takes its directory under this lock too,
//! and puts its ID in at once. So nobody reads what an earlier host has said as if it were
//! from this one, and a request reaches only the host that it was meant for.
//!
//! The file also counts how often somebody has said stop. Each host hands the number on to
//! the next one. Whoever starts a host notes it when they agree to that, and the host takes
//! the directory only if the number is still the same. So a stop also ends every start that
//! began before it, wherever that one is by then.
//!
//! The order of the locks: whoever has the one of [`crate::sessions`] may take the short
//! one here, and nobody waits for another lock while they have the short one. A host takes
//! its directory here first, then reads its session under that lock, and opens the store,
//! which has a lock of its own, last.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use zrig_host::program::Exactly;

/// Everybody holds the lock on what a host says only for a moment.
const PATIENCE: Duration = Duration::from_secs(10);

/// The file that this process was started from. The first call notes it, so that an update
/// after that counts.
pub fn this_zrig() -> &'static Exactly {
    static THIS: LazyLock<Exactly> =
        LazyLock::new(|| Exactly::of(std::env::current_exe().ok().as_deref()));
    &THIS
}

/// Another file can be another version, which goes by other rules for a provider.
pub fn is_this_zrig(one: &Exactly) -> bool {
    !one.as_str().is_empty() && one == this_zrig()
}

/// What the host that runs now says about itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub id: String,
    /// Clients can find it.
    pub ready: bool,
    /// A phone may connect, and `phone.json` says how.
    pub phone: bool,
    /// Somebody has asked it to stop.
    pub stop: bool,
    /// What it was started for: the digest that it has compared with its session.
    #[serde(default)]
    pub serves: String,
    /// Which zrig it is. An earlier one does not say so.
    #[serde(default)]
    pub zrig: Exactly,
    /// How often somebody has said stop here, to this host or to any before it.
    #[serde(default)]
    pub stops: u64,
    /// Its last run, if that has ended and no other has been asked for.
    #[serde(default)]
    pub over: Option<Over>,
    /// What somebody has asked for, until the host takes it up.
    #[serde(default)]
    pub again: Option<Again>,
}

/// A run of a host that goes on without a provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Over {
    pub run: u64,
    /// Such as "exited with code 1".
    pub how: String,
    /// Its cause, or the last warning before it, on one line. It can come from the provider.
    pub said: Option<String>,
    /// Something that the provider had started may still be running. An earlier zrig didn't
    /// look.
    #[serde(default = "nobody_knows")]
    pub left: bool,
    /// What the session says of that.
    #[serde(default)]
    pub left_words: Option<String>,
    /// What the host has found as the provider's program.
    pub program: Option<String>,
}

fn nobody_knows() -> bool {
    true
}

/// Another run, after this one and with this program.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Again {
    pub run: u64,
    pub program: Exactly,
}

/// What becomes of a host that wants a directory.
#[derive(Debug)]
pub enum Taken {
    Its(Hold),
    /// Another host has it.
    InUse,
    /// Somebody has said stop since the start.
    Stopped,
}

/// The directory belongs to this process until it drops this or ends.
#[derive(Debug)]
pub struct Hold {
    directory: PathBuf,
    id: String,
    _alive: File,
}

impl Hold {
    /// For a host that serves `serves`, and whose start noted `since` as the number of
    /// stops.
    pub fn take(directory: &Path, since: u64, serves: &str) -> io::Result<Taken> {
        let said = Said::open(directory, true)?.expect("it is made if it is missing");
        let stops = said.last()?.map_or(0, |(last, _)| last.stops);
        if stops != since {
            return Ok(Taken::Stopped);
        }
        let Some(alive) = free(&said.alive, true)? else {
            return Ok(Taken::InUse);
        };
        let random = zrig_host::listen::random()?.0;
        let id: String = random[..16].iter().map(|b| format!("{b:02x}")).collect();
        said.write(&Host {
            id: id.clone(),
            ready: false,
            phone: false,
            stop: false,
            serves: serves.to_owned(),
            zrig: this_zrig().clone(),
            stops,
            over: None,
            again: None,
        })?;
        Ok(Taken::Its(Self {
            directory: directory.to_owned(),
            id,
            _alive: alive,
        }))
    }

    /// Clients can find the host from now on, and a phone if `phone`.
    pub fn is_ready(&self, phone: bool) -> io::Result<()> {
        change(&self.directory, &self.id, |host| {
            (host.ready, host.phone) = (true, phone);
        })?;
        Ok(())
    }

    pub fn is_asked_to_stop(&self) -> io::Result<bool> {
        Ok(current(&self.directory)?.is_some_and(|host| host.id == self.id && host.stop))
    }

    pub fn has_run(&self, over: Option<Over>) -> io::Result<()> {
        change(&self.directory, &self.id, |host| host.over = over)?;
        Ok(())
    }

    /// Each request for another run is given out once, and none after somebody has said stop.
    pub fn is_asked_for_a_run(&self) -> io::Result<Option<Again>> {
        let mut again = None;
        change(&self.directory, &self.id, |host| {
            again = host.again.take().filter(|_| !host.stop);
        })?;
        Ok(again)
    }
}

/// The host that has `directory` now, from the moment it takes it until it has ended.
pub fn current(directory: &Path) -> io::Result<Option<Host>> {
    let last = last(directory)?;
    Ok(last.and_then(|(host, runs)| runs.then_some(host)))
}

/// What the last host of `directory` has said, and whether it runs. So whoever has waited
/// for one can still tell that it was asked to stop, however fast it has ended.
pub fn last(directory: &Path) -> io::Result<Option<(Host, bool)>> {
    match Said::open(directory, false)? {
        Some(said) => said.last(),
        None => Ok(None),
    }
}

/// How often somebody has said stop here.
pub fn stops(directory: &Path) -> io::Result<u64> {
    Ok(last(directory)?.map_or(0, |(host, _)| host.stops))
}

/// Says stop: to the host that runs, whose ID this returns, and to every start that has
/// begun. In one step, so none of them can slip through.
pub fn stop(directory: &Path) -> io::Result<Option<String>> {
    let said = match Said::open(directory, true) {
        Ok(said) => said.expect("it is made if it is missing"),
        // Nothing has ever been started here.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let (mut host, runs) = said.last()?.unwrap_or_default();
    host.stop = true;
    host.stops += 1;
    said.write(&host)?;
    Ok(runs.then_some(host.id))
}

/// Asks the host with this ID to end, because the session goes on elsewhere. False if
/// somebody has said stop since `since`.
///
/// This is not counted as a stop. Several windows can do it at once, and only one of them
/// gets the session; it must not end the start of that one. Whoever waits for this host
/// learns from the session that it has changed.
pub fn make_way(directory: &Path, id: &str, since: u64) -> io::Result<bool> {
    change(directory, id, |host| host.stop |= host.stops == since)?;
    Ok(stops(directory)? == since)
}

/// Asks this one host for another run. False if it has ended, whether another one runs or not.
pub fn ask_for_a_run(directory: &Path, id: &str, again: Again) -> io::Result<bool> {
    change(directory, id, |host| host.again = Some(again))
}

/// False if the host with this ID does not run.
fn change(directory: &Path, id: &str, how: impl FnOnce(&mut Host)) -> io::Result<bool> {
    let Some(said) = Said::open(directory, false)? else {
        return Ok(false);
    };
    let Some(mut host) = said.current()?.filter(|host| host.id == id) else {
        return Ok(false);
    };
    let before = host.clone();
    how(&mut host);
    if host != before {
        said.write(&host)?;
    }
    Ok(true)
}

/// What the last host has said, for whoever has the lock.
struct Said {
    file: PathBuf,
    _lock: File,
    /// The file that a host keeps locked while it lives.
    alive: PathBuf,
}

impl Said {
    fn open(directory: &Path, make: bool) -> io::Result<Option<Self>> {
        let path = directory.with_added_extension("host.lock");
        let Some(lock) = open(&path, make)? else {
            return Ok(None);
        };
        let until = Instant::now() + PATIENCE;
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    sleep(Duration::from_millis(1));
                }
                Err(TryLockError::WouldBlock) => {
                    let words = format!("another program keeps {} locked", path.display());
                    return Err(io::Error::new(io::ErrorKind::TimedOut, words));
                }
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        Ok(Some(Self {
            file: directory.with_added_extension("host"),
            _lock: lock,
            alive: directory.with_added_extension("alive"),
        }))
    }

    fn current(&self) -> io::Result<Option<Host>> {
        Ok(self.last()?.and_then(|(host, runs)| runs.then_some(host)))
    }

    fn last(&self) -> io::Result<Option<(Host, bool)>> {
        let runs = self.alive.exists() && free(&self.alive, false)?.is_none();
        let said = fs::read(&self.file).and_then(|said| Ok(serde_json::from_slice(&said)?));
        match said {
            Ok(host) => Ok(Some((host, runs))),
            Err(error) if runs => Err(error),
            // Nobody needs it any more.
            Err(_) => Ok(None),
        }
    }

    /// Whole, because whoever writes can be killed while the host lives on.
    fn write(&self, host: &Host) -> io::Result<()> {
        let new = self.file.with_added_extension("new");
        let mut file = open(&new, true)?.expect("it is made if it is missing");
        file.set_len(0)?;
        file.write_all(&serde_json::to_vec(host)?)?;
        drop(file);
        fs::rename(new, &self.file)
    }
}

/// The file, locked for this process. `None` if a host has it, or if it is missing.
fn free(alive: &Path, make: bool) -> io::Result<Option<File>> {
    let Some(file) = open(alive, make)? else {
        return Ok(None);
    };
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// For this user only.
fn open(path: &Path, make: bool) -> io::Result<Option<File>> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(make).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    match options.open(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if !make && error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::*;

    static TURN: Mutex<()> = Mutex::new(());

    /// For a test that gives a lock back or starts a program. A program that another test
    /// starts has a copy of every open file for a moment, and so keeps its lock.
    pub(crate) fn alone() -> MutexGuard<'static, ()> {
        TURN.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) struct Root {
        _files: tempfile::TempDir,
        _alone: MutexGuard<'static, ()>,
    }

    /// A host's directory in a folder of its own.
    pub(crate) fn directory() -> (Root, PathBuf) {
        let _alone = alone();
        let files = tempfile::tempdir().unwrap();
        let directory = files.path().join("s");
        let _files = files;
        (Root { _files, _alone }, directory)
    }

    fn again() -> Again {
        Again {
            run: 1,
            program: Exactly::of(None),
        }
    }

    /// As a host that somebody has started just now.
    pub(crate) fn take(directory: &Path) -> Option<Hold> {
        take_since(directory, stops(directory).unwrap())
    }

    pub(crate) fn take_since(directory: &Path, since: u64) -> Option<Hold> {
        match Hold::take(directory, since, "").unwrap() {
            Taken::Its(hold) => Some(hold),
            Taken::InUse | Taken::Stopped => None,
        }
    }

    /// RIG-SES-003: a stop reaches a start whose host is on its way, and also after other
    /// hosts have come and gone.
    #[test]
    fn no_host_comes_from_a_start_before_the_last_stop() {
        let (_root, directory) = directory();
        let is_stopped = |since| {
            let taken = Hold::take(&directory, since, "").unwrap();
            assert!(matches!(taken, Taken::Stopped), "{taken:?}");
        };
        // Nobody has the directory yet.
        assert_eq!(stop(&directory).unwrap(), None);
        is_stopped(0);
        let since = stops(&directory).unwrap();
        let first = take_since(&directory, since).unwrap();
        assert_eq!(stop(&directory).unwrap().as_ref(), Some(&first.id));
        is_stopped(since);
        drop(first);
        is_stopped(since);
        // The next one overwrites what the first one has said, but not this.
        drop(take(&directory).unwrap());
        is_stopped(since);
        assert_eq!(stops(&directory).unwrap(), since + 1);
        assert!(take_since(&directory, since + 1).is_some());
    }

    #[test]
    fn making_way_spares_other_hosts_and_never_hides_a_stop() {
        let (_root, directory) = directory();
        let first = take(&directory).unwrap();
        assert!(make_way(&directory, "another", 0).unwrap());
        assert!(!first.is_asked_to_stop().unwrap());
        // Two windows at once, and both can still start.
        for _ in 0..2 {
            assert!(make_way(&directory, &first.id, 0).unwrap());
            assert!(first.is_asked_to_stop().unwrap());
            assert_eq!(stops(&directory).unwrap(), 0);
        }
        stop(&directory).unwrap();
        assert!(!make_way(&directory, &first.id, 0).unwrap());
        assert!(!make_way(&directory, "another", 0).unwrap());
        drop(first);
        let next = take(&directory).unwrap();
        assert!(!make_way(&directory, &next.id, 0).unwrap());
        assert!(!next.is_asked_to_stop().unwrap());
    }

    /// RIG-SES-003. Everything here can happen within one tick of any clock.
    #[test]
    fn what_a_killed_host_said_is_never_from_the_next_one() {
        let (_root, directory) = directory();
        assert_eq!(current(&directory).unwrap(), None);
        for _ in 0..50 {
            let killed = take(&directory).unwrap();
            killed.is_ready(true).unwrap();
            assert_eq!(stop(&directory).unwrap().as_ref(), Some(&killed.id));
            assert!(killed.is_asked_to_stop().unwrap());
            assert!(ask_for_a_run(&directory, &killed.id, again()).unwrap());
            assert!(take(&directory).is_none(), "it has it");
            // Nothing is cleaned up, as after a kill.
            drop(killed);
            assert_eq!(current(&directory).unwrap(), None);
            let next = take(&directory).unwrap();
            let host = current(&directory).unwrap().unwrap();
            assert_eq!(host.id, next.id);
            assert!(!host.ready && !host.phone && !host.stop, "{host:?}");
            assert_eq!((host.over, host.again), (None, None));
        }
    }

    #[test]
    fn a_request_reaches_only_the_host_that_it_is_for() {
        let (_root, directory) = directory();
        let first = take(&directory).unwrap();
        let id = first.id.clone();
        drop(first);
        assert!(make_way(&directory, &id, 0).unwrap(), "nobody runs");
        let second = take(&directory).unwrap();
        assert!(make_way(&directory, &id, 0).unwrap(), "another runs");
        assert!(!ask_for_a_run(&directory, &id, again()).unwrap());
        assert!(!second.is_asked_to_stop().unwrap());
        assert_eq!(second.is_asked_for_a_run().unwrap(), None);
    }

    /// RIG-LIFE-001: a host takes up each request once, and forgets nothing else.
    #[test]
    fn a_request_for_a_run_is_taken_up_once() {
        let (_root, directory) = directory();
        let host = take(&directory).unwrap();
        host.is_ready(true).unwrap();
        let over = Over {
            run: 1,
            how: "exited".into(),
            said: None,
            left: false,
            left_words: None,
            program: None,
        };
        host.has_run(Some(over.clone())).unwrap();
        assert_eq!(host.is_asked_for_a_run().unwrap(), None);
        for _ in 0..2 {
            assert!(ask_for_a_run(&directory, &host.id, again()).unwrap());
            assert_eq!(host.is_asked_for_a_run().unwrap(), Some(again()));
            assert_eq!(host.is_asked_for_a_run().unwrap(), None);
        }
        // Whichever of the two came first, no provider starts any more.
        assert!(ask_for_a_run(&directory, &host.id, again()).unwrap());
        assert!(stop(&directory).unwrap().is_some());
        assert_eq!(host.is_asked_for_a_run().unwrap(), None);
        assert!(ask_for_a_run(&directory, &host.id, again()).unwrap());
        assert_eq!(host.is_asked_for_a_run().unwrap(), None);
        let said = current(&directory).unwrap().unwrap();
        assert!(said.ready && said.phone && said.stop, "{said:?}");
        assert_eq!(said.over, Some(over));
    }

    /// Somebody was killed while they wrote, which leaves only the new file cut off.
    #[test]
    fn half_a_file_keeps_nobody_from_the_host() {
        let (_root, directory) = directory();
        let half = |name| fs::write(directory.with_added_extension(name), "{\"id\":").unwrap();
        let host = take(&directory).unwrap();
        half("host.new");
        #[cfg(unix)]
        let mut before = File::open(directory.with_added_extension("host")).unwrap();
        assert_eq!(stop(&directory).unwrap().as_ref(), Some(&host.id));
        assert!(host.is_asked_to_stop().unwrap());
        // The file that was there has not been touched, so it was never half written.
        #[cfg(unix)]
        {
            let before: Host = serde_json::from_reader(&mut before).unwrap();
            assert!(before.id == host.id && !before.stop);
        }
        drop(host);
        // Such as after a power loss.
        half("host");
        assert_eq!(current(&directory).unwrap(), None);
        assert!(take(&directory).is_some());
        assert_eq!(current(&directory).unwrap(), None);
    }

    /// While hosts come and go, everybody who looks sees one that is complete.
    #[test]
    fn nobody_sees_a_host_half_way() {
        let (_root, directory) = directory();
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let look = || {
                let mut ready = 0;
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    let host = current(&directory).unwrap();
                    ready += u32::from(host.is_some_and(|host| host.ready && host.phone));
                }
                ready
            };
            let looking = [scope.spawn(look), scope.spawn(look)];
            for _ in 0..300 {
                // A look never keeps a host from its directory.
                let hold = take(&directory).expect("nobody has it");
                hold.is_ready(true).unwrap();
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            for looking in looking {
                looking.join().unwrap();
            }
        });
    }
}
