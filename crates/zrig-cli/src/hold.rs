//! Which host has a session's directory, and what it says about itself.
//!
//! A host keeps `<name>.alive` locked for as long as it lives, so a killed one is never
//! taken for a running one. What it says is in `<name>.host`, which is read and written
//! only while `<name>.host.lock` is held. A host takes its directory under this lock too,
//! and puts its ID in at once. So nobody reads what an earlier host has said as if it were
//! from this one, and a request reaches only the host that it was meant for.
//!
//! The order of the locks: whoever has the one of [`crate::sessions`] may take the short
//! one here, and nobody waits for another lock while they have the short one. A host takes
//! its directory here first, then reads its session under that lock, and opens the store,
//! which has a lock of its own, last.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Everybody holds the lock on what a host says only for a moment.
const PATIENCE: Duration = Duration::from_secs(10);

/// What the host that runs now says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    pub id: String,
    /// Clients can find it.
    pub ready: bool,
    /// A phone may connect, and `phone.json` says how.
    pub phone: bool,
    /// Somebody has asked it to stop.
    pub stop: bool,
}

/// The directory belongs to this process until it drops this or ends.
#[derive(Debug)]
pub struct Hold {
    directory: PathBuf,
    id: String,
    _alive: File,
}

impl Hold {
    /// `None` if another host has it.
    pub fn take(directory: &Path) -> io::Result<Option<Self>> {
        let said = Said::open(directory, true)?.expect("it is made if it is missing");
        let Some(alive) = free(&said.alive, true)? else {
            return Ok(None);
        };
        let random = zrig_host::listen::random()?.0;
        let id: String = random[..16].iter().map(|b| format!("{b:02x}")).collect();
        said.write(&Host {
            id: id.clone(),
            ready: false,
            phone: false,
            stop: false,
        })?;
        Ok(Some(Self {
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

/// Asks this one host to stop. False if it has ended, whether another one runs or not.
pub fn ask_to_stop(directory: &Path, id: &str) -> io::Result<bool> {
    change(directory, id, |host| host.stop = true)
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

    /// RIG-SES-003. Everything here can happen within one tick of any clock.
    #[test]
    fn what_a_killed_host_said_is_never_from_the_next_one() {
        let (_root, directory) = directory();
        assert_eq!(current(&directory).unwrap(), None);
        for _ in 0..50 {
            let killed = Hold::take(&directory).unwrap().unwrap();
            killed.is_ready(true).unwrap();
            assert!(ask_to_stop(&directory, &killed.id).unwrap());
            assert!(killed.is_asked_to_stop().unwrap());
            assert!(Hold::take(&directory).unwrap().is_none(), "it has it");
            // Nothing is cleaned up, as after a kill.
            drop(killed);
            assert_eq!(current(&directory).unwrap(), None);
            let next = Hold::take(&directory).unwrap().unwrap();
            let host = current(&directory).unwrap().unwrap();
            assert_eq!(host.id, next.id);
            assert!(!host.ready && !host.phone && !host.stop, "{host:?}");
        }
    }

    #[test]
    fn a_request_reaches_only_the_host_that_it_is_for() {
        let (_root, directory) = directory();
        let first = Hold::take(&directory).unwrap().unwrap();
        let id = first.id.clone();
        drop(first);
        assert!(!ask_to_stop(&directory, &id).unwrap(), "nobody runs");
        let second = Hold::take(&directory).unwrap().unwrap();
        assert!(!ask_to_stop(&directory, &id).unwrap(), "another one runs");
        assert!(!second.is_asked_to_stop().unwrap());
    }

    /// Somebody was killed while they wrote, which leaves only the new file cut off.
    #[test]
    fn half_a_file_keeps_nobody_from_the_host() {
        let (_root, directory) = directory();
        let half = |name| fs::write(directory.with_added_extension(name), "{\"id\":").unwrap();
        let host = Hold::take(&directory).unwrap().unwrap();
        half("host.new");
        #[cfg(unix)]
        let mut before = File::open(directory.with_added_extension("host")).unwrap();
        assert!(ask_to_stop(&directory, &host.id).unwrap());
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
        assert!(Hold::take(&directory).unwrap().is_some());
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
                let hold = Hold::take(&directory).unwrap().expect("nobody has it");
                hold.is_ready(true).unwrap();
            }
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            for looking in looking {
                looking.join().unwrap();
            }
        });
    }
}
