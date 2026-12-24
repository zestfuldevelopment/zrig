//! Which folder has which session. Each session belongs to one folder and one provider.
//!
//! Every session has a directory with a short random name. In it, next to the log, is
//! `session.json`, which says what the session is for. Nothing is kept in the project.

use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use zrig_host::listen::is_inside;

use crate::background;

const FORMAT: u64 = 1;
const ABOUT: &str = "session.json";
/// Next to it, once somebody has decided about the mode. Not in it, because an older zrig
/// would then refuse a session in which nothing has changed.
const ASKED: &str = "mode.asked";

/// What `session.json` says. A member that this version does not know could be about what
/// the provider may do, so it is refused and not passed over.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    format: u64,
    /// The whole path, with links resolved.
    pub folder: PathBuf,
    identity: Identity,
    pub provider: String,
    pub mode: Mode,
    /// The provider's program, if the person named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<PathBuf>,
}

/// What the provider may do. It stays with the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The provider is told to ask before it changes files, and the person approves each
    /// edit that it asks for. What else it asks for is refused. The person's own rules for
    /// the provider can still let something run unasked, which zrig can't see. For a
    /// provider that needs commands to read text, this means that it can't.
    Edits,
    /// The same for edits, but the provider reads files by itself, also outside the folder.
    /// Its commands can't write. A session of the other mode gets this one only after a yes
    /// at the computer (RIG-AUTH-003).
    ReadsAndEdits,
}

impl Mode {
    /// As a person names it, and as `session.json` has it.
    pub const NAMES: [(&str, Self); 2] = [
        ("reads_and_edits", Self::ReadsAndEdits),
        ("edits", Self::Edits),
    ];

    pub fn named(name: &str) -> Option<Self> {
        let mut all = Self::NAMES.into_iter();
        all.find_map(|(its, mode)| (its == name).then_some(mode))
    }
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
        // The time alone is not enough: two folders that are made within about a millisecond
        // can have the same one.
        #[cfg(windows)]
        let number = winapi_util::Handle::from_path_any(folder)
            .and_then(winapi_util::file::information)
            .map(|it| it.file_index())
            // A file system that has none says 0.
            .ok()
            .filter(|number| *number != 0);
        #[cfg(not(any(unix, windows)))]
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

impl About {
    /// For a session that `folder` does not have yet.
    pub fn new(
        folder: &Path,
        provider: &str,
        program: Option<PathBuf>,
        mode: Mode,
    ) -> io::Result<Self> {
        let folder = real(folder)?;
        Ok(Self {
            format: FORMAT,
            identity: Identity::of(&folder)?,
            folder,
            provider: provider.to_owned(),
            mode,
            program,
        })
    }

    /// The same in another folder.
    pub fn moved_to(&self, folder: &Path) -> io::Result<Self> {
        let folder = real(folder)?;
        let identity = Identity::of(&folder)?;
        Ok(Self {
            identity,
            folder,
            ..self.clone()
        })
    }

    pub fn place(&self) -> Place {
        let folder = &self.folder;
        match Identity::of(folder) {
            _ if !folder.is_dir() => Place::Nothing,
            Ok(now) if !self.identity.may_be(&now) => Place::Another,
            _ => Place::Same,
        }
    }

    /// Whether both are for one folder, whatever else has changed.
    pub fn is_for_the_folder_of(&self, other: &Self) -> bool {
        (&self.folder, &self.identity) == (&other.folder, &other.identity)
    }

    /// Short, to compare two of them in one build of zrig. It is no protection against
    /// anybody: whoever can write a session's file is its owner.
    pub fn digest(&self) -> String {
        let mut hasher = DefaultHasher::new();
        let all = serde_json::to_vec(self).expect("it has only plain values");
        all.hash(&mut hasher);
        format!("{:016x}", hasher.finish())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// Where the log and the host's files are.
    pub directory: PathBuf,
    pub about: About,
}

/// What is at the path of a session's folder now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Same,
    /// Another folder, which has the same path.
    Another,
    Nothing,
}

impl Session {
    /// Whether somebody has already decided about its mode.
    pub fn keeps_its_mode(&self) -> bool {
        self.directory.join(ASKED).exists()
    }

    pub fn keep_its_mode(&self) -> io::Result<()> {
        fs::write(self.directory.join(ASKED), "")
    }

    pub fn place(&self) -> Place {
        self.about.place()
    }
}

/// The session that a person means with a folder.
#[derive(Debug, PartialEq, Eq)]
pub enum Named {
    /// It is for this folder, also if that has another name now or is gone.
    Its(Session),
    /// It was for a folder that had the same path.
    Another(Session),
}

impl Named {
    fn session(&self) -> &Session {
        let (Self::Its(session) | Self::Another(session)) = self;
        session
    }
}

/// What there is for a folder.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Session(Session),
    /// The folder of this session had the same path, but was another one.
    Replaced(Session),
    Nothing {
        /// The session of the nearest folder around this one.
        around: Option<Session>,
        /// Sessions whose folder is not at its path any more, also if another one is. If
        /// one of them seems to be this folder under its old name, it comes first.
        gone: Vec<Session>,
        /// Sessions that cannot be read, and why. Each could be this folder's.
        unreadable: Vec<String>,
    },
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
    pub fn all(&self) -> io::Result<(Vec<Session>, Vec<String>)> {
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
                    Err(why) => unreadable.push(format!("{}: {why}", file.display())),
                },
                // Not a session, or one that was not finished.
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) => {}
                Err(error) => unreadable.push(format!("{}: {error}", file.display())),
            }
        }
        sessions.sort_by(|one, two| one.about.folder.cmp(&two.about.folder));
        unreadable.sort();
        Ok((sessions, unreadable))
    }

    /// What there is for `folder`, which has to exist.
    pub fn find(&self, folder: &Path) -> io::Result<Found> {
        let folder = real(folder)?;
        let now = Identity::of(&folder)?;
        let (sessions, unreadable) = self.all()?;
        let of = |folder: &Path| {
            let mut sessions = sessions.iter();
            sessions
                .find(|it| is_same(&it.about.folder, folder))
                .cloned()
        };
        // A link at the path of a session can lead here. That does not make this folder the
        // one that has replaced the session's own.
        let at_its_path = |it: &&Session| {
            let noted = &it.about.folder;
            let lower = |path: &Path| path.to_string_lossy().to_lowercase();
            is_same(noted, &folder)
                && (it.about.identity.may_be(&now) || lower(noted) == lower(&folder))
        };
        let exactly = sessions.iter().find(|it| it.about.folder == folder);
        if let Some(session) = exactly.or_else(|| sessions.iter().find(at_its_path)) {
            let session = session.clone();
            return Ok(if session.about.identity.may_be(&now) {
                Found::Session(session)
            } else {
                Found::Replaced(session)
            });
        }
        let around = folder.ancestors().skip(1).find_map(of);
        let gone = sessions.iter().filter(|it| it.place() != Place::Same);
        let mut gone: Vec<Session> = gone.cloned().collect();
        gone.sort_by_key(|it| it.about.identity != now);
        Ok(Found::Nothing {
            around,
            gone,
            unreadable,
        })
    }

    /// Makes a session for `folder`, or returns the one that somebody else has just made.
    /// If a session cannot be read, the caller has asked whether it is this folder's.
    /// Fails if another folder has the path now than the one in `about`.
    pub fn make(&self, about: &About) -> io::Result<Session> {
        let _alone = self.lock()?;
        match self.find(&about.folder)? {
            Found::Nothing { .. } => {}
            Found::Session(session) | Found::Replaced(session) => return Ok(session),
        }
        if about.place() != Place::Same {
            return Err(has_changed(&about.folder));
        }
        let about = about.clone();
        let random = zrig_host::listen::random()?.0;
        let name: String = random[..8]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        // The host listens at the path without links.
        let way_out = "Set XDG_STATE_HOME to a folder with a shorter path";
        room_for_a_socket(&self.root.canonicalize()?.join(&name), way_out)?;
        let directory = self.root.join(name);
        private_directory(&directory)?;
        let session = Session { directory, about };
        write(&session)?;
        Ok(session)
    }

    /// The session of `folder` as a person names it. The folder may be gone, or something
    /// else may be at its path. Fails if the path stands for more than one session.
    pub fn named(&self, folder: &Path) -> io::Result<Option<Named>> {
        let mut meant = Vec::new();
        if folder.is_dir() {
            let found = self.find(folder)?;
            let has_its_own = matches!(found, Found::Session(_));
            match found {
                Found::Session(session) => meant.push(Named::Its(session)),
                Found::Replaced(session) => meant.push(Named::Another(session)),
                Found::Nothing { .. } => {}
            }
            let now = Identity::of(folder)?;
            // Without the time, another folder could have got the number. One that has made
            // a session under its new name means that one.
            if !has_its_own && now.created.is_some() {
                let (sessions, _) = self.all()?;
                let same = sessions.into_iter().filter(|it| it.about.identity == now);
                meant.extend(same.map(Named::Its));
            }
        }
        let whole = std::path::absolute(folder)?;
        // Links around it still lead to the path that was noted.
        let around = whole.parent().and_then(|it| real(it).ok());
        let real = around
            .zip(whole.file_name())
            .map(|(it, name)| it.join(name));
        let (sessions, _) = self.all()?;
        for session in sessions {
            let noted = &session.about.folder;
            if *noted == whole || Some(noted) == real.as_ref() {
                meant.push(match session.place() {
                    Place::Another => Named::Another(session),
                    Place::Same | Place::Nothing => Named::Its(session),
                });
            }
        }
        let mut meant = meant.into_iter();
        let Some(first) = meant.next() else {
            return Ok(None);
        };
        if let Some(other) = meant.find(|it| it.session().directory != first.session().directory) {
            return Err(io::Error::other(format!(
                "{} stands for two sessions, that of {} and that of {}, and nothing was done to \
                 either. Give what is at this path another name; then each path means one",
                whole.display(),
                first.session().about.folder.display(),
                other.session().about.folder.display()
            )));
        }
        Ok(Some(first))
    }

    /// The session whose files are in `directory`.
    pub fn at(directory: &Path) -> io::Result<Session> {
        let about = read(&fs::read(directory.join(ABOUT))?).map_err(io::Error::other)?;
        let directory = directory.to_owned();
        Ok(Session { directory, about })
    }

    /// Fails if it is not as somebody has read it: another window has moved it or given it
    /// another program since. What anybody has agreed to was the old state.
    pub fn unchanged(session: &Session) -> io::Result<()> {
        if Self::at(&session.directory)? == *session {
            return Ok(());
        }
        Err(has_changed(&session.about.folder))
    }

    /// For the host that has taken `directory`. Nobody changes the session after that,
    /// and whoever has begun to do so before is done when this has the lock.
    ///
    /// `agreed` is the digest of what somebody has said yes to. Fails if that is not what
    /// would start now, or if another folder has the path of the one that they saw.
    pub fn to_serve(directory: &Path, agreed: &str) -> io::Result<Session> {
        let root = directory.parent().unwrap_or(Path::new("."));
        let _alone = Self::new(root.to_owned()).lock()?;
        let session = Self::at(directory)?;
        if session.about.digest() != agreed || session.place() != Place::Same {
            return Err(has_changed(&session.about.folder));
        }
        Ok(session)
    }

    /// Fails if a host has just been started, because it has another program.
    pub fn use_program(&self, session: &Session, program: PathBuf) -> io::Result<Session> {
        let _alone = self.lock()?;
        Self::unchanged(session)?;
        nothing_runs(session)?;
        let mut session = session.clone();
        session.about.program = Some(program);
        write(&session)?;
        Ok(session)
    }

    /// Changes what the provider may do from the next start on. Only for somebody who has
    /// been asked about this at the computer. Fails if a host runs, because it keeps the old
    /// mode, and if anything has changed since they were asked.
    pub fn use_mode(&self, session: &Session, mode: Mode) -> io::Result<Session> {
        let _alone = self.lock()?;
        Self::unchanged(session)?;
        nothing_runs(session)?;
        let mut session = session.clone();
        session.about.mode = mode;
        write(&session)?;
        Ok(session)
    }

    /// Notes that `folder` is the session's from now on. Fails with `ResourceBusy` if a host
    /// runs, because it works in the old one.
    pub fn move_to(&self, session: &Session, folder: &Path) -> io::Result<Session> {
        let _alone = self.lock()?;
        Self::unchanged(session)?;
        nothing_runs(session)?;
        match self.find(folder)? {
            Found::Session(other) | Found::Replaced(other)
                if other.directory != session.directory =>
            {
                let words = format!("{} has a session of its own", folder.display());
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, words));
            }
            _ => {}
        }
        let mut session = session.clone();
        session.about = session.about.moved_to(folder)?;
        write(&session)?;
        Ok(session)
    }

    /// Only one process at a time makes or moves a session.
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

pub fn has_changed(folder: &Path) -> io::Error {
    io::Error::other(format!(
        "the session of {} or its folder has changed since somebody was asked, so nothing was \
         started or changed. Try again",
        folder.display()
    ))
}

/// Unix takes only about a hundred bytes for the path of a socket, and the host puts one
/// into the session's directory.
fn room_for_a_socket(directory: &Path, way_out: &str) -> io::Result<()> {
    #[cfg(unix)]
    if std::os::unix::net::SocketAddr::from_pathname(directory.join("sock")).is_err() {
        let words = format!(
            "the path of {} is too long for a host. {way_out}",
            directory.display()
        );
        return Err(io::Error::new(io::ErrorKind::InvalidFilename, words));
    }
    let _ = (directory, way_out);
    Ok(())
}

/// The same for a session that is there already. An earlier zrig listened at the path with its
/// links, which can be shorter, and the folder may have been moved.
pub fn has_room(session: &Path) -> io::Result<()> {
    const WAY_OUT: &str = "To go on with this session, move the folder `zrig` in it to a \
                           folder with a shorter path, and set XDG_STATE_HOME to that one";
    match session.canonicalize() {
        Ok(session) => room_for_a_socket(&session, WAY_OUT),
        // The host says what is wrong with it.
        Err(_) => Ok(()),
    }
}

/// Asked under the lock, which a host that has taken its directory waits for before it
/// reads the session.
fn nothing_runs(session: &Session) -> io::Result<()> {
    if background::running(&session.directory)? {
        let words = "the host of this session has just been started. End it first: `zrig stop`";
        return Err(io::Error::new(io::ErrorKind::ResourceBusy, words));
    }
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

/// Whether a provider in `folder` could write where `sessions` are kept, or nobody can tell.
pub fn is_among(folder: &Path, sessions: &Sessions) -> bool {
    let root = &sessions.root;
    is_inside(root, folder) || (root.exists() && is_inside(folder, root))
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
pub fn harmless(text: &str) -> String {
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
            // Short, because a Mac's folder for temporary files leaves little of what the
            // path of a socket can have.
            let sessions = Sessions::new(root.path().join("state/s"));
            Self { root, sessions }
        }

        fn folder(&self, name: &str) -> PathBuf {
            let folder = self.root.path().join(name);
            fs::create_dir_all(&folder).unwrap();
            folder
        }

        fn make(&self, folder: &Path) -> Session {
            let about = About::new(folder, "one", None, Mode::Edits).unwrap();
            self.sessions.make(&about).unwrap()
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
        let about = About::new(&one, "two", None, Mode::Edits).unwrap();
        let again = computer.sessions.make(&about).unwrap();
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

    /// Whoever asked before Enter whether a host runs has an old answer by now.
    #[test]
    fn rig_ses_003_nobody_changes_the_session_of_a_running_host() {
        let _alone = crate::hold::tests::alone();
        let computer = Computer::new();
        let (folder, other) = (computer.folder("app"), computer.folder("other"));
        let session = computer.make(&folder);
        let (sessions, file) = (&computer.sessions, session.directory.join(ABOUT));
        let before = fs::read(&file).unwrap();
        // A host starts while somebody else changes the session.
        let changing = sessions.lock().unwrap();
        let host = crate::hold::tests::take(&session.directory);
        let reading = {
            let directory = session.directory.clone();
            let agreed = session.about.digest();
            std::thread::spawn(move || Sessions::to_serve(&directory, &agreed).unwrap())
        };
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!reading.is_finished());
        drop(changing);
        assert_eq!(reading.join().unwrap(), session);
        let refused = [
            sessions.use_program(&session, "/another".into()),
            sessions.move_to(&session, &other),
        ];
        for refused in refused {
            let why = refused.unwrap_err().to_string();
            assert!(why.contains("zrig stop"), "{why}");
        }
        assert_eq!(fs::read(&file).unwrap(), before);
        drop(host);
        sessions.use_program(&session, "/another".into()).unwrap();
        assert_ne!(fs::read(&file).unwrap(), before);
    }

    #[test]
    fn rig_ses_003_another_folder_under_the_old_name_is_noticed() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let session = computer.make(&folder);
        // Kept, so that its number and time are not used again.
        fs::rename(&folder, computer.root.path().join("before")).unwrap();
        let folder = computer.folder("app");
        assert_eq!(computer.found(&folder), Found::Replaced(session.clone()));
        let kept = computer.sessions.move_to(&session, &folder).unwrap();
        assert_eq!(computer.found(&folder), Found::Session(kept));
    }

    /// Two folders can have the same time, so it doesn't count alone.
    #[test]
    fn rig_ses_003_a_folder_of_the_same_time_is_not_taken_for_the_old_one() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let mut session = computer.make(&folder);
        fs::rename(&folder, computer.root.path().join("before")).unwrap();
        let folder = computer.folder("app");
        session.about.identity.created = Identity::of(&folder).unwrap().created;
        write(&session).unwrap();
        assert_eq!(computer.found(&folder), Found::Replaced(session));
    }

    /// Nobody has been asked about the folder that has the path now.
    #[test]
    fn no_session_is_made_for_a_folder_that_has_come_since() {
        let computer = Computer::new();
        let folder = computer.folder("a");
        let about = About::new(&folder, "one", None, Mode::Edits).unwrap();
        fs::rename(&folder, computer.folder("b").join("old")).unwrap();
        computer.folder("a");
        let why = computer.sessions.make(&about).unwrap_err().to_string();
        assert!(why.contains("has changed since"), "{why}");
        assert_eq!(computer.sessions.all().unwrap().0, []);
    }

    /// RIG-AUTH-003: the host compares, so nothing can come in between.
    #[test]
    fn a_host_serves_only_what_somebody_has_agreed_to() {
        let computer = Computer::new();
        let [folder, second] = ["a", "b"].map(|name| computer.folder(name));
        let session = computer.make(&folder);
        let serve = |agreed: &About| Sessions::to_serve(&session.directory, &agreed.digest());
        assert_eq!(serve(&session.about).unwrap(), session);
        let other = |change: &dyn Fn(&mut About)| {
            let mut about = session.about.clone();
            change(&mut about);
            about
        };
        for agreed in [
            other(&|about| about.program = Some("/another".into())),
            other(&|about| about.provider = "another".into()),
            session.about.moved_to(&second).unwrap(),
        ] {
            let why = serve(&agreed).unwrap_err().to_string();
            assert!(why.contains("has changed since"), "{why}");
        }
        // The file is the same, but another folder has the path now.
        fs::rename(&folder, computer.folder("c").join("old")).unwrap();
        computer.folder("a");
        let why = serve(&session.about).unwrap_err().to_string();
        assert!(why.contains("has changed since"), "{why}");
    }

    /// Nobody writes back what another window has changed since.
    #[test]
    fn rig_ses_003_a_change_is_not_undone_by_one_who_has_not_seen_it() {
        let computer = Computer::new();
        let [folder, second, third] = ["a", "b", "c"].map(|name| computer.folder(name));
        let old = computer.make(&folder);
        let sessions = &computer.sessions;
        let moved = sessions.move_to(&old, &second).unwrap();
        for undone in [
            sessions.use_program(&old, "/another".into()),
            sessions.move_to(&old, &third),
        ] {
            let why = undone.unwrap_err().to_string();
            assert!(why.contains("has changed since"), "{why}");
        }
        assert_eq!(Sessions::at(&old.directory).unwrap(), moved);
        sessions.use_program(&moved, "/another".into()).unwrap();
    }

    /// A link at the old path of a session leads to a folder that has nothing to do with it.
    #[cfg(unix)]
    #[test]
    fn rig_ses_003_a_link_gives_a_folder_no_session_and_takes_none() {
        use std::os::unix::fs::symlink;
        let computer = Computer::new();
        // Its session comes first in the list.
        let first = computer.folder("a");
        let gone = computer.make(&first);
        let other = computer.folder("b");
        let moved = computer.root.path().join("c");
        fs::rename(&first, &moved).unwrap();
        symlink(&other, &first).unwrap();
        let found = computer.found(&other);
        assert!(
            matches!(&found, Found::Nothing { gone: it, .. } if *it == [gone.clone()]),
            "{found:?}"
        );
        let its = computer.make(&other);
        assert_ne!(its, gone);
        assert_eq!(computer.found(&other), Found::Session(its));

        // Now to its own folder, which first goes on with it and then has another one.
        fs::remove_file(&first).unwrap();
        let new = computer.make(&moved);
        assert_ne!(new, gone);
        symlink(&moved, &first).unwrap();
        assert_eq!(computer.found(&moved), Found::Session(new));
    }

    #[test]
    fn rig_cfg_002_an_unknown_version_is_refused_and_left_alone() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let file = computer.make(&folder).directory.join(ABOUT);
        let whole = fs::read_to_string(&file).unwrap();
        assert!(whole.contains("\"mode\":\"edits\""), "{whole}");
        for (content, word) in [
            (r#"{"format":2,"place":"elsewhere"}"#, "format 2"),
            (r#"{"format":1}"#, "missing"),
            ("", "cannot use it"),
            (&whole.replace("\"edits\"", "\"all\""), "`all`"),
            (&whole.replace("\"mode\"", "\"modes\""), "`modes`"),
        ] {
            fs::write(&file, content).unwrap();
            let Found::Nothing { unreadable, .. } = computer.found(&folder) else {
                panic!("it cannot be read");
            };
            assert_eq!(unreadable.len(), 1);
            assert!(unreadable[0].contains(word), "{unreadable:?}");
            assert!(unreadable[0].contains(file.to_str().unwrap()));
            assert_eq!(fs::read_to_string(&file).unwrap(), content);
            let (sessions, unreadable) = computer.sessions.all().unwrap();
            assert_eq!((sessions.len(), unreadable.len()), (0, 1));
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
