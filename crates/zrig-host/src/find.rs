//! Finds a program by its name.
//!
//! Only the absolute folders of `PATH` count, so a name means the same program
//! whichever project is open. It knows nothing about providers.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Component, Path, PathBuf};

/// The folders of a `PATH`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    absolute: Vec<PathBuf>,
    /// Left out, because they depend on the working directory. An empty entry means
    /// that directory itself.
    skipped: Vec<PathBuf>,
}

/// Why there is no program to start. It says what a person needs to put it right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotFound {
    /// Neither a plain name nor an absolute path.
    Relative(PathBuf),
    Nowhere {
        name: OsString,
        folders: Folders,
    },
}

impl Folders {
    /// From the environment of this process.
    pub fn from_env() -> Self {
        Self::new(&std::env::var_os("PATH").unwrap_or_default())
    }

    pub fn new(path: &OsStr) -> Self {
        let (absolute, skipped) = std::env::split_paths(path).partition(|it| it.is_absolute());
        Self { absolute, skipped }
    }

    /// The whole path of a program. An absolute path is taken as it is.
    pub fn find(&self, program: &OsStr) -> Result<PathBuf, NotFound> {
        let path = Path::new(program);
        if path.is_absolute() {
            return Ok(path.to_owned());
        }
        let mut parts = path.components();
        // The comparison refuses `name/` and `./name`, which have the same parts.
        let is_name = matches!(
            (parts.next(), parts.next()),
            (Some(Component::Normal(name)), None) if name == program
        );
        if !is_name {
            return Err(NotFound::Relative(path.to_owned()));
        }
        let mut places = self.absolute.iter().flat_map(|it| candidates(it, program));
        places
            .find(|place| can_start(place))
            .ok_or_else(|| NotFound::Nowhere {
                name: program.to_owned(),
                folders: self.clone(),
            })
    }

    /// A `PATH` for the program itself, which often looks for others by their names.
    /// `None` if nothing is left, because an empty `PATH` means the working directory.
    pub fn path(&self) -> Option<OsString> {
        let path = std::env::join_paths(&self.absolute).ok()?;
        (!path.is_empty()).then_some(path)
    }
}

#[cfg(unix)]
fn candidates(folder: &Path, name: &OsStr) -> Vec<PathBuf> {
    vec![folder.join(name)]
}

#[cfg(unix)]
fn can_start(place: &Path) -> bool {
    use rustix::fs::{Access, access};
    place.is_file() && access(place, Access::EXEC_OK).is_ok()
}

/// With each ending that Windows can start, in the order of `PATHEXT`. A name that
/// has such an ending is taken as it is.
#[cfg(windows)]
fn candidates(folder: &Path, name: &OsStr) -> Vec<PathBuf> {
    const CAN_START: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];
    let endings = std::env::var("PATHEXT").unwrap_or_default().to_lowercase();
    let mut endings: Vec<&str> = endings.split(';').map(str::trim).collect();
    endings.retain(|ending| CAN_START.contains(ending));
    if endings.is_empty() {
        endings = CAN_START.to_vec();
    }
    let lower = name.to_string_lossy().to_lowercase();
    if CAN_START.iter().any(|ending| lower.ends_with(ending)) {
        return vec![folder.join(name)];
    }
    let with = |ending: &&str| {
        let mut name = name.to_owned();
        name.push(ending);
        folder.join(name)
    };
    endings.iter().map(with).collect()
}

#[cfg(windows)]
fn can_start(place: &Path) -> bool {
    place.is_file()
}

impl fmt::Display for NotFound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |folders: &[PathBuf]| {
            let folders = folders.iter().map(|it| format!("\"{}\"", it.display()));
            folders.collect::<Vec<_>>().join(", ")
        };
        match self {
            Self::Relative(path) => write!(
                f,
                "\"{}\" is neither a name nor an absolute path.",
                path.display()
            ),
            Self::Nowhere { name, folders } => {
                write!(f, "{} was not found.", name.display())?;
                if folders.absolute.is_empty() {
                    write!(f, " PATH has no absolute folder.")?;
                } else {
                    write!(f, " Searched: {}.", list(&folders.absolute))?;
                }
                if !folders.skipped.is_empty() {
                    let skipped = list(&folders.skipped);
                    write!(f, " Left out, because not absolute: {skipped}.")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for NotFound {}
