//! Which folder has which session. Each session belongs to one folder and one provider.
//! A folder can have several, and the one with the highest number is current. Only that
//! one can have a host, so two providers never work in one folder through zrig.
//!
//! Every session has a directory with a short random name. In it, next to the log, is
//! `session.json`, which says what the session is for. Nothing is kept in the project.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const FORMAT: u64 = 1;
const ABOUT: &str = "session.json";

/// What `session.json` says. A member that this version does not know could be about what
/// the provider may do, so it is refused and not passed over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    format: u64,
    /// The whole path, with links resolved.
    pub folder: PathBuf,
    identity: Identity,
    /// Its own for good among those of the folder.
    #[serde(default = "first")]
    pub number: u64,
    /// In seconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    made: Option<u64>,
    pub provider: String,
    pub mode: Mode,
    /// The provider's program, if the person named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<PathBuf>,
}

fn first() -> u64 {
    1
}

/// What the provider may do. It stays with the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The provider is told to ask before it changes files, and the person approves each
    /// edit that it asks for. What else it asks for is refused. The person's own rules for
    /// the provider can still let something run unasked, which zrig can't see.
    Edits,
}

/// Tells a folder from another one that was made later under the same name. A device
/// number is left out, because it can change when the computer starts again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Identity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    number: Option<u64>,
    /// In nanoseconds since 1970, if the file system keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created: Option<u64>,
}

impl Identity {
    fn of(folder: &Path) -> io::Result<Self> {
        let data = fs::metadata(folder)?;
        #[cfg(unix)]
        let number = Some(std::os::unix::fs::MetadataExt::ino(&data));
        #[cfg(not(unix))]
        let number = None;
        let created = data.created().ok();
        let created = created.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        let created = created.and_then(|at| u64::try_from(at.as_nanos()).ok());
        Ok(Self { number, created })
    }

    /// Compares what both of them know.
    fn may_be(&self, other: &Self) -> bool {
        let agree =
            |one: Option<u64>, two: Option<u64>| one.is_none() || two.is_none() || one == two;
        agree(self.number, other.number) && agree(self.created, other.created)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// Where the log and the host's files are.
    pub directory: PathBuf,
    pub about: About,
}

/// What there is for a folder.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// The current one.
    Session(Session),
    /// The folder of this session had the same path, but was another one.
    Replaced(Session),
    /// One of this folder's cannot be read, and why. It could be the current one.
    Unreadable(String),
    Nothing {
        /// The session of the nearest folder around this one.
        around: Option<Session>,
        /// Of each folder that is not there any more, the current session. If one of them seems to be
        /// this folder under its old name, it comes first.
        gone: Vec<Session>,
        /// Sessions that cannot be read, and why. Each could be this folder's.
        unreadable: Vec<String>,
    },
}

/// A session that cannot be read.
#[derive(Debug, PartialEq, Eq)]
pub struct Unreadable {
    /// Its file, and what is wrong.
    pub why: String,
    /// If at least that can be told.
    folder: Option<PathBuf>,
}

pub struct Sessions {
    root: PathBuf,
}

impl Sessions {
    /// `root` is made when the first session is.
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Every session, and what is wrong with those that cannot be read.
    pub fn all(&self) -> io::Result<(Vec<Session>, Vec<Unreadable>)> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
            Err(error) => return Err(error),
        };
        let (mut sessions, mut unreadable) = (Vec::new(), Vec::new());
        for entry in entries {
            let directory = entry?.path();
            let file = directory.join(ABOUT);
            match fs::read(&file) {
                Ok(content) => match read(&content) {
                    Ok(about) => sessions.push(Session { directory, about }),
                    Err(why) => unreadable.push(Unreadable {
                        why: format!("{}: {why}", file.display()),
                        folder: folder_in(&content),
                    }),
                },
                // Not a session, or one that was not finished.
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) => {}
                Err(error) => unreadable.push(Unreadable {
                    why: format!("{}: {error}", file.display()),
                    folder: None,
                }),
            }
        }
        sessions.sort_by(|one, two| {
            let key = |it: &Session| (it.about.folder.clone(), it.about.number);
            key(one).cmp(&key(two))
        });
        unreadable.sort_by(|one, two| one.why.cmp(&two.why));
        Ok((sessions, unreadable))
    }

    /// What there is for `folder`, which has to exist.
    pub fn find(&self, folder: &Path) -> io::Result<Found> {
        let folder = real(folder)?;
        let now = Identity::of(&folder)?;
        let (sessions, unreadable) = self.all()?;
        let of = |folder: &Path| {
            let its = sessions.iter();
            let its = its.filter(|it| is_same(&it.about.folder, folder));
            its.max_by_key(|it| it.about.number).cloned()
        };
        let its = |it: &&Unreadable| it.folder.as_ref().is_some_and(|it| is_same(it, &folder));
        if let Some(one) = unreadable.iter().find(its) {
            return Ok(Found::Unreadable(one.why.clone()));
        }
        if let Some(session) = of(&folder) {
            return Ok(if session.about.identity.may_be(&now) {
                Found::Session(session)
            } else {
                Found::Replaced(session)
            });
        }
        let around = folder.ancestors().skip(1).find_map(of);
        // The last one of each folder is current.
        let mut gone: Vec<Session> = Vec::new();
        for it in sessions.iter().filter(|it| !it.about.folder.exists()) {
            gone.pop_if(|last| last.about.folder == it.about.folder);
            gone.push(it.clone());
        }
        gone.sort_by_key(|it| it.about.identity != now);
        let unknown = unreadable.into_iter().filter(|it| it.folder.is_none());
        let unreadable = unknown.map(|it| it.why).collect();
        Ok(Found::Nothing {
            around,
            gone,
            unreadable,
        })
    }

    /// Makes a session for `folder`, or returns the one that somebody else has just made.
    /// If a session cannot be read, the caller has asked whether it is this folder's.
    pub fn make(
        &self,
        folder: &Path,
        provider: &str,
        program: Option<PathBuf>,
    ) -> io::Result<Session> {
        let _alone = self.lock()?;
        match self.find(folder)? {
            Found::Nothing { .. } => {}
            Found::Session(session) | Found::Replaced(session) => return Ok(session),
            Found::Unreadable(why) => return Err(io::Error::other(why)),
        }
        self.write_new(folder, provider, program, first())
    }

    /// Makes another session for `folder`, which is then the current one. Nothing is
    /// written to an older one. `before` is what the caller found, and it is still current
    /// and has no host: otherwise nothing is made.
    pub fn make_another(
        &self,
        folder: &Path,
        provider: &str,
        program: Option<PathBuf>,
        before: Option<&Session>,
        runs: impl Fn(&Path) -> bool,
    ) -> io::Result<Session> {
        // A host starts under the same lock, so none can start meanwhile.
        let _alone = self.lock()?;
        let now = match self.find(folder)? {
            Found::Nothing { .. } => None,
            Found::Session(session) | Found::Replaced(session) => Some(session),
            Found::Unreadable(why) => return Err(io::Error::other(why)),
        };
        let place = |it: &Session| it.directory.clone();
        if now.as_ref().map(place) != before.map(place) || now.iter().any(|it| runs(&it.directory))
        {
            let words = "somebody else has just started a session here, so nothing was made. \
                         Try again, or use `zrig` to go to that one";
            return Err(io::Error::other(words));
        }
        let number = now.map_or(first(), |it| it.about.number + 1);
        self.write_new(folder, provider, program, number)
    }

    /// The caller has the lock. If this is cut off, there is no session.
    fn write_new(
        &self,
        folder: &Path,
        provider: &str,
        program: Option<PathBuf>,
        number: u64,
    ) -> io::Result<Session> {
        let folder = real(folder)?;
        let about = About {
            format: FORMAT,
            identity: Identity::of(&folder)?,
            folder,
            number,
            made: seconds(SystemTime::now()),
            provider: provider.to_owned(),
            mode: Mode::Edits,
            program,
        };
        let random = zrig_host::listen::random()?.0;
        let name: String = random[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let directory = self.root.join(name);
        room_for_a_socket(&directory)?;
        private_directory(&directory)?;
        let session = Session { directory, about };
        write(&session)?;
        Ok(session)
    }

    /// The session of `folder` as a person names it. The folder may be gone.
    pub fn named(&self, folder: &Path) -> io::Result<Option<Session>> {
        if folder.exists() {
            return Ok(match self.find(folder)? {
                Found::Session(session) | Found::Replaced(session) => Some(session),
                Found::Nothing { .. } => None,
                Found::Unreadable(why) => return Err(io::Error::other(why)),
            });
        }
        let whole = std::path::absolute(folder)?;
        // Links around it still lead to the path that was noted.
        let around = whole.parent().and_then(|it| real(it).ok());
        let real = around
            .zip(whole.file_name())
            .map(|(it, name)| it.join(name));
        let (sessions, _) = self.all()?;
        let its = sessions.into_iter();
        let its =
            its.filter(|it| it.about.folder == whole || Some(&it.about.folder) == real.as_ref());
        Ok(its.max_by_key(|it| it.about.number))
    }

    /// For the host of the session in `directory`: the session, if it is current. Until
    /// the lock is given back, that stays so, and nobody makes another one. The host has
    /// to have taken the directory by then.
    pub fn to_serve(directory: &Path) -> io::Result<(Session, File)> {
        let root = directory.parent().unwrap_or(Path::new("."));
        let sessions = Self::new(root.to_owned());
        let alone = sessions.lock()?;
        let about = read(&fs::read(directory.join(ABOUT))?).map_err(io::Error::other)?;
        let directory = directory.to_owned();
        let session = Session { directory, about };
        // A folder that is gone has no provider either, and the caller says so.
        if session.about.folder.is_dir() {
            let current = match sessions.find(&session.about.folder)? {
                Found::Session(current) | Found::Replaced(current) => Some(current),
                Found::Nothing { .. } => None,
                Found::Unreadable(why) => return Err(io::Error::other(why)),
            };
            if current.is_none_or(|it| it.directory != session.directory) {
                let words = "this folder has a newer session by now. `zrig` opens it";
                return Err(io::Error::other(words));
            }
        }
        Ok((session, alone))
    }

    /// The caller has made sure that no host runs there.
    pub fn use_program(&self, session: &Session, program: PathBuf) -> io::Result<Session> {
        let _alone = self.lock()?;
        let mut session = session.clone();
        session.about.program = Some(program);
        write(&session)?;
        Ok(session)
    }

    /// Notes that `folder` is where the sessions of the folder `old` belong from now on.
    /// The caller has made sure that none of them has a host. If this is cut off, it can
    /// be done again: the current one comes first, so it is current in the new folder too.
    pub fn move_all(&self, old: &Path, folder: &Path) -> io::Result<()> {
        let _alone = self.lock()?;
        let (sessions, _) = self.all()?;
        let (its, others): (Vec<_>, Vec<_>) =
            sessions.into_iter().partition(|it| it.about.folder == old);
        let mut there = others
            .iter()
            .filter(|it| is_same(&it.about.folder, folder))
            .map(|it| it.about.number);
        if there.any(|number| its.iter().any(|it| it.about.number == number)) {
            return Err(has_its_own(folder));
        }
        let folder = real(folder)?;
        let identity = Identity::of(&folder)?;
        for mut session in its.into_iter().rev() {
            session.about.folder = folder.clone();
            session.about.identity = identity;
            write(&session)?;
        }
        Ok(())
    }

    /// Notes that `folder` is the session's from now on. The caller has made sure that
    /// no host runs there.
    pub fn move_to(&self, session: &Session, folder: &Path) -> io::Result<Session> {
        let _alone = self.lock()?;
        match self.find(folder)? {
            Found::Session(other) | Found::Replaced(other)
                if other.directory != session.directory =>
            {
                return Err(has_its_own(folder));
            }
            Found::Unreadable(why) => return Err(io::Error::other(why)),
            _ => {}
        }
        let mut session = session.clone();
        session.about.folder = real(folder)?;
        session.about.identity = Identity::of(&session.about.folder)?;
        write(&session)?;
        Ok(session)
    }

    /// Only one process at a time makes or moves a session, or starts a host for one.
    fn lock(&self) -> io::Result<File> {
        private_directory(&self.root)?;
        // Windows locks only a file that may be read or written, not just appended to.
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join("lock"))?;
        file.lock()?;
        Ok(file)
    }
}

impl Session {
    /// How long ago it was made, in words. A clock that was set back makes it unknown.
    pub fn age(&self) -> Option<String> {
        let made = UNIX_EPOCH.checked_add(Duration::from_secs(self.about.made?))?;
        let minutes = SystemTime::now().duration_since(made).ok()?.as_secs() / 60;
        Some(match minutes {
            0 => "just now".into(),
            1..60 => format!("{minutes} min ago"),
            60..1440 => format!("{} h ago", minutes / 60),
            1440..2880 => "1 day ago".into(),
            _ => format!("{} days ago", minutes / 1440),
        })
    }
}

fn seconds(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH).ok().map(|it| it.as_secs())
}

fn has_its_own(folder: &Path) -> io::Error {
    let words = format!("{} has a session of its own", folder.display());
    io::Error::new(io::ErrorKind::AlreadyExists, words)
}

/// Unix takes only about a hundred bytes for the path of a socket, and the host puts one
/// into the session's directory.
fn room_for_a_socket(directory: &Path) -> io::Result<()> {
    #[cfg(unix)]
    if std::os::unix::net::SocketAddr::from_pathname(directory.join("sock")).is_err() {
        let words = format!(
            "the path of {} is too long for a host. Set XDG_STATE_HOME to a folder with a \
             shorter path",
            directory.display()
        );
        return Err(io::Error::new(io::ErrorKind::InvalidFilename, words));
    }
    let _ = directory;
    Ok(())
}

/// The version first: what another version wrote may look different in every other way.
fn read(content: &[u8]) -> Result<About, String> {
    #[derive(Deserialize)]
    struct Version {
        format: u64,
    }
    let unreadable = |error: serde_json::Error| format!("this zrig cannot use it: {error}");
    let Version { format } = serde_json::from_slice(content).map_err(unreadable)?;
    if format != FORMAT {
        return Err(format!(
            "it has format {format}, and this zrig reads only {FORMAT}"
        ));
    }
    serde_json::from_slice(content).map_err(unreadable)
}

/// The folder, if a file that cannot be used says at least that.
fn folder_in(content: &[u8]) -> Option<PathBuf> {
    #[derive(Deserialize)]
    struct Place {
        folder: PathBuf,
    }
    let place: Place = serde_json::from_slice(content).ok()?;
    Some(place.folder)
}

/// Whole or not at all, and for this user only.
fn write(session: &Session) -> io::Result<()> {
    let new = session.directory.join("session.new");
    let _ = fs::remove_file(&new);
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&new)?;
    file.write_all(&serde_json::to_vec(&session.about)?)?;
    file.sync_all()?;
    drop(file);
    fs::rename(new, session.directory.join(ABOUT))
}

pub fn private_directory(directory: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(directory)
}

/// The path without links. Only one that can be written down and shown is taken.
fn real(folder: &Path) -> io::Result<PathBuf> {
    let folder = plain(folder.canonicalize()?);
    if folder.to_str().is_none() {
        let words = "the folder's path is not valid Unicode, so zrig cannot keep a session for it";
        return Err(io::Error::new(io::ErrorKind::InvalidInput, words));
    }
    Ok(folder)
}

/// On Windows, a path without links comes as `\\?\C:\app`. Many programs cannot work
/// there, and nobody writes it like that.
fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_str().and_then(|it| it.strip_prefix(r"\\?\"));
    match text {
        // Longer ones exist only in the other form.
        Some(text) if cfg!(windows) && text.get(1..3) == Some(r":\") && text.len() < 248 => {
            text.into()
        }
        _ => path,
    }
}

/// Whether both paths lead to one folder now. On some systems `App` and `app` do.
fn is_same(one: &Path, other: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let id = |path: &Path| path.metadata().map(|it| (it.dev(), it.ino())).ok();
        id(one).is_some_and(|one| Some(one) == id(other))
    }
    #[cfg(not(unix))]
    {
        // A real path has the names as they are on the disk.
        let real = |path: &Path| path.canonicalize().ok();
        real(one).is_some_and(|one| Some(one) == real(other))
    }
}

/// Whether a provider in `folder` could work on more than a project: the home folder,
/// whatever is around it, and the top of a drive.
pub fn is_wide(folder: &Path, home: Option<&Path>) -> io::Result<bool> {
    let folder = folder.canonicalize()?;
    let home = home.and_then(|home| home.canonicalize().ok());
    let around_home = home.is_some_and(|home| home.ancestors().any(|it| is_same(it, &folder)));
    Ok(around_home || folder.parent().is_none())
}

/// The path as people see it, and as the log and a phone get it: without the name of
/// the account.
pub fn shown(folder: &Path, home: Option<&Path>) -> String {
    let real = home.and_then(|home| real(home).ok());
    let inside = [real.as_deref(), home]
        .into_iter()
        .flatten()
        .find_map(|home| folder.strip_prefix(home).ok());
    let path = match inside {
        Some(rest) if rest.as_os_str().is_empty() => PathBuf::from("~"),
        Some(rest) => Path::new("~").join(rest),
        None => folder.to_owned(),
    };
    harmless(&path.display().to_string())
}

/// A name can hold characters that move the cursor or turn the text around.
fn harmless(text: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
    };
    let mut out = String::new();
    for c in text.chars() {
        if hidden(c) {
            out.extend(c.escape_unicode());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Computer {
        root: tempfile::TempDir,
        sessions: Sessions,
    }

    impl Computer {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let sessions = Sessions::new(root.path().join("state/zrig/sessions"));
            Self { root, sessions }
        }

        fn folder(&self, name: &str) -> PathBuf {
            let folder = self.root.path().join(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        }

        fn make(&self, folder: &Path) -> Session {
            self.sessions.make(folder, "one", None).unwrap()
        }

        fn found(&self, folder: &Path) -> Found {
            self.sessions.find(folder).unwrap()
        }
    }

    const NOTHING: Found = Found::Nothing {
        around: None,
        gone: vec![],
        unreadable: vec![],
    };

    #[test]
    fn rig_ses_003_two_folders_of_one_name_have_two_sessions() {
        let computer = Computer::new();
        let (one, two) = (computer.folder("a/app"), computer.folder("b/app"));
        assert_eq!(computer.found(&one), NOTHING);
        let first = computer.make(&one);
        assert_eq!(computer.found(&two), NOTHING);
        let second = computer.make(&two);
        assert_ne!(first.directory, second.directory);
        assert_eq!(computer.found(&one), Found::Session(first.clone()));
        assert_eq!(computer.found(&two), Found::Session(second));
        // A second call makes no second session, whatever it asks for.
        let again = computer.sessions.make(&one, "two", None).unwrap();
        assert_eq!(again, first);
        assert_eq!(first.directory.file_name().unwrap().len(), 16);
    }

    #[test]
    fn rig_ses_003_folders_with_odd_names_keep_theirs() {
        let computer = Computer::new();
        let names = ["it's größer 日本", "a  b", "-x", "$HOME", "~"];
        let made: Vec<_> = names.map(|name| computer.folder(name)).into();
        let sessions: Vec<_> = made.iter().map(|folder| computer.make(folder)).collect();
        for (folder, session) in made.iter().zip(&sessions) {
            assert_eq!(computer.found(folder), Found::Session(session.clone()));
            assert_eq!(session.about.folder, real(folder).unwrap());
        }
        assert_eq!(computer.sessions.all().unwrap().0.len(), names.len());
    }

    /// On a disk that does not tell `App` from `app`, both are one folder.
    #[test]
    fn rig_ses_003_one_folder_has_one_session_however_it_is_written() {
        let computer = Computer::new();
        let folder = computer.folder("App/inside");
        let session = computer.make(&folder);
        let dots = folder.join("..").join("inside");
        assert_eq!(computer.found(&dots), Found::Session(session.clone()));
        let other = computer.root.path().join("aPP/INSIDE");
        if other.exists() {
            assert_eq!(computer.found(&other), Found::Session(session.clone()));
            assert_eq!(computer.make(&other), session);
        } else {
            #[cfg(any(target_os = "macos", windows))]
            panic!("this disk tells them apart, so nothing was tried");
            #[cfg(not(any(target_os = "macos", windows)))]
            assert_eq!(computer.found(&computer.folder("aPP/INSIDE")), NOTHING);
        }
        #[cfg(unix)]
        {
            let link = computer.root.path().join("link");
            std::os::unix::fs::symlink(&folder, &link).unwrap();
            assert_eq!(computer.found(&link), Found::Session(session));
        }
    }

    #[test]
    fn rig_ses_003_many_at_once_make_one_session() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let made: Vec<Session> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| computer.make(&folder)))
                .collect();
            all.into_iter().map(|one| one.join().unwrap()).collect()
        });
        assert!(made.iter().all(|one| *one == made[0]));
        assert_eq!(computer.sessions.all().unwrap().0.len(), 1);
    }

    #[test]
    fn rig_ses_003_a_folder_inside_is_told_of_the_session_and_does_not_get_it() {
        let computer = Computer::new();
        let (outer, inner) = (computer.folder("app"), computer.folder("app/src/deep"));
        let session = computer.make(&outer);
        let Found::Nothing { around, gone, .. } = computer.found(&inner) else {
            panic!("it has none");
        };
        assert_eq!((around, gone), (Some(session), vec![]));
    }

    #[test]
    fn rig_ses_003_a_renamed_folder_gets_its_session_only_when_asked() {
        let computer = Computer::new();
        let (old, new) = (computer.folder("old"), computer.root.path().join("new"));
        // Windows can tell them apart only by the time, which moves in steps of up to 16 ms.
        std::thread::sleep(std::time::Duration::from_millis(50));
        let lost = computer.folder("another");
        let (session, other) = (computer.make(&old), computer.make(&lost));
        fs::remove_dir(&lost).unwrap();
        fs::rename(&old, &new).unwrap();
        let Found::Nothing {
            around: None, gone, ..
        } = computer.found(&new)
        else {
            panic!("nobody has said that it is the same");
        };
        // Both could be meant. The one that it seems to be comes first.
        assert_eq!(gone, [session.clone(), other]);
        let moved = computer.sessions.move_to(&session, &new).unwrap();
        assert_eq!(moved.directory, session.directory);
        assert_eq!(moved.about.provider, session.about.provider);
        assert_eq!(computer.found(&new), Found::Session(moved.clone()));

        // A folder with a session of its own keeps that one.
        let taken = computer.folder("taken");
        let its = computer.make(&taken);
        let refused = computer.sessions.move_to(&moved, &taken).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(computer.found(&taken), Found::Session(its));
        assert_eq!(computer.found(&new), Found::Session(moved));
    }

    #[test]
    fn rig_ses_003_another_folder_under_the_old_name_is_noticed() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let session = computer.make(&folder);
        // Kept, so that its number and time are not used again.
        fs::rename(&folder, computer.root.path().join("before")).unwrap();
        let folder = computer.folder("app");
        if cfg!(windows) {
            // The system gives a name that was just used its old time of creation.
            return;
        }
        assert_eq!(computer.found(&folder), Found::Replaced(session.clone()));
        let kept = computer.sessions.move_to(&session, &folder).unwrap();
        assert_eq!(computer.found(&folder), Found::Session(kept));
    }

    #[test]
    fn rig_cfg_002_an_unknown_version_is_refused_and_left_alone() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let file = computer.make(&folder).directory.join(ABOUT);
        let whole = fs::read_to_string(&file).unwrap();
        assert!(whole.contains("\"mode\":\"edits\""), "{whole}");
        let other = computer.folder("other");
        for (content, word, says_whose) in [
            (r#"{"format":2,"place":"elsewhere"}"#, "format 2", false),
            (r#"{"format":1}"#, "missing", false),
            ("", "cannot use it", false),
            (
                &whole.replace("\"format\":1", "\"format\":2"),
                "format 2",
                true,
            ),
            (&whole.replace("\"edits\"", "\"all\""), "`all`", true),
            (&whole.replace("\"mode\"", "\"modes\""), "`modes`", true),
        ] {
            fs::write(&file, content).unwrap();
            let why = match computer.found(&folder) {
                Found::Unreadable(why) if says_whose => why,
                Found::Nothing { unreadable, .. } if !says_whose => unreadable.concat(),
                other => panic!("{content}: {other:?}"),
            };
            assert!(why.contains(word), "{why}");
            assert!(why.contains(file.to_str().unwrap()), "{why}");
            // Nobody is asked about a session that is known to be another folder's.
            let Found::Nothing { unreadable, .. } = computer.found(&other) else {
                panic!("it has none");
            };
            assert_eq!(unreadable.is_empty(), says_whose);
            assert_eq!(fs::read_to_string(&file).unwrap(), content);
            let (sessions, unreadable) = computer.sessions.all().unwrap();
            assert_eq!((sessions.len(), unreadable.len()), (0, 1));
        }
    }

    impl Computer {
        fn another(&self, folder: &Path, before: Option<&Session>) -> io::Result<Session> {
            let sessions = &self.sessions;
            sessions.make_another(folder, "two", None, before, |_| false)
        }
    }

    /// RIG-SES-001.
    #[test]
    fn another_session_is_current_and_the_older_one_stays_as_it_is() {
        let computer = Computer::new();
        let (folder, other) = (computer.folder("app"), computer.folder("other"));
        let (one, elsewhere) = (computer.make(&folder), computer.make(&other));
        let file = one.directory.join(ABOUT);
        let before = fs::read(&file).unwrap();
        let two = computer.another(&folder, Some(&one)).unwrap();
        let three = computer.another(&folder, Some(&two)).unwrap();
        let numbers = [&one, &two, &three].map(|it| it.about.number);
        assert_eq!(numbers, [1, 2, 3]);
        assert_eq!(computer.found(&folder), Found::Session(three.clone()));
        assert_eq!(computer.make(&folder), three);
        assert_eq!(fs::read(&file).unwrap(), before);
        assert_eq!(computer.found(&other), Found::Session(elsewhere));

        // A host starts only for the current one, and nobody makes another meanwhile.
        for old in [&one, &two] {
            let refused = Sessions::to_serve(&old.directory).unwrap_err();
            assert!(refused.to_string().contains("newer session"), "{refused}");
        }
        let (served, alone) = Sessions::to_serve(&three.directory).unwrap();
        assert_eq!(served, three);
        let lock = File::options()
            .write(true)
            .open(computer.sessions.root.join("lock"))
            .unwrap();
        assert!(lock.try_lock().is_err());
        drop(alone);
        lock.try_lock().unwrap();
        drop(lock);

        // One that cannot be read may still be the current one.
        let newest = three.directory.join(ABOUT);
        let newer = fs::read_to_string(&newest).unwrap();
        fs::write(&newest, newer.replace("\"format\":1", "\"format\":2")).unwrap();
        let refused = Sessions::to_serve(&two.directory).unwrap_err();
        assert!(refused.to_string().contains("format 2"), "{refused}");
    }

    #[test]
    fn a_session_from_before_there_were_numbers_is_the_first() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let one = computer.make(&folder);
        let file = one.directory.join(ABOUT);
        let whole = fs::read_to_string(&file).unwrap();
        let old = whole.replace("\"number\":1,", "");
        assert_ne!(old, whole);
        fs::write(&file, &old).unwrap();
        assert_eq!(computer.found(&folder), Found::Session(one.clone()));
        let two = computer.another(&folder, Some(&one)).unwrap();
        assert_eq!(two.about.number, 2);
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
    }

    #[test]
    fn of_many_that_start_over_at_once_only_one_does() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        for before in [None, Some(1)] {
            let before = before.map(|_| computer.make(&folder));
            let made: Vec<_> = std::thread::scope(|scope| {
                let all: Vec<_> = (0..8)
                    .map(|_| scope.spawn(|| computer.another(&folder, before.as_ref())))
                    .collect();
                all.into_iter().map(|one| one.join().unwrap()).collect()
            });
            let refused = made.iter().filter_map(|it| it.as_ref().err());
            let refused: Vec<_> = refused.map(io::Error::to_string).collect();
            assert_eq!(refused.len(), 7);
            assert!(refused.iter().all(|it| it.contains("Try again")));
        }
        assert_eq!(computer.sessions.all().unwrap().0.len(), 2);
        // Nor while the older one has a host.
        let Found::Session(now) = computer.found(&folder) else {
            panic!("it has one");
        };
        let runs = |it: &Path| *it == now.directory;
        let refused = computer
            .sessions
            .make_another(&folder, "two", None, Some(&now), runs);
        assert!(refused.unwrap_err().to_string().contains("Try again"));
        assert_eq!(computer.found(&folder), Found::Session(now));
    }

    #[test]
    fn a_session_that_was_not_finished_is_none() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let one = computer.make(&folder);
        let half = computer.sessions.root.join("0123456789abcdef");
        private_directory(&half).unwrap();
        assert_eq!(computer.found(&folder), Found::Session(one.clone()));
        fs::write(half.join("session.new"), "{").unwrap();
        assert_eq!(computer.found(&folder), Found::Session(one.clone()));
        assert_eq!(
            computer.another(&folder, Some(&one)).unwrap().about.number,
            2
        );
    }

    #[test]
    fn all_sessions_of_a_renamed_folder_go_with_it() {
        let computer = Computer::new();
        let (old, new) = (computer.folder("old"), computer.root.path().join("new"));
        let one = computer.make(&old);
        let two = computer.another(&old, Some(&one)).unwrap();
        let three = computer.another(&old, Some(&two)).unwrap();
        let was = three.about.folder.clone();
        fs::rename(&old, &new).unwrap();
        let Found::Nothing { gone, .. } = computer.found(&new) else {
            panic!("nobody has said that it is the same");
        };
        assert_eq!(gone, std::slice::from_ref(&three), "one for each folder");

        // As if it had been cut off after the first one, which is the current one.
        computer.sessions.move_to(&three, &new).unwrap();
        for _ in 0..2 {
            let Found::Session(now) = computer.found(&new) else {
                panic!("it is there");
            };
            assert_eq!(now.directory, three.directory);
            computer.sessions.move_all(&was, &new).unwrap();
        }
        let (sessions, _) = computer.sessions.all().unwrap();
        let its = |it: &Session| (it.about.folder.clone(), it.about.number);
        let folder = real(&new).unwrap();
        let expected = [1, 2, 3].map(|number| (folder.clone(), number));
        assert_eq!(sessions.iter().map(its).collect::<Vec<_>>(), expected);

        // A folder with sessions of its own keeps those.
        let taken = computer.folder("taken");
        let its = computer.make(&taken);
        let refused = computer.sessions.move_all(&folder, &taken).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(computer.found(&taken), Found::Session(its));
        assert_eq!(computer.sessions.all().unwrap().0.len(), 4);
    }

    #[test]
    fn an_age_is_told_in_words() {
        let computer = Computer::new();
        let mut session = computer.make(&computer.folder("app"));
        let now = seconds(SystemTime::now()).unwrap();
        for (ago, words) in [
            (0, "just now"),
            (5 * 60 + 30, "5 min ago"),
            (3 * 3600 + 60, "3 h ago"),
            (30 * 3600, "1 day ago"),
            (75 * 3600, "3 days ago"),
        ] {
            session.about.made = Some(now - ago);
            assert_eq!(session.age().as_deref(), Some(words));
        }
        for made in [None, Some(now + 3600), Some(u64::MAX)] {
            session.about.made = made;
            assert_eq!(session.age(), None);
        }
    }

    #[test]
    fn a_folder_is_too_wide_from_the_home_folder_up() {
        let computer = Computer::new();
        let home = computer.folder("people/me");
        let project = computer.folder("people/me/app");
        let wide = |folder: &Path| is_wide(folder, Some(&home)).unwrap();
        assert!(!wide(&project));
        assert!(!wide(&computer.folder("people/you")));
        assert!(wide(&home));
        assert!(wide(&computer.folder("people")));
        assert!(wide(home.ancestors().last().unwrap()));
        let root = project.canonicalize().unwrap();
        assert!(is_wide(root.ancestors().last().unwrap(), None).unwrap());
    }

    #[test]
    fn a_path_is_shown_without_the_name_of_the_account() {
        let computer = Computer::new();
        let home = computer.folder("me");
        let project = real(&computer.folder("me/work/app")).unwrap();
        let expected = Path::new("~").join("work").join("app");
        assert_eq!(shown(&project, Some(&home)), expected.display().to_string());
        assert_eq!(shown(&real(&home).unwrap(), Some(&home)), "~");
        let other = real(&computer.folder("mean")).unwrap();
        assert_eq!(shown(&other, Some(&home)), other.display().to_string());
        assert_eq!(
            shown(Path::new("/a\u{1b}[2J\u{202e}b"), None),
            "/a\\u{1b}[2J\\u{202e}b"
        );
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_what_is_kept() {
        use std::os::unix::fs::PermissionsExt;
        let computer = Computer::new();
        let session = computer.make(&computer.folder("app"));
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&session.directory), 0o700);
        assert_eq!(mode(&session.directory.join(ABOUT)), 0o600);
        assert_eq!(mode(&computer.sessions.root), 0o700);
    }
}
