//! A running host and remote clients, over real sockets.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{actor, made_from};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::timeout;
use zrig_client::auth::{Bytes32, ClientAuth, Endpoint, HostAuth, Key};
use zrig_client::connect::{Connection, Incoming, Target};
use zrig_client::frame::{Decoder, MAX_TO_CLIENT, encode};
use zrig_core::{Replica, Session, Signal, Start, Sync, Task};
use zrig_host::host::{Host, Ids, Input, Limits, stored_events};
use zrig_host::listen::LOCAL_DEVICE;
use zrig_host::logic::Run;
use zrig_host::serve::Server;
use zrig_proto::*;
use zrig_store::FsDisk;

pub const KEY: Key = Key(Bytes32([7; 32]));

/// A client that waits hears something at least this often, on any machine.
const QUIET: Duration = Duration::from_secs(10);
/// Only so that a test ends whose client hears things for ever.
const LONGEST: Duration = Duration::from_secs(120);

/// What a client's callback saw.
pub enum Seen {
    Changed(Box<Replica>),
    Result(CommandResult),
}

/// A replica on a real connection. It attaches and sends again what was not
/// answered, as a view has to.
pub struct Remote {
    pub commands: UnboundedSender<Command>,
    pub seen: UnboundedReceiver<Seen>,
    pub results: Vec<CommandResult>,
    pub replica: Option<Replica>,
    actor: ActorId,
    pub end: tokio::task::JoinHandle<Option<CloseReason>>,
}

impl Remote {
    pub fn attach(target: Target, session: SessionId) -> Self {
        Self::resume(target, Replica::new(session))
    }

    /// Goes away, and returns what it has.
    pub fn leave(self) -> Replica {
        let mut replica = self.replica.expect("it has seen something");
        replica.disconnected();
        replica
    }

    /// Comes back with what it had.
    pub fn resume(target: Target, mut replica: Replica) -> Self {
        let actor = match &target {
            Target::Directory { .. } => actor(LOCAL_DEVICE),
            Target::Loopback { device, .. } => device.clone(),
        };
        let (commands, mut to_send) = unbounded_channel::<Command>();
        let (tell, seen) = unbounded_channel();
        let (deliver, mut incoming) = unbounded_channel();
        let connection = Connection::start(target, move |frame| deliver.send(frame).is_ok());
        let connection = connection.unwrap();
        let end = tokio::spawn(async move {
            let mut unanswered: Vec<Command> = Vec::new();
            let mut named = false;
            loop {
                let frame = tokio::select! {
                    command = to_send.recv() => {
                        let command = command?;
                        let _ = connection.send(&ClientFrame::Command(command.clone()));
                        unanswered.push(command);
                        continue;
                    }
                    frame = incoming.recv() => match frame {
                        Some(Incoming::Frame(frame)) => *frame,
                        Some(Incoming::Unreadable) => {
                            replica.unreadable();
                            let next = incoming.recv().await;
                            assert!(matches!(next, Some(Incoming::Disconnected)), "{next:?}");
                            replica.disconnected();
                            let _ = tell.send(Seen::Changed(Box::new(replica.clone())));
                            continue;
                        }
                        Some(Incoming::Disconnected) => {
                            replica.disconnected();
                            let _ = tell.send(Seen::Changed(Box::new(replica.clone())));
                            continue;
                        }
                        // The connection has ended for good.
                        None => match replica.sync() {
                            Sync::Closed { reason } => return Some(reason.clone()),
                            sync => panic!("ended while {sync:?}"),
                        },
                    },
                };
                if let HostFrame::Welcome(_) = frame {
                    let attach = replica.attach();
                    named = attach.after.is_some();
                    let _ = connection.send(&ClientFrame::Attach(attach));
                }
                if let HostFrame::Attached(attached) = &frame {
                    // Otherwise the receipt that stops a second dispatch may be
                    // gone, and nobody knows what became of these.
                    if !named || attached.next == Next::Diverged {
                        unanswered.clear();
                    }
                    for command in &unanswered {
                        let _ = connection.send(&ClientFrame::Command(command.clone()));
                    }
                }
                replica.receive(frame.clone());
                let _ = tell.send(Seen::Changed(Box::new(replica.clone())));
                if let HostFrame::Result(result) = frame {
                    unanswered.retain(|command| command.id != result.command);
                    let _ = tell.send(Seen::Result(result));
                }
            }
        });
        Self {
            commands,
            actor,
            seen,
            results: Vec::new(),
            replica: None,
            end,
        }
    }

    /// Waits until this client shows what is asked for. A slow machine may take its time, but
    /// something new has to come every few seconds.
    pub async fn until(&mut self, what: &str, ready: impl Fn(&Replica, &[CommandResult]) -> bool) {
        let began = Instant::now();
        let mut news = 0;
        loop {
            if let Some(replica) = &self.replica
                && ready(replica, &self.results)
            {
                return;
            }
            let left = LONGEST.saturating_sub(began.elapsed());
            let Ok(seen) = timeout(QUIET.min(left), self.seen.recv()).await else {
                let how = match left > QUIET {
                    true => format!("nothing new came for {QUIET:?}"),
                    false => format!("it was not there after {LONGEST:?}, with news to the end"),
                };
                // It can be all of a long text.
                let what: String = what.chars().take(60).collect();
                let last = self.replica.as_ref().and_then(Replica::cursor);
                let last = last.map(|cursor| cursor.sequence);
                panic!(
                    "timed out waiting for: {what}: {how}. {news} changes came in {:?}, the last \
                     one at {last:?}",
                    began.elapsed(),
                );
            };
            news += 1;
            match seen.expect("the client has ended") {
                Seen::Changed(replica) => self.replica = Some(*replica),
                Seen::Result(result) => self.results.push(result),
            }
        }
    }

    /// Everything seen from now on until `ready`, in order.
    pub async fn watch(&mut self, ready: impl Fn(&Seen) -> bool) -> Vec<Seen> {
        let mut seen = Vec::new();
        while !seen.last().is_some_and(&ready) {
            let next = timeout(QUIET, self.seen.recv()).await;
            seen.push(next.expect("timed out").expect("the client has ended"));
        }
        seen
    }

    pub async fn until_text(&mut self, text: &str) {
        self.until(text, |replica, _| {
            *replica.sync() == Sync::Live
                && replica.state().items.iter().any(|item| item.text == text)
        })
        .await;
    }

    pub fn submit(&self, id: &str, text: &str) {
        let body = super::submit(text);
        self.commands.send(self.command(id, body)).unwrap();
    }

    pub fn command(&self, id: &str, body: CommandBody) -> Command {
        let replica = self.replica.as_ref().unwrap();
        made_from(replica, &self.actor, id, body)
    }
}

pub fn random_ids() -> Ids {
    Ids::new(|| {
        zrig_host::listen::random().unwrap().0[..16]
            .try_into()
            .unwrap()
    })
}

pub struct Running {
    pub server: Server<Run>,
    pub session: SessionId,
    /// The run that the provider's signals are about.
    run: u64,
    directory: PathBuf,
    pub effects: std::sync::mpsc::Receiver<Task>,
}

/// The hosts and clients of all tests in a file share one process, and a client takes
/// several files. A Mac allows a process only 256 unless it asks for more.
#[cfg(unix)]
fn allow_more_files() {
    use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
    const ENOUGH: u64 = 4096;
    let Rlimit { current, maximum } = getrlimit(Resource::Nofile);
    if current.is_some_and(|current| current < ENOUGH) {
        let current = Some(maximum.map_or(ENOUGH, |maximum| maximum.min(ENOUGH)));
        setrlimit(Resource::Nofile, Rlimit { current, maximum }).unwrap();
    }
}

pub async fn start(directory: &Path) -> Running {
    let (tell, effects) = std::sync::mpsc::channel();
    let tell = move |effect| {
        let _ = tell.send(effect);
    };
    start_with(directory, true, effects, tell).await
}

pub async fn start_with(
    directory: &Path,
    loopback: bool,
    effects: std::sync::mpsc::Receiver<Task>,
    on_effect: impl FnMut(Task) + Send + 'static,
) -> Running {
    start_limited(directory, loopback, effects, on_effect, Limits::default()).await
}

pub async fn start_limited(
    directory: &Path,
    loopback: bool,
    effects: std::sync::mpsc::Receiver<Task>,
    on_effect: impl FnMut(Task) + Send + 'static,
    limits: Limits,
) -> Running {
    #[cfg(unix)]
    allow_more_files();
    let mut disk = FsDisk::open(directory).unwrap();
    let events = stored_events(&mut disk).unwrap_or_default();
    let starts = events.iter().filter(|event| event.kind == "run.starting");
    let run = starts.count() as u64 + 1;
    let mut host: Host<Session, _> = Host::open(disk, random_ids(), limits, 1000).unwrap();
    if !host.knows(&actor("phone")) {
        let admit = Input::Admit {
            actor: actor("phone"),
            label: "phone".into(),
            can: vec![CommandKind::Submit, CommandKind::Decide],
            key: Some(KEY),
        };
        host.input(1000, admit).unwrap();
        host.commit().unwrap();
    }
    let label = "Fake provider".to_owned();
    host.input(
        1000,
        Input::Provider(Run::Start(Start {
            label,
            ..Start::default()
        })),
    )
    .unwrap();
    host.commit().unwrap();
    let session = host.session().clone();
    let server = Server::start(host, directory, loopback, on_effect)
        .await
        .unwrap();
    Running {
        server,
        session,
        run,
        directory: directory.to_owned(),
        effects,
    }
}

impl Running {
    pub fn provider(&self, signals: Vec<Signal>) {
        for signal in signals {
            let run = self.run;
            let signal = Run::Signal { run, signal };
            assert!(self.server.inputs().send(Input::Provider(signal)));
        }
    }

    /// A client of the same user on this machine.
    pub fn terminal(&self) -> Remote {
        Remote::attach(self.terminal_target(), self.session.clone())
    }

    pub fn terminal_target(&self) -> Target {
        Target::local(&self.directory).unwrap()
    }

    pub fn phone(&self) -> Remote {
        self.device("phone")
    }

    pub fn device(&self, name: &str) -> Remote {
        Remote::attach(self.loopback(name), self.session.clone())
    }

    pub fn loopback(&self, name: &str) -> Target {
        Target::Loopback {
            port: self.server.port().unwrap(),
            device: actor(name),
            key: KEY,
        }
    }
}

/// One connection to a phone, spoken frame by frame.
pub struct Wire {
    stream: TcpStream,
    decoder: Decoder,
}

impl Wire {
    fn new(stream: TcpStream) -> Self {
        Self {
            stream,
            decoder: Decoder::new(MAX_TO_CLIENT),
        }
    }

    /// Connects as the phone and authenticates.
    pub async fn phone(port: u16) -> Self {
        let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let mut wire = Self::new(stream);
        let nonce = zrig_host::listen::random().unwrap();
        let at = Endpoint::Loopback(port);
        let (auth, opening) = ClientAuth::open("phone".into(), KEY, nonce, at);
        wire.send(&[opening]).await;
        let challenge = wire.receive().await.unwrap();
        wire.send(&[auth.answer(&challenge).unwrap()]).await;
        wire
    }

    /// Accepts a phone, as a host that holds its key.
    pub async fn accept(listener: &TcpListener) -> Self {
        let port = listener.local_addr().unwrap().port();
        let (stream, _) = listener.accept().await.unwrap();
        let mut wire = Self::new(stream);
        let opening = wire.receive().await.unwrap();
        let random = [(); 2].map(|()| zrig_host::listen::random().unwrap());
        let at = Endpoint::Loopback(port);
        let (auth, challenge) = HostAuth::challenge(&opening, at, random, |_| Some(KEY)).unwrap();
        wire.send(&[challenge]).await;
        auth.verify(&wire.receive().await.unwrap()).unwrap();
        wire
    }

    /// Accepts anyone and proves nothing.
    pub async fn accept_unproven(listener: &TcpListener) -> Self {
        Self::new(listener.accept().await.unwrap().0)
    }

    /// Writes all of them at once.
    pub async fn send(&mut self, messages: &[impl serde::Serialize]) {
        let frames = messages.iter().flat_map(|message| {
            encode(&serde_json::to_vec(message).unwrap(), MAX_TO_CLIENT).unwrap()
        });
        let bytes: Vec<u8> = frames.collect();
        self.stream.write_all(&bytes).await.unwrap();
    }

    /// The next message, or `None` once the other side has closed.
    pub async fn receive<T: serde::de::DeserializeOwned>(&mut self) -> Option<T> {
        let mut buffer = [0; 4096];
        loop {
            if let Some(body) = self.decoder.next().unwrap() {
                return Some(serde_json::from_slice(&body).unwrap());
            }
            let read = timeout(Duration::from_secs(5), self.stream.read(&mut buffer));
            match read.await.expect("the other side is silent") {
                Ok(read) if read > 0 => self.decoder.push(&buffer[..read]),
                _ => return None,
            }
        }
    }
}
