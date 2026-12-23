//! Finds a program by its name.
//!
//! Only the absolute folders of `PATH` outside the project count, so a name means the
//! same program whichever project is open. It knows nothing about providers.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Component, Path, PathBuf};

/// The folders of a `PATH`, as one project may use them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folders {
    all: Vec<(PathBuf, Place)>,
    project: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Searched,
    /// It depends on the working directory. An empty entry means that directory.
    NotAbsolute,
    /// It is in the project, or a link in it leads there.
    InProject,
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
    /// From the environment of this process, for a program that works in `directory`.
    pub fn from_env(directory: &Path) -> Self {
        let path = std::env::var_os("PATH").unwrap_or_default();
        Self::new(&path, directory, std::env::home_dir().as_deref())
    }

    pub fn new(path: &OsStr, directory: &Path, home: Option<&Path>) -> Self {
        let project = project(directory, home);
        let place = |folder: &Path| {
            if !folder.is_absolute() {
                Place::NotAbsolute
            } else if project.as_ref().is_some_and(|it| leads_into(folder, it)) {
                Place::InProject
            } else {
                Place::Searched
            }
        };
        let all = std::env::split_paths(path).map(|folder| {
            let place = place(&folder);
            (folder, place)
        });
        Self {
            all: all.collect(),
            project,
        }
    }

    /// The whole path of a program. An absolute path is taken as it is, because
    /// somebody has chosen that very file.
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
        let mut folders = self.clone();
        for (folder, place) in &mut folders.all {
            if *place != Place::Searched {
                continue;
            }
            let found = candidates(folder, program);
            if let Some(found) = found.into_iter().find(|it| can_start(it)) {
                let project = self.project.as_ref();
                if !project.is_some_and(|it| leads_into(&found, it)) {
                    return Ok(found);
                }
                *place = Place::InProject;
            }
        }
        let name = program.to_owned();
        Err(NotFound::Nowhere { name, folders })
    }

    /// A `PATH` for the program itself, which often looks for others by their names. It
    /// keeps the folders in the project, where its tools can be. `None` if nothing is
    /// left, because an empty `PATH` means the working directory.
    pub fn path(&self) -> Option<OsString> {
        let kept = self.all.iter();
        let kept = kept.filter(|(_, place)| *place != Place::NotAbsolute);
        let path = std::env::join_paths(kept.map(|(folder, _)| folder)).ok()?;
        (!path.is_empty()).then_some(path)
    }
}

/// The repository that `directory` is in, or else `directory` itself. The outermost one
/// counts, so that a submodule does not hide the repository around it. A folder that
/// has the home folder in it is not a project: the user's own programs are there.
fn project(directory: &Path, home: Option<&Path>) -> Option<PathBuf> {
    let directory = directory.canonicalize().ok()?;
    let home = home.and_then(|home| home.canonicalize().ok());
    let is_project = |it: &&Path| !home.as_ref().is_some_and(|home| has(it, home));
    let around = directory.ancestors().filter(is_project);
    let repository = around.filter(|it| is_repository(it));
    let project = repository.last().or(Some(&*directory).filter(is_project));
    project.map(Path::to_owned)
}

/// As Git sees it. A worktree or a submodule has a file that says where the rest is. An
/// empty `.git` is none: a sandbox can leave one behind, even in the system's folder for
/// temporary files.
fn is_repository(folder: &Path) -> bool {
    use std::io::Read;
    let git = folder.join(".git");
    if !git.is_file() {
        return git.join("HEAD").symlink_metadata().is_ok();
    }
    let mut start = [0; 7];
    let read = std::fs::File::open(git).and_then(|mut file| file.read_exact(&mut start));
    read.is_ok() && start == *b"gitdir:"
}

fn leads_into(path: &Path, project: &Path) -> bool {
    path.canonicalize().is_ok_and(|real| has(project, &real))
}

/// Whether `inner` is `outer` or in it. Both are real paths.
fn has(outer: &Path, inner: &Path) -> bool {
    inner.ancestors().any(|it| is_same(it, outer))
}

/// By the file itself, because names can differ in case on macOS.
#[cfg(unix)]
fn is_same(one: &Path, other: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |path: &Path| path.metadata().map(|it| (it.dev(), it.ino())).ok();
    one == other || id(one).is_some_and(|one| Some(one) == id(other))
}

/// A real path has the case of the names on the disk.
#[cfg(windows)]
fn is_same(one: &Path, other: &Path) -> bool {
    one == other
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
        let (name, folders) = match self {
            Self::Relative(path) => {
                let path = path.display();
                return write!(f, "\"{path}\" is neither a name nor an absolute path.");
            }
            Self::Nowhere { name, folders } => (name, folders),
        };
        let list = |which: Place| {
            let these = folders.all.iter().filter(|(_, place)| *place == which);
            let these = these.map(|(folder, _)| format!("\"{}\"", folder.display()));
            these.collect::<Vec<_>>().join(", ")
        };
        write!(f, "{} was not found.", name.display())?;
        match list(Place::Searched) {
            none if none.is_empty() => write!(f, " PATH has no folder to search.")?,
            searched => write!(f, " Searched: {searched}.")?,
        }
        let relative = list(Place::NotAbsolute);
        if !relative.is_empty() {
            write!(f, " Left out, because not absolute: {relative}.")?;
        }
        let inside = list(Place::InProject);
        if let Some(project) = folders.project.as_ref().filter(|_| !inside.is_empty()) {
            let project = project.display();
            write!(
                f,
                " Left out, because it leads into the project \"{project}\": {inside}. \
                 A program there is only started if its absolute path is configured."
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for NotFound {}
