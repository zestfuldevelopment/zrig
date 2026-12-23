use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::disk::Disk;
use crate::store::StoreError;

const LOCK: &str = "lock";

/// How long to wait for a lock that is held. On Unix, a process that is just being
/// started has a copy of every lock of the one that starts it, until it runs its own
/// program. That took up to about 1.5 ms when it was measured. A busy machine may need
/// more, and nobody minds a refusal that comes this much later.
const LOCK_WAIT: Duration = Duration::from_millis(250);

/// A session directory on a local file system, locked for this process.
///
/// The operating system releases the lock when the process ends, however it
/// ends. Network file systems may not honour the lock and are not supported.
#[derive(Debug)]
pub struct FsDisk {
    dir: PathBuf,
    /// Kept open so that a write and its sync use the same handle.
    open: BTreeMap<String, File>,
    _lock: File,
}

impl FsDisk {
    /// Creates the directory if needed, readable by its owner only, and locks it. If
    /// another process has it, this takes a moment to say so.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, StoreError> {
        let dir = dir.into();
        let failed = |op| {
            let file = dir.display().to_string();
            move |source| StoreError::Io { op, file, source }
        };
        access::create_dir(&dir).map_err(failed("create"))?;
        access::check_dir(&dir)?;
        let lock = access::private(
            OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false),
        )
        .open(dir.join(LOCK))
        .map_err(failed("open the lock in"))?;
        let began = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if began.elapsed() < LOCK_WAIT => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Err(TryLockError::WouldBlock) => return Err(StoreError::InUse(dir)),
                Err(TryLockError::Error(source)) => return Err(failed("lock")(source)),
            }
        }
        Ok(Self {
            dir,
            open: BTreeMap::new(),
            _lock: lock,
        })
    }

    fn handle(&mut self, name: &str, create: bool) -> io::Result<&mut File> {
        if !self.open.contains_key(name) {
            let mut options = OpenOptions::new();
            options.read(true).write(true).create(create);
            let file = access::private(&mut options).open(self.dir.join(name))?;
            self.open.insert(name.to_owned(), file);
        }
        self.open
            .get_mut(name)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}

impl Disk for FsDisk {
    fn list(&mut self) -> io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            if let Ok(name) = entry?.file_name().into_string()
                && name != LOCK
            {
                names.push(name);
            }
        }
        Ok(names)
    }

    fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        fs::read(self.dir.join(name))
    }

    fn write(&mut self, name: &str, offset: u64, bytes: &[u8]) -> io::Result<()> {
        let file = self.handle(name, true)?;
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(bytes)
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        self.handle(name, false)?.set_len(len)
    }

    fn sync(&mut self, name: &str) -> io::Result<()> {
        // On Apple platforms the standard library uses F_FULLFSYNC here.
        self.handle(name, false)?.sync_data()
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.open.remove(from);
        self.open.remove(to);
        fs::rename(self.dir.join(from), self.dir.join(to))
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.open.remove(name);
        fs::remove_file(self.dir.join(name))
    }

    fn sync_dir(&mut self) -> io::Result<()> {
        access::sync_dir(&self.dir)
    }
}

#[cfg(unix)]
mod access {
    use super::{File, OpenOptions, Path, StoreError, fs, io};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

    pub fn create_dir(dir: &Path) -> io::Result<()> {
        if dir.is_dir() {
            return Ok(());
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        match dir.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => sync_dir(parent),
            _ => sync_dir(Path::new(".")),
        }
    }

    /// Refuses rather than repairs: a directory that others could read may
    /// already have been read, and the owner should know.
    pub fn check_dir(dir: &Path) -> Result<(), StoreError> {
        let insecure = |reason| StoreError::Insecure {
            path: dir.to_owned(),
            reason,
        };
        let meta = fs::metadata(dir).map_err(|error| insecure(error.to_string()))?;
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Err(insecure("it belongs to another user".into()));
        }
        if meta.mode() & 0o077 != 0 {
            let mode = meta.mode() & 0o777;
            return Err(insecure(format!(
                "mode {mode:03o} gives other users access, expected 700"
            )));
        }
        Ok(())
    }

    pub fn private(options: &mut OpenOptions) -> &mut OpenOptions {
        options.mode(0o600)
    }

    pub fn sync_dir(dir: &Path) -> io::Result<()> {
        File::open(dir)?.sync_all()
    }
}

#[cfg(windows)]
mod access {
    use super::{OpenOptions, Path, StoreError, fs, io};
    use std::process::{Command, Stdio};

    /// OWNER RIGHTS: whoever owns the object. Inherited by files created here.
    const OWNER_ONLY: &str = "*S-1-3-4:(OI)(CI)F";

    /// Replaces inherited access with owner-only access before any session data
    /// is written. The system tool avoids unsafe calls to the security API.
    pub fn create_dir(dir: &Path) -> io::Result<()> {
        // The lock file appears only after access was restricted, so a crash in
        // between is repaired by the next start.
        if dir.join(super::LOCK).exists() {
            return Ok(());
        }
        fs::create_dir_all(dir)?;
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let icacls = Path::new(&root).join(r"System32\icacls.exe");
        // A new directory can have entries of its own, which `/inheritance:r`
        // keeps. The reset leaves only inherited ones.
        for arguments in [&["/reset"][..], &["/inheritance:r", "/grant:r", OWNER_ONLY]] {
            let status = Command::new(&icacls)
                .arg(dir)
                .args(arguments)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()?;
            if !status.success() {
                return Err(io::Error::other(
                    "could not restrict access to the session directory",
                ));
            }
        }
        Ok(())
    }

    /// An existing directory's access list is not inspected on Windows.
    pub fn check_dir(_dir: &Path) -> Result<(), StoreError> {
        Ok(())
    }

    pub fn private(options: &mut OpenOptions) -> &mut OpenOptions {
        options
    }

    /// Windows has no directory sync. NTFS journals metadata, but this makes no
    /// promise about when a rename becomes durable.
    pub fn sync_dir(_dir: &Path) -> io::Result<()> {
        Ok(())
    }
}
