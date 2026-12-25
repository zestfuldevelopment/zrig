//! Which folder has which session. Each session belongs to one folder and one provider.
//! A folder can have several, and the one that was chosen last is current. Only that
//! one can have a host, so two providers never work in one folder through zrig.
//!
//! Every session has a directory with a short random name. In it, next to the log, is
//! `session.json`, which says what the session is for. Nothing is kept in the project.

use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    /// Its own for good among the sessions of the folder, which are numbered from 1.
    #[serde(default = "first")]
    pub number: u64,
    /// The current session of a folder is the one with the highest. Making one chooses it.
    /// Without it, the number counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chosen: Option<u64>,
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

    /// Whether `folder` is known to be another one, although it can have the same path. If
    /// it is no folder at all, the one that was meant is gone.
    fn is_not_of(&self, folder: &Path) -> bool {
        folder.is_dir() && Self::of(folder).is_ok_and(|now| !self.may_be(&now))
    }

    /// Whether both are known to be one folder, under whatever names. Without the time,
    /// another folder could have got the number.
    fn is_surely(&self, other: &Self) -> bool {
        self.created.is_some() && self == other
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
            number: first(),
            chosen: None,
            made: None,
            provider: provider.to_owned(),
            mode,
            program,
        })
    }

    fn chosen(&self) -> u64 {
        self.chosen.unwrap_or(self.number)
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
        // Nobody has to agree to these two.
        let (chosen, made) = (None, None);
        let all = serde_json::to_vec(&Self {
            chosen,
            made,
            ..self.clone()
        })
        .expect("it has only plain values");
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

    /// Whether `folder` is known to be another one, although it can have the same path.
    pub fn is_not_of(&self, folder: &Path) -> bool {
        self.about.identity.is_not_of(folder)
    }

    /// Whether it is the current one of its folder, if `all` has every session there.
    pub fn is_current_of(&self, all: &[Session]) -> bool {
        let its = all.iter().filter(|it| it.about.folder == self.about.folder);
        its.max_by_key(|it| it.about.chosen())
            .is_some_and(|it| it.directory == self.directory)
    }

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

/// A session that cannot be read.
#[derive(Debug, PartialEq, Eq)]
pub struct Unreadable {
    /// Its file, and what is wrong.
    pub why: String,
    /// A host can run in it all the same.
    pub directory: PathBuf,
    /// Which folder it is for, if the file says at least that.
    folder: Option<PathBuf>,
    identity: Option<Identity>,
}

impl Unreadable {
    pub fn is_not_of(&self, folder: &Path) -> bool {
        self.identity.is_some_and(|its| its.is_not_of(folder))
    }
}

/// Every session of one folder, whichever of them is the current one, and also those of
/// another folder that had its path.
pub struct OfFolder {
    pub sessions: Vec<Session>,
    pub unreadable: Vec<Unreadable>,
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
    pub fn session(&self) -> &Session {
        let (Self::Its(session) | Self::Another(session)) = self;
        session
    }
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
        /// Of each folder that is not at its path any more, also if another one is, the
        /// current session. If one of them seems to be this folder under its old name, it
        /// comes first.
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

    /// Every session, by folder and number, and what is wrong with those that cannot be
    /// read.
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
                    Err(why) => {
                        let (folder, identity) = folder_in(&content).unzip();
                        unreadable.push(Unreadable {
                            why: format!("{}: {why}", file.display()),
                            directory,
                            folder,
                            identity: identity.flatten(),
                        });
                    }
                },
                // Not a session, or one that was not finished.
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) => {}
                Err(error) => unreadable.push(Unreadable {
                    why: format!("{}: {error}", file.display()),
                    directory,
                    folder: None,
                    identity: None,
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

    /// The same without the older ones. All that have noted one path are of one folder.
    fn current(&self) -> io::Result<(Vec<Session>, Vec<Unreadable>)> {
        let (sessions, unreadable) = self.all()?;
        let current = sessions.iter().filter(|it| it.is_current_of(&sessions));
        Ok((current.cloned().collect(), unreadable))
    }

    /// Fails if its folder has a newer one, or one that cannot be read and may be newer.
    /// Asked under the lock.
    fn is_current(&self, session: &Session) -> io::Result<()> {
        let (current, unreadable) = self.current()?;
        let folder = &session.about.folder;
        if let Some(one) = unreadable
            .iter()
            .find(|it| it.folder.as_ref() == Some(folder))
        {
            return Err(io::Error::other(one.why.clone()));
        }
        if current.iter().any(|it| it.directory == session.directory) {
            return Ok(());
        }
        let words = "this folder has a newer session by now. `zrig` opens it";
        Err(io::Error::other(words))
    }

    /// What there is for `folder`, which has to exist.
    pub fn find(&self, folder: &Path) -> io::Result<Found> {
        let folder = real(folder)?;
        let now = Identity::of(&folder)?;
        let (sessions, unreadable) = self.current()?;
        let its = |it: &&Unreadable| it.folder.as_ref().is_some_and(|it| is_same(it, &folder));
        if let Some(one) = unreadable.iter().find(its) {
            return Ok(Found::Unreadable(one.why.clone()));
        }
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
        let here = exactly.or_else(|| sessions.iter().find(at_its_path));
        // It can also name this folder by what it was called before.
        if !here.is_some_and(|it| it.about.identity.may_be(&now))
            && let Some(one) = unreadable
                .iter()
                .find(|it| it.identity.is_some_and(|its| its.is_surely(&now)))
        {
            return Ok(Found::Unreadable(one.why.clone()));
        }
        if let Some(session) = here {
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
    /// Fails if another folder has the path now than the one in `about`.
    pub fn make(&self, about: &About) -> io::Result<Session> {
        let _alone = self.lock()?;
        match self.find(&about.folder)? {
            Found::Nothing { .. } => {}
            Found::Session(session) | Found::Replaced(session) => return Ok(session),
            Found::Unreadable(why) => return Err(io::Error::other(why)),
        }
        // Above one, the number also passes one that cannot be read.
        let chosen = (about.number > 1).then_some(about.number);
        self.write_new(&About {
            chosen,
            ..about.clone()
        })
    }

    /// What [`Self::make`] is to write, for somebody to say yes to.
    pub fn first(&self, folder: &Path, provider: &str, mode: Mode) -> io::Result<About> {
        let about = About::new(folder, provider, None, mode)?;
        let number = self.free_number(0, &about.identity)?;
        Ok(About { number, ..about })
    }

    /// For another session in `folder`, with a number that none has had. `before` is the
    /// current one, and its folder had the same path.
    pub fn next(
        &self,
        before: &Session,
        folder: &Path,
        provider: &str,
        mode: Mode,
    ) -> io::Result<About> {
        let about = About::new(folder, provider, None, mode)?;
        let number = self.free_number(self.highest(before, |it| it.number)?, &about.identity)?;
        Ok(About { number, ..about })
    }

    /// A number above `highest` for a session of the folder of `identity`. One that cannot
    /// be read may be of this folder, with any number that has been given out, and none of
    /// those is higher than there are sessions.
    fn free_number(&self, highest: u64, identity: &Identity) -> io::Result<u64> {
        let (all, unreadable) = self.all()?;
        let may_be_its = |it: &Unreadable| {
            it.folder.is_none() || it.identity.is_some_and(|its| its.is_surely(identity))
        };
        if !unreadable.iter().any(may_be_its) {
            return Ok(highest + 1);
        }
        Ok(highest.max((all.len() + unreadable.len()) as u64) + 1)
    }

    /// Of all sessions in the folder of `one`.
    fn highest(&self, one: &Session, of: impl Fn(&About) -> u64) -> io::Result<u64> {
        let (all, _) = self.all()?;
        let its = all.iter().map(|it| &it.about);
        let its = its.filter(|it| it.folder == one.about.folder);
        Ok(its.map(of).max().unwrap_or_default())
    }

    /// Makes the session after `before`, which is then the current one. Nothing is written
    /// to the older one, unless the folder has another name by now. Fails if that has
    /// changed, is not current any more or has a host, or if somebody has stopped it since
    /// `since` was counted.
    pub fn make_another(&self, about: &About, before: &Session, since: u64) -> io::Result<Session> {
        // A host reads its session under the same lock, so none can start meanwhile.
        let _alone = self.lock()?;
        Self::unchanged(before)?;
        self.is_current(before)?;
        nothing_runs(before)?;
        if background::stops(&before.directory)? != since {
            return Err(io::Error::other(background::STOPPED_SINCE));
        }
        if self.highest(before, |it| it.number)? >= about.number {
            return Err(has_changed(&about.folder));
        }
        // Not below the number, which also passes one that cannot be read.
        let chosen = self.highest(before, About::chosen)? + 1;
        let chosen = Some(chosen.max(about.number));
        self.note_the_name(before, about)?;
        self.write_new(&About {
            chosen,
            ..about.clone()
        })
    }

    /// If the folder of `before` is the one of `about` under another name, its sessions are
    /// noted under that one. Otherwise, if it got the old name back, the older ones would
    /// be its own again and the newer one would not. The caller has the lock.
    fn note_the_name(&self, before: &Session, about: &About) -> io::Result<()> {
        let old = &before.about;
        if old.folder == about.folder || !old.identity.may_be(&about.identity) {
            return Ok(());
        }
        let (mut its, _) = self.all()?;
        its.retain(|it| it.about.folder == old.folder);
        // The current one first, as in a move: if this is cut off, no older one is current
        // under the new name.
        its.sort_by_key(|it| std::cmp::Reverse(it.about.chosen()));
        for mut it in its {
            nothing_runs(&it)?;
            it.about.folder.clone_from(&about.folder);
            write(&it)?;
        }
        Ok(())
    }

    /// The caller has the lock. If this is cut off, there is no session.
    fn write_new(&self, about: &About) -> io::Result<Session> {
        if about.place() != Place::Same {
            return Err(has_changed(&about.folder));
        }
        let made = SystemTime::now().duration_since(UNIX_EPOCH).ok();
        let about = About {
            made: made.map(|it| it.as_secs()),
            ..about.clone()
        };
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
        if folder.is_dir()
            && let Found::Unreadable(why) = self.find(folder)?
        {
            return Err(io::Error::other(why));
        }
        self.named_if_readable(folder)
    }

    /// The sessions that cannot be read and do not say which folder they are for.
    pub fn of_no_known_folder(&self) -> io::Result<Vec<Unreadable>> {
        let (_, mut unreadable) = self.all()?;
        unreadable.retain(|it| it.folder.is_none());
        Ok(unreadable)
    }

    /// Whether `path` is where the files of a session are kept, or a place for them.
    pub fn keeps(&self, path: &Path) -> bool {
        path.parent()
            .is_some_and(|parent| is_same(parent, &self.root))
    }

    /// Looks for `folder` itself too: a renamed one is still the same. Fails for nothing that
    /// cannot be read.
    pub fn of_folder(&self, folder: &Path) -> io::Result<OfFolder> {
        let whole = std::path::absolute(folder)?;
        // Without the time, another folder could have got the number.
        let now = Identity::of(folder).ok();
        let now = now.filter(|now| now.created.is_some());
        let is_its = |noted: &Path, identity: Option<Identity>| {
            *noted == whole || is_same(noted, &whole) || (now.is_some() && identity == now)
        };
        let (mut sessions, mut unreadable) = self.all()?;
        sessions.retain(|it| is_its(&it.about.folder, Some(it.about.identity)));
        unreadable
            .retain(|it| (it.folder.as_ref()).is_some_and(|noted| is_its(noted, it.identity)));
        Ok(OfFolder {
            sessions,
            unreadable,
        })
    }

    /// The same as [`Self::named`], but one that cannot be read is passed over.
    pub fn named_if_readable(&self, folder: &Path) -> io::Result<Option<Named>> {
        let mut meant = Vec::new();
        if folder.is_dir() {
            let found = self.find(folder)?;
            let has_its_own = matches!(found, Found::Session(_));
            match found {
                Found::Session(session) => meant.push(Named::Its(session)),
                Found::Replaced(session) => meant.push(Named::Another(session)),
                Found::Nothing { .. } | Found::Unreadable(_) => {}
            }
            let now = Identity::of(folder)?;
            // Without the time, another folder could have got the number. One that has made
            // a session under its new name means that one.
            if !has_its_own && now.created.is_some() {
                let (sessions, _) = self.current()?;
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
        let (sessions, _) = self.current()?;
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
        let sessions = Self::new(root.to_owned());
        let _alone = sessions.lock()?;
        let session = Self::at(directory)?;
        if session.about.digest() != agreed || session.place() != Place::Same {
            return Err(has_changed(&session.about.folder));
        }
        sessions.is_current(&session)?;
        Ok(session)
    }

    /// Fails if a host has just been started, because it has another program.
    pub fn use_program(&self, session: &Session, program: PathBuf) -> io::Result<Session> {
        let _alone = self.lock()?;
        Self::unchanged(session)?;
        self.is_current(session)?;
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
        self.is_current(session)?;
        nothing_runs(session)?;
        let mut session = session.clone();
        session.about.mode = mode;
        write(&session)?;
        Ok(session)
    }

    /// Notes that `folder` is where this session and the older ones of its folder belong
    /// from now on. Fails with `ResourceBusy` if a host runs, because it works in the old
    /// one. If this is cut off, it can be done again: the current one comes first, so it is
    /// current in the new folder too.
    pub fn move_to(&self, session: &Session, folder: &Path) -> io::Result<Session> {
        let _alone = self.lock()?;
        Self::unchanged(session)?;
        self.is_current(session)?;
        nothing_runs(session)?;
        if let Found::Unreadable(why) = self.find(folder)? {
            return Err(io::Error::other(why));
        }
        let (all, _) = self.all()?;
        let (mut its, others): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|it| it.about.folder == session.about.folder);
        its.sort_by_key(|it| std::cmp::Reverse(it.about.chosen()));
        // If a move was cut off, the ones there have other numbers and were chosen later.
        let mut there = others.iter().filter(|it| is_same(&it.about.folder, folder));
        if there.any(|there| {
            its.iter().any(|it| {
                it.about.number == there.about.number || it.about.chosen() > there.about.chosen()
            })
        }) {
            let words = format!("{} has a session of its own", folder.display());
            return Err(io::Error::new(io::ErrorKind::AlreadyExists, words));
        }
        let mut now = session.clone();
        for mut one in its {
            one.about = one.about.moved_to(folder)?;
            write(&one)?;
            if one.directory == session.directory {
                now = one;
            }
        }
        Ok(now)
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

/// The folder, if a file that cannot be used says at least that, and what tells it from
/// another one, if that can be read too.
fn folder_in(content: &[u8]) -> Option<(PathBuf, Option<Identity>)> {
    let about: serde_json::Value = serde_json::from_slice(content).ok()?;
    let folder = about.get("folder")?.as_str()?.into();
    let identity = about.get("identity").cloned();
    let identity = identity.and_then(|it| serde_json::from_value(it).ok());
    Some((folder, identity))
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
        fn another(&self, folder: &Path, before: &Session) -> io::Result<Session> {
            let about = self
                .sessions
                .next(before, folder, "two", Mode::Edits)
                .unwrap();
            self.sessions.make_another(&about, before, 0)
        }
    }

    fn serve(session: &Session) -> io::Result<Session> {
        Sessions::to_serve(&session.directory, &session.about.digest())
    }

    /// RIG-SES-001.
    #[test]
    fn another_session_is_current_and_the_older_one_stays_as_it_is() {
        let computer = Computer::new();
        let (folder, other) = (computer.folder("app"), computer.folder("other"));
        let (one, elsewhere) = (computer.make(&folder), computer.make(&other));
        let file = one.directory.join(ABOUT);
        let before = fs::read(&file).unwrap();
        let two = computer.another(&folder, &one).unwrap();
        let three = computer.another(&folder, &two).unwrap();
        let numbers = [&one, &two, &three].map(|it| it.about.number);
        assert_eq!(numbers, [1, 2, 3]);
        assert_eq!(computer.found(&folder), Found::Session(three.clone()));
        assert_eq!(computer.make(&folder), three);
        assert_eq!(computer.found(&other), Found::Session(elsewhere));
        let named = computer.sessions.named(&folder).unwrap();
        assert_eq!(named, Some(Named::Its(three.clone())));

        // Whoever still has an older one before them neither starts nor changes it.
        let sessions = &computer.sessions;
        for old in [&one, &two] {
            for refused in [
                serve(old),
                sessions.use_program(old, "/another".into()),
                sessions.move_to(old, &computer.folder("third")),
                computer.another(&folder, old),
            ] {
                let why = refused.unwrap_err().to_string();
                assert!(why.contains("newer session"), "{why}");
            }
        }
        assert_eq!(serve(&three).unwrap(), three);
        assert_eq!(fs::read(&file).unwrap(), before);

        // One that cannot be read may still be the current one.
        let newest = three.directory.join(ABOUT);
        let newer = fs::read_to_string(&newest).unwrap();
        fs::write(&newest, newer.replace("\"format\":1", "\"format\":2")).unwrap();
        for refused in [serve(&two), computer.another(&folder, &two)] {
            let why = refused.unwrap_err().to_string();
            assert!(why.contains("format 2"), "{why}");
        }
        let why = sessions.named(&folder).unwrap_err().to_string();
        assert!(why.contains("format 2"), "{why}");
    }

    /// RIG-SES-001: nor after a stop that whoever starts over has not seen.
    #[test]
    fn nobody_starts_over_beside_a_host() {
        let _alone = crate::hold::tests::alone();
        let computer = Computer::new();
        let folder = computer.folder("app");
        let one = computer.make(&folder);
        let host = crate::hold::tests::take(&one.directory).unwrap();
        let why = computer.another(&folder, &one).unwrap_err().to_string();
        assert!(why.contains("zrig stop"), "{why}");
        assert!(crate::hold::stop(&one.directory).unwrap().is_some());
        drop(host);
        let why = computer.another(&folder, &one).unwrap_err().to_string();
        assert!(why.contains("has stopped this session"), "{why}");
        assert_eq!(computer.found(&folder), Found::Session(one.clone()));
        let about = computer
            .sessions
            .next(&one, &folder, "two", Mode::Edits)
            .unwrap();
        computer.sessions.make_another(&about, &one, 1).unwrap();
    }

    #[test]
    fn a_session_from_before_there_were_numbers_is_the_first() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let one = computer.make(&folder);
        let file = one.directory.join(ABOUT);
        let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        for word in ["number", "made"] {
            assert!(old.as_object_mut().unwrap().remove(word).is_some());
        }
        let old = old.to_string();
        fs::write(&file, &old).unwrap();
        let Found::Session(now) = computer.found(&folder) else {
            panic!("it is there");
        };
        // Whoever has agreed to it has agreed to the same.
        assert_eq!(now.about.digest(), one.about.digest());
        assert_eq!(now.age(), None);
        let two = computer.another(&folder, &now).unwrap();
        assert_eq!(two.about.number, 2);
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
    }

    /// RIG-SES-001: the number stays what people call it. What was chosen last is current.
    #[test]
    fn the_session_that_was_chosen_last_is_current() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let one = computer.make(&folder);
        let two = computer.another(&folder, &one).unwrap();
        assert_eq!((one.about.chosen, two.about.chosen), (None, Some(2)));
        let late = computer
            .sessions
            .next(&two, &folder, "two", Mode::Edits)
            .unwrap();
        // As if somebody had gone back to the first one.
        let mut back = one.clone();
        back.about.chosen = Some(3);
        write(&back).unwrap();
        assert_eq!(back.about.digest(), one.about.digest());
        assert_eq!(computer.found(&folder), Found::Session(back.clone()));
        assert_eq!(serve(&back).unwrap(), back);
        assert!(serve(&two).is_err());
        let (all, _) = computer.sessions.all().unwrap();
        let current = [&all[0], &all[1]].map(|it| it.is_current_of(&all));
        assert_eq!(current, [true, false]);

        // The next one has a number that nobody has had.
        let three = computer.another(&folder, &back).unwrap();
        assert_eq!((three.about.number, three.about.chosen), (3, Some(4)));
        assert_eq!(computer.found(&folder), Found::Session(three.clone()));
        let taken = computer.sessions.make_another(&late, &three, 0);
        let why = taken.unwrap_err().to_string();
        assert!(why.contains("has changed since"), "{why}");
    }

    /// RIG-SES-003: also if the first one is current and so was moved first.
    #[test]
    fn a_move_that_was_cut_off_goes_on_and_mixes_no_folders() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let mut one = computer.make(&folder);
        let two = computer.another(&folder, &one).unwrap();
        one.about.chosen = Some(3);
        write(&one).unwrap();
        let new = computer.root.path().join("new");
        fs::rename(&folder, &new).unwrap();
        // The second one cannot be written.
        let in_the_way = two.directory.join("session.new");
        fs::create_dir(&in_the_way).unwrap();
        computer.sessions.move_to(&one, &new).unwrap_err();
        fs::remove_dir(&in_the_way).unwrap();
        let Found::Session(moved) = computer.found(&new) else {
            panic!("it is there");
        };
        assert_eq!(moved.directory, one.directory);

        let other = computer.folder("other");
        let its = computer.make(&other);
        let mixed = computer.sessions.move_to(&two, &other).unwrap_err();
        assert_eq!(mixed.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(computer.found(&other), Found::Session(its));
        let rest = computer.sessions.move_to(&two, &new).unwrap();
        assert_eq!(rest.directory, two.directory);
        assert_eq!(rest.about.folder, moved.about.folder);
        assert_eq!(computer.found(&new), Found::Session(moved));
    }

    /// RIG-SES-001: one that cannot be read may have any number that has been given out.
    #[test]
    fn a_new_session_has_a_number_that_no_unreadable_one_has() {
        let computer = Computer::new();
        let (folder, other) = (computer.folder("app"), computer.folder("other"));
        let one = computer.make(&folder);
        let two = computer.another(&folder, &one).unwrap();
        let file = two.directory.join(ABOUT);
        let content = fs::read(&file).unwrap();
        fs::write(&file, "").unwrap();
        let three = computer.another(&folder, &one).unwrap();
        assert_eq!((three.about.number, three.about.chosen), (3, Some(3)));
        // Also the first session of a folder, which may have had the unreadable one.
        let its = computer.sessions.first(&other, "one", Mode::Edits).unwrap();
        assert_eq!(its.number, 4);
        let its = computer.sessions.make(&its).unwrap();
        assert_eq!((its.about.number, its.about.chosen), (4, Some(4)));
        fs::write(&file, content).unwrap();
        assert_eq!(computer.found(&folder), Found::Session(three));
    }

    /// RIG-SES-001: if noting a new name is cut off, no older session is current under it.
    #[test]
    fn a_new_name_that_is_noted_halfway_makes_no_older_session_current() {
        for current_fails in [true, false] {
            let computer = Computer::new();
            let folder = computer.folder("app");
            let one = computer.make(&folder);
            let two = computer.another(&folder, &one).unwrap();
            let moved = computer.root.path().join("moved");
            fs::rename(&folder, &moved).unwrap();
            let fails = if current_fails { &two } else { &one };
            fs::create_dir(fails.directory.join("session.new")).unwrap();
            let about = computer.sessions.next(&two, &moved, "one", Mode::Edits);
            let about = about.unwrap();
            computer.sessions.make_another(&about, &two, 0).unwrap_err();
            let found = computer.found(&moved);
            let is = |it: &Found, of: &Session| matches!(it, Found::Session(it) if it.directory == of.directory);
            assert!(!is(&found, &one), "{found:?}");
            assert_eq!(is(&found, &two), !current_fails, "{found:?}");
        }
    }

    #[test]
    fn of_many_that_start_over_at_once_only_one_does() {
        let computer = Computer::new();
        let folder = computer.folder("app");
        let one = computer.make(&folder);
        let made: Vec<_> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| computer.another(&folder, &one)))
                .collect();
            all.into_iter().map(|one| one.join().unwrap()).collect()
        });
        let refused = made.iter().filter_map(|it| it.as_ref().err());
        let refused: Vec<_> = refused.map(io::Error::to_string).collect();
        assert_eq!(refused.len(), 7);
        assert!(refused.iter().all(|it| it.contains("newer session")));
        assert_eq!(computer.sessions.all().unwrap().0.len(), 2);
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
        let two = computer.another(&folder, &one).unwrap();
        assert_eq!(two.about.number, 2);
    }

    #[test]
    fn all_sessions_of_a_renamed_folder_go_with_it() {
        let computer = Computer::new();
        let (old, new) = (computer.folder("old"), computer.root.path().join("new"));
        let one = computer.make(&old);
        let two = computer.another(&old, &one).unwrap();
        let three = computer.another(&old, &two).unwrap();
        fs::rename(&old, &new).unwrap();
        let Found::Nothing { gone, .. } = computer.found(&new) else {
            panic!("nobody has said that it is the same");
        };
        assert_eq!(gone, std::slice::from_ref(&three), "one for each folder");

        // It is cut off, because the oldest one cannot be written. The current one is there.
        let in_the_way = one.directory.join("session.new");
        fs::create_dir(&in_the_way).unwrap();
        computer.sessions.move_to(&three, &new).unwrap_err();
        let Found::Session(first) = computer.found(&new) else {
            panic!("it is there");
        };
        assert_eq!(first.directory, three.directory);
        // The rest follows when somebody does it again.
        fs::remove_dir(&in_the_way).unwrap();
        let moved = computer.sessions.move_to(&one, &new).unwrap();
        assert_eq!(moved.directory, one.directory);
        assert_eq!(computer.found(&new), Found::Session(first.clone()));
        let (sessions, _) = computer.sessions.all().unwrap();
        let its = |it: &Session| (it.about.folder.clone(), it.about.number);
        let folder = real(&new).unwrap();
        let expected = [1, 2, 3].map(|number| (folder.clone(), number));
        assert_eq!(sessions.iter().map(its).collect::<Vec<_>>(), expected);

        // A folder with sessions of its own keeps those.
        let taken = computer.folder("taken");
        let its = computer.make(&taken);
        let refused = computer.sessions.move_to(&first, &taken).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(computer.found(&taken), Found::Session(its));

        // At once, too.
        let last = computer.root.path().join("last");
        fs::rename(&new, &last).unwrap();
        computer.sessions.move_to(&first, &last).unwrap();
        let (sessions, _) = computer.sessions.all().unwrap();
        let there = sessions
            .iter()
            .filter(|it| it.about.folder == real(&last).unwrap());
        assert_eq!(there.count(), 3);
    }

    #[test]
    fn an_age_is_told_in_words() {
        let computer = Computer::new();
        let mut session = computer.make(&computer.folder("app"));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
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
