//! Local endpoints and the authentication of whoever connects to them.
//!
//! There is deliberately no way to listen on any address but 127.0.0.1.

use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;
use zrig_client::auth::{Bytes32, Endpoint, FromClient, FromHost, HostAuth, Key};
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
pub struct Found(Vec<PathBuf>);

impl Found {
    /// Describes the endpoint, in a file that only the owner can read. It is
    /// written before the endpoint is of any use, and a client that finds an old
    /// one fails to connect or to authenticate.
    fn describe(&mut self, directory: &Path, json: &serde_json::Value) -> io::Result<()> {
        let file = directory.join(ENDPOINT_FILE);
        self.0.push(file.clone());
        std::fs::write(file, json.to_string())
    }
}

impl Drop for Found {
    fn drop(&mut self) {
        // Leftovers are harmless. The next host replaces them.
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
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
        })
    }
}

#[cfg(unix)]
pub use unix::Local;

#[cfg(unix)]
mod unix {
    use super::{Found, Path, Pending, SessionId, Trust, io};
    use tokio::net::UnixListener;

    /// The endpoint for clients of the same user on this machine.
    #[derive(Debug)]
    pub struct Local {
        listener: UnixListener,
    }

    impl Local {
        /// Listens in the session directory, which must be private and locked by
        /// this process. The lock is what makes removing an old socket safe.
        pub fn bind(directory: &Path, session: &SessionId) -> io::Result<(Self, Found)> {
            let path = directory.join("sock");
            match std::fs::remove_file(&path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            let mut found = Found(vec![path.clone()]);
            let listener = UnixListener::bind(&path).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("cannot listen on {}: {error}", path.display()),
                )
            })?;
            found.describe(directory, &serde_json::json!({ "session": session }))?;
            Ok((Self { listener }, found))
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
    use super::{Endpoint, Found, Key, Path, Pending, SessionId, Trust, io, random};
    use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

    /// The endpoint for clients of the same user on this machine.
    #[derive(Debug)]
    pub struct Local {
        /// Always one instance waiting, so that a client never finds none.
        next: NamedPipeServer,
        name: String,
        key: Key,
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
            let mut found = Found(Vec::new());
            found.describe(directory, &json)?;
            Ok((Self { next, name, key }, found))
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
            Trust::SameUser => LOCAL_DEVICE.to_owned(),
            Trust::Key(endpoint) => {
                let opening = receive(&mut self.stream, &mut decoder).await?;
                let random = [random()?, random()?];
                let outcome = match HostAuth::challenge(&opening, endpoint, random, find) {
                    Ok((auth, challenge)) => {
                        send(&mut self.stream, &challenge).await?;
                        auth.verify(&receive(&mut self.stream, &mut decoder).await?)
                    }
                    Err(refusal) => Err(refusal),
                };
                match outcome {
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
                }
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
