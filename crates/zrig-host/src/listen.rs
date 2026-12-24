//! Local endpoints and the authentication of whoever connects to them.
//!
//! There is deliberately no way to listen on any address but 127.0.0.1.

use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;
use zrig_client::auth::{
    Bytes32, Endpoint, FromClient, FromHost, HostAuth, Key, Refusal, shown_name,
};
use zrig_client::frame::{Decoder, MAX_TO_HOST, MAX_UNAUTHENTICATED, encode};
use zrig_proto::SessionId;

/// How long a peer may take to authenticate.
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(5);

/// The device ID of a client on this machine that runs as the same user.
pub const LOCAL_DEVICE: &str = "local";

pub(crate) const ENDPOINT_FILE: &str = "endpoint.json";

pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// How a peer has to prove who it is.
#[derive(Debug, Clone)]
enum Trust {
    /// The operating system reported that the peer runs as the same user.
    #[cfg(unix)]
    SameUser,
    /// The peer must hold a device key.
    Key(Endpoint),
}

/// A connection that has not proved anything yet.
pub struct Pending {
    stream: Box<dyn Stream>,
    trust: Trust,
    /// Where a client on this computer has to show that it can write.
    shown: Option<Shown>,
}

/// A private folder of the host, in which whoever connects makes a file (RIG-AUTH-003).
///
/// A command that a provider runs in its sandbox has the same user as the person, and can
/// read every file. What the sandbox takes away is writing outside the project.
#[derive(Clone, Debug)]
struct Shown {
    folder: Arc<Path>,
    at: Endpoint,
}

impl Shown {
    fn new(directory: &Path, at: Endpoint) -> io::Result<Self> {
        let folder = shown_folder(directory)?;
        // What clients of a killed host have left there. Whoever has the session
        // directory's lock has this folder too.
        match std::fs::remove_dir_all(&folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let shown = Self {
            folder: folder.into(),
            at,
        };
        shown.make()?;
        Ok(shown)
    }

    fn make(&self) -> io::Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            let mut folder = std::fs::DirBuilder::new();
            folder.mode(0o700).create(&self.folder)
        }
        #[cfg(not(unix))]
        std::fs::create_dir(&self.folder)
    }

    /// Whether the client has made the file with this name. The name counts once.
    fn has(&self, nonce: &Bytes32) -> bool {
        let file = self.folder.join(shown_name(nonce, &self.at));
        let made = file.symlink_metadata().is_ok_and(|file| file.is_file());
        std::fs::remove_file(file).is_ok() && made
    }
}

/// Where a client of the host in `directory` shows that it can write. This must not be in
/// the project, because the provider's commands can write there.
///
/// On Linux it is in the user's runtime folder. A sandbox that by mistake lets commands
/// write beside the session's files still keeps them out of there.
fn shown_folder(directory: &Path) -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(runtime) = runtime_folder() {
        let directory = directory.canonicalize()?;
        // The same for every host of the session, so that the next one can clean up.
        let name = shown_name(
            &Bytes32([0; 32]),
            &Endpoint::Pipe(format!("{}", directory.display())),
        );
        return Ok(runtime.join(format!("zrig-{}", &name[..32])));
    }
    Ok(directory.join("shown"))
}

/// Whether whoever can write in `project` can also write in `folder`, or nobody can tell.
pub fn is_inside(folder: &Path, project: &Path) -> bool {
    #[cfg(unix)]
    let id = |path: &Path| {
        use std::os::unix::fs::MetadataExt;
        path.metadata().map(|it| (it.dev(), it.ino()))
    };
    // A real path has the names as they are on the disk.
    #[cfg(not(unix))]
    let id = |path: &Path| path.canonicalize();
    // It may be missing for a while, and is made again where it was.
    let there = folder.ancestors().find_map(|it| it.canonicalize().ok());
    let (Some(folder), Ok(project)) = (there, id(project)) else {
        return true;
    };
    folder
        .ancestors()
        .any(|around| id(around).is_ok_and(|around| around == project))
}

/// The user's own, if there is one. Not in a folder for temporary files, where a sandbox
/// usually lets commands write.
#[cfg(target_os = "linux")]
pub(crate) fn runtime_folder() -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let folder = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    let is = folder.symlink_metadata().ok()?;
    let is_private = is.is_dir() && is.mode() & 0o077 == 0;
    let is_ours = is.uid() == rustix::process::geteuid().as_raw();
    let is_temporary = [PathBuf::from("/tmp"), std::env::temp_dir()]
        .iter()
        .any(|temporary| temporary.exists() && is_inside(&folder, temporary));
    let is_usable = folder.is_absolute() && is_private && is_ours && !is_temporary;
    is_usable.then_some(folder)
}

/// A connection from a known device. Whether that device is still allowed in is
/// for the host to decide, and nothing has been sent to it that says so.
pub struct Authenticated {
    pub device_id: String,
    pub stream: Box<dyn Stream>,
    /// Holds any bytes that arrived behind the last frame.
    pub decoder: Decoder,
}

/// Random bytes from the operating system.
pub fn random() -> io::Result<Bytes32> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(Bytes32(bytes))
}

/// What clients find in the session directory. Dropping this removes it.
///
/// The next host puts files with the same names there. So drop this before the
/// lock on the directory is released, or it can remove the files of another host.
#[derive(Debug)]
pub struct Found {
    files: Vec<PathBuf>,
    shown: Arc<Path>,
}

impl Found {
    /// Where a client shows that it can write.
    pub(crate) fn shown(&self) -> Arc<Path> {
        self.shown.clone()
    }

    /// Describes the endpoint, in a file that only the owner can read. It is
    /// written before the endpoint is of any use, and a client that finds an old
    /// one fails to connect or to authenticate.
    fn describe(&mut self, directory: &Path, json: &serde_json::Value) -> io::Result<()> {
        let file = directory.join(ENDPOINT_FILE);
        self.files.push(file.clone());
        let mut json = json.clone();
        json["shown"] = self
            .shown
            .to_str()
            .ok_or(io::ErrorKind::InvalidFilename)?
            .into();
        std::fs::write(file, json.to_string())
    }
}

impl Drop for Found {
    fn drop(&mut self) {
        // Leftovers are harmless. The next host replaces them.
        for path in &self.files {
            let _ = std::fs::remove_file(path);
        }
        let _ = std::fs::remove_dir_all(&self.shown);
    }
}

/// The opt-in listener for the iPhone simulator, on a port chosen by the
/// operating system.
#[derive(Debug)]
pub struct Loopback(TcpListener);

impl Loopback {
    pub async fn bind() -> io::Result<Self> {
        TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.map(Self)
    }

    pub fn port(&self) -> io::Result<u16> {
        Ok(self.0.local_addr()?.port())
    }

    pub async fn accept(&self) -> io::Result<Pending> {
        let (stream, _) = self.0.accept().await?;
        stream.set_nodelay(true)?;
        let trust = Trust::Key(Endpoint::Loopback(self.port()?));
        Ok(Pending {
            stream: Box::new(stream),
            trust,
            shown: None,
        })
    }
}

#[cfg(unix)]
pub use unix::Local;

#[cfg(unix)]
mod unix {
    use super::{Endpoint, Found, Path, Pending, SessionId, Shown, Trust, io};
    use tokio::net::UnixListener;

    /// The endpoint for clients of the same user on this machine.
    #[derive(Debug)]
    pub struct Local {
        listener: UnixListener,
        shown: Shown,
    }

    impl Local {
        /// Listens in the session directory, which must be private and locked by
        /// this process. The lock is what makes removing an old socket safe.
        pub fn bind(directory: &Path, session: &SessionId) -> io::Result<(Self, Found)> {
            // Clients connect to the path without links, so that one must not be too long.
            let directory = &directory.canonicalize()?;
            let path = directory.join("sock");
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let shown = Shown::new(directory, Endpoint::Socket(directory.clone()))?;
            let mut found = Found {
                files: vec![path.clone()],
                shown: shown.folder.clone(),
            };
            let listener = UnixListener::bind(&path).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("cannot listen on {}: {error}", path.display()),
                )
            })?;
            found.describe(directory, &serde_json::json!({ "session": session }))?;
            Ok((Self { listener, shown }, found))
        }

        /// The next connection from the same user. Others are dropped.
        pub async fn accept(&mut self) -> io::Result<Pending> {
            loop {
                let (stream, _) = self.listener.accept().await?;
                let same = stream
                    .peer_cred()
                    .is_ok_and(|peer| peer.uid() == rustix::process::geteuid().as_raw());
                if same {
                    return Ok(Pending {
                        stream: Box::new(stream),
                        trust: Trust::SameUser,
                        shown: Some(self.shown.clone()),
                    });
                }
            }
        }
    }
}

#[cfg(windows)]
pub use windows::Local;

#[cfg(windows)]
mod windows {
    use super::{Endpoint, Found, Key, Path, Pending, SessionId, Shown, Trust, io, random};
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    /// The endpoint for clients of the same user on this machine.
    #[derive(Debug)]
    pub struct Local {
        /// Always one instance waiting, so that a client never finds none.
        next: NamedPipeServer,
        name: String,
        key: Key,
        shown: Shown,
    }

    impl Local {
        /// Listens on a new pipe and describes it in the session directory,
        /// which must be private and locked by this process.
        pub fn bind(directory: &Path, session: &SessionId) -> io::Result<(Self, Found)> {
            let id = String::from(random()?);
            let name = format!(r"\\.\pipe\zrig-{}", &id[..32]);
            Self::bind_to(name, directory, session)
        }

        fn bind_to(
            name: String,
            directory: &Path,
            session: &SessionId,
        ) -> io::Result<(Self, Found)> {
            let key = Key(random()?);
            // Fails if anyone else has already created this name.
            let next = ServerOptions::new()
                .first_pipe_instance(true)
                .reject_remote_clients(true)
                .create(&name)?;
            let json = serde_json::json!({ "session": session, "pipe": name, "key": key });
            let shown = Shown::new(directory, Endpoint::Pipe(name.clone()))?;
            let mut found = Found {
                files: Vec::new(),
                shown: shown.folder.clone(),
            };
            found.describe(directory, &json)?;
            let local = Self {
                next,
                name,
                key,
                shown,
            };
            Ok((local, found))
        }

        /// The key that the device `local` proves it holds.
        pub fn key(&self) -> Key {
            self.key
        }

        pub async fn accept(&mut self) -> io::Result<Pending> {
            self.next.connect().await?;
            let next = ServerOptions::new()
                .reject_remote_clients(true)
                .create(&self.name)?;
            let stream = std::mem::replace(&mut self.next, next);
            let trust = Trust::Key(Endpoint::Pipe(self.name.clone()));
            Ok(Pending {
                stream: Box::new(stream),
                trust,
                shown: Some(self.shown.clone()),
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// RIG-AUTH-004: the host does not share a pipe with whoever made it.
        #[tokio::test]
        async fn a_pipe_that_someone_else_made_is_refused() {
            let root = tempfile::tempdir().unwrap();
            let session = SessionId::new("s").unwrap();
            let name = format!(r"\\.\pipe\zrig-test-{}", std::process::id());
            let theirs = ServerOptions::new().create(&name).unwrap();
            let refused = Local::bind_to(name.clone(), root.path(), &session);
            assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            // No client is sent there either.
            assert!(!root.path().join("endpoint.json").exists());
            drop(theirs);
            Local::bind_to(name, root.path(), &session).unwrap();
        }
    }
}

impl Pending {
    /// Runs the exchange. `find` returns a device's key, also for a revoked
    /// device. A peer that fails is told why where the protocol allows it, and
    /// is disconnected.
    pub async fn authenticate(
        self,
        find: impl FnOnce(&str) -> Option<Key>,
    ) -> io::Result<Authenticated> {
        timeout(AUTH_TIMEOUT, self.exchange(find))
            .await
            .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
    }

    async fn exchange(
        mut self,
        find: impl FnOnce(&str) -> Option<Key>,
    ) -> io::Result<Authenticated> {
        let mut decoder = Decoder::new(MAX_UNAUTHENTICATED);
        let device_id = match self.trust {
            #[cfg(unix)]
            Trust::SameUser => Ok(LOCAL_DEVICE.to_owned()),
            Trust::Key(endpoint) => {
                let opening = receive(&mut self.stream, &mut decoder).await?;
                let random = [random()?, random()?];
                match HostAuth::challenge(&opening, endpoint, random, find) {
                    Ok((auth, challenge)) => {
                        send(&mut self.stream, &challenge).await?;
                        auth.verify(&receive(&mut self.stream, &mut decoder).await?)
                    }
                    Err(refusal) => Err(refusal),
                }
            }
        };
        let device_id = match (device_id, &self.shown) {
            (Ok(device_id), Some(shown)) => match receive(&mut self.stream, &mut decoder).await {
                Ok(FromClient::Ask {}) => {
                    // The system may have cleared the folder when the user logged out.
                    let _ = shown.make();
                    let nonce = random()?;
                    send(&mut self.stream, &FromHost::Show { nonce }).await?;
                    let answer = receive(&mut self.stream, &mut decoder).await;
                    let has_shown = shown.has(&nonce);
                    match answer? {
                        FromClient::Shown {} if has_shown => Ok(device_id),
                        FromClient::Shown {} => Err(Refusal::Unauthorized),
                        _ => Err(Refusal::ProtocolError),
                    }
                }
                // An earlier zrig says hello at once.
                Ok(_) => Err(Refusal::UnsupportedSchema),
                Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                    Err(Refusal::UnsupportedSchema)
                }
                Err(error) => return Err(error),
            },
            (outcome, _) => outcome,
        };
        let device_id = match device_id {
            Ok(device_id) => device_id,
            Err(refusal) => {
                let reason = refusal.as_str();
                let closed = FromHost::Closed {
                    reason: reason.into(),
                };
                send(&mut self.stream, &closed).await?;
                self.stream.shutdown().await?;
                return Err(io::Error::new(io::ErrorKind::PermissionDenied, reason));
            }
        };
        decoder.set_limit(MAX_TO_HOST);
        Ok(Authenticated {
            device_id,
            stream: self.stream,
            decoder,
        })
    }
}

/// Reads one frame. Anything malformed ends the connection without an answer,
/// because the peer may not be a zrig client at all.
async fn receive(stream: &mut Box<dyn Stream>, decoder: &mut Decoder) -> io::Result<FromClient> {
    let invalid = |error: String| io::Error::new(io::ErrorKind::InvalidData, error);
    let mut buffer = [0; 1024];
    loop {
        if let Some(frame) = decoder.next().map_err(|error| invalid(error.to_string()))? {
            return serde_json::from_slice(&frame).map_err(|error| invalid(error.to_string()));
        }
        match stream.read(&mut buffer).await? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            read => decoder.push(&buffer[..read]),
        }
    }
}

async fn send(stream: &mut Box<dyn Stream>, message: &FromHost) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    let frame = encode(&body, MAX_UNAUTHENTICATED).map_err(io::Error::other)?;
    stream.write_all(&frame).await?;
    stream.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RIG-AUTH-003: whatever a project is called, and whether or not the folder is there.
    #[test]
    fn a_folder_is_inside_a_project_under_every_name() {
        let root = tempfile::tempdir().unwrap();
        let [project, state] = ["project", "project/state"].map(|name| root.path().join(name));
        std::fs::create_dir_all(&state).unwrap();
        std::fs::create_dir(root.path().join("project2")).unwrap();
        let shown = state.join("shown");
        for there in [false, true] {
            if there {
                std::fs::create_dir(&shown).unwrap();
            }
            for around in [&project, &state, &project.join("state").join("..")] {
                assert!(is_inside(&shown, around), "{there} {}", around.display());
            }
            for beside in ["project2", "gone"] {
                let is = is_inside(&shown, &root.path().join(beside));
                assert_eq!(is, beside == "gone", "{there} {beside}");
            }
        }
        #[cfg(unix)]
        {
            let link = root.path().join("link");
            std::os::unix::fs::symlink(&project, &link).unwrap();
            assert!(is_inside(&shown, &link));
            assert!(is_inside(&link.join("state").join("shown"), &project));
        }
    }
}
