//! Runs a [`Host`] for real: sockets on tokio, the host on its own thread.
//!
//! The host thread is the only one that touches the store, so a slow disk
//! never blocks the sockets, and a slow socket never blocks the host.

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::Path;
use std::sync::mpsc as std_mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, split};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{MissedTickBehavior, interval, sleep, timeout};
use zrig_client::auth::Key;
use zrig_client::frame::{Decoder, MAX_TO_CLIENT, encode};
use zrig_proto::{ActorId, CommandKind, HostFrame, Ping};
use zrig_store::Disk;

use crate::host::{ConnId, Host, HostError, Input, Logic};
use crate::listen::{Found, LOCAL_DEVICE, Local, Loopback, Pending};

/// Clients of one listener that may wait for a place or have yet to prove
/// themselves.
const AUTHENTICATING: usize = 16;
/// Places for clients that have proved themselves, for each listener.
const CONNECTIONS: usize = 64;
/// Inputs from the rest of the process that may wait for the host.
const WAITING: usize = 1024;
/// How long a client may take to read one frame.
const WRITE_TIMEOUT: Duration = Duration::from_secs(45);
/// How often a client is asked for a sign of life.
const PING_EVERY: Duration = Duration::from_secs(15);
/// How long a client may be silent.
const SILENCE: Duration = Duration::from_secs(45);
/// How long clients get to read why the host is stopping.
const STOP_TIMEOUT: Duration = Duration::from_secs(1);
/// Inputs that may share one commit.
const BATCH: usize = 256;

enum Message<P> {
    Connected {
        conn: ConnId,
        actor: ActorId,
        link: Link,
    },
    /// From a connection.
    Input(Input<P>),
    /// From [`Inputs`].
    Given(Input<P>),
    /// The connection's writer can take a frame.
    Writable(ConnId),
    Stop,
}

/// The host thread's side of one connection.
struct Link {
    /// Gone once `closed` has been handed over.
    frames: Option<mpsc::Sender<Vec<u8>>>,
    /// One permit lets the reader pass on one frame.
    reads: Arc<Semaphore>,
    writable: bool,
    owes_read: bool,
}

type Keys = Arc<Mutex<BTreeMap<ActorId, Key>>>;

/// A running host. Dropping it stops the listeners and the host.
pub struct Server<P> {
    inputs: Inputs<P>,
    listeners: Vec<JoinHandle<()>>,
    done: oneshot::Receiver<Result<(), HostError>>,
    port: Option<u16>,
    shown: Arc<Path>,
}

impl<P: Send + 'static> Server<P> {
    /// Listens in the session directory, and on 127.0.0.1 if `loopback` is
    /// set. `effects` runs on the host thread and must not block.
    pub async fn start<L, D>(
        mut host: Host<L, D>,
        directory: &Path,
        loopback: bool,
        effects: impl FnMut(L::Effect) + Send + 'static,
    ) -> io::Result<Self>
    where
        L: Logic<Provider = P> + Send + 'static,
        L::Effect: Send,
        D: Disk + Send + 'static,
    {
        let owner = ActorId::new(LOCAL_DEVICE).expect("the name is valid");
        if !host.knows(&owner) {
            let admit = Input::Admit {
                actor: owner,
                label: "This computer".into(),
                can: vec![
                    CommandKind::Submit,
                    CommandKind::Decide,
                    CommandKind::Interrupt,
                ],
                key: None,
            };
            let admitted = host.input(now(), admit).and_then(|()| host.commit());
            admitted.map_err(io::Error::other)?;
        }
        let (local, found) = Local::bind(directory, host.session())?;
        let shown = found.shown();
        let loopback = match loopback {
            true => Some(Loopback::bind().await?),
            false => None,
        };
        let port = loopback.as_ref().map(Loopback::port).transpose()?;
        let keys = Keys::default();
        #[cfg(windows)]
        let local_key = Some(local.key());
        #[cfg(not(windows))]
        let local_key = None;

        let (sender, received) = std_mpsc::channel();
        let waiting = Arc::new(Waiting {
            count: Mutex::new(Some(0)),
            changed: Condvar::new(),
        });
        let inputs = Inputs {
            inputs: sender,
            waiting: waiting.clone(),
        };
        let (finished, done) = oneshot::channel();
        let thread = Thread {
            _found: found,
            host,
            links: BTreeMap::new(),
            keys: keys.clone(),
            effects,
            waiting: waiting.clone(),
        };
        thread.publish_keys();
        std::thread::Builder::new()
            .name("zrig-host".into())
            .spawn(move || {
                let result = thread.run(&received);
                waiting.stop();
                let _ = finished.send(result);
            })?;

        let door = Door {
            inputs: inputs.inputs.clone(),
            keys,
            local_key,
            next: Arc::default(),
        };
        let mut listeners = vec![tokio::spawn(door.clone().admit_local(local))];
        if let Some(loopback) = loopback {
            listeners.push(tokio::spawn(door.admit_loopback(loopback)));
        }
        Ok(Self {
            inputs,
            listeners,
            done,
            port,
            shown,
        })
    }

    /// Where a client on this computer shows that it can write.
    pub(crate) fn shown(&self) -> Arc<Path> {
        self.shown.clone()
    }

    /// The loopback port, if there is one.
    pub fn port(&self) -> Option<u16> {
        self.port
    }

    /// A sender for provider events, admissions and revocations.
    pub fn inputs(&self) -> Inputs<P> {
        self.inputs.clone()
    }

    /// Waits until the host fails. The process must then exit.
    pub async fn failed(&mut self) -> HostError {
        match (&mut self.done).await {
            Ok(Err(error)) => error,
            _ => HostError::Failed,
        }
    }

    /// Tells every client, then stops.
    pub async fn stop(mut self) -> Result<(), HostError> {
        self.close_listeners();
        let _ = self.inputs.inputs.send(Message::Stop);
        (&mut self.done).await.unwrap_or(Err(HostError::Failed))
    }

    fn close_listeners(&mut self) {
        for listener in self.listeners.drain(..) {
            listener.abort();
        }
    }
}

impl<P> Drop for Server<P> {
    fn drop(&mut self) {
        for listener in &self.listeners {
            listener.abort();
        }
        let _ = self.inputs.inputs.send(Message::Stop);
    }
}

/// Where the rest of the process gives input to the host.
pub struct Inputs<P> {
    inputs: std_mpsc::Sender<Message<P>>,
    waiting: Arc<Waiting>,
}

impl<P> Clone for Inputs<P> {
    fn clone(&self) -> Self {
        Self {
            inputs: self.inputs.clone(),
            waiting: self.waiting.clone(),
        }
    }
}

impl<P> Inputs<P> {
    /// Blocks while too much input is waiting, so a provider that produces
    /// faster than the disk takes is slowed down. Do not call it from the
    /// `effects` callback, which runs on the thread that it would wait for.
    ///
    /// Returns false once the host has stopped.
    pub fn send(&self, input: Input<P>) -> bool {
        self.waiting.enter() && self.inputs.send(Message::Given(input)).is_ok()
    }
}

/// Counts what waits for the host. `None` once the host has stopped.
struct Waiting {
    count: Mutex<Option<usize>>,
    changed: Condvar,
}

impl Waiting {
    fn enter(&self) -> bool {
        let count = self.count.lock().expect("no holder panics");
        let full = |count: &mut Option<usize>| count.is_some_and(|count| count >= WAITING);
        let mut count = self
            .changed
            .wait_while(count, full)
            .expect("no holder panics");
        match count.as_mut() {
            Some(count) => {
                *count += 1;
                true
            }
            None => false,
        }
    }

    fn leave(&self) {
        if let Some(count) = self.count.lock().expect("no holder panics").as_mut() {
            *count -= 1;
        }
        self.changed.notify_one();
    }

    fn stop(&self) {
        *self.count.lock().expect("no holder panics") = None;
        self.changed.notify_all();
    }
}

struct Thread<L: Logic, D, F> {
    /// Above `host`, which holds the lock on the directory. Fields are dropped in
    /// this order, however the thread ends.
    _found: Found,
    host: Host<L, D>,
    links: BTreeMap<ConnId, Link>,
    keys: Keys,
    effects: F,
    waiting: Arc<Waiting>,
}

impl<L: Logic, D: Disk, F: FnMut(L::Effect)> Thread<L, D, F> {
    fn run(mut self, received: &std_mpsc::Receiver<Message<L::Provider>>) -> Result<(), HostError> {
        let mut stopping: Option<Instant> = None;
        // Effects of opening the session.
        self.release();
        loop {
            let first = match stopping {
                None => received.recv().ok(),
                Some(_) if self.links.is_empty() => return Ok(()),
                Some(end) => received
                    .recv_timeout(end.saturating_duration_since(Instant::now()))
                    .ok(),
            };
            let Some(first) = first else { return Ok(()) };
            let mut new_keys = false;
            for message in std::iter::once(first).chain(received.try_iter().take(BATCH - 1)) {
                match message {
                    Message::Connected { conn, actor, link } => {
                        self.links.insert(conn, link);
                        self.host.input(now(), Input::Connected { conn, actor })?;
                    }
                    Message::Writable(conn) => {
                        if let Some(link) = self.links.get_mut(&conn) {
                            link.writable = true;
                        }
                    }
                    Message::Input(input) => {
                        match &input {
                            Input::Disconnected { conn } => drop(self.links.remove(conn)),
                            Input::Frame { conn, .. } => {
                                if let Some(link) = self.links.get_mut(conn) {
                                    link.owes_read = true;
                                }
                            }
                            _ => {}
                        }
                        self.host.input(now(), input)?;
                    }
                    Message::Given(input) => {
                        self.waiting.leave();
                        new_keys |= matches!(input, Input::Admit { .. });
                        self.host.input(now(), input)?;
                    }
                    Message::Stop => {
                        stopping.get_or_insert_with(|| Instant::now() + STOP_TIMEOUT);
                        self.host.input(now(), Input::Stop)?;
                    }
                }
            }
            self.host.commit()?;
            if new_keys {
                self.publish_keys();
            }
            self.release();
        }
    }

    /// Hands out whatever is due after a commit.
    fn release(&mut self) {
        while let Some(effect) = self.host.next_effect() {
            (self.effects)(effect);
        }
        for (&conn, link) in &mut self.links {
            if link.writable
                && let Some(frame) = self.host.next_frame(conn)
            {
                link.writable = false;
                if let Some(frames) = &link.frames {
                    // Fails only if the connection has just ended.
                    let _ = frames.try_send(frame);
                }
                if self.host.has_closed(conn) {
                    link.frames = None;
                }
            }
            if link.owes_read && self.host.accepts_input(conn) {
                link.owes_read = false;
                link.reads.add_permits(1);
            }
        }
    }

    fn publish_keys(&self) {
        *self.keys.lock().expect("no holder panics") = self.host.keys().clone();
    }
}

fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

/// The clients of one listener that have no place yet, oldest first. A newer one
/// pushes out the oldest, so silent ones cannot keep the others out.
#[derive(Default)]
struct Newcomers(VecDeque<oneshot::Sender<()>>);

impl Newcomers {
    /// The result ends when the client has to go. Dropping it leaves the line.
    fn join(&mut self) -> oneshot::Receiver<()> {
        self.0.retain(|client| !client.is_closed());
        if self.0.len() >= AUTHENTICATING {
            self.0.pop_front();
        }
        let (stay, go) = oneshot::channel();
        self.0.push_back(stay);
        go
    }
}

/// Lets connections in.
struct Door<P> {
    inputs: std_mpsc::Sender<Message<P>>,
    keys: Keys,
    local_key: Option<Key>,
    next: Arc<Mutex<u64>>,
}

impl<P> Clone for Door<P> {
    fn clone(&self) -> Self {
        Self {
            inputs: self.inputs.clone(),
            keys: self.keys.clone(),
            local_key: self.local_key,
            next: self.next.clone(),
        }
    }
}

impl<P: Send + 'static> Door<P> {
    async fn admit_local(self, mut local: Local) {
        // Each listener has its own places, so devices on the loopback port
        // cannot keep a local client out.
        let places = Arc::new(Semaphore::new(CONNECTIONS));
        let mut newcomers = Newcomers::default();
        loop {
            match local.accept().await {
                Ok(pending) => self.admit(pending, newcomers.join(), &places, self.local_key),
                Err(_) => sleep(Duration::from_millis(100)).await,
            }
        }
    }

    async fn admit_loopback(self, loopback: Loopback) {
        let places = Arc::new(Semaphore::new(CONNECTIONS));
        let mut newcomers = Newcomers::default();
        loop {
            match loopback.accept().await {
                Ok(pending) => self.admit(pending, newcomers.join(), &places, None),
                Err(_) => sleep(Duration::from_millis(100)).await,
            }
        }
    }

    /// `local_key` is what the device `local` proves on this listener. Without
    /// one, a peer that claims to be `local` is a stranger.
    fn admit(
        &self,
        pending: Pending,
        mut go: oneshot::Receiver<()>,
        places: &Arc<Semaphore>,
        local_key: Option<Key>,
    ) {
        let door = self.clone();
        let places = places.clone();
        tokio::spawn(async move {
            let keys = door.keys.clone();
            let find = move |id: &str| match local_key {
                Some(key) if id == LOCAL_DEVICE => Some(key),
                _ => keys
                    .lock()
                    .expect("no holder panics")
                    .get(&ActorId::new(id).ok()?)
                    .copied(),
            };
            let proved = async {
                let peer = pending.authenticate(find).await.ok()?;
                Some((peer, places.acquire_owned().await.ok()?))
            };
            let proved = tokio::select! {
                proved = proved => proved,
                _ = &mut go => None,
            };
            // The place is held until the connection has ended.
            let Some((peer, _place)) = proved else {
                return;
            };
            drop(go);
            let Ok(actor) = ActorId::new(peer.device_id) else {
                return;
            };
            let conn = {
                let mut next = door.next.lock().expect("no holder panics");
                *next += 1;
                ConnId(*next)
            };
            let (frames, to_write) = mpsc::channel(1);
            let reads = Arc::new(Semaphore::new(1));
            let link = Link {
                frames: Some(frames),
                reads: reads.clone(),
                writable: true,
                owes_read: false,
            };
            if door
                .inputs
                .send(Message::Connected { conn, actor, link })
                .is_err()
            {
                return;
            }
            let (mut from, mut to) = split(peer.stream);
            // Either side ending ends the connection.
            tokio::select! {
                () = read(&mut from, peer.decoder, conn, reads, &door.inputs) => {}
                () = write(&mut to, to_write, conn, &door.inputs) => {}
            }
            // Closing a TCP connection with input still unread can destroy the
            // last frame on its way to the client.
            let _ = timeout(STOP_TIMEOUT, async {
                to.shutdown().await?;
                tokio::io::copy(&mut from, &mut tokio::io::sink()).await
            })
            .await;
            let _ = door
                .inputs
                .send(Message::Input(Input::Disconnected { conn }));
        });
    }
}

/// Passes on one frame at a time, so a client cannot fill the host's queue.
async fn read<P>(
    from: &mut (impl AsyncRead + Unpin),
    mut decoder: Decoder,
    conn: ConnId,
    reads: Arc<Semaphore>,
    inputs: &std_mpsc::Sender<Message<P>>,
) {
    let mut buffer = vec![0; 16 * 1024];
    let mut may_read = false;
    loop {
        if !may_read {
            let Ok(permit) = reads.acquire().await else {
                return;
            };
            permit.forget();
            may_read = true;
        }
        match decoder.next() {
            Ok(Some(body)) => {
                may_read = false;
                if inputs
                    .send(Message::Input(Input::Frame { conn, body }))
                    .is_err()
                {
                    return;
                }
            }
            Ok(None) => match timeout(SILENCE, from.read(&mut buffer)).await {
                Ok(Ok(read)) if read > 0 => decoder.push(&buffer[..read]),
                _ => return,
            },
            Err(_) => return,
        }
    }
}

/// Writes frames, and a ping from time to time. `welcome` comes before any ping.
async fn write<P>(
    to: &mut (impl AsyncWrite + Unpin),
    mut frames: mpsc::Receiver<Vec<u8>>,
    conn: ConnId,
    inputs: &std_mpsc::Sender<Message<P>>,
) {
    let mut pings = interval(PING_EVERY);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut sent_pings = None;
    loop {
        let (body, from_host) = tokio::select! {
            body = frames.recv() => match body {
                Some(body) => (body, true),
                // The host thread has dropped its side.
                None => return,
            },
            _ = pings.tick(), if sent_pings.is_some() => {
                // `closed` was the last frame.
                if frames.is_closed() {
                    continue;
                }
                let n = sent_pings.unwrap_or(0) + 1;
                sent_pings = Some(n);
                let ping = HostFrame::Ping(Ping { n });
                (serde_json::to_vec(&ping).expect("a frame has string keys"), false)
            }
        };
        if sent_pings.is_none() {
            sent_pings = Some(0);
            pings.reset();
        }
        let Ok(frame) = encode(&body, MAX_TO_CLIENT) else {
            return;
        };
        let sent = timeout(WRITE_TIMEOUT, async {
            to.write_all(&frame).await?;
            to.flush().await
        });
        if !matches!(sent.await, Ok(Ok(()))) {
            return;
        }
        if from_host && inputs.send(Message::Writable(conn)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{DuplexStream, duplex};
    use tokio::time::Instant;

    const CONN: ConnId = ConnId(1);

    async fn frame(from: &mut DuplexStream) -> HostFrame {
        let len = from.read_u32().await.unwrap();
        let mut body = vec![0; len as usize];
        from.read_exact(&mut body).await.unwrap();
        serde_json::from_slice(&body).unwrap()
    }

    /// RIG-AUTH-004.
    #[test]
    fn only_clients_that_still_wait_are_counted() {
        let mut newcomers = Newcomers::default();
        let mut slow = newcomers.join();
        for _ in 0..40 {
            drop(newcomers.join());
        }
        let empty = Err(oneshot::error::TryRecvError::Empty);
        assert_eq!(slow.try_recv(), empty);
        let mut others: Vec<_> = (1..AUTHENTICATING).map(|_| newcomers.join()).collect();
        assert_eq!(slow.try_recv(), empty);
        let _newest = newcomers.join();
        assert_ne!(slow.try_recv(), empty);
        assert_eq!(others[0].try_recv(), empty);
    }

    /// RIG-SES-002: a client that vanished without a word does not hold its
    /// connection for ever, and one that says anything keeps it.
    #[tokio::test(start_paused = true)]
    async fn a_silent_client_is_let_go() {
        let (mut client, mut host) = duplex(1024);
        let (inputs, received) = std_mpsc::channel::<Message<()>>();
        let start = Instant::now();
        let reads = Arc::new(Semaphore::new(9));
        let reading = tokio::spawn(async move {
            read(&mut host, Decoder::new(1024), CONN, reads, &inputs).await;
            start.elapsed()
        });
        for _ in 0..3 {
            sleep(Duration::from_secs(40)).await;
            client
                .write_all(&encode(b"{}", 1024).unwrap())
                .await
                .unwrap();
        }
        let ended = reading.await.unwrap().as_secs();
        assert_eq!(ended, 3 * 40 + 45);
        assert_eq!(received.iter().count(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_client_is_asked_for_a_sign_of_life_after_its_welcome() {
        let (mut client, mut host) = duplex(1024);
        let (inputs, received) = std_mpsc::channel::<Message<()>>();
        let (frames, to_write) = mpsc::channel(1);
        let writing = tokio::spawn(async move {
            write(&mut host, to_write, CONN, &inputs).await;
        });
        let welcome = HostFrame::Welcome(zrig_proto::Welcome {
            schema: 0,
            actor: ActorId::new("phone").unwrap(),
        });
        // However long the client takes to say hello, `welcome` is the first.
        sleep(Duration::from_secs(100)).await;
        let body = serde_json::to_vec(&welcome).unwrap();
        frames.send(body.clone()).await.unwrap();
        assert_eq!(frame(&mut client).await, welcome);
        let start = Instant::now();
        for n in 1..4 {
            // A client that is busy reading is asked too.
            sleep(Duration::from_secs(10)).await;
            frames.send(body.clone()).await.unwrap();
            assert_eq!(frame(&mut client).await, welcome);
            assert_eq!(frame(&mut client).await, HostFrame::Ping(Ping { n }));
            assert_eq!(start.elapsed().as_secs(), 15 * n);
        }
        // Nothing follows the last frame.
        frames.send(body).await.unwrap();
        drop(frames);
        assert_eq!(frame(&mut client).await, welcome);
        writing.await.unwrap();
        assert_eq!(client.read(&mut [0]).await.unwrap(), 0);
        // Each frame makes room for one more. After a ping the host would send
        // one too many, and it would be lost.
        assert_eq!(received.iter().count(), 5);
    }
}
