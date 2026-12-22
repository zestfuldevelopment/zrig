//! The simulated world: one host, one disk, one provider and several clients,
//! run from a single seed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Debug, Write};

use crate::check::{Case, Checker, View, Violation};
use crate::disk::{Disk, IoError};
use crate::fact::{Entry, Fact, Op};
use crate::ports::{Conn, Device, Fatal, Host, Ports, Step, ToClient, ToHost};
use crate::rng::Rng;
use crate::standin::OWNER;
use zrig_provider_fake::{
    Action, AskKind, Call, Emitted, FakeProvider, Micros, OnInterrupt, Op as ProviderOp, Script,
    Step as Beat, Unanswered,
};

const MS: Micros = 1_000;
/// An acknowledgement that takes this long lets other work overtake it.
const SLOW_ACK: Micros = 10 * MS;
/// How long the world runs without faults before it is judged.
const SETTLE: Micros = 400 * MS;
/// A run that needs more steps than this is feeding on itself.
const MAX_HANDLED: u64 = 500_000;
/// Messages the transport holds for a client that is not reading.
const TRANSPORT_BUFFER: usize = 8;

macro_rules! faults {
    ($($name:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Fault { $($name),* }
        impl Fault {
            pub const ALL: &'static [Fault] = &[$(Fault::$name),*];
        }
    };
}

faults! {
    // Between client and host
    MessageDropped, MessageDuplicated, MessageReordered, MessageDelayed,
    Disconnected, ClientStalled,
    // Storage
    WriteFailed, SyncFailed,
    // The host process stops at this point
    KillBeforeWrite, KillDuringWrite, KillAfterWrite,
    KillBeforeSync, KillAfterSync,
    KillBeforeSend, KillAfterSend,
    KillBeforeStart, KillAfterStart,
    KillBeforeDispatch, KillAfterDispatch,
    PowerLost, PowerLostWhileDown, UnsyncedDataLost,
    // Provider
    RepeatedOutput, MalformedOutput, ProviderExited,
    InterruptIgnored, InterruptSlow, LateOutput, RequestRevised, StaleRunOutput,
    // Clients
    RevocationSent, DeviceRevoked, RevokedDeviceReturned, CommandRetried, CommandIdReused, StaleDecision,
}

pub type Counts = BTreeMap<Fault, u64>;

/// Bugs planted in the simulated client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientPlant {
    ApplyDuplicates,
    IgnoreGaps,
}

#[derive(Debug)]
pub struct Outcome {
    pub violation: Option<Violation>,
    pub faults: Counts,
    pub cases: BTreeMap<Case, u64>,
    /// Hash of every line of the run log.
    pub digest: u64,
    /// The run log, if it was asked for.
    pub log: String,
    pub events: usize,
}

#[derive(Debug)]
struct Trace {
    now: Micros,
    digest: u64,
    keep: bool,
    text: String,
    line: String,
}

impl Trace {
    fn put(&mut self, what: &str, detail: &dyn Debug) {
        self.line.clear();
        let _ = writeln!(self.line, "{} {what} {detail:?}", self.now);
        for b in self.line.bytes() {
            self.digest = (self.digest ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
        }
        if self.keep {
            self.text.push_str(&self.line);
        }
    }
}

/// Which faults this seed uses, as percentages. Each seed gets its own mix, so
/// rare combinations are not drowned out by common ones.
#[derive(Debug)]
struct Mix {
    drop: u64,
    duplicate: u64,
    reorder: u64,
    delay: u64,
    disconnect: u64,
    stall: u64,
    write_fail: u64,
    sync_fail: u64,
    kill: u64,
    power: u64,
    revoke: u64,
}

impl Mix {
    fn new(rng: &mut Rng) -> Self {
        let mut some = |max: u64| {
            if rng.chance(50) {
                rng.range(1, max + 1)
            } else {
                0
            }
        };
        Self {
            drop: some(10),
            duplicate: some(15),
            reorder: some(15),
            delay: some(15),
            disconnect: some(10),
            stall: some(15),
            write_fail: some(3),
            sync_fail: some(4),
            kill: some(3),
            power: some(80),
            revoke: some(10),
        }
    }
}

/// The host's side of the world. Implements [`Ports`].
struct Io<H> {
    trace: Trace,
    ids: Rng,
    rng: Rng,
    mix: Mix,
    faults_on: bool,
    counts: Counts,
    disk: Disk,
    checker: Checker,
    dead: bool,
    devices: BTreeMap<Conn, Device>,
    /// Connections whose client is not reading, with what they are owed.
    stalled: BTreeMap<Conn, Vec<ToClient>>,
    sent: Vec<(Conn, ToClient)>,
    closed: Vec<Conn>,
    started: Vec<u64>,
    calls: Vec<(u64, Call)>,
    host: std::marker::PhantomData<H>,
}

impl<H: Host> Io<H> {
    fn hit(&mut self, fault: Fault) {
        *self.counts.entry(fault).or_default() += 1;
        self.trace.put("fault", &fault);
    }

    fn roll(&mut self, percent: u64) -> bool {
        self.faults_on && self.rng.chance(percent)
    }

    /// The host may be killed here. Returns true if it is no longer running.
    fn point(&mut self, fault: Fault) -> bool {
        if !self.dead && self.roll(self.mix.kill) {
            self.hit(fault);
            self.die();
        }
        self.dead
    }

    fn die(&mut self) {
        self.dead = true;
        if self.roll(self.mix.power) {
            self.hit(Fault::PowerLost);
            self.lose_power();
        }
    }

    fn lose_power(&mut self) {
        let unsynced = self.disk.read() != self.disk.durable();
        self.checker.on_power_cut(unsynced);
        if self.disk.power_loss(&mut self.rng) {
            self.hit(Fault::UnsyncedDataLost);
        }
        self.observe();
    }

    fn observe(&mut self) {
        let before = self.checker.revocations();
        self.checker.on_durable(H::decode(self.disk.durable()));
        for _ in before..self.checker.revocations() {
            self.hit(Fault::DeviceRevoked);
        }
    }
}

impl<H: Host> Ports for Io<H> {
    fn now(&self) -> Micros {
        self.trace.now
    }

    fn random(&mut self) -> u64 {
        self.ids.draw()
    }

    fn log_read(&mut self) -> Vec<u8> {
        self.disk.read().to_vec()
    }

    fn log_write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), IoError> {
        if self.point(Fault::KillBeforeWrite) {
            return Err(IoError);
        }
        let part = self.rng.range(0, bytes.len() as u64) as usize;
        if self.roll(self.mix.kill) {
            self.hit(Fault::KillDuringWrite);
            self.disk.write(offset, &bytes[..part]);
            self.die();
            return Err(IoError);
        }
        if self.roll(self.mix.write_fail) {
            self.hit(Fault::WriteFailed);
            self.disk.write(offset, &bytes[..part]);
            return Err(IoError);
        }
        self.disk.write(offset, bytes);
        self.trace.put("write", &(offset, bytes.len()));
        if self.point(Fault::KillAfterWrite) {
            return Err(IoError);
        }
        Ok(())
    }

    fn log_truncate(&mut self, len: usize) -> Result<(), IoError> {
        if self.dead {
            return Err(IoError);
        }
        self.disk.truncate(len);
        self.trace.put("truncate", &len);
        Ok(())
    }

    fn log_sync(&mut self) -> Result<(), IoError> {
        if self.point(Fault::KillBeforeSync) {
            return Err(IoError);
        }
        if self.roll(self.mix.sync_fail) {
            self.hit(Fault::SyncFailed);
            self.disk.fail_sync();
            return Err(IoError);
        }
        self.disk.sync();
        self.observe();
        self.trace.put("sync", &self.checker.durable().len());
        if self.point(Fault::KillAfterSync) {
            return Err(IoError);
        }
        Ok(())
    }

    fn can_send(&self, conn: Conn) -> bool {
        let full = |owed: &Vec<ToClient>| owed.len() >= TRANSPORT_BUFFER;
        !self.dead && !self.stalled.get(&conn).is_some_and(full)
    }

    fn send(&mut self, conn: Conn, message: ToClient) {
        if self.point(Fault::KillBeforeSend) {
            return;
        }
        if let Some(device) = self.devices.get(&conn) {
            self.trace.put("send", &(device, &message));
            self.checker.on_send(*device, &message);
        }
        match self.stalled.get_mut(&conn) {
            Some(owed) => owed.push(message),
            None => self.sent.push((conn, message)),
        }
        self.point(Fault::KillAfterSend);
    }

    fn close(&mut self, conn: Conn) {
        if !self.dead {
            self.trace.put("close", &conn);
            self.closed.push(conn);
        }
    }

    fn start_run(&mut self, run: u64) {
        if !self.point(Fault::KillBeforeStart) {
            self.trace.put("start-run", &run);
            self.checker.on_start(run);
            self.started.push(run);
            self.point(Fault::KillAfterStart);
        }
    }

    fn dispatch(&mut self, run: u64, call: Call) {
        if !self.point(Fault::KillBeforeDispatch) {
            self.trace.put("dispatch", &(run, &call));
            self.checker.on_dispatch(run, &call);
            self.calls.push((run, call));
            self.point(Fault::KillAfterDispatch);
        }
    }
}

#[derive(Debug)]
struct Client {
    device: Device,
    conn: Option<Conn>,
    connecting: bool,
    view: Vec<Entry>,
    unanswered: BTreeMap<u64, Op>,
    /// The view length at which it last asked for a missing event, so that one
    /// gap causes one request however many events arrive beyond it.
    asked_at: Option<usize>,
    /// Commands sent before, for retries after the answer arrived.
    history: Vec<(u64, Op)>,
}

#[derive(Debug)]
enum Event {
    Tick,
    Act(usize),
    /// Reconnect, resume and retry whatever is unanswered.
    Refresh(usize),
    Connect(usize),
    ToHost(Conn, ToHost),
    ToClient(Conn, ToClient),
    Cut(Conn),
    Unstall(Conn),
    HostSeesCut(Conn),
    Reopen,
    ToProvider(u64, Call),
    Wake(u64),
    FromProvider(u64, Emitted),
    KillRun(u64),
}

struct World<H: Host> {
    config: H::Config,
    plant: Option<ClientPlant>,
    io: Io<H>,
    host: Option<H>,
    rng: Rng,
    horizon: Micros,
    queue: BTreeMap<(Micros, u64), Event>,
    next_event: u64,
    next_conn: Conn,
    clients: Vec<Client>,
    runs: BTreeMap<u64, FakeProvider>,
    on_interrupt: BTreeMap<u64, OnInterrupt>,
    /// Last delivery time per ordered link, to keep it ordered.
    links: BTreeMap<(u8, u64), Micros>,
}

/// Run one seed to completion.
pub fn run<H: Host>(
    seed: u64,
    config: &H::Config,
    plant: Option<ClientPlant>,
    keep_log: bool,
) -> Outcome {
    let root = Rng::new(seed);
    let mut rng = root.fork(1);
    let horizon = rng.range(100, 500) * MS;
    let count = rng.range(2, 5);
    let clients = (0..count).map(|device| Client {
        device,
        conn: None,
        connecting: false,
        view: vec![],
        unanswered: BTreeMap::new(),
        asked_at: None,
        history: vec![],
    });
    let mut world = World::<H> {
        config: config.clone(),
        plant,
        io: Io {
            trace: Trace {
                now: 0,
                digest: 0xCBF2_9CE4_8422_2325,
                keep: keep_log,
                text: String::new(),
                line: String::new(),
            },
            ids: root.fork(2),
            rng: root.fork(3),
            mix: Mix::new(&mut root.fork(4)),
            faults_on: true,
            counts: Counts::new(),
            disk: Disk::default(),
            checker: Checker::default(),
            dead: false,
            devices: BTreeMap::new(),
            stalled: BTreeMap::new(),
            sent: vec![],
            closed: vec![],
            started: vec![],
            calls: vec![],
            host: std::marker::PhantomData,
        },
        host: None,
        rng,
        horizon,
        queue: BTreeMap::new(),
        next_event: 0,
        next_conn: 1,
        clients: clients.collect(),
        runs: BTreeMap::new(),
        on_interrupt: BTreeMap::new(),
        links: BTreeMap::new(),
    };
    world.play(seed);
    let io = world.io;
    Outcome {
        violation: io.checker.violation().cloned(),
        cases: io.checker.cases().clone(),
        faults: io.counts,
        digest: io.trace.digest,
        log: io.trace.text,
        events: io.checker.durable().len(),
    }
}

impl<H: Host> World<H> {
    fn play(&mut self, seed: u64) {
        self.io.trace.put("seed", &seed);
        self.at(0, Event::Reopen);
        self.at(MS, Event::Tick);
        for i in 0..self.clients.len() {
            self.after(1, 5 * MS, Event::Connect(i));
            self.after(5 * MS, 20 * MS, Event::Act(i));
            self.after(5 * MS, 20 * MS, Event::Refresh(i));
        }
        let end = self.horizon + SETTLE;
        let mut handled = 0;
        while let Some(((now, _), event)) = self.queue.pop_first() {
            handled += 1;
            if handled > MAX_HANDLED {
                self.io.checker.stuck(handled);
            }
            if now > end || self.io.checker.violation().is_some() {
                break;
            }
            self.io.trace.now = now;
            self.io.faults_on = now < self.horizon;
            self.handle(event);
        }
        let views: Vec<View> = self
            .clients
            .iter()
            .map(|c| View {
                device: c.device,
                entries: &c.view,
                unanswered: c.unanswered.len(),
            })
            .collect();
        self.io.checker.finish(&views);
        if let Some(violation) = self.io.checker.violation() {
            self.io.trace.put("violation", violation);
        }
    }

    fn now(&self) -> Micros {
        self.io.trace.now
    }

    fn at(&mut self, time: Micros, event: Event) {
        // The counter keeps keys unique. Its high bits are random, so events
        // due at the same time run in an order chosen by the seed.
        let tie = (self.rng.draw() << 32) | self.next_event;
        self.next_event += 1;
        self.queue.insert((time, tie), event);
    }

    fn after(&mut self, lo: Micros, hi: Micros, event: Event) {
        let time = self.now() + self.rng.range(lo, hi);
        self.at(time, event);
    }

    /// Deliver in order on `link`.
    fn ordered(&mut self, link: (u8, u64), hi: Micros, event: Event) {
        let due = self.now() + self.rng.range(20, hi);
        let last = self.links.get(&link).map_or(0, |t| t + 1);
        let time = due.max(last);
        self.links.insert(link, time);
        self.at(time, event);
    }

    /// Deliver between client and host, with network faults.
    fn network(&mut self, link: (u8, Conn), event: Event, copy: Event) {
        if self.io.roll(self.io.mix.drop) {
            return self.io.hit(Fault::MessageDropped);
        }
        if self.io.roll(self.io.mix.duplicate) {
            self.io.hit(Fault::MessageDuplicated);
            self.after(20, 5 * MS, copy);
        }
        if self.io.roll(self.io.mix.reorder) {
            self.io.hit(Fault::MessageReordered);
            return self.after(20, 3 * MS, event);
        }
        if self.io.roll(self.io.mix.delay) {
            self.io.hit(Fault::MessageDelayed);
            return self.ordered(link, 30 * MS, event);
        }
        self.ordered(link, 500, event);
    }

    /// Call the host, then act on what it did. Handles its death.
    fn host(&mut self, call: impl FnOnce(&mut H, &mut Io<H>) -> Step) {
        let Some(mut host) = self.host.take() else {
            return;
        };
        let result = call(&mut host, &mut self.io);
        self.settle_host(result.map(|()| host));
    }

    fn settle_host(&mut self, result: Result<H, Fatal>) {
        for run in std::mem::take(&mut self.io.started) {
            let script = self.script();
            self.on_interrupt.insert(run, script.on_interrupt);
            self.runs.insert(run, FakeProvider::new(script));
        }
        for (run, call) in std::mem::take(&mut self.io.calls) {
            self.ordered((2, run), 500, Event::ToProvider(run, call));
        }
        for (conn, message) in std::mem::take(&mut self.io.sent) {
            let copy = Event::ToClient(conn, message.clone());
            self.network((1, conn), Event::ToClient(conn, message), copy);
        }
        for conn in std::mem::take(&mut self.io.closed) {
            self.io.stalled.remove(&conn);
            self.io.devices.remove(&conn);
            self.ordered((1, conn), 500, Event::Cut(conn));
        }
        match result {
            Ok(host) if !self.io.dead => self.host = Some(host),
            _ => self.host_exited(),
        }
    }

    fn host_exited(&mut self) {
        self.io.trace.put("host-exit", &());
        self.io.dead = false;
        self.io.checker.on_host_exit();
        for conn in std::mem::take(&mut self.io.devices).into_keys() {
            self.io.stalled.remove(&conn);
            self.ordered((1, conn), 500, Event::Cut(conn));
        }
        // The provider runs on for a moment, as an orphan would.
        let runs: Vec<u64> = self.runs.keys().copied().collect();
        for run in runs {
            self.after(0, 3 * MS, Event::KillRun(run));
        }
        if self.io.roll(self.io.mix.power / 4) {
            self.io.hit(Fault::PowerLostWhileDown);
            self.io.lose_power();
        }
        self.after(MS, 20 * MS, Event::Reopen);
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Tick => {
                self.host(|h, io| h.tick(io));
                self.at(self.now() + 4 * MS, Event::Tick);
            }
            Event::Reopen => {
                let result = H::open(&self.config, &mut self.io);
                self.io.trace.put("open", &result.is_ok());
                self.settle_host(result);
            }
            Event::Connect(i) => self.connect(i),
            Event::Act(i) => {
                self.act(i);
                if self.now() < self.horizon {
                    self.after(2 * MS, 25 * MS, Event::Act(i));
                }
            }
            Event::Refresh(i) => {
                self.refresh(i);
                self.after(15 * MS, 25 * MS, Event::Refresh(i));
            }
            Event::ToHost(conn, message) => {
                if self.io.devices.contains_key(&conn) {
                    self.io.trace.put("host-reads", &(conn, &message));
                    self.host(|h, io| h.message(io, conn, message));
                }
            }
            Event::ToClient(conn, message) => self.client_reads(conn, message),
            Event::Cut(conn) => {
                let client = self.clients.iter().position(|c| c.conn == Some(conn));
                if let Some(i) = client {
                    self.clients[i].conn = None;
                    self.reconnect(i);
                }
                // The host may notice much later than the client.
                self.after(20, 10 * MS, Event::HostSeesCut(conn));
            }
            Event::HostSeesCut(conn) => {
                self.io.stalled.remove(&conn);
                if self.io.devices.remove(&conn).is_some()
                    && let Some(host) = &mut self.host
                {
                    host.closed(conn);
                }
            }
            Event::Unstall(conn) => {
                for message in self.io.stalled.remove(&conn).unwrap_or_default() {
                    self.ordered((1, conn), 500, Event::ToClient(conn, message));
                }
                if self.io.devices.contains_key(&conn) {
                    self.host(|h, io| h.writable(io, conn));
                }
            }
            Event::ToProvider(run, call) => {
                let now = self.now();
                if let Some(provider) = self.runs.get_mut(&run)
                    && provider.call(now, call.clone())
                {
                    self.io.trace.put("provider-reads", &(run, &call));
                    self.io.checker.on_receive(&call);
                    if call.op == ProviderOp::Interrupt {
                        match self.on_interrupt.get(&run) {
                            Some(OnInterrupt::Ignore) => self.io.hit(Fault::InterruptIgnored),
                            Some(OnInterrupt::Ack {
                                after: SLOW_ACK.., ..
                            }) => self.io.hit(Fault::InterruptSlow),
                            _ => {}
                        }
                    }
                    self.wake(run);
                }
            }
            Event::Wake(run) => {
                let now = self.now();
                let Some(provider) = self.runs.get_mut(&run) else {
                    return;
                };
                for emitted in provider.poll(now) {
                    self.io.checker.on_produce(run, &emitted);
                    self.ordered((3, run), 400, Event::FromProvider(run, emitted));
                }
                self.wake(run);
            }
            Event::FromProvider(run, emitted) => {
                self.count_output(run, &emitted);
                if self.host.is_some() {
                    self.io.trace.put("provider-says", &(run, &emitted));
                    self.io.checker.on_hand(run, &emitted);
                    self.host(|h, io| h.provider(io, run, emitted));
                }
            }
            Event::KillRun(run) => {
                if let Some(provider) = self.runs.get_mut(&run) {
                    provider.kill();
                }
            }
        }
    }

    fn wake(&mut self, run: u64) {
        let now = self.now();
        if let Some(at) = self.runs.get(&run).and_then(|p| p.next_wake(now)) {
            self.at(at.max(now), Event::Wake(run));
        }
    }

    fn count_output(&mut self, run: u64, emitted: &Emitted) {
        use zrig_provider_fake::Output;
        if self.runs.get(&run).is_some_and(|p| p.has_exited())
            && emitted.output != Output::Exited
            && self.host.is_some()
        {
            self.io.hit(Fault::StaleRunOutput);
        }
        match &emitted.output {
            Output::Malformed(_) => self.io.hit(Fault::MalformedOutput),
            Output::Exited => self.io.hit(Fault::ProviderExited),
            Output::Request { revision: 2.., .. } => self.io.hit(Fault::RequestRevised),
            Output::Text { text, .. } if text == "late" => self.io.hit(Fault::LateOutput),
            Output::Text { text, .. } if text == "again" => self.io.hit(Fault::RepeatedOutput),
            _ => {}
        }
    }

    fn script(&mut self) -> Script {
        let rng = &mut self.rng;
        let mut steps = Vec::new();
        let mut beat = |rng: &mut Rng, action| {
            let delay = rng.range(50, 3 * MS);
            steps.push(Beat { delay, action });
        };
        for _ in 0..rng.range(2, 9) {
            match rng.range(0, 20) {
                0..8 => beat(rng, Action::Text("text".into())),
                8..10 => {
                    beat(rng, Action::ToolStart("tool".into()));
                    let ok = rng.chance(70);
                    beat(rng, Action::ToolEnd { ok });
                }
                10..15 => {
                    let kind = match rng.range(0, 4) {
                        0..2 => AskKind::Approval,
                        2 => AskKind::Question,
                        _ => AskKind::Secret,
                    };
                    let unanswered = match rng.range(0, 10) {
                        0..3 => Some(Unanswered::Revise),
                        3 => Some(Unanswered::EndTurn),
                        4 => Some(Unanswered::Exit),
                        _ => None,
                    };
                    let unanswered = unanswered.map(|what| (rng.range(MS, 20 * MS), what));
                    let options = vec!["yes".into(), "no".into()];
                    beat(
                        rng,
                        Action::Ask {
                            kind,
                            options,
                            unanswered,
                        },
                    );
                }
                15..18 => {
                    beat(rng, Action::Text("again".into()));
                    beat(rng, Action::RepeatLast);
                }
                18 => beat(rng, Action::Malformed(vec![0xFF, 0x00])),
                _ => {
                    beat(rng, Action::Exit);
                    break;
                }
            }
        }
        let on_interrupt = if rng.chance(20) {
            OnInterrupt::Ignore
        } else {
            let slow = rng.chance(30);
            let after = if slow {
                rng.range(SLOW_ACK, 40 * MS)
            } else {
                rng.range(50, MS)
            };
            let late = rng.range(0, 4) as u8;
            OnInterrupt::Ack { after, late }
        };
        Script {
            steps,
            on_interrupt,
        }
    }

    fn reconnect(&mut self, i: usize) {
        if !self.clients[i].connecting {
            self.clients[i].connecting = true;
            self.after(100, 15 * MS, Event::Connect(i));
        }
    }

    fn connect(&mut self, i: usize) {
        self.clients[i].connecting = false;
        if self.host.is_none() {
            return self.reconnect(i);
        }
        let conn = self.next_conn;
        self.next_conn += 1;
        let device = self.clients[i].device;
        self.clients[i].conn = Some(conn);
        self.io.devices.insert(conn, device);
        self.io.trace.put("connect", &(device, conn));
        if self.is_revoked(device) {
            self.io.hit(Fault::RevokedDeviceReturned);
        }
        self.host(|h, io| h.connect(io, conn, device));
        self.refresh(i);
    }

    fn is_revoked(&self, device: Device) -> bool {
        let durable = self.io.checker.durable().iter();
        durable
            .rev()
            .any(|(_, f)| matches!(f, Fact::Revoked { device: d, .. } if *d == device))
    }

    fn refresh(&mut self, i: usize) {
        if self.clients[i].conn.is_none() {
            return self.reconnect(i);
        }
        self.resume(i);
        let unanswered: Vec<(u64, Op)> = self.clients[i]
            .unanswered
            .iter()
            .map(|(cmd, op)| (*cmd, *op))
            .collect();
        for (cmd, op) in unanswered {
            self.io.hit(Fault::CommandRetried);
            self.submit(i, cmd, op);
        }
    }

    fn resume(&mut self, i: usize) {
        self.clients[i].asked_at = Some(self.clients[i].view.len());
        let view = &self.clients[i].view;
        let seq = view.len() as u64;
        let id = view.last().map_or(0, |(id, _)| *id);
        self.client_sends(i, ToHost::Resume { seq, id });
    }

    fn submit(&mut self, i: usize, cmd: u64, op: Op) {
        self.io.checker.on_submit(self.clients[i].device, cmd, op);
        self.client_sends(i, ToHost::Command { cmd, op });
    }

    fn client_sends(&mut self, i: usize, message: ToHost) {
        if let Some(conn) = self.clients[i].conn {
            let copy = Event::ToHost(conn, message.clone());
            self.network((0, conn), Event::ToHost(conn, message), copy);
        }
    }

    fn client_reads(&mut self, conn: Conn, message: ToClient) {
        let Some(i) = self.clients.iter().position(|c| c.conn == Some(conn)) else {
            return;
        };
        let plant = self.plant;
        let client = &mut self.clients[i];
        self.io
            .trace
            .put("client-reads", &(client.device, &message));
        match message {
            ToClient::Reset => client.view.clear(),
            ToClient::Result { cmd, outcome } => {
                if client.unanswered.remove(&cmd).is_some() {
                    self.io.checker.on_answer(client.device, cmd, outcome);
                }
            }
            ToClient::Event { seq, id, fact } => {
                let have = client.view.len() as u64;
                let apply = seq == have + 1
                    || (seq <= have && plant == Some(ClientPlant::ApplyDuplicates))
                    || (seq > have + 1 && plant == Some(ClientPlant::IgnoreGaps));
                if apply {
                    let at = client.view.len();
                    client.view.push((id, fact));
                    self.io.checker.on_apply(client.device, at, &(id, fact));
                } else if seq > have + 1 && client.asked_at != Some(client.view.len()) {
                    self.resume(i);
                }
            }
        }
    }

    /// One thing a person or a flaky client might do.
    fn act(&mut self, i: usize) {
        if let Some(conn) = self.clients[i].conn {
            if self.io.roll(self.io.mix.disconnect) {
                self.io.hit(Fault::Disconnected);
                return self.at(self.now(), Event::Cut(conn));
            }
            if self.io.devices.contains_key(&conn)
                && !self.io.stalled.contains_key(&conn)
                && self.io.roll(self.io.mix.stall)
            {
                self.io.hit(Fault::ClientStalled);
                self.io.stalled.insert(conn, vec![]);
                self.after(MS, 80 * MS, Event::Unstall(conn));
            }
        }
        if self.now() >= self.horizon {
            return;
        }
        let device = self.clients[i].device;
        let new = self.rng.draw();
        match self.rng.range(0, 100) {
            0..10 => {
                // Ask again although the answer may already have arrived.
                let history = &self.clients[i].history;
                let at = self.rng.range(0, history.len() as u64) as usize;
                if let Some((cmd, op)) = history.get(at).copied() {
                    self.io.hit(Fault::CommandRetried);
                    self.submit(i, cmd, op);
                }
            }
            10..15 => {
                // Use an ID that another device already used.
                let seen = self.clients[i].view.iter();
                let other = seen.rev().find_map(|(_, f)| match f {
                    Fact::Command { cmd, device: d, .. } if *d != device => Some(*cmd),
                    _ => None,
                });
                if let Some(cmd) = other {
                    self.io.hit(Fault::CommandIdReused);
                    let op = if self.rng.chance(50) {
                        Op::Interrupt
                    } else {
                        Op::Prompt { text: new }
                    };
                    self.submit(i, cmd, op);
                }
            }
            15..25 => self.fresh(i, new, Op::Interrupt),
            25..30 if self.io.mix.revoke > 0 => {
                let target = self.rng.range(0, self.clients.len() as u64);
                if device == OWNER && target != OWNER && self.io.roll(self.io.mix.revoke * 5) {
                    self.io.hit(Fault::RevocationSent);
                    self.fresh(i, new, Op::Revoke { device: target });
                } else if device != OWNER {
                    self.fresh(i, new, Op::Revoke { device: target });
                }
            }
            30..65 => {
                let text = self.rng.draw();
                self.fresh(i, new, Op::Prompt { text });
            }
            _ => self.decide(i, new),
        }
    }

    /// Answer a request this client has seen, current or not.
    fn decide(&mut self, i: usize, cmd: u64) {
        let mut open = BTreeSet::new();
        let mut seen = Vec::new();
        for (_, fact) in &self.clients[i].view {
            match *fact {
                Fact::Opened {
                    request,
                    revision,
                    secret,
                    ..
                } => {
                    open.insert((request, revision, secret));
                    seen.push((request, revision, secret));
                }
                Fact::Decided {
                    request, revision, ..
                }
                | Fact::Withdrawn { request, revision } => {
                    open.retain(|(r, v, _)| (*r, *v) != (request, revision));
                }
                _ => {}
            }
        }
        let stale = self.rng.chance(20);
        let target = if stale { seen.last() } else { open.last() };
        if let Some(&(request, revision, secret)) = target {
            if !open.contains(&(request, revision, secret)) {
                self.io.hit(Fault::StaleDecision);
            }
            let option = self.rng.range(0, 2);
            let secret = if secret == 0 { 0 } else { self.rng.draw() };
            self.fresh(
                i,
                cmd,
                Op::Decide {
                    request,
                    revision,
                    option,
                    secret,
                },
            );
        }
    }

    fn fresh(&mut self, i: usize, cmd: u64, op: Op) {
        self.clients[i].unanswered.insert(cmd, op);
        self.clients[i].history.push((cmd, op));
        self.submit(i, cmd, op);
    }
}
