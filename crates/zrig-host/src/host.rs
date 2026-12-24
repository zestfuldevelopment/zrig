//! The session host as a single-threaded state machine.
//!
//! The only I/O is through [`Disk`]. A driver stages input, commits it, and
//! then pulls frames and effects. The real process and the simulator are two
//! drivers of this one type.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zrig_client::auth::{Bytes32, Key};
use zrig_core::check_fence;
use zrig_proto::{
    ActorFenced, ActorId, Attach, Attached, ClientFrame, CloseReason, Closed, Command, CommandBody,
    CommandId, CommandKind, CommandResult, Cursor, Event, EventBody, EventId, HistoryLost,
    HostFrame, IncarnationId, MAX_COMMIT, Next, Outcome, Ping, Position, Reason, SCHEMA, SessionId,
    Snapshot, State, Welcome,
};
use zrig_store::{Disk, Incarnation, MAX_RECORD, Recovery, Status, Store, StoreError};

/// The session logic that the host drives. It does no I/O and keeps no state
/// that is not a result of [`apply`](Logic::apply), so recovery is a replay.
pub trait Logic: Sized {
    /// What a provider run reports, passed through from the driver.
    type Provider;
    /// Work for the driver, such as a provider operation.
    type Effect;

    /// The state before any event.
    fn new() -> Self;
    /// Restores what [`save`](Logic::save) wrote. This must include the outcome
    /// of every recorded command.
    fn load(saved: &serde_json::value::RawValue) -> Result<Self, String>;
    fn save(&self) -> Result<Box<serde_json::value::RawValue>, String>;

    /// Decides what follows from an input, without changing anything. Whatever
    /// is random comes from `ids`.
    fn decide(&self, input: Cause<Self::Provider>, ids: &mut Ids) -> Decision<Self::Effect>;
    fn apply(&mut self, event: &Event);
    fn state(&self) -> &State;
}

/// Why the session logic is asked for a decision. Like the other types here
/// that carry session content, it has no debug output.
pub enum Cause<P> {
    /// The first step of a new session.
    Created,
    /// The first step after a stop. `lost_from` is set when committed events
    /// from that sequence on are gone. The host then puts `history.lost` before
    /// the events of this step. It removes every actor, and this step must not
    /// admit a device again, or the session does not open.
    Restarted {
        lost_from: Option<u64>,
    },
    Admit {
        actor: ActorId,
        label: String,
        can: Vec<CommandKind>,
    },
    Revoke {
        actor: ActorId,
    },
    /// `actor` is authenticated and was not revoked when this was staged. The
    /// command is for this session, this incarnation and the actor's fence.
    Command {
        actor: ActorId,
        command: Command,
        /// For `command.recorded`. The same command has the same digest.
        digest: String,
    },
    Provider(P),
    Tick,
}

/// What a step adds. The events become one durable record, all or nothing.
pub struct Decision<E> {
    pub events: Vec<EventBody>,
    /// Released only once the events are durable.
    pub effects: Vec<E>,
    /// The answer to a command.
    pub reply: Option<Reply>,
}

impl<E> Default for Decision<E> {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            effects: Vec::new(),
            reply: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub outcome: Outcome,
    /// For a retry, the end of the commit that recorded the outcome. The host
    /// fills it in for an outcome recorded by this step.
    pub recorded: Option<u64>,
}

/// The source of all identifiers. A simulator supplies its own.
pub struct Ids(Box<dyn FnMut() -> [u8; 16] + Send>);

impl Ids {
    pub fn new(source: impl FnMut() -> [u8; 16] + Send + 'static) -> Self {
        Self(Box::new(source))
    }

    /// 32 hexadecimal digits, which is a valid ID of any kind.
    pub fn text(&mut self) -> String {
        hex(&(self.0)())
    }
}

impl fmt::Debug for Ids {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Ids")
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Names one connection. Chosen by the driver and never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConnId(pub u64);

/// What the driver tells the host.
pub enum Input<P> {
    /// A connection whose peer has proved that it is `actor`.
    Connected {
        conn: ConnId,
        actor: ActorId,
    },
    /// One complete frame body. Deliver it only while
    /// [`accepts_input`](Host::accepts_input) says so.
    Frame {
        conn: ConnId,
        body: Vec<u8>,
    },
    Disconnected {
        conn: ConnId,
    },
    /// Lets a device in. `key` is what it proves itself with, if anything.
    Admit {
        actor: ActorId,
        label: String,
        can: Vec<CommandKind>,
        key: Option<Key>,
    },
    Revoke {
        actor: ActorId,
    },
    Provider(P),
    Tick,
    /// Tell every client that the host is stopping.
    Stop,
}

/// Limits that a test may want to lower.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Events kept in memory for clients that reconnect or read slowly. The
    /// latest commit is always kept.
    pub history: usize,
    /// The size of those events.
    pub history_bytes: usize,
    /// Records after which the log is compacted into a snapshot.
    pub records_per_snapshot: u64,
    /// The size of those records.
    pub bytes_per_snapshot: usize,
    /// Answers waiting for one client before the host stops reading from it.
    pub replies: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            history: 10_000,
            history_bytes: 32 << 20,
            records_per_snapshot: 5_000,
            bytes_per_snapshot: 64 << 20,
            replies: 64,
        }
    }
}

/// What the host holds for one client that has yet to read it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Waiting {
    /// Events that this client will get one by one. At most [`Limits::history`]. It is 0
    /// once the client is further behind, because it then gets a snapshot, which is
    /// made when the client reads.
    pub events: usize,
    /// Their size. At most [`Limits::history_bytes`], or the size of the latest commit.
    pub bytes: usize,
    /// Answers to its commands and pings. The host stops reading from the client at
    /// [`Limits::replies`].
    pub answers: usize,
}

/// The session cannot continue in this process.
#[derive(Debug)]
pub enum HostError {
    Store(StoreError),
    /// The store is intact but this build cannot make sense of a record.
    Unreadable(String),
    /// The session logic gave a device access again right after a loss.
    Unfenced,
    /// An earlier commit failed.
    Failed,
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => error.fmt(f),
            Self::Unreadable(reason) => write!(f, "cannot read the stored session: {reason}"),
            Self::Unfenced => f.write_str("a device was given access again after a loss"),
            Self::Failed => f.write_str("an earlier commit failed"),
        }
    }
}

impl std::error::Error for HostError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Store(error) => Some(error),
            _ => None,
        }
    }
}

impl From<StoreError> for HostError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// Says where, not what, because the parser's own message can quote content.
fn unreadable(error: &serde_json::Error) -> HostError {
    let (kind, line, column) = (error.classify(), error.line(), error.column());
    HostError::Unreadable(format!("{kind:?} error at line {line}, column {column}"))
}

/// One step as stored. Keys are private to the host and never in an event.
#[derive(Default, Serialize, Deserialize)]
struct Record {
    events: Vec<Event>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    keys: BTreeMap<ActorId, Key>,
    /// Only in the first record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    digest_key: Option<Key>,
}

/// Everything but the logic's own state.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Ledger {
    session: SessionId,
    /// The last sequence, and the event there.
    head: u64,
    last: Option<EventId>,
    /// The first sequence written by each start of the host, with the random
    /// part of its event IDs. This is enough to check any position a client
    /// names, however old, and a restored copy of the store has other IDs.
    starts: Vec<(u64, String)>,
    /// Kept after revocation and after lost history, so a device can be told
    /// that it has no access.
    keys: BTreeMap<ActorId, Key>,
    digest_key: Key,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    ledger: Ledger,
    logic: Box<serde_json::value::RawValue>,
}

impl Ledger {
    fn add(&mut self, event: &Event) -> Result<(), String> {
        if event.cursor.sequence != self.head + 1 || event.session != self.session {
            return Err(format!(
                "event {} does not follow {}",
                event.cursor.sequence, self.head
            ));
        }
        let (start, _) = event
            .id
            .as_str()
            .split_once('-')
            .ok_or("an event ID has no start")?;
        if self.starts.last().is_none_or(|(_, known)| known != start) {
            self.starts.push((event.cursor.sequence, start.to_owned()));
        }
        self.head = event.cursor.sequence;
        self.last = Some(event.id.clone());
        Ok(())
    }

    fn event_id(start: &str, sequence: u64) -> EventId {
        EventId::new(format!("{start}-{sequence}")).expect("hexadecimal and digits are valid")
    }

    /// Whether this log has exactly this event at this sequence.
    fn has(&self, sequence: u64, id: &EventId) -> bool {
        let start = self
            .starts
            .iter()
            .rev()
            .find(|(first, _)| *first <= sequence);
        sequence <= self.head
            && start.is_some_and(|(_, start)| Self::event_id(start, sequence) == *id)
    }
}

/// How often the log takes a new fence for one actor in [`FENCE_WINDOW`]
/// milliseconds. An honest client needs one for each time that the log went back.
const FENCES: usize = 8;
const FENCE_WINDOW: u64 = 60_000;

/// Whether the log has the event that an attach names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// It does, or the attach names none.
    Known,
    /// It does not. The actor has a new fence.
    Unknown,
}

#[derive(Debug)]
struct Conn {
    actor: ActorId,
    greeted: bool,
    welcome_due: bool,
    attach: Option<(Attach, Place)>,
    /// The number of the latest attach that was answered.
    answered: u64,
    /// The last sequence sent, while attached.
    sent: Option<u64>,
    snapshot_due: bool,
    results: VecDeque<CommandResult>,
    /// Pings to answer.
    pings: VecDeque<Ping>,
    closing: Option<CloseReason>,
    closed: bool,
}

/// An event with its encoded size.
struct Kept {
    event: Event,
    bytes: usize,
}

impl Kept {
    fn new(event: Event) -> Self {
        let bytes = serde_json::to_vec(&event).map_or(0, |encoded| encoded.len());
        Self { event, bytes }
    }
}

/// Committed events of this incarnation, ending at the head. It holds whole
/// commits, so the event before the oldest one always ended a commit.
#[derive(Default)]
struct History {
    events: VecDeque<Kept>,
    bytes: usize,
}

impl History {
    /// Adds the next commit. A client gives up on a commit longer than
    /// [`MAX_COMMIT`], so such a commit is left out with all before it. Clients
    /// then get past it with a snapshot.
    fn add(&mut self, commit: Vec<Kept>) {
        if commit.len() > MAX_COMMIT {
            *self = Self::default();
            return;
        }
        self.bytes += commit.iter().map(|kept| kept.bytes).sum::<usize>();
        self.events.extend(commit);
    }

    /// Drops the oldest commits beyond the limits, but never the latest one.
    fn trim(&mut self, limits: &Limits) {
        while self.events.len() > limits.history || self.bytes > limits.history_bytes {
            let end = self.events.iter().position(|kept| kept.event.ends_commit);
            let Some(end) = end.filter(|end| end + 1 < self.events.len()) else {
                break;
            };
            let dropped = self.events.drain(..=end).map(|kept| kept.bytes);
            self.bytes -= dropped.sum::<usize>();
        }
    }
}

/// One session. See the [module documentation](self).
pub struct Host<L: Logic, D> {
    store: Store<D>,
    logic: L,
    ledger: Ledger,
    incarnation: IncarnationId,
    /// The random part of event IDs written by this process.
    start: String,
    ids: Ids,
    limits: Limits,
    history: History,
    conns: BTreeMap<ConnId, Conn>,
    /// When each actor was last fenced, to limit what a client can write.
    fenced: BTreeMap<ActorId, VecDeque<u64>>,
    effects: VecDeque<L::Effect>,
    unsaved: u64,
    unsaved_bytes: usize,
    staged: Vec<Vec<u8>>,
    staged_events: Vec<Vec<Kept>>,
    staged_effects: Vec<L::Effect>,
    failed: bool,
}

impl<L: Logic, D> fmt::Debug for Host<L, D> {
    /// Leaves out everything that a person or a provider wrote.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Host")
            .field("session", &self.ledger.session)
            .field("head", &self.ledger.head)
            .field("connections", &self.conns.len())
            .field("failed", &self.failed)
            .finish_non_exhaustive()
    }
}

impl<L: Logic, D: Disk> Host<L, D> {
    /// Opens or creates a session and commits the step that says so. `now` is
    /// in milliseconds since the Unix epoch.
    pub fn open(disk: D, mut ids: Ids, limits: Limits, now: u64) -> Result<Self, HostError> {
        let (store, recovery) = Store::open(disk, Incarnation((ids.0)()))?;
        let incarnation =
            IncarnationId::new(store.incarnation().to_string()).expect("hexadecimal is valid");
        let mut history = History::default();
        let (ledger, logic) = replay::<L>(&recovery, |events| {
            // A client must not mix events from two incarnations. It gets
            // the older ones as part of a snapshot.
            let now = events
                .into_iter()
                .filter(|event| event.cursor.incarnation == incarnation);
            history.add(now.map(Kept::new).collect());
        })?;
        let cause = match (&ledger, recovery.status) {
            (None, _) => Cause::Created,
            (Some(ledger), Status::Lost { .. }) => Cause::Restarted {
                lost_from: Some(ledger.head + 1),
            },
            (Some(_), _) => Cause::Restarted { lost_from: None },
        };
        let ledger = match ledger {
            Some(ledger) => ledger,
            None => {
                let session = SessionId::new(ids.text()).expect("hexadecimal is valid");
                let mut key = [0; 32];
                key[..16].copy_from_slice(&(ids.0)());
                key[16..].copy_from_slice(&(ids.0)());
                Ledger::new(session, Key(Bytes32(key)))
            }
        };
        let mut host = Self {
            store,
            logic,
            ledger,
            incarnation,
            start: ids.text(),
            ids,
            limits,
            history,
            conns: BTreeMap::new(),
            fenced: BTreeMap::new(),
            effects: VecDeque::new(),
            unsaved: recovery.records.len() as u64,
            unsaved_bytes: recovery.records.iter().map(|r| r.payload.len()).sum(),
            staged: Vec::new(),
            staged_events: Vec::new(),
            staged_effects: Vec::new(),
            failed: false,
        };
        host.step(now, cause, BTreeMap::new())?;
        host.commit()?;
        Ok(host)
    }

    pub fn session(&self) -> &SessionId {
        &self.ledger.session
    }

    /// The last sequence, including what is staged.
    pub fn head(&self) -> u64 {
        self.ledger.head
    }

    /// The keys of all devices, also of revoked ones.
    pub fn keys(&self) -> &BTreeMap<ActorId, Key> {
        &self.ledger.keys
    }

    /// Whether this actor was ever admitted, even if it has been revoked since.
    pub fn knows(&self, actor: &ActorId) -> bool {
        let mut actors = self.logic.state().actors.iter();
        actors.any(|known| known.id == *actor)
    }

    /// Whether `closed` was the last frame of this connection.
    pub fn has_closed(&self, conn: ConnId) -> bool {
        self.conns.get(&conn).is_none_or(|conn| conn.closed)
    }

    /// Stages one input. Nothing it causes is visible before [`commit`](Self::commit).
    pub fn input(&mut self, now: u64, input: Input<L::Provider>) -> Result<(), HostError> {
        match input {
            Input::Connected { conn, actor } => {
                self.conns.insert(conn, Conn::new(actor));
            }
            Input::Disconnected { conn } => {
                self.conns.remove(&conn);
            }
            Input::Frame { conn, body } => self.frame(now, conn, &body)?,
            Input::Admit {
                actor,
                label,
                can,
                key,
            } => {
                let keys = key.map(|key| (actor.clone(), key)).into_iter().collect();
                self.step(now, Cause::Admit { actor, label, can }, keys)?;
            }
            Input::Revoke { actor } => {
                self.step(now, Cause::Revoke { actor }, BTreeMap::new())?;
            }
            Input::Provider(event) => {
                self.step(now, Cause::Provider(event), BTreeMap::new())?;
            }
            Input::Tick => {
                self.step(now, Cause::Tick, BTreeMap::new())?;
            }
            Input::Stop => {
                for conn in self.conns.values_mut() {
                    conn.close(CloseReason::HostStopping);
                }
            }
        }
        Ok(())
    }

    /// Makes everything staged durable, then visible. After an error nothing
    /// more is ever sent or done, and the process must exit.
    pub fn commit(&mut self) -> Result<(), HostError> {
        if self.failed {
            return Err(HostError::Failed);
        }
        if self.staged.is_empty() {
            return Ok(());
        }
        self.failed = true;
        self.store.append(&self.staged)?;
        self.unsaved += self.staged.len() as u64;
        self.unsaved_bytes += self.staged.iter().map(Vec::len).sum::<usize>();
        self.staged.clear();
        for commit in self.staged_events.drain(..) {
            self.history.add(commit);
        }
        self.history.trim(&self.limits);
        self.effects.extend(self.staged_effects.drain(..));
        if self.unsaved >= self.limits.records_per_snapshot
            || self.unsaved_bytes >= self.limits.bytes_per_snapshot
        {
            let logic = self.logic.save().map_err(HostError::Unreadable)?;
            let saved = Saved {
                ledger: self.ledger.clone(),
                logic,
            };
            let bytes = serde_json::to_vec(&saved).expect("a snapshot has string keys");
            // A state too large to save leaves a long log, which still works.
            // Failing here would fail again at every start.
            if bytes.len() <= MAX_RECORD {
                self.store.snapshot(&bytes)?;
            }
            self.unsaved = 0;
            self.unsaved_bytes = 0;
        }
        self.failed = false;
        Ok(())
    }

    /// The next effect of a committed step.
    pub fn next_effect(&mut self) -> Option<L::Effect> {
        if self.failed {
            None
        } else {
            self.effects.pop_front()
        }
    }

    /// Whether the driver may read another frame from this connection. False
    /// while the client leaves its answers unread.
    pub fn accepts_input(&self, conn: ConnId) -> bool {
        self.conns.get(&conn).is_some_and(|conn| {
            let waiting = conn.results.len() + conn.pings.len();
            conn.closing.is_none() && !conn.closed && waiting < self.limits.replies
        })
    }

    /// What waits for this client (RIG-EVT-006). Clients share the events, so this is
    /// not memory for each of them.
    pub fn waiting(&self, conn: ConnId) -> Waiting {
        let Some(conn) = self.conns.get(&conn) else {
            return Waiting::default();
        };
        let kept = &self.history.events;
        // Not counted from the head, which includes what is staged.
        let oldest = kept.front().map(|kept| kept.event.cursor.sequence);
        let next = conn
            .sent
            .filter(|_| !conn.snapshot_due)
            .map(|sent| sent + 1);
        // Without its next event, a client gets a snapshot.
        let next = next.filter(|next| oldest.is_some_and(|oldest| oldest <= *next));
        let unread = kept
            .iter()
            .filter(|kept| next.is_some_and(|next| next <= kept.event.cursor.sequence));
        Waiting {
            events: unread.clone().count(),
            bytes: unread.map(|kept| kept.bytes).sum(),
            answers: conn.results.len() + conn.pings.len(),
        }
    }

    /// The next frame body to write to a connection. Call it only when the
    /// transport can take one, because access is checked here and not again.
    ///
    /// Returns `None` while anything is staged, since the state is then ahead
    /// of what is durable. After a `closed` frame, close the connection.
    pub fn next_frame(&mut self, conn: ConnId) -> Option<Vec<u8>> {
        if self.failed || !self.staged.is_empty() {
            return None;
        }
        let frame = self.frame_for(conn)?;
        Some(serde_json::to_vec(&frame).expect("a frame has string keys"))
    }

    fn frame_for(&mut self, id: ConnId) -> Option<HostFrame> {
        let conn = self.conns.get_mut(&id)?;
        if conn.closed {
            return None;
        }
        if let Some(reason) = refusal(self.logic.state(), &conn.actor) {
            conn.close(reason);
        }
        if let Some(reason) = conn.closing.take() {
            conn.closed = true;
            return Some(HostFrame::Closed(Closed { reason }));
        }
        if std::mem::take(&mut conn.welcome_due) {
            return Some(HostFrame::Welcome(Welcome {
                schema: SCHEMA,
                actor: conn.actor.clone(),
            }));
        }
        if let Some(ping) = conn.pings.pop_front() {
            return Some(HostFrame::Pong(ping));
        }
        // An attached client must first have every event that explains a result.
        let explained = |result: &CommandResult| match (result.sequence, conn.sent) {
            (Some(recorded), Some(sent)) => recorded <= sent && !conn.snapshot_due,
            _ => true,
        };
        if conn.attach.is_none()
            && let Some(at) = conn.results.iter().position(explained)
        {
            return conn.results.remove(at).map(HostFrame::Result);
        }
        let head = self.ledger.head;
        let oldest = head + 1 - self.history.events.len() as u64;
        if let Some((attach, place)) = conn.attach.take() {
            let after = attach.after.as_ref();
            let sent = after.map_or(0, |position| position.cursor.sequence);
            let next = if place == Place::Unknown {
                Next::Diverged
            } else if sent + 1 < oldest {
                Next::Snapshot
            } else {
                // No client is inside a commit, unless it is wrong about what
                // it applied. Such a position is never continued.
                let at = sent.checked_sub(oldest).and_then(|at| at.try_into().ok());
                let kept = at.and_then(|at: usize| self.history.events.get(at));
                if kept.is_none_or(|kept| kept.event.ends_commit) {
                    Next::Events
                } else {
                    Next::Snapshot
                }
            };
            conn.answered = attach.attach;
            conn.sent = Some(sent);
            conn.snapshot_due = next != Next::Events;
            return Some(HostFrame::Attached(Attached {
                session: attach.session,
                attach: attach.attach,
                incarnation: self.incarnation.clone(),
                head,
                next,
            }));
        }
        let sent = conn.sent?;
        if conn.snapshot_due || sent + 1 < oldest {
            // There is one, because every start of the host records an event.
            let event = self.ledger.last.clone()?;
            conn.sent = Some(head);
            conn.snapshot_due = false;
            return Some(HostFrame::Snapshot(Snapshot {
                schema: SCHEMA,
                session: self.ledger.session.clone(),
                attach: conn.answered,
                cursor: Cursor {
                    incarnation: self.incarnation.clone(),
                    sequence: head,
                },
                event,
                state: self.logic.state().clone(),
            }));
        }
        let event = &self
            .history
            .events
            .get(usize::try_from(sent + 1 - oldest).ok()?)?
            .event;
        conn.sent = Some(sent + 1);
        Some(HostFrame::Event(event.clone()))
    }

    fn frame(&mut self, now: u64, id: ConnId, body: &[u8]) -> Result<(), HostError> {
        let accepts = self.accepts_input(id);
        let Some(conn) = self.conns.get_mut(&id) else {
            return Ok(());
        };
        if conn.closed || conn.closing.is_some() {
            return Ok(());
        }
        // The actor may have been revoked earlier in this same batch. An unknown
        // one is refused for good, even if it is admitted before the answer.
        if let Some(reason) = refusal(self.logic.state(), &conn.actor) {
            conn.close(reason);
            return Ok(());
        }
        if !accepts {
            conn.close(CloseReason::TooSlow);
            return Ok(());
        }
        let frame = match serde_json::from_slice(body) {
            Ok(ClientFrame::Hello(hello)) if !conn.greeted => {
                conn.greeted = true;
                if hello.schemas.contains(&SCHEMA) {
                    conn.welcome_due = true;
                } else {
                    conn.close(CloseReason::UnsupportedSchema);
                }
                return Ok(());
            }
            Ok(frame) if conn.greeted => frame,
            Err(_)
                if conn.greeted
                    && let Some(refused) = malformed(body) =>
            {
                conn.results.push_back(refused);
                return Ok(());
            }
            _ => {
                conn.close(CloseReason::ProtocolError);
                return Ok(());
            }
        };
        match frame {
            ClientFrame::Attach(attach) if attach.session == self.ledger.session => {
                let known = |position: &Position| {
                    position.cursor.incarnation == self.incarnation
                        && self.ledger.has(position.cursor.sequence, &position.event)
                };
                if attach.after.as_ref().is_none_or(known) {
                    conn.attach = Some((attach, Place::Known));
                } else {
                    let actor = conn.actor.clone();
                    if !self.may_fence(now, &actor) {
                        self.conn(id, |conn| conn.close(CloseReason::ProtocolError));
                        return Ok(());
                    }
                    // This client has seen events that are gone, so receipts of
                    // its commands may be gone too. The answer is only sent once
                    // this is durable.
                    let fence = vec![ActorFenced { actor }.into()];
                    self.write(now, fence, BTreeMap::new(), false)?;
                    self.conn(id, |conn| conn.attach = Some((attach, Place::Unknown)));
                }
            }
            ClientFrame::Detach(detach) if detach.session == self.ledger.session => {
                conn.attach = None;
                conn.sent = None;
                conn.snapshot_due = false;
            }
            ClientFrame::Ping(ping) => conn.pings.push_back(ping),
            // Its arrival was all that mattered.
            ClientFrame::Pong(_) => {}
            ClientFrame::Command(command) => {
                let actor = conn.actor.clone();
                // The order is part of the protocol. The last two mean that the
                // history it was made in is gone, and with it the record of
                // whether it was carried out.
                let checked = if command.schema != SCHEMA {
                    Err(Reason::Malformed)
                } else if matches!(command.body, CommandBody::Other(_)) {
                    Err(Reason::UnknownCommand)
                } else if command.session != self.ledger.session {
                    Err(Reason::WrongSession)
                } else if command.incarnation != self.incarnation {
                    Err(Reason::WrongIncarnation)
                } else {
                    check_fence(self.logic.state(), &actor, &command.fence)
                };
                if let Err(reason) = checked {
                    let refused = refused(command.session, command.id, reason);
                    conn.results.push_back(refused);
                    return Ok(());
                }
                let (session, id_of_command) = (command.session.clone(), command.id.clone());
                let digest = digest(&self.ledger.digest_key, &command);
                let cause = Cause::Command {
                    actor,
                    command,
                    digest,
                };
                let (reply, recorded) = self.step(now, cause, BTreeMap::new())?;
                if let (Some(reply), Some(conn)) = (reply, self.conns.get_mut(&id)) {
                    conn.results.push_back(CommandResult {
                        session,
                        command: id_of_command,
                        outcome: reply.outcome,
                        sequence: recorded.or(reply.recorded),
                    });
                }
            }
            _ => conn.close(CloseReason::ProtocolError),
        }
        Ok(())
    }

    fn conn(&mut self, id: ConnId, change: impl FnOnce(&mut Conn)) {
        if let Some(conn) = self.conns.get_mut(&id) {
            change(conn);
        }
    }

    /// Counts one more fence for this actor, unless it has had too many lately.
    fn may_fence(&mut self, now: u64, actor: &ActorId) -> bool {
        let times = self.fenced.entry(actor.clone()).or_default();
        // A clock that was set back counts as time that has passed.
        times.retain(|&at| at <= now && now - at < FENCE_WINDOW);
        let may = times.len() < FENCES;
        if may {
            times.push_back(now);
        }
        may
    }

    /// Runs one step and stages it as one record, which is one commit. Returns
    /// the reply, and the end of this commit if it recorded a command.
    fn step(
        &mut self,
        now: u64,
        cause: Cause<L::Provider>,
        keys: BTreeMap<ActorId, Key>,
    ) -> Result<(Option<Reply>, Option<u64>), HostError> {
        if self.failed {
            return Err(HostError::Failed);
        }
        let lost = matches!(cause, Cause::Restarted { lost_from: Some(_) });
        let Decision {
            mut events,
            effects,
            reply,
        } = self.logic.decide(cause, &mut self.ids);
        let recorded = events
            .iter()
            .any(|body| matches!(body, EventBody::CommandRecorded(_)));
        if lost {
            // It clears the list of actors, because a revocation may be among
            // what was lost. It has to be in the same record as the restart, or
            // a crash between the two would leave the access in place unnoticed.
            events.insert(0, HistoryLost {}.into());
        }
        // Effects alone need a record too, or nothing would release them.
        let end = self.write(now, events, keys, !effects.is_empty())?;
        let mut actors = self.logic.state().actors.iter();
        if lost && actors.any(|actor| self.ledger.keys.contains_key(&actor.id)) {
            return Err(HostError::Unfenced);
        }
        self.staged_effects.extend(effects);
        Ok((reply, recorded.then_some(end)))
    }

    /// Stages one record, which is one commit. Returns the last sequence. Without
    /// events or keys there is only a record if one is `needed`.
    fn write(
        &mut self,
        now: u64,
        events: Vec<EventBody>,
        keys: BTreeMap<ActorId, Key>,
        needed: bool,
    ) -> Result<u64, HostError> {
        if self.failed {
            return Err(HostError::Failed);
        }
        let mut record = Record {
            events: Vec::with_capacity(events.len()),
            keys,
            digest_key: (self.ledger.head == 0).then_some(self.ledger.digest_key),
        };
        let end = self.ledger.head + events.len() as u64;
        for body in events {
            let sequence = self.ledger.head + 1;
            let cursor = Cursor {
                incarnation: self.incarnation.clone(),
                sequence,
            };
            let id = Ledger::event_id(&self.start, sequence);
            let session = self.ledger.session.clone();
            let event = Event::new(session, cursor, id, now, &body, sequence == end);
            self.ledger.add(&event).map_err(HostError::Unreadable)?;
            self.logic.apply(&event);
            record.events.push(event);
        }
        self.ledger.keys.extend(record.keys.clone());
        if !record.events.is_empty() || !record.keys.is_empty() || needed {
            self.staged
                .push(serde_json::to_vec(&record).expect("a record has string keys"));
        }
        if !record.events.is_empty() {
            let commit = record.events.into_iter().map(Kept::new).collect();
            self.staged_events.push(commit);
        }
        Ok(end)
    }
}

fn refused(session: SessionId, command: CommandId, reason: Reason) -> CommandResult {
    CommandResult {
        session,
        command,
        outcome: Outcome::Refused { reason },
        sequence: None,
    }
}

/// The answer to a command that cannot be read, if it says which one it is.
fn malformed(body: &[u8]) -> Option<CommandResult> {
    #[derive(Deserialize)]
    struct Frame {
        kind: String,
        body: Named,
    }
    #[derive(Deserialize)]
    struct Named {
        session: SessionId,
        id: CommandId,
    }
    let frame: Frame = serde_json::from_slice(body).ok()?;
    let Named { session, id } = frame.body;
    (frame.kind == "command").then(|| refused(session, id, Reason::Malformed))
}

/// Tells a retry from another command with the same ID. Clients see it, and a
/// plain hash of a short text could be guessed.
fn digest(key: &Key, command: &Command) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(&key.0.0).expect("HMAC accepts any key length");
    mac.update(&serde_json::to_vec(command).expect("a command has string keys"));
    let mac = Bytes32(mac.finalize().into_bytes().into());
    format!("hmac-sha256:{}", String::from(mac))
}

impl Ledger {
    fn new(session: SessionId, digest_key: Key) -> Self {
        Self {
            session,
            head: 0,
            last: None,
            starts: Vec::new(),
            keys: BTreeMap::new(),
            digest_key,
        }
    }
}

impl Conn {
    fn new(actor: ActorId) -> Self {
        Self {
            actor,
            greeted: false,
            welcome_due: false,
            attach: None,
            answered: 0,
            sent: None,
            snapshot_due: false,
            results: VecDeque::new(),
            pings: VecDeque::new(),
            closing: None,
            closed: false,
        }
    }

    /// Drops everything still to be sent. The first reason stands.
    fn close(&mut self, reason: CloseReason) {
        self.closing.get_or_insert(reason);
        self.results.clear();
        self.pings.clear();
    }
}

/// Why this actor may receive nothing, if so.
fn refusal(state: &State, actor: &ActorId) -> Option<CloseReason> {
    match state.actors.iter().find(|known| known.id == *actor) {
        Some(known) if known.revoked => Some(CloseReason::Revoked),
        Some(_) => None,
        None => Some(CloseReason::Unauthorized),
    }
}

/// What the snapshot and the records of a session add up to. `each` gets the events of
/// each record, in order.
fn replay<L: Logic>(
    recovery: &Recovery,
    mut each: impl FnMut(Vec<Event>),
) -> Result<(Option<Ledger>, L), HostError> {
    let mut logic = L::new();
    let mut ledger = None;
    if let Some(snapshot) = &recovery.snapshot {
        let saved: Saved =
            serde_json::from_slice(&snapshot.payload).map_err(|error| unreadable(&error))?;
        logic = L::load(&saved.logic).map_err(HostError::Unreadable)?;
        ledger = Some(saved.ledger);
    }
    for record in &recovery.records {
        let record: Record =
            serde_json::from_slice(&record.payload).map_err(|error| unreadable(&error))?;
        let ledger = match &mut ledger {
            Some(ledger) => ledger,
            None => {
                let created = record.events.first().zip(record.digest_key);
                let (event, key) = created.ok_or_else(|| {
                    HostError::Unreadable("the log does not start with a session".into())
                })?;
                ledger.insert(Ledger::new(event.session.clone(), key))
            }
        };
        for event in &record.events {
            ledger.add(event).map_err(HostError::Unreadable)?;
            logic.apply(event);
        }
        each(record.events);
        ledger.keys.extend(record.keys);
    }
    Ok((ledger, logic))
}

/// What is stored of a session, for somebody who shows it without a host. It has no keys
/// and no commands.
#[derive(Clone, Debug)]
pub struct Stored {
    pub session: SessionId,
    /// The last event, and where it is.
    pub cursor: Cursor,
    pub event: EventId,
    pub state: State,
}

/// Reads a session without a host and without changing any file. `None` if nothing has been
/// stored yet. A session that has lost events is an error, because what is left can look
/// complete.
pub fn look<L: Logic, D: Disk>(disk: &mut D) -> Result<Option<Stored>, HostError> {
    let recovery = zrig_store::read(disk)?;
    if let Status::Lost { first_lost } = recovery.status {
        let words = format!("what was stored from record {first_lost} on is lost");
        return Err(HostError::Unreadable(words));
    }
    let (ledger, logic) = replay::<L>(&recovery, |_| {})?;
    let last = ledger.and_then(|it| Some((it.session, it.head, it.last?)));
    let Some(((session, sequence, event), incarnation)) = last.zip(recovery.incarnation) else {
        return Ok(None);
    };
    let incarnation = IncarnationId::new(incarnation.to_string()).expect("hexadecimal is valid");
    Ok(Some(Stored {
        session,
        cursor: Cursor {
            incarnation,
            sequence,
        },
        event,
        state: logic.state().clone(),
    }))
}

/// The events in a stored session, without opening a host. For a checker that
/// must not depend on what a host says about itself. It does not include events
/// already compacted into a snapshot.
pub fn stored_events<D: Disk>(disk: &mut D) -> Result<Vec<Event>, HostError> {
    let mut events = Vec::new();
    for record in zrig_store::read(disk)?.records {
        let record: Record =
            serde_json::from_slice(&record.payload).map_err(|error| unreadable(&error))?;
        events.extend(record.events);
    }
    Ok(events)
}
