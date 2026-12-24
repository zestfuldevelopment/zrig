//! A connection to a session host that comes back when it is lost.
//!
//! This carries frames. What to attach to and what to send again is decided by
//! whoever holds the replica.

use std::io;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, split};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::{Instant, sleep, sleep_until, timeout};
use zrig_proto::{ActorId, ClientFrame, CloseReason, Closed, Hello, HostFrame, SCHEMA, SessionId};

use crate::auth::{Bytes32, ClientAuth, Endpoint, FromClient, FromHost, Key, shown_name};
use crate::frame::{Decoder, MAX_TO_CLIENT, MAX_TO_HOST, MAX_UNAUTHENTICATED, encode};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How long frames that were handed over may still take when leaving.
const LEAVE_TIMEOUT: Duration = Duration::from_secs(1);
/// How long the host may be silent. It sends a ping more often than this.
const SILENCE: Duration = Duration::from_secs(45);
const FIRST_RETRY: Duration = Duration::from_millis(100);
const LAST_RETRY: Duration = Duration::from_secs(2);

/// Where the host is, and as whom to connect.
#[derive(Debug, Clone)]
pub enum Target {
    /// The session directory of a host of the same user on this machine. A host
    /// of another session in that directory is not connected to.
    Directory {
        directory: PathBuf,
        session: SessionId,
    },
    /// The host's loopback listener.
    Loopback {
        port: u16,
        device: ActorId,
        key: Key,
    },
}

impl Target {
    /// The session of the host that runs in this directory. Fails while there
    /// is none.
    pub fn local(directory: &Path) -> io::Result<Self> {
        Ok(Self::Directory {
            directory: directory.to_owned(),
            session: describe(directory)?.session,
        })
    }
}

#[derive(Debug)]
pub enum Incoming {
    /// `welcome` is the first one of every connection. Pings are answered here
    /// and not delivered.
    Frame(Box<HostFrame>),
    /// The host sent something that this version cannot read. It may have been
    /// an event, so the next attach must not name a position, or the same frame
    /// would come again. `Disconnected` follows.
    Unreadable,
    /// The connection was lost without a `closed` frame.
    Disconnected,
}

/// A connection with its own thread. Dropping it leaves, after what was handed
/// over has been written.
#[derive(Debug)]
pub struct Connection {
    frames: Option<UnboundedSender<Vec<u8>>>,
    open: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Connection {
    /// Starts connecting and returns at once, also when there is no host yet.
    /// `hello` is sent for every connection. After a loss it connects again,
    /// unless the host closed with a reason that would be the same next time.
    ///
    /// `deliver` runs on the connection's thread, in order. It ends the
    /// connection by returning false.
    pub fn start(
        target: Target,
        deliver: impl FnMut(Incoming) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (frames, to_send) = unbounded_channel();
        let open = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            target,
            deliver,
            frames: to_send,
            open: open.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("zrig-client".into())
            .spawn(move || runtime.block_on(worker.run()))?;
        Ok(Self {
            frames: Some(frames),
            open,
            thread: Some(thread),
        })
    }

    /// Hands over one frame. An error means that it was not sent. No error means
    /// only that it was handed over, because the connection can still be lost.
    /// A frame is never carried over to the next connection.
    pub fn send(&self, frame: &ClientFrame) -> io::Result<()> {
        let body = serde_json::to_vec(frame)?;
        let bytes = encode(&body, MAX_TO_HOST)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.to_string()))?;
        let frames = self
            .frames
            .as_ref()
            .filter(|_| self.open.load(Ordering::SeqCst));
        frames
            .and_then(|frames| frames.send(bytes).ok())
            .ok_or_else(|| io::ErrorKind::NotConnected.into())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.frames = None;
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != std::thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

/// The contents of `endpoint.json`.
#[derive(Deserialize)]
struct Local {
    session: SessionId,
    /// Where a client shows that it can write. A host of an earlier zrig has none.
    shown: Option<PathBuf>,
    #[cfg(windows)]
    pipe: String,
    #[cfg(windows)]
    key: Key,
}

fn describe(directory: &Path) -> io::Result<Local> {
    let described = std::fs::read(directory.join("endpoint.json"))?;
    serde_json::from_slice(&described).map_err(invalid)
}

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// How a connection ended.
enum End {
    /// Nobody wants it any more, or trying again would give the same answer.
    Finished,
    /// The host said that it closes, and has not refused this client for good.
    Closed,
    Lost,
    Unreadable,
}

struct Worker<F> {
    target: Target,
    deliver: F,
    frames: UnboundedReceiver<Vec<u8>>,
    open: Arc<AtomicBool>,
}

impl<F: FnMut(Incoming) -> bool> Worker<F> {
    async fn run(mut self) {
        let mut wait = FIRST_RETRY;
        loop {
            let opened = tokio::select! {
                opened = timeout(CONNECT_TIMEOUT, open(&self.target)) => opened,
                () = left(&mut self.frames) => return,
            };
            if let Ok(Ok(Opened::Closed(reason))) = opened {
                let is_final = reason.is_final();
                let closed = HostFrame::Closed(Closed { reason });
                if !(self.deliver)(Incoming::Frame(Box::new(closed))) || is_final {
                    return;
                }
            } else if let Ok(Ok(Opened::Open(stream, decoder))) = opened {
                let since = Instant::now();
                self.open.store(true, Ordering::SeqCst);
                let end = self.connection(stream, decoder).await;
                self.open.store(false, Ordering::SeqCst);
                if matches!(end, End::Unreadable) && !(self.deliver)(Incoming::Unreadable) {
                    return;
                }
                match end {
                    End::Finished => return,
                    End::Closed => {}
                    End::Lost | End::Unreadable => {
                        if !(self.deliver)(Incoming::Disconnected) {
                            return;
                        }
                    }
                }
                // A host that closes at once each time is not asked faster.
                if since.elapsed() > LAST_RETRY {
                    wait = FIRST_RETRY;
                }
            }
            tokio::select! {
                () = sleep(wait) => {}
                () = left(&mut self.frames) => return,
            }
            wait = (wait * 2).min(LAST_RETRY);
        }
    }

    async fn connection(&mut self, stream: Box<dyn Stream>, mut decoder: Decoder) -> End {
        let hello = ClientFrame::Hello(Hello {
            schemas: vec![SCHEMA],
            client: concat!("zrig ", env!("CARGO_PKG_VERSION")).into(),
        });
        let body = serde_json::to_vec(&hello).expect("a frame has string keys");
        // Never waited for on its own, because the host may stop reading until
        // this client has read.
        let mut out = encode(&body, MAX_TO_HOST).expect("a hello is small");
        let (mut from, mut to) = split(stream);
        let mut buffer = vec![0; 64 * 1024];
        let mut heard = Instant::now();
        let mut closed = false;
        loop {
            tokio::select! {
                () = sleep_until(heard + SILENCE) => return End::Lost,
                read = from.read(&mut buffer) => {
                    heard = Instant::now();
                    match read {
                        Ok(read) if read > 0 => decoder.push(&buffer[..read]),
                        _ => return End::Lost,
                    }
                    loop {
                        let frame = match decoder.next() {
                            Ok(Some(body)) => serde_json::from_slice::<HostFrame>(&body),
                            Ok(None) => break,
                            Err(_) => return End::Unreadable,
                        };
                        let Ok(frame) = frame else {
                            return End::Unreadable;
                        };
                        match frame {
                            HostFrame::Ping(ping) => {
                                let pong = serde_json::to_vec(&ClientFrame::Pong(ping));
                                let pong = pong.expect("a frame has string keys");
                                if !closed {
                                    out.extend(encode(&pong, MAX_TO_HOST).expect("a pong is small"));
                                }
                                continue;
                            }
                            HostFrame::Pong(_) => continue,
                            _ => {}
                        }
                        let end = match &frame {
                            HostFrame::Closed(closed) => Some(if closed.reason.is_final() {
                                End::Finished
                            } else {
                                End::Closed
                            }),
                            _ => None,
                        };
                        // No answer can be sent for a connection that is over.
                        if end.is_some() {
                            self.open.store(false, Ordering::SeqCst);
                        }
                        if !(self.deliver)(Incoming::Frame(Box::new(frame))) {
                            return End::Finished;
                        }
                        if let Some(end) = end {
                            return end;
                        }
                    }
                }
                written = to.write(&out), if !out.is_empty() => match written {
                    Ok(written) if written > 0 => drop(out.drain(..written)),
                    // The host has closed. It may have said why, and that can still be read.
                    _ => {
                        closed = true;
                        self.open.store(false, Ordering::SeqCst);
                        out.clear();
                    }
                },
                frame = self.frames.recv() => match frame {
                    Some(_) if closed => {}
                    Some(frame) => out.extend(frame),
                    None => {
                        let _ = timeout(LEAVE_TIMEOUT, to.write_all(&out)).await;
                        return End::Finished;
                    }
                },
            }
        }
    }
}

/// Returns once the [`Connection`] is dropped. Runs whenever there is no
/// connection, and discards what was still waiting for the last one.
async fn left(frames: &mut UnboundedReceiver<Vec<u8>>) {
    while frames.recv().await.is_some() {}
}

fn invalid(error: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

enum Opened {
    Open(Box<dyn Stream>, Decoder),
    /// The host is there, and has said why it hears nothing from this client.
    Closed(CloseReason),
}

/// Connects and proves both sides to each other where the transport needs it.
async fn open(target: &Target) -> io::Result<Opened> {
    match target {
        Target::Directory { directory, session } => {
            // From here on only this path. Whoever has made another directory with the same
            // files cannot give it the path of the host's.
            #[cfg(unix)]
            let directory = &directory.canonicalize()?;
            let mut local = describe(directory)?;
            if local.session != *session {
                return Err(invalid("another session runs in this directory"));
            }
            // An earlier zrig, and that stays so for as long as it runs.
            let Some(folder) = local.shown.take() else {
                return Ok(Opened::Closed(CloseReason::UnsupportedSchema));
            };
            #[cfg(unix)]
            {
                let stream = tokio::net::UnixStream::connect(directory.join("sock")).await?;
                let mut stream: Box<dyn Stream> = Box::new(stream);
                let mut decoder = Decoder::new(MAX_UNAUTHENTICATED);
                let at = Endpoint::Socket(directory.clone());
                let closed = show(&mut stream, &mut decoder, &folder, &at).await?;
                decoder.set_limit(MAX_TO_CLIENT);
                Ok(closed.map_or(Opened::Open(stream, decoder), Opened::Closed))
            }
            #[cfg(windows)]
            {
                let options = tokio::net::windows::named_pipe::ClientOptions::new();
                let mut stream: Box<dyn Stream> = Box::new(options.open(&local.pipe)?);
                let at = Endpoint::Pipe(local.pipe);
                let mut decoder = prove(&mut stream, "local", local.key, at.clone()).await?;
                let closed = show(&mut stream, &mut decoder, &folder, &at).await?;
                Ok(closed.map_or(Opened::Open(stream, decoder), Opened::Closed))
            }
        }
        Target::Loopback { port, device, key } => {
            let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, *port)).await?;
            stream.set_nodelay(true)?;
            let mut stream: Box<dyn Stream> = Box::new(stream);
            let at = Endpoint::Loopback(*port);
            let decoder = prove(&mut stream, device.as_str(), *key, at).await?;
            Ok(Opened::Open(stream, decoder))
        }
    }
}

/// Makes the file that the host asks for. If that is not possible, the host says so to the
/// view, so this is not an error here. A host that asks for nothing can say why.
async fn show(
    stream: &mut Box<dyn Stream>,
    decoder: &mut Decoder,
    folder: &Path,
    at: &Endpoint,
) -> io::Result<Option<CloseReason>> {
    // A host that has closed already can have said why, and that can still be read.
    let _ = stream.write_all(&said(&FromClient::Ask {})?).await;
    let nonce = match hear(stream, decoder).await? {
        FromHost::Show { nonce } => nonce,
        FromHost::Closed { reason } => {
            let reason = serde_json::from_value(reason.into()).map_err(invalid)?;
            return Ok(Some(reason));
        }
        FromHost::Challenge { .. } => return Err(invalid("the host asks for something else")),
    };
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let _ = options.open(folder.join(shown_name(&nonce, at)));
    let _ = stream.write_all(&said(&FromClient::Shown {})?).await;
    Ok(None)
}

fn said(message: &FromClient) -> io::Result<Vec<u8>> {
    encode(&serde_json::to_vec(message)?, MAX_UNAUTHENTICATED).map_err(invalid)
}

async fn hear(stream: &mut Box<dyn Stream>, decoder: &mut Decoder) -> io::Result<FromHost> {
    let mut buffer = [0; 1024];
    loop {
        if let Some(body) = decoder.next().map_err(invalid)? {
            return serde_json::from_slice(&body).map_err(invalid);
        }
        match stream.read(&mut buffer).await? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            read => decoder.push(&buffer[..read]),
        }
    }
}

async fn prove(
    stream: &mut Box<dyn Stream>,
    device: &str,
    key: Key,
    at: Endpoint,
) -> io::Result<Decoder> {
    let mut nonce = [0; 32];
    getrandom::fill(&mut nonce).map_err(io::Error::other)?;
    let (auth, opening) = ClientAuth::open(device.to_owned(), key, Bytes32(nonce), at);
    stream.write_all(&said(&opening)?).await?;
    let mut decoder = Decoder::new(MAX_UNAUTHENTICATED);
    let challenge = hear(stream, &mut decoder).await?;
    // Until here nothing the peer said can be believed, whatever it was.
    let proof = auth
        .answer(&challenge)
        .map_err(|_| invalid("the peer is not the host"))?;
    stream.write_all(&said(&proof)?).await?;
    decoder.set_limit(MAX_TO_CLIENT);
    Ok(decoder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::DuplexStream;
    use zrig_proto::{Detach, Ping, Welcome};

    async fn say(to: &mut DuplexStream, frame: &HostFrame) {
        let body = serde_json::to_vec(frame).unwrap();
        let bytes = encode(&body, MAX_TO_CLIENT).unwrap();
        to.write_all(&bytes).await.unwrap();
    }

    async fn hear(from: &mut DuplexStream) -> ClientFrame {
        let len = from.read_u32().await.unwrap();
        let mut body = vec![0; len as usize];
        from.read_exact(&mut body).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    /// Pings are answered without the view. A host that stops sending them is
    /// gone, even if this client still has something to say.
    #[tokio::test(start_paused = true)]
    async fn a_silent_host_is_given_up() {
        let (stream, mut host) = tokio::io::duplex(1024);
        let (frames, to_send) = unbounded_channel();
        let (delivered, mut incoming) = unbounded_channel();
        let session = SessionId::new("s").unwrap();
        let mut worker = Worker {
            target: Target::Directory {
                directory: PathBuf::new(),
                session: session.clone(),
            },
            deliver: move |incoming| delivered.send(incoming).is_ok(),
            frames: to_send,
            open: Arc::new(AtomicBool::new(true)),
        };
        let start = Instant::now();
        let connection = tokio::spawn(async move {
            let end = worker.connection(Box::new(stream), Decoder::new(MAX_TO_CLIENT));
            (matches!(end.await, End::Lost), start.elapsed().as_secs())
        });
        assert!(matches!(hear(&mut host).await, ClientFrame::Hello(_)));
        let welcome = HostFrame::Welcome(Welcome {
            schema: SCHEMA,
            actor: ActorId::new("phone").unwrap(),
        });
        say(&mut host, &welcome).await;
        for n in 1..4 {
            sleep(Duration::from_secs(40)).await;
            say(&mut host, &HostFrame::Ping(Ping { n })).await;
            assert_eq!(hear(&mut host).await, ClientFrame::Pong(Ping { n }));
        }
        say(&mut host, &HostFrame::Pong(Ping { n: 1 })).await;
        let detach = ClientFrame::Detach(Detach { session });
        let talking = tokio::spawn(async move {
            let bytes = encode(&serde_json::to_vec(&detach).unwrap(), MAX_TO_HOST).unwrap();
            while frames.send(bytes.clone()).is_ok() {
                sleep(Duration::from_secs(10)).await;
            }
        });
        assert_eq!(connection.await.unwrap(), (true, 3 * 40 + 45));
        talking.await.unwrap();
        let Some(Incoming::Frame(first)) = incoming.recv().await else {
            panic!("no welcome");
        };
        assert_eq!(*first, welcome);
        assert!(incoming.recv().await.is_none(), "a ping was delivered");
    }
}
