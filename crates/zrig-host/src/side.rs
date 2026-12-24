//! The side channel of one run: what the host listens on for it, and the program
//! the provider starts, which connects there. See
//! [`zrig_provider::SideChannel`].
//!
//! The program only passes lines between its standard streams and the host. It
//! connects once. Without its host it stays alive and answers every request with
//! an error: a provider may start a program again that ends, and that one would
//! take whatever listens in the same place.
//!
//! On Unix there is no secret. The directory is private to the user, the host
//! takes one connection and removes the socket, and each end checks that the
//! other runs as the same user. That does not stop a command of the provider
//! from removing a socket in a directory it can write to, so the directory must
//! not be one.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::{Value, json};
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
    /// Listens in `directory`, which must be private to the user and one that no
    /// command of the provider can write to. `program` with `args` starts
    /// zrig's [`bridge`]; where to connect is added as the last argument.
    pub fn open(
        directory: &Path,
        program: OsString,
        mut args: Vec<OsString>,
    ) -> io::Result<(Self, SideChannel)> {
        let (listener, endpoint) = platform::Listener::open(directory)?;
        args.push(endpoint.into_os_string());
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

/// Where a socket in `directory` goes. The path is whole, because the provider
/// starts the program in the project's directory.
#[cfg(unix)]
fn endpoint(directory: &Path) -> io::Result<PathBuf> {
    let random = crate::listen::random()?;
    // Short, since the whole path of a socket has little room.
    let name: String = random.0[..4].iter().map(|b| format!("{b:02x}")).collect();
    Ok(std::path::absolute(directory)?.join(format!("s{name}")))
}

/// The whole work of the program that the provider starts. It returns when its
/// standard input closes.
pub fn bridge(endpoint: &Path) -> ExitCode {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build();
    let Ok(runtime) = runtime else {
        return ExitCode::FAILURE;
    };
    let (send, input) = mpsc::channel(AHEAD);
    std::thread::spawn(move || read_lines(io::stdin().lock(), &send));
    runtime.block_on(async {
        // With no host to reach, everything is refused.
        let host = platform::connect(endpoint).await.ok();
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
    use super::{Path, PathBuf, Stream, endpoint, io};
    use tokio::net::{UnixListener, UnixStream};

    fn same_user(stream: &UnixStream) -> bool {
        stream
            .peer_cred()
            .is_ok_and(|peer| peer.uid() == rustix::process::geteuid().as_raw())
    }

    #[derive(Debug)]
    pub struct Listener {
        /// Until the one connection is taken.
        listener: Option<UnixListener>,
        path: PathBuf,
    }

    impl Listener {
        pub fn open(directory: &Path) -> io::Result<(Self, PathBuf)> {
            let path = endpoint(directory)?;
            let listener = UnixListener::bind(&path).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!("cannot listen on {}: {error}", path.display()),
                )
            })?;
            let listener = Some(listener);
            Ok((
                Self {
                    listener,
                    path: path.clone(),
                },
                path,
            ))
        }

        pub async fn accept(&mut self) -> io::Result<Box<dyn Stream>> {
            let Some(listener) = &self.listener else {
                return Err(io::Error::other("the one connection was taken"));
            };
            loop {
                let (stream, _) = listener.accept().await?;
                if same_user(&stream) {
                    self.close();
                    return Ok(Box::new(stream));
                }
            }
        }

        fn close(&mut self) {
            if self.listener.take().is_some() {
                // What stays behind is harmless: the next run has another name.
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            self.close();
        }
    }

    pub async fn connect(endpoint: &Path) -> io::Result<UnixStream> {
        let stream = UnixStream::connect(endpoint).await?;
        if same_user(&stream) {
            Ok(stream)
        } else {
            Err(io::Error::other("another user listens there"))
        }
    }
}

/// Not built yet. A host that can't open a channel starts no such provider.
#[cfg(not(unix))]
mod platform {
    use super::{Path, PathBuf, Stream, io};

    fn unsupported() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "zrig cannot yet run a provider that calls back on this system",
        )
    }

    #[derive(Debug)]
    pub struct Listener;

    impl Listener {
        pub fn open(_: &Path) -> io::Result<(Self, PathBuf)> {
            Err(unsupported())
        }

        pub async fn accept(&mut self) -> io::Result<Box<dyn Stream>> {
            Err(unsupported())
        }
    }

    pub async fn connect(_: &Path) -> io::Result<tokio::io::DuplexStream> {
        Err(unsupported())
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

    #[cfg(unix)]
    #[tokio::test]
    async fn rig_auth_003_the_host_takes_one_connection_and_removes_the_socket() {
        let directory = tempfile::tempdir().expect("directory");
        let program = OsString::from("/opt/zrig");
        let args = vec![OsString::from("__bridge")];
        let (mut listener, channel) =
            Listener::open(directory.path(), program.clone(), args).expect("listening");
        let path = PathBuf::from(channel.args.last().expect("where to connect"));
        assert_eq!(channel.program, program);
        assert_eq!(channel.args.first(), Some(&OsString::from("__bridge")));
        assert!(channel.set_env.is_empty() && path.is_absolute() && path.exists());

        let (bridge, host) = tokio::join!(platform::connect(&path), listener.accept());
        let (bridge, host) = (bridge.expect("connected"), host.expect("taken"));
        assert!(!path.exists());
        assert!(platform::connect(&path).await.is_err());
        assert!(listener.accept().await.is_err());

        // The two ends are joined.
        let mut host = tokio::io::BufReader::new(host);
        running(Some(bridge), async |provider| {
            provider.writes(call(1)).await;
            let mut line = String::new();
            host.read_line(&mut line).await.expect("a line");
            assert_eq!(serde_json::from_str::<Value>(&line).expect("JSON"), call(1));
        })
        .await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn rig_auth_003_a_listener_that_nobody_used_leaves_nothing() {
        let directory = tempfile::tempdir().expect("directory");
        let (listener, channel) =
            Listener::open(directory.path(), "zrig".into(), Vec::new()).expect("listening");
        let path = PathBuf::from(&channel.args[0]);
        assert!(path.exists());
        drop(listener);
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn rig_prv_004_the_socket_is_named_by_a_whole_path_and_anew() {
        let [first, second] = [0, 1].map(|_| endpoint(Path::new("session")).expect("a path"));
        assert!(first.is_absolute() && first.parent().is_some_and(|p| p.ends_with("session")));
        assert_ne!(first, second);
        assert_eq!(first.file_name().expect("a name").len(), 9);
    }
}
