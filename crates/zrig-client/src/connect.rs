//! Keeps one client attached to one session.

use std::io;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, split};
use tokio::net::TcpStream;
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{sleep, timeout};
use zrig_core::{Replica, Sync};
use zrig_proto::{
    ActorId, ClientFrame, CloseReason, Command, CommandResult, Hello, HostFrame, SCHEMA, SessionId,
};

use crate::auth::{Bytes32, ClientAuth, Endpoint, FromHost, Key};
use crate::frame::{Decoder, MAX_TO_CLIENT, MAX_TO_HOST, MAX_UNAUTHENTICATED, encode};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const FIRST_RETRY: Duration = Duration::from_millis(100);
const LAST_RETRY: Duration = Duration::from_secs(2);

/// Where the session is, and as whom to attach.
#[derive(Debug, Clone)]
pub enum Target {
    /// The session directory of a host of the same user on this machine.
    Directory(PathBuf),
    /// The host's loopback listener.
    Loopback {
        port: u16,
        session: SessionId,
        device: ActorId,
        key: Key,
    },
}

#[derive(Debug)]
pub enum Update<'a> {
    /// The replica changed, or its connection did. See [`Replica::sync`].
    Changed(&'a Replica),
    /// The answer to a command, after the events that explain it.
    Result(&'a CommandResult),
}

/// The contents of `endpoint.json`.
#[derive(Deserialize)]
struct Local {
    session: SessionId,
    #[cfg(windows)]
    pipe: String,
    #[cfg(windows)]
    key: Key,
}

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// How a connection ended.
enum End {
    /// The host said so. Trying again would give the same answer.
    Refused(CloseReason),
    /// Nobody sends commands any more.
    Detached,
    /// Anything else. Try again.
    Lost,
}

/// Attaches, and attaches again from the same position whenever the connection
/// is lost. A command without an answer is sent again with the same ID, which
/// the host performs at most once.
///
/// Returns `None` once every sender of `commands` is dropped, or the reason if
/// the host refuses this client for good.
pub async fn run(
    target: &Target,
    mut commands: UnboundedReceiver<Command>,
    mut update: impl FnMut(Update<'_>),
) -> Option<CloseReason> {
    let mut replica: Option<Replica> = None;
    let mut unanswered: Vec<Command> = Vec::new();
    let mut wait = FIRST_RETRY;
    loop {
        if let Ok(Ok((stream, decoder, session))) = timeout(CONNECT_TIMEOUT, open(target)).await {
            // Another session in the same directory is not a continuation.
            if replica.as_ref().is_none_or(|old| *old.session() != session) {
                replica = Some(Replica::new(session));
                unanswered.clear();
            }
            let replica = replica.as_mut().expect("set above");
            let mut connection = Connection {
                replica,
                unanswered: &mut unanswered,
                update: &mut update,
                out: Vec::new(),
                attaching: false,
                greeted: false,
            };
            let end = connection.run(stream, decoder, &mut commands).await;
            if connection.greeted {
                wait = FIRST_RETRY;
            }
            replica.disconnected();
            update(Update::Changed(replica));
            match end {
                End::Refused(reason) => return Some(reason),
                End::Detached => return None,
                End::Lost => {}
            }
        }
        let retry = sleep(wait);
        tokio::pin!(retry);
        loop {
            tokio::select! {
                () = &mut retry => break,
                command = commands.recv() => match command {
                    Some(command) => unanswered.push(command),
                    None => return None,
                },
            }
        }
        wait = (wait * 2).min(LAST_RETRY);
    }
}

fn invalid(error: impl ToString) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

/// Connects and proves both sides to each other where the transport needs it.
async fn open(target: &Target) -> io::Result<(Box<dyn Stream>, Decoder, SessionId)> {
    match target {
        Target::Directory(directory) => {
            let described = std::fs::read(directory.join("endpoint.json"))?;
            let local: Local = serde_json::from_slice(&described).map_err(invalid)?;
            #[cfg(unix)]
            {
                let stream = tokio::net::UnixStream::connect(directory.join("sock")).await?;
                let decoder = Decoder::new(MAX_TO_CLIENT);
                Ok((Box::new(stream), decoder, local.session))
            }
            #[cfg(windows)]
            {
                let options = tokio::net::windows::named_pipe::ClientOptions::new();
                let mut stream: Box<dyn Stream> = Box::new(options.open(&local.pipe)?);
                let at = Endpoint::Pipe(local.pipe);
                let decoder = prove(&mut stream, "local", local.key, at).await?;
                Ok((stream, decoder, local.session))
            }
        }
        Target::Loopback {
            port,
            session,
            device,
            key,
        } => {
            let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, *port)).await?;
            stream.set_nodelay(true)?;
            let mut stream: Box<dyn Stream> = Box::new(stream);
            let at = Endpoint::Loopback(*port);
            let decoder = prove(&mut stream, device.as_str(), *key, at).await?;
            Ok((stream, decoder, session.clone()))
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
    let frame = |message| -> io::Result<Vec<u8>> {
        encode(&serde_json::to_vec(&message)?, MAX_UNAUTHENTICATED).map_err(invalid)
    };
    stream.write_all(&frame(opening)?).await?;
    let mut decoder = Decoder::new(MAX_UNAUTHENTICATED);
    let mut buffer = [0; 1024];
    let body = loop {
        if let Some(body) = decoder.next().map_err(invalid)? {
            break body;
        }
        match stream.read(&mut buffer).await? {
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            read => decoder.push(&buffer[..read]),
        }
    };
    let challenge: FromHost = serde_json::from_slice(&body).map_err(invalid)?;
    // Until here nothing the peer said can be believed, whatever it was.
    let proof = auth
        .answer(&challenge)
        .map_err(|_| invalid("the peer is not the host"))?;
    stream.write_all(&frame(proof)?).await?;
    decoder.set_limit(MAX_TO_CLIENT);
    Ok(decoder)
}

struct Connection<'a, F> {
    replica: &'a mut Replica,
    unanswered: &'a mut Vec<Command>,
    update: &'a mut F,
    /// Still to be written. Never waited for on its own, because the host may
    /// stop reading until this client has read.
    out: Vec<u8>,
    /// An attach is on its way.
    attaching: bool,
    greeted: bool,
}

impl<F: FnMut(Update<'_>)> Connection<'_, F> {
    async fn run(
        &mut self,
        stream: Box<dyn Stream>,
        mut decoder: Decoder,
        commands: &mut UnboundedReceiver<Command>,
    ) -> End {
        let hello = Hello {
            schemas: vec![SCHEMA],
            client: concat!("zrig ", env!("CARGO_PKG_VERSION")).into(),
            credential: None,
        };
        self.queue(&ClientFrame::Hello(hello));
        self.attach();
        for command in std::mem::take(self.unanswered) {
            self.command(command);
        }
        let (mut from, mut to) = split(stream);
        let mut buffer = vec![0; 64 * 1024];
        loop {
            tokio::select! {
                read = from.read(&mut buffer) => {
                    match read {
                        Ok(read) if read > 0 => decoder.push(&buffer[..read]),
                        _ => return End::Lost,
                    }
                    loop {
                        match decoder.next() {
                            Ok(Some(body)) => {
                                let Ok(frame) = serde_json::from_slice(&body) else {
                                    return End::Lost;
                                };
                                if let Some(end) = self.receive(frame) {
                                    return end;
                                }
                            }
                            Ok(None) => break,
                            Err(_) => return End::Lost,
                        }
                    }
                    (self.update)(Update::Changed(self.replica));
                }
                written = to.write(&self.out), if !self.out.is_empty() => match written {
                    Ok(written) if written > 0 => drop(self.out.drain(..written)),
                    _ => return End::Lost,
                },
                command = commands.recv() => match command {
                    Some(command) => self.command(command),
                    None => {
                        // What was already handed over still goes out.
                        let _ = timeout(CONNECT_TIMEOUT, to.write_all(&self.out)).await;
                        return End::Detached;
                    }
                },
            }
        }
    }

    fn queue(&mut self, frame: &ClientFrame) -> bool {
        let body = serde_json::to_vec(frame).expect("a frame has string keys");
        let Ok(bytes) = encode(&body, MAX_TO_HOST) else {
            return false;
        };
        self.out.extend(bytes);
        true
    }

    fn attach(&mut self) {
        self.attaching = true;
        self.queue(&ClientFrame::Attach(self.replica.attach()));
    }

    fn command(&mut self, command: Command) {
        // One that is too large to send would only be lost again and again.
        if self.queue(&ClientFrame::Command(command.clone())) {
            self.unanswered.push(command);
        }
    }

    fn receive(&mut self, frame: HostFrame) -> Option<End> {
        self.greeted = true;
        match &frame {
            HostFrame::Attached(_) => self.attaching = false,
            HostFrame::Result(result) => {
                self.unanswered
                    .retain(|command| command.id != result.command);
                self.replica.receive(frame.clone());
                (self.update)(Update::Changed(self.replica));
                (self.update)(Update::Result(result));
                return None;
            }
            HostFrame::Closed(closed) => {
                let reason = closed.reason.clone();
                self.replica.receive(frame);
                return Some(match reason {
                    CloseReason::Revoked
                    | CloseReason::Unauthorized
                    | CloseReason::UnsupportedSchema => End::Refused(reason),
                    _ => End::Lost,
                });
            }
            _ => {}
        }
        self.replica.receive(frame);
        if !self.attaching && matches!(self.replica.sync(), Sync::Gap { .. } | Sync::Resync { .. })
        {
            self.attach();
        }
        None
    }
}
