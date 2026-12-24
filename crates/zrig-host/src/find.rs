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
    /// Nothing is at this absolute path.
    Gone(PathBuf),
    /// Something is there, but it is no program that this user can start.
    NoProgram(PathBuf),
    /// A script whose interpreter the project would choose.
    Interpreter {
        script: PathBuf,
        interpreter: PathBuf,
        /// `None` if the interpreter depends on the working directory.
        project: Option<PathBuf>,
    },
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
            } else if project.as_ref().is_some_and(|it| is_up_to(it, folder)) {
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

    /// The whole path of a program. An absolute path is not searched for and may be in
    /// the project, because somebody has chosen that very file.
    pub fn find(&self, program: &OsStr) -> Result<PathBuf, NotFound> {
        let path = Path::new(program);
        if path.is_absolute() {
            return match can_start(path) {
                true => self.with_its_interpreter(path.to_owned()),
                false if path.exists() => Err(NotFound::NoProgram(path.to_owned())),
                false => Err(NotFound::Gone(path.to_owned())),
            };
        }
        if !is_name(program) {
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
                    // Not the next one: that would be another program than expected.
                    return self.with_its_interpreter(found);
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
        let path = std::env::join_paths(self.passed_on()).ok()?;
        (!path.is_empty()).then_some(path)
    }

    fn passed_on(&self) -> impl Iterator<Item = &Path> {
        let kept = self.all.iter();
        let kept = kept.filter(|(_, place)| *place != Place::NotAbsolute);
        kept.map(|(folder, _)| &**folder)
    }

    /// A script gets the `PATH` above, so the project could choose what runs it. Only
    /// what decides the start counts, not what the script does later.
    fn with_its_interpreter(&self, program: PathBuf) -> Result<PathBuf, NotFound> {
        for wanted in interpreters(&program) {
            let (interpreter, project) = match wanted {
                Wanted::At(path) if !path.is_absolute() => (path, None),
                Wanted::At(path) => match self.around(&path) {
                    Some(project) => (path, Some(project)),
                    None => continue,
                },
                Wanted::Named(name) => {
                    let places = self.passed_on().flat_map(|it| run_by_name(it, &name));
                    let first = places.into_iter().find(|it| can_start(it));
                    match first.and_then(|it| Some((self.around(&it)?, it))) {
                        Some((project, it)) => (it, Some(project)),
                        None => continue,
                    }
                }
            };
            return Err(NotFound::Interpreter {
                script: program,
                interpreter,
                project: project.map(Path::to_owned),
            });
        }
        Ok(program)
    }

    /// The project, if it decides what this file is.
    fn around(&self, file: &Path) -> Option<&Path> {
        let project = self.project.as_deref()?;
        is_up_to(project, file).then_some(project)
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

/// Whether the project decides what is at `path`: it is in the project, or a link leads
/// from one to the other. That can be the link of any folder on the way.
fn is_up_to(project: &Path, path: &Path) -> bool {
    let mut next: Option<&Path> = None;
    path.ancestors().any(|it| {
        // `project/..` only goes past the project.
        let turns_back = next.is_some_and(|next| next.ends_with(".."));
        next = Some(it);
        !turns_back && leads_into(it, project)
    })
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

/// Whether it is a name and no path. `name/` and `./name` have the same parts as a name,
/// so it is compared as well.
fn is_name(text: &OsStr) -> bool {
    let mut parts = Path::new(text).components();
    matches!(
        (parts.next(), parts.next()),
        (Some(Component::Normal(name)), None) if name == text
    )
}

/// What a script says about the program that runs it.
enum Wanted {
    At(PathBuf),
    /// To be looked for in `PATH`.
    Named(OsString),
}

/// From the first line, as the system reads it. After `env`, every word counts, because
/// its options and variables can come before the name.
#[cfg(unix)]
fn interpreters(program: &Path) -> Vec<Wanted> {
    use std::os::unix::ffi::OsStrExt;
    // Linux reads 256 bytes, macOS 512. What cannot be read is no script.
    let start = start_of(program, 512);
    let line = start.strip_prefix(b"#!").unwrap_or_default();
    let line = line.split(|byte| *byte == b'\n').next().unwrap_or_default();
    let mut words = line.split(u8::is_ascii_whitespace);
    let Some(first) = words.find(|word| !word.is_empty()) else {
        return Vec::new();
    };
    let first = PathBuf::from(OsStr::from_bytes(first));
    let is_env = first.file_name() == Some("env".as_ref());
    let mut wanted = vec![Wanted::At(first)];
    for word in words.filter(|_| is_env) {
        // `-S` can be written together with the first word that it splits off.
        let options = [&b"-S"[..], b"-vS", b"--split-string="];
        let rest = options.iter().find_map(|it| word.strip_prefix(*it));
        let word = rest.unwrap_or(word);
        let quote = |byte: &u8| matches!(byte, b'"' | b'\'');
        let word: Vec<u8> = word.iter().copied().filter(|it| !quote(it)).collect();
        let word = OsStr::from_bytes(&word);
        if is_name(word) {
            wanted.push(Wanted::Named(word.to_owned()));
        } else if !word.is_empty() && !word.as_bytes().contains(&b'=') {
            wanted.push(Wanted::At(word.into()));
        }
    }
    wanted
}

/// npm writes the same few lines for every program: the `node` beside the script if there
/// is one, or else the one in `PATH`. Other command scripts are not looked into.
#[cfg(windows)]
fn interpreters(program: &Path) -> Vec<Wanted> {
    let is_script = program.extension().is_some_and(|ending| {
        ending.eq_ignore_ascii_case("cmd") || ending.eq_ignore_ascii_case("bat")
    });
    if !is_script {
        return Vec::new();
    }
    let start = start_of(program, 4096);
    let start = String::from_utf8_lossy(&start);
    let folder = program.parent().unwrap_or(program);
    let set = start.lines().filter_map(|line| {
        let line = line.trim();
        line.strip_prefix("SET \"_prog=")?.strip_suffix('"')
    });
    let mut wanted = Vec::new();
    for value in set {
        if let Some(beside) = value.strip_prefix("%dp0%\\") {
            let beside = folder.join(beside);
            if beside.exists() {
                return vec![Wanted::At(beside)];
            }
        } else if is_name(value.as_ref()) {
            wanted.push(Wanted::Named(value.into()));
        } else {
            wanted.push(Wanted::At(value.into()));
        }
    }
    wanted
}

/// Nothing if it cannot be read.
fn start_of(file: &Path, most: u64) -> Vec<u8> {
    use std::io::Read;
    let mut start = Vec::new();
    let read = std::fs::File::open(file).and_then(|it| it.take(most).read_to_end(&mut start));
    read.map(|_| start).unwrap_or_default()
}

/// The files that a script can mean with a name.
#[cfg(unix)]
fn run_by_name(folder: &Path, name: &OsStr) -> Vec<PathBuf> {
    candidates(folder, name)
}

/// `cmd` takes any ending in `PATHEXT`, such as `.vbs`. The scripts of npm take out `.js`.
#[cfg(windows)]
fn run_by_name(folder: &Path, name: &OsStr) -> Vec<PathBuf> {
    with_endings(folder, name, |ending| ending != ".js")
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
    with_endings(folder, name, |ending| CAN_START.contains(&ending))
}

#[cfg(windows)]
const CAN_START: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];

#[cfg(windows)]
fn with_endings(folder: &Path, name: &OsStr, counts: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let endings = std::env::var("PATHEXT").unwrap_or_default().to_lowercase();
    let mut endings: Vec<&str> = endings.split(';').map(str::trim).collect();
    endings.retain(|ending| ending.starts_with('.') && counts(ending));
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
            Self::Gone(path) => return write!(f, "\"{}\" is not there.", path.display()),
            Self::NoProgram(path) => {
                let path = path.display();
                return write!(f, "\"{path}\" is not a program that you can start.");
            }
            Self::Interpreter {
                script,
                interpreter,
                project,
            } => {
                let (script, interpreter) = (script.display(), interpreter.display());
                write!(
                    f,
                    "\"{script}\" is a script. It would be run by \"{interpreter}\", "
                )?;
                return match project {
                    Some(it) => write!(f, "which is in the project \"{}\".", it.display()),
                    None => write!(f, "which depends on the working directory."),
                };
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
                " Left out, because it leads into the project \"{project}\": {inside}."
            )?;
        }
        Ok(())
    }
}

impl std::error::Error for NotFound {}
