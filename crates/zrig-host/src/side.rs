//! The side channel of one run: what the host listens on for it, and the program
//! the provider starts, which connects there. See
//! [`zrig_provider::SideChannel`].
//!
//! The program only passes lines between its standard streams and the host. It
//! connects once. Without its host it stays alive and answers every request with
//! an error: a provider may start a program again that ends, and that one would
//! take whatever listens in the same place.
//!
//! On Unix there is no secret. The host takes one connection of the same user
//! and removes the socket. The program talks only to the process the host named
//! when it started it, as the system reports it, so a socket that something else
//! has put there is not obeyed. A command of the provider can remove a socket in
//! a directory it can write to, so the socket goes into the user's runtime
//! directory on Linux, and into the session's directory only if the project
//! does not contain it.
//!
//! On Windows nothing here says which process serves a pipe, so both sides prove
//! a key of the run. It is in a file in the session's directory until the one
//! connection is taken, and the file's name, which the program gets as an
//! argument, says which key it holds. So a program that is started again takes
//! no other key than the run's.
//!
//! Another program of the user, or a command whose sandbox lets it connect, can
//! be quicker and take the one connection. The program then finds nobody and
//! refuses, but the other can have requests appear that the provider never made.
//! On Unix nothing is allowed by mistake that way. On Windows that does not
//! always hold, because the key is all that tells the host from another: a
//! program that got it while its file was there can pass for the host, and what
//! reaches the provider then need not come from the host. The file stays if the
//! host is killed before the connection is taken. Other users of a Windows
//! machine can also open the pipe to read, which keeps the program waiting, and
//! a run then gets no channel.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};
#[cfg(any(windows, test))]
use tokio::io::AsyncReadExt;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use zrig_provider::SideChannel;

use crate::listen::Stream;

const LOST: &str = "zrig's host is gone, so nothing is allowed";
/// Lines read ahead of the host.
const AHEAD: usize = 16;

/// What the host listens on for one run. Dropping it removes what it made.
#[derive(Debug)]
pub struct Listener(platform::Listener);

impl Listener {
    /// Listens where the commands of a provider that works in `project` can't
    /// write, or fails. `session` is the session's directory, private to the
    /// user. `program` with `args` starts zrig's [`bridge`]; where to connect
    /// and the host's process ID are added as the last two arguments.
    pub fn open(
        session: &Path,
        project: &Path,
        program: OsString,
        args: Vec<OsString>,
    ) -> io::Result<(Self, SideChannel)> {
        // Elsewhere nothing says what that variable names.
        let runtime = cfg!(target_os = "linux")
            .then(|| std::env::var_os("XDG_RUNTIME_DIR"))
            .flatten()
            .map(PathBuf::from);
        Self::open_in(runtime.as_deref(), session, project, program, args)
    }

    fn open_in(
        runtime: Option<&Path>,
        session: &Path,
        project: &Path,
        program: OsString,
        mut args: Vec<OsString>,
    ) -> io::Result<(Self, SideChannel)> {
        let (listener, endpoint) = platform::Listener::open(runtime, session, project)?;
        args.push(endpoint.into_os_string());
        args.push(std::process::id().to_string().into());
        let channel = SideChannel {
            program,
            args,
            set_env: Vec::new(),
        };
        Ok((Self(listener), channel))
    }

    /// The first connection of the same user. Nobody can connect after it, and
    /// this is not asked again. Safe to drop and call again before that.
    pub async fn accept(&mut self) -> io::Result<Box<dyn Stream>> {
        self.0.accept().await
    }
}

/// `prefix` and `digits` random hexadecimal digits.
#[cfg(unix)]
fn name(prefix: &str, digits: usize) -> io::Result<String> {
    let random = crate::listen::random()?;
    let hex: String = random.0.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{prefix}{}", &hex[..digits]))
}

/// A name for a socket in the session's directory: no longer than `sock`, which
/// `zrig` makes sure there is room for. Not a secret.
#[cfg(unix)]
fn socket_name() -> io::Result<String> {
    name("s", 3)
}

/// The whole work of the program that the provider starts, given the last two
/// arguments of its [`SideChannel`]. It returns when its standard input closes.
pub fn bridge(endpoint: &Path, host: u32) -> ExitCode {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build();
    let Ok(runtime) = runtime else {
        return ExitCode::FAILURE;
    };
    let (send, input) = mpsc::channel(AHEAD);
    std::thread::spawn(move || read_lines(io::stdin().lock(), &send));
    runtime.block_on(async {
        // With no host to reach, everything is refused.
        let host = platform::connect(endpoint, host).await.ok();
        carry(input, io::stdout(), host).await;
    });
    ExitCode::SUCCESS
}

fn read_lines(mut from: impl BufRead, to: &mpsc::Sender<Vec<u8>>) {
    loop {
        let mut line = Vec::new();
        match from.read_until(b'\n', &mut line) {
            Ok(1..) if to.blocking_send(line).is_ok() => {}
            _ => break,
        }
    }
}

/// The ID of a message that asks for an answer.
fn request(line: &[u8]) -> Option<String> {
    let message: Value = serde_json::from_slice(line).ok()?;
    message.get("method")?;
    message
        .get("id")
        .filter(|id| !id.is_null())
        .map(ToString::to_string)
}

/// The ID of a message that answers one.
fn response(line: &[u8]) -> Option<String> {
    let message: Value = serde_json::from_slice(line).ok()?;
    if message.get("method").is_some() {
        return None;
    }
    message.get("id").map(ToString::to_string)
}

/// What both directions share.
struct State<W> {
    out: RefCell<W>,
    /// The requests passed on and not yet answered.
    open: RefCell<BTreeSet<String>>,
    lost: Cell<bool>,
}

impl<W: Write> State<W> {
    /// False once the provider no longer reads.
    fn say(&self, line: &[u8]) -> bool {
        let mut out = self.out.borrow_mut();
        out.write_all(line).and_then(|()| out.flush()).is_ok()
    }

    fn refuse(&self, id: &str) -> bool {
        let id: Value = serde_json::from_str(id).unwrap_or(Value::Null);
        let error = json!({"jsonrpc": "2.0", "id": id,
            "error": {"code": -32000, "message": LOST}});
        self.say(format!("{error}\n").as_bytes())
    }

    /// The host is gone: refuses all that waits for it.
    fn lose(&self) {
        self.lost.set(true);
        for id in std::mem::take(&mut *self.open.borrow_mut()) {
            self.refuse(&id);
        }
    }
}

/// Passes lines between the two sides until `input` closes.
async fn carry<S: AsyncRead + AsyncWrite>(
    mut input: mpsc::Receiver<Vec<u8>>,
    output: impl Write,
    host: Option<S>,
) {
    let state = State {
        out: RefCell::new(output),
        open: RefCell::default(),
        lost: Cell::default(),
    };
    let (from_host, mut to_host) = match host.map(tokio::io::split) {
        Some((read, write)) => (Some(read), Some(write)),
        None => (None, None),
    };
    // The two directions run side by side, so that a host that is slow to read
    // can't keep its answers from being passed on.
    let up = async {
        while let Some(line) = input.recv().await {
            let id = request(&line);
            if let Some(to_host) = to_host.as_mut().filter(|_| !state.lost.get()) {
                if let Some(id) = id {
                    state.open.borrow_mut().insert(id);
                }
                if to_host.write_all(&line).await.is_err() {
                    state.lose();
                }
            } else if let Some(id) = id
                && !state.refuse(&id)
            {
                break;
            }
        }
    };
    let down = async {
        if let Some(from_host) = from_host {
            let mut from_host = tokio::io::BufReader::new(from_host);
            let mut line = Vec::new();
            while let Ok(1..) = from_host.read_until(b'\n', &mut line).await {
                // A line without an end was cut off.
                if state.lost.get() || !line.ends_with(b"\n") {
                    break;
                }
                if let Some(id) = response(&line) {
                    state.open.borrow_mut().remove(&id);
                }
                if !state.say(&line) {
                    break;
                }
                line.clear();
            }
            state.lose();
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        () = up => {}
        () = down => {}
    }
}

#[cfg(unix)]
mod platform {
    use super::{Path, PathBuf, Stream, io, name};
    use std::fs;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use tokio::net::{UnixListener, UnixStream};

    /// Tries for a free name.
    const NAMES: usize = 100;

    fn user() -> u32 {
        rustix::process::geteuid().as_raw()
    }

    #[derive(Debug)]
    pub struct Listener {
        /// Until the one connection is taken.
        listener: Option<UnixListener>,
        path: PathBuf,
        /// The directory made for the socket alone.
        folder: Option<PathBuf>,
    }

    impl Listener {
        pub fn open(
            runtime: Option<&Path>,
            session: &Path,
            project: &Path,
        ) -> io::Result<(Self, PathBuf)> {
            // Links are resolved, both to compare and to listen: a link in the
            // project could be turned elsewhere afterwards.
            let project = fs::canonicalize(project)?;
            if let Some(runtime) = runtime
                && let Ok(listening) = Self::in_runtime(runtime, &project)
            {
                return Ok(listening);
            }
            let session = fs::canonicalize(session)?;
            if session.starts_with(&project) {
                return Err(io::Error::other(
                    "the project contains zrig's own files, so zrig has no place to \
                     listen where the provider's commands can't write",
                ));
            }
            let names = std::iter::repeat_with(super::socket_name).take(NAMES);
            Self::bind_new(&session, names)
        }

        /// Under the first of `names` that is free.
        pub(super) fn bind_new(
            directory: &Path,
            names: impl Iterator<Item = io::Result<String>>,
        ) -> io::Result<(Self, PathBuf)> {
            for name in names {
                match Self::bind(directory.join(name?), None) {
                    Err(error) if error.kind() == io::ErrorKind::AddrInUse => {}
                    bound => return bound,
                }
            }
            Err(io::Error::other(format!(
                "no free name for a socket in {}",
                directory.display()
            )))
        }

        /// In a new directory of its own in the user's runtime directory.
        fn in_runtime(runtime: &Path, project: &Path) -> io::Result<(Self, PathBuf)> {
            let resolved = fs::canonicalize(runtime)?;
            let found = fs::metadata(&resolved)?;
            let usable = runtime.is_absolute()
                && found.is_dir()
                && found.uid() == user()
                && !resolved.starts_with(project);
            if !usable {
                return Err(io::Error::other("not a runtime directory to use"));
            }
            let folder = resolved.join(name("zrig-", 8)?);
            fs::DirBuilder::new().mode(0o700).create(&folder)?;
            Self::bind(folder.join("s"), Some(folder.clone())).inspect_err(|_| {
                let _ = fs::remove_dir(&folder);
            })
        }

        fn bind(path: PathBuf, folder: Option<PathBuf>) -> io::Result<(Self, PathBuf)> {
            let listener = UnixListener::bind(&path).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("cannot listen on {}: {error}", path.display()),
                )
            })?;
            let listening = Self {
                listener: Some(listener),
                path: path.clone(),
                folder,
            };
            Ok((listening, path))
        }

        pub async fn accept(&mut self) -> io::Result<Box<dyn Stream>> {
            let Some(listener) = &self.listener else {
                return Err(io::Error::other("the one connection was taken"));
            };
            loop {
                let (stream, _) = listener.accept().await?;
                if stream.peer_cred().is_ok_and(|peer| peer.uid() == user()) {
                    self.close();
                    return Ok(Box::new(stream));
                }
            }
        }

        fn close(&mut self) {
            if self.listener.take().is_some() {
                // What stays behind is harmless: the next run has another name.
                let _ = fs::remove_file(&self.path);
                if let Some(folder) = &self.folder {
                    let _ = fs::remove_dir(folder);
                }
            }
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            self.close();
        }
    }

    /// The host that started this program, and nothing else that listens there.
    pub async fn connect(endpoint: &Path, host: u32) -> io::Result<UnixStream> {
        let stream = UnixStream::connect(endpoint).await?;
        let peer = stream.peer_cred()?;
        let pid = peer.pid().and_then(|pid| u32::try_from(pid).ok());
        if peer.uid() == user() && pid == Some(host) {
            Ok(stream)
        } else {
            Err(io::Error::other("it is not the host that listens there"))
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::{Path, PathBuf, Stream, io, keyed};
    use crate::listen::AUTH_TIMEOUT;
    use std::future::Future;
    use std::pin::Pin;
    use std::time::Duration;
    use tokio::net::windows::named_pipe::{
        ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
    };
    use tokio::time::{Instant, sleep, timeout};

    /// The system's `ERROR_PIPE_BUSY`: every instance of the pipe is taken.
    const BUSY: i32 = 231;

    type Admitting = Pin<Box<dyn Future<Output = io::Result<NamedPipeServer>> + Send>>;

    pub struct Listener {
        /// Waits for the one connection, until that is taken. It is kept here,
        /// so that dropping [`Listener::accept`] loses nothing.
        admitting: Option<Admitting>,
        key: keyed::KeyFile,
    }

    impl std::fmt::Debug for Listener {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Listener").finish_non_exhaustive()
        }
    }

    impl Listener {
        pub fn open(_: Option<&Path>, session: &Path, _: &Path) -> io::Result<(Self, PathBuf)> {
            let (file, key) = keyed::KeyFile::create(session)?;
            let name = keyed::pipe(&key);
            // Fails if anyone else has already created this name.
            let mut pipe = ServerOptions::new()
                .first_pipe_instance(true)
                .max_instances(1)
                .reject_remote_clients(true)
                .create(&name)?;
            let admitting = Box::pin(async move {
                loop {
                    // Fails for a client that left before this.
                    if pipe.connect().await.is_ok() {
                        let proving = keyed::admit(&mut pipe, key, &name);
                        if matches!(timeout(AUTH_TIMEOUT, proving).await, Ok(Ok(()))) {
                            return Ok(pipe);
                        }
                    }
                    // Never in a tight loop, whatever the system says.
                    sleep(Duration::from_millis(20)).await;
                    pipe.disconnect()?;
                }
            });
            let path = file.path().to_owned();
            let listening = Self {
                admitting: Some(admitting),
                key: file,
            };
            Ok((listening, path))
        }

        pub async fn accept(&mut self) -> io::Result<Box<dyn Stream>> {
            let Some(admitting) = &mut self.admitting else {
                return Err(io::Error::other("the one connection was taken"));
            };
            let pipe = admitting.await;
            self.admitting = None;
            self.key.remove();
            Ok(Box::new(pipe?))
        }
    }

    /// Whoever holds the key of this run, and nothing else that serves a pipe.
    pub async fn connect(endpoint: &Path, _: u32) -> io::Result<NamedPipeClient> {
        let key = keyed::read(endpoint)?;
        let name = keyed::pipe(&key);
        // Long enough for the host to drop one that only took the pipe.
        let deadline = Instant::now() + AUTH_TIMEOUT * 2;
        let mut pipe = loop {
            match ClientOptions::new().open(&name) {
                Err(error) if error.raw_os_error() == Some(BUSY) && Instant::now() < deadline => {
                    sleep(Duration::from_millis(20)).await;
                }
                opened => break opened?,
            }
        };
        timeout(AUTH_TIMEOUT * 2, keyed::prove(&mut pipe, key, &name)).await??;
        Ok(pipe)
    }
}

/// The key of a run, where no system call says who serves a pipe.
#[cfg(any(windows, test))]
mod keyed {
    use super::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, Path, PathBuf, io};
    use crate::listen::random;
    use sha2::{Digest, Sha256};
    use zrig_client::auth::{Bytes32, ClientAuth, Endpoint, HostAuth, Key};
    use zrig_client::frame::{Decoder, MAX_UNAUTHENTICATED, encode};

    /// The only device of this exchange.
    const DEVICE: &str = "bridge";
    /// Sent by the host once it has taken the connection. No frame begins so.
    const TAKEN: u8 = b'\n';

    fn digest(label: &[u8], key: &Key) -> String {
        let hash = Sha256::new().chain_update(label).chain_update(key.0.0);
        let digest = hash.finalize();
        digest[..16].iter().map(|b| format!("{b:02x}")).collect()
    }

    fn file_name(key: &Key) -> String {
        format!("side-{}.key", digest(b"zrig side file", key))
    }

    pub fn pipe(key: &Key) -> String {
        format!(r"\\.\pipe\zrig-side-{}", digest(b"zrig side pipe", key))
    }

    /// Removed when dropped.
    pub struct KeyFile(PathBuf);

    impl KeyFile {
        /// A new key, in a file in `directory`, which is private to the user.
        pub fn create(directory: &Path) -> io::Result<(Self, Key)> {
            let key = Key(random()?);
            let path = directory.join(file_name(&key));
            std::fs::write(&path, String::from(key.0))?;
            Ok((Self(path), key))
        }

        pub fn path(&self) -> &Path {
            &self.0
        }

        pub fn remove(&self) {
            // What stays behind is harmless: the next run has another key.
            let _ = std::fs::remove_file(&self.0);
        }
    }

    impl Drop for KeyFile {
        fn drop(&mut self) {
            self.remove();
        }
    }

    /// The key in `path`, if it is the one that the file's name says.
    pub fn read(path: &Path) -> io::Result<Key> {
        let text = std::fs::read_to_string(path)?;
        let key = Bytes32::try_from(text).map(Key).map_err(io::Error::other)?;
        if path.file_name() == Some(file_name(&key).as_ref()) {
            Ok(key)
        } else {
            Err(io::Error::other("it is not the key of this run"))
        }
    }

    async fn send<M: serde::Serialize>(
        stream: &mut (impl AsyncWrite + Unpin),
        message: &M,
    ) -> io::Result<()> {
        let body = serde_json::to_vec(message)?;
        let frame = encode(&body, MAX_UNAUTHENTICATED).map_err(io::Error::other)?;
        stream.write_all(&frame).await?;
        stream.flush().await
    }

    /// One frame. Nothing follows it before it is answered.
    async fn receive<M: serde::de::DeserializeOwned>(
        stream: &mut (impl AsyncRead + Unpin),
    ) -> io::Result<M> {
        let mut decoder = Decoder::new(MAX_UNAUTHENTICATED);
        let mut buffer = [0; 1024];
        loop {
            let frame = decoder.next().map_err(io::Error::other)?;
            if let Some(frame) = frame {
                return serde_json::from_slice(&frame).map_err(io::Error::from);
            }
            match stream.read(&mut buffer).await? {
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                read => decoder.push(&buffer[..read]),
            }
        }
    }

    fn refused(why: &str) -> io::Error {
        io::Error::new(io::ErrorKind::PermissionDenied, why)
    }

    /// The host's side. The peer learns the host has the key, and proves that it
    /// has it too.
    pub async fn admit(
        stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
        key: Key,
        pipe: &str,
    ) -> io::Result<()> {
        let opening = receive(stream).await?;
        let endpoint = Endpoint::Pipe(pipe.to_owned());
        let nonces = [random()?, random()?];
        let find = |device: &str| (device == DEVICE).then_some(key);
        let (auth, challenge) = HostAuth::challenge(&opening, endpoint, nonces, find)
            .map_err(|refusal| refused(refusal.as_str()))?;
        send(stream, &challenge).await?;
        auth.verify(&receive(stream).await?)
            .map_err(|refusal| refused(refusal.as_str()))?;
        stream.write_all(&[TAKEN]).await?;
        stream.flush().await
    }

    /// The program's side. Nothing of the peer is believed before it has shown
    /// that it has the key.
    pub async fn prove(
        stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
        key: Key,
        pipe: &str,
    ) -> io::Result<()> {
        let endpoint = Endpoint::Pipe(pipe.to_owned());
        let (auth, opening) = ClientAuth::open(DEVICE.to_owned(), key, random()?, endpoint);
        send(stream, &opening).await?;
        let challenge = receive(stream).await?;
        let proof = auth
            .answer(&challenge)
            .map_err(|_| refused("it is not the host that serves the pipe"))?;
        send(stream, &proof).await?;
        if stream.read_u8().await? == TAKEN {
            Ok(())
        } else {
            Err(refused("the host did not take the connection"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use tokio::io::{BufReader, DuplexStream};

    /// What the program writes to the provider, one write at a time.
    struct Said(mpsc::UnboundedSender<String>);

    impl Write for Said {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            let line = String::from_utf8_lossy(bytes).into_owned();
            let _ = self.0.send(line);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// The provider's side of a running program.
    struct Provider {
        input: mpsc::Sender<Vec<u8>>,
        output: mpsc::UnboundedReceiver<String>,
    }

    impl Provider {
        async fn writes(&self, message: Value) {
            let line = format!("{message}\n").into_bytes();
            self.input.send(line).await.expect("the program reads");
        }

        async fn reads(&mut self) -> Value {
            let line = tokio::time::timeout(Duration::from_secs(10), self.output.recv())
                .await
                .expect("in time")
                .expect("a line");
            serde_json::from_str(&line).expect("JSON")
        }
    }

    /// Runs the program with `host` behind it while `act` plays both sides, and
    /// then holds that it ends when its input closes and not before.
    async fn running<S: AsyncRead + AsyncWrite>(
        host: Option<S>,
        act: impl AsyncFnOnce(&mut Provider),
    ) {
        let (input, lines) = mpsc::channel(AHEAD);
        let (said, output) = mpsc::unbounded_channel();
        let mut provider = Provider { input, output };
        let mut carried = std::pin::pin!(carry(lines, Said(said), host));
        tokio::select! {
            () = &mut carried => panic!("ended with its input open"),
            () = act(&mut provider) => {}
        }
        drop(provider.input);
        tokio::time::timeout(Duration::from_secs(10), carried)
            .await
            .expect("ends with its input");
        assert_eq!(provider.output.recv().await, None, "said more");
    }

    async fn host_reads(host: &mut BufReader<DuplexStream>) -> Value {
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(10), host.read_line(&mut line))
            .await
            .expect("in time")
            .expect("a line");
        serde_json::from_str(&line).expect("JSON")
    }

    fn call(id: u64) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call"})
    }

    fn answer(id: u64) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "result": {}})
    }

    fn refusal(id: u64) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": LOST}})
    }

    #[tokio::test]
    async fn rig_prv_004_the_bridge_passes_lines_both_ways() {
        let (near, far) = tokio::io::duplex(1024);
        let mut host = BufReader::new(far);
        running(Some(near), async |provider| {
            let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
            for message in [call(1), note] {
                provider.writes(message.clone()).await;
                assert_eq!(host_reads(&mut host).await, message);
            }
            let line = format!("{}\n", answer(1));
            host.write_all(line.as_bytes()).await.expect("written");
            assert_eq!(provider.reads().await, answer(1));
        })
        .await;
    }

    #[tokio::test]
    async fn rig_auth_003_without_its_host_the_bridge_refuses_what_is_open_and_what_follows() {
        let (near, far) = tokio::io::duplex(1024);
        let mut host = BufReader::new(far);
        running(Some(near), async |provider| {
            for id in [1, 2] {
                provider.writes(call(id)).await;
                host_reads(&mut host).await;
            }
            // One answered, and the start of an answer that is cut off.
            let bytes = format!("{}\n{{\"id\":2,\"result\":", answer(1));
            host.write_all(bytes.as_bytes()).await.expect("written");
            assert_eq!(provider.reads().await, answer(1));
            drop(host);
            assert_eq!(provider.reads().await, refusal(2));
            let note = json!({"jsonrpc": "2.0", "method": "notifications/cancelled"});
            provider.writes(note).await;
            provider.writes(call(3)).await;
            assert_eq!(provider.reads().await, refusal(3));
        })
        .await;
    }

    #[tokio::test]
    async fn rig_auth_003_a_bridge_that_finds_no_host_refuses_everything() {
        running(None::<DuplexStream>, async |provider| {
            for id in [1, 2] {
                provider.writes(call(id)).await;
                assert_eq!(provider.reads().await, refusal(id));
            }
        })
        .await;
    }

    /// A project, and a session's directory and a runtime directory beside it.
    #[cfg(unix)]
    struct Places {
        base: tempfile::TempDir,
    }

    #[cfg(unix)]
    impl Places {
        fn new() -> Self {
            let base = tempfile::tempdir().expect("directory");
            for name in ["p", "s", "r"] {
                std::fs::create_dir(base.path().join(name)).expect("directory");
            }
            Self { base }
        }

        fn at(&self, name: &str) -> PathBuf {
            self.base.path().join(name)
        }

        /// Listens, and gives the socket and the host's process ID as named.
        fn open(
            &self,
            runtime: Option<&str>,
            session: &str,
            project: &str,
        ) -> io::Result<(Listener, PathBuf, u32)> {
            let (listener, channel) = Listener::open_in(
                runtime.map(|name| self.at(name)).as_deref(),
                &self.at(session),
                &self.at(project),
                "/opt/zrig".into(),
                vec!["__bridge".into()],
            )?;
            assert_eq!(channel.program, OsString::from("/opt/zrig"));
            assert!(channel.set_env.is_empty());
            let [first, path, host] = &channel.args[..] else {
                panic!("{:?}", channel.args)
            };
            assert_eq!(first, "__bridge");
            let host = host.to_str().expect("text").parse().expect("a process ID");
            Ok((listener, PathBuf::from(path), host))
        }

        /// The directory the socket is in, under the name it has here.
        fn holds(&self, socket: &Path, name: &str) -> bool {
            let held = std::fs::canonicalize(self.at(name)).expect("there");
            socket.starts_with(held)
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rig_auth_003_the_host_takes_one_connection_and_removes_the_socket() {
        let places = Places::new();
        let (mut listener, path, host) = places.open(None, "s", "p").expect("listening");
        assert_eq!(host, std::process::id());
        assert!(path.is_absolute() && places.holds(&path, "s") && path.exists());

        let (bridge, taken) = tokio::join!(platform::connect(&path, host), listener.accept());
        let (bridge, taken) = (bridge.expect("connected"), taken.expect("taken"));
        assert!(!path.exists());
        assert!(platform::connect(&path, host).await.is_err());
        assert!(listener.accept().await.is_err());

        // The two ends are joined.
        let mut taken = tokio::io::BufReader::new(taken);
        running(Some(bridge), async |provider| {
            provider.writes(call(1)).await;
            let mut line = String::new();
            taken.read_line(&mut line).await.expect("a line");
            assert_eq!(serde_json::from_str::<Value>(&line).expect("JSON"), call(1));
        })
        .await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rig_auth_003_a_listener_that_nobody_used_leaves_nothing() {
        let places = Places::new();
        for runtime in [None, Some("r")] {
            let (listener, path, _) = places.open(runtime, "s", "p").expect("listening");
            assert!(path.exists());
            drop(listener);
            assert!(!path.exists());
        }
        for name in ["s", "r"] {
            let left = std::fs::read_dir(places.at(name)).expect("there").count();
            assert_eq!(left, 0, "{name}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rig_auth_003_the_socket_goes_where_the_projects_commands_cannot_write() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let places = Places::new();

        // The runtime directory, in a directory of its own that is private.
        let (_listener, path, _) = places.open(Some("r"), "s", "p").expect("listening");
        assert!(places.holds(&path, "r"));
        let folder = path.parent().expect("a directory");
        let mode = std::fs::metadata(folder)
            .expect("there")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);

        // The project is the home directory, which holds the session.
        std::fs::create_dir(places.at("p/s")).expect("directory");
        let (_listener, path, _) = places.open(Some("r"), "p/s", "p").expect("listening");
        assert!(places.holds(&path, "r"));

        // With no runtime directory to use there is then no place: none at
        // all, one that is missing, one inside the project, and a link to one.
        symlink(places.at("p/s"), places.at("linked")).expect("a link");
        std::fs::create_dir(places.at("p/r")).expect("directory");
        for runtime in [None, Some("missing"), Some("p/r")] {
            for session in ["p/s", "linked"] {
                let refused = places.open(runtime, session, "p").expect_err("no place");
                assert!(
                    refused.to_string().contains("zrig's own files"),
                    "{refused}"
                );
            }
        }

        // A link from the project to a session outside it is followed once.
        symlink(places.at("s"), places.at("p/link")).expect("a link");
        let (_listener, path, _) = places.open(None, "p/link", "p").expect("listening");
        assert!(places.holds(&path, "s"));
    }

    /// Ends the program it holds, also when a test fails.
    #[cfg(unix)]
    struct Started(std::process::Child);

    #[cfg(unix)]
    impl Drop for Started {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[cfg(unix)]
    const STRANGER: &str = "ZRIG_TEST_STRANGER";

    /// Not a test by itself: the program that takes the socket's place. It keeps
    /// whoever connects, until it is ended.
    #[cfg(unix)]
    #[test]
    fn stranger() {
        let Some(path) = std::env::var_os(STRANGER) else {
            return;
        };
        let listener = std::os::unix::net::UnixListener::bind(path).expect("listening");
        let _callers: Vec<_> = listener.incoming().collect();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rig_auth_003_a_socket_that_another_program_put_there_is_not_obeyed() {
        let places = Places::new();
        let (_listener, path, host) = places.open(None, "s", "p").expect("listening");
        // As a command could that may write there.
        std::fs::remove_file(&path).expect("removed");
        let program = std::env::current_exe().expect("this program");
        let started = std::process::Command::new(program)
            .args(["--exact", "side::tests::stranger", "--test-threads=1"])
            .env(STRANGER, &path)
            .stdout(std::process::Stdio::null())
            .spawn()
            .expect("started");
        let started = Started(started);

        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        // The system names the process that listens, and not the one that asks.
        while let Err(error) = platform::connect(&path, started.0.id()).await {
            assert!(std::time::Instant::now() < deadline, "{error}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let refused = platform::connect(&path, host)
            .await
            .expect_err("not the host");
        assert!(refused.to_string().contains("not the host"), "{refused}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rig_prv_004_a_socket_fits_wherever_sock_fits_and_takes_no_taken_name() {
        assert_eq!(socket_name().expect("a name").len(), "sock".len());
        let directory = tempfile::tempdir().expect("directory");
        std::fs::write(directory.path().join("s000"), "kept").expect("written");
        let names = |all: &[&str]| all.iter().map(|n| Ok((*n).to_owned())).collect::<Vec<_>>();
        let (_listener, path) =
            platform::Listener::bind_new(directory.path(), names(&["s000", "s001"]).into_iter())
                .expect("listening");
        assert_eq!(path, directory.path().join("s001"));
        let taken = platform::Listener::bind_new(directory.path(), names(&["s000"]).into_iter());
        assert!(taken.is_err());
        let kept = std::fs::read(directory.path().join("s000")).expect("there");
        assert_eq!(kept, b"kept");
    }

    fn key(byte: u8) -> zrig_client::auth::Key {
        zrig_client::auth::Key(zrig_client::auth::Bytes32([byte; 32]))
    }

    /// So that a side that waits for the other for ever fails the test.
    async fn soon<T>(work: impl Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(10), work)
            .await
            .expect("in time")
    }

    #[tokio::test]
    async fn rig_auth_003_both_sides_prove_the_key_of_the_run() {
        let (mut host, mut program) = tokio::io::duplex(1024);
        let both = async {
            tokio::join!(
                keyed::admit(&mut host, key(1), "pipe"),
                keyed::prove(&mut program, key(1), "pipe"),
            )
        };
        let (admitted, proved) = soon(both).await;
        admitted.expect("taken");
        proved.expect("the host");
        // Nothing of the exchange is left over for the lines that follow.
        program.write_all(b"after\n").await.expect("written");
        let mut line = [0; 6];
        soon(host.read_exact(&mut line)).await.expect("read");
        assert_eq!(&line, b"after\n");
    }

    #[tokio::test]
    async fn rig_auth_003_neither_side_takes_another_key_or_another_pipe() {
        for (theirs, name) in [(key(2), "pipe"), (key(1), "another")] {
            let (mut host, mut program) = tokio::io::duplex(1024);
            // Each side closes its end when it is done, as a pipe is closed.
            let admit = async move {
                let admitted = keyed::admit(&mut host, theirs, name).await;
                drop(host);
                admitted
            };
            let prove = async move {
                let proved = keyed::prove(&mut program, key(1), "pipe").await;
                drop(program);
                proved
            };
            let (admitted, proved) = soon(async { tokio::join!(admit, prove) }).await;
            let refused = proved.expect_err("not the host");
            assert!(refused.to_string().contains("not the host"), "{refused}");
            assert!(admitted.is_err());
        }
    }

    #[tokio::test]
    async fn rig_auth_003_a_peer_without_the_key_is_not_taken() {
        use zrig_client::auth::{Bytes32, ClientAuth, Endpoint, FromClient};
        let (mut host, mut peer) = tokio::io::duplex(1024);
        let pipe = Endpoint::Pipe("pipe".into());
        let (_, opening) = ClientAuth::open("bridge".into(), key(2), Bytes32([3; 32]), pipe);
        // It opens as the program does and answers with a proof it made up.
        let proof = FromClient::Proof {
            proof: Bytes32([4; 32]),
        };
        let speaks = async {
            for message in [opening, proof] {
                let body = serde_json::to_vec(&message).expect("JSON");
                let frame = zrig_client::frame::encode(&body, 1024).expect("a frame");
                peer.write_all(&frame).await.expect("written");
                // The host's challenge, before the next one.
                peer.read_exact(&mut [0; 4]).await.ok();
                let mut rest = [0; 1024];
                let _ =
                    tokio::time::timeout(Duration::from_millis(100), peer.read(&mut rest)).await;
            }
        };
        let admit = async {
            let admitted = keyed::admit(&mut host, key(1), "pipe").await;
            drop(host);
            admitted
        };
        let (admitted, ()) = soon(async { tokio::join!(admit, speaks) }).await;
        let refused = admitted.expect_err("no key");
        assert_eq!(refused.kind(), io::ErrorKind::PermissionDenied, "{refused}");
    }

    #[test]
    fn rig_auth_003_the_file_name_says_which_key_it_holds() {
        let directory = tempfile::tempdir().expect("directory");
        let (file, made) = keyed::KeyFile::create(directory.path()).expect("made");
        let path = file.path().to_owned();
        assert!(keyed::read(&path).expect("read") == made);
        // The pipe's name can be seen by others, and gives the key away no more
        // than the file's.
        let secret = String::from(made.0);
        for name in [keyed::pipe(&made), path.display().to_string()] {
            assert!(!name.contains(&secret[..8]), "{name}");
        }
        // Another program writes its own key there.
        let other = String::from(key(2).0);
        std::fs::write(&path, other).expect("written");
        let Err(refused) = keyed::read(&path) else {
            panic!("took another key");
        };
        assert!(refused.to_string().contains("key of this run"), "{refused}");
        drop(file);
        assert!(!path.exists());
        assert!(keyed::read(&path).is_err());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn rig_auth_003_the_host_takes_one_connection_to_its_pipe_and_removes_the_key() {
        let session = tempfile::tempdir().expect("directory");
        let (mut listener, channel) = Listener::open(
            session.path(),
            session.path(),
            "zrig".into(),
            vec!["__bridge".into()],
        )
        .expect("listening");
        let path = PathBuf::from(&channel.args[1]);
        assert!(path.exists());
        // Kept, to try again with what a program could have copied.
        let copy = std::fs::read(&path).expect("the key");

        let (bridge, taken) = tokio::join!(platform::connect(&path, 0), listener.accept());
        let (bridge, taken) = (bridge.expect("connected"), taken.expect("taken"));
        assert!(!path.exists());
        assert!(platform::connect(&path, 0).await.is_err());
        std::fs::write(&path, copy).expect("written");
        assert!(platform::connect(&path, 0).await.is_err(), "a second");
        assert!(listener.accept().await.is_err());

        let mut taken = tokio::io::BufReader::new(taken);
        running(Some(bridge), async |provider| {
            provider.writes(call(1)).await;
            let mut line = String::new();
            taken.read_line(&mut line).await.expect("a line");
            assert_eq!(serde_json::from_str::<Value>(&line).expect("JSON"), call(1));
        })
        .await;
    }
}
