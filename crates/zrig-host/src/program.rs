//! Notices when the file of a running program is replaced.
//!
//! A program can start itself again, for example as the sandbox of a command. After an
//! update, that is another program than the one that said what it does.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The file that a program was started from.
#[derive(Clone, Debug)]
pub struct Program {
    /// Without links. An update that only points a link at a new version leaves the file
    /// of the running program alone.
    file: PathBuf,
    /// `None` if it could not be read. It then counts as changed.
    noted: Option<Version>,
}

/// One file of a program, in a form that can be handed to another process and compared
/// there. A person's yes to a start names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Exactly(String);

impl Exactly {
    /// The file that is there now. Without one, no program is ever this one.
    pub fn of(program: Option<&Path>) -> Self {
        let noted = program.map(Program::note);
        noted.map_or(Self(String::new()), |program| program.exactly())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for Exactly {
    fn from(text: String) -> Self {
        Self(text)
    }
}

/// Not the time of the last access, which changes when the program is started.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Version {
    size: u64,
    written: u64,
    /// A new file can have the size and the times of the old one.
    file: (u64, u64),
}

impl Program {
    /// Call this before the program is started. A change in between then counts.
    pub fn note(path: &Path) -> Self {
        let file = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let noted = version(&file).ok();
        Self { file, noted }
    }

    fn exactly(&self) -> Exactly {
        let Some(version) = &self.noted else {
            return Exactly(String::new());
        };
        let (size, written, (first, second)) = (version.size, version.written, version.file);
        let path = self.file.display();
        Exactly(format!("{size} {written} {first} {second} {path}"))
    }

    pub fn is(&self, one: &Exactly) -> bool {
        self.noted.is_some() && self.exactly() == *one
    }

    /// Whether this is no longer the same file with the same contents, as far as its
    /// size, its times and its place on the disk tell. A missing file has changed.
    pub fn has_changed(&self) -> bool {
        self.noted.is_none() || version(&self.file).ok() != self.noted
    }
}

#[cfg(unix)]
fn version(file: &Path) -> io::Result<Version> {
    use std::os::unix::fs::MetadataExt;
    let is = file.metadata()?;
    // Seconds since 1970 as nanoseconds, in 64 bits. Only a comparison needs it.
    let seconds = is.mtime().wrapping_mul(1_000_000_000);
    Ok(Version {
        size: is.size(),
        written: seconds.wrapping_add(is.mtime_nsec()).cast_unsigned(),
        file: (is.dev(), is.ino()),
    })
}

/// The standard library does not give the number of a file here. The time at which it was
/// made stands in for it.
#[cfg(windows)]
fn version(file: &Path) -> io::Result<Version> {
    use std::os::windows::fs::MetadataExt;
    let is = file.metadata()?;
    Ok(Version {
        size: is.file_size(),
        written: is.last_write_time(),
        file: (is.creation_time(), 0),
    })
}
