//! The real `zrig-host` and `zrig-store`, driven under crashes and disk faults.
//!
//! The session logic is a stand-in, so this is evidence about storage and
//! delivery only. The stand-in saves its whole event log, which lets the
//! checker read the full history from the disk without asking the host.
//! Clients are real `zrig-core` replicas.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::rc::Rc;

use serde_json::value::RawValue;
use zrig_client::auth::{Bytes32, Key};
use zrig_core::proto::*;
use zrig_core::{Replica, Sync, apply, check_decide, check_submit};
use zrig_host::host::{
    Cause, ConnId, Decision, Host, HostError, Ids, Input, Limits, Logic, Reply, stored_events,
};
use zrig_store::{Disk, StoreError};

use crate::dir::Dir;
use crate::replica::rules;
use crate::rng::Rng;

rules! {
    /// Whatever was committed is still there after any crash, unchanged
    /// (RIG-SES-001).
    KeepsHistory,
    /// Without damage, the incarnation and session never change.
    KeepsIdentity,
    /// If damage loses committed events, what is left is a true beginning, the
    /// incarnation is new and no device keeps its access (RIG-SES-002).
    FencesAfterLoss,
    /// A host starts again after any crash.
    Reopens,
    /// It refuses to open only if no snapshot and no first record is as it was,
    /// or if a file seems to be from a newer version (RIG-SES-002).
    RefusesOnlyLoss,
    /// The session logic gets every input once and unchanged. Exactly what it
    /// decides is stored, and handed to the driver, in order (RIG-EVT-001,
    /// RIG-CMD-001/002).
    Faithful,
    /// A commit fails only if the disk failed.
    CommitsWhenHealthy,
    /// Clients and the provider see only committed events (RIG-EVT-001).
    CommittedOnly,
    /// Each connection gets every event once and in order, and a snapshot that
    /// equals ordered replay (RIG-EVT-002).
    InOrder,
    /// A result matches what was recorded and follows the events that explain it.
    TrueResults,
    /// Commands are recorded, decided and dispatched once (RIG-CMD-001/002).
    Once,
    /// Someone without access gets only a `closed` frame (RIG-AUTH-002).
    OnlyAdmitted,
    /// A connection is closed only for a reason that is true.
    TrueCloses,
    /// A host stops reading from a client that leaves its answers unread.
    BoundedAnswers,
    /// Nothing is released after a failed commit.
    SilentAfterFailure,
    /// Device keys are stored together with the admission they belong to.
    KeepsKeys,
    /// Without faults, every client is sent everything up to the last event and
    /// an answer to every command.
    Delivers,
    /// Each client's replica gets to the same state as ordered replay. This is
    /// about `zrig-core`, not the host.
    Converges,
}

/// The first breach of each rule.
pub type Breaches = BTreeMap<Rule, String>;
/// How often each fault or situation occurred.
pub type Counts = BTreeMap<&'static str, u64>;

/// A defect in the simulated disk, to show that the checker would notice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plant {
    None,
    /// `sync` reports success and does nothing.
    SyncLies,
    /// `sync_dir` reports success and does nothing.
    DirSyncLies,
}

macro_rules! make {
    ($kind:ident, $($text:tt)*) => {
        $kind::new(format!($($text)*)).expect("generated IDs are valid")
    };
}

// ---- the disk ----

struct Shared {
    dir: Dir,
    rng: Rng,
    /// The process was killed. Every call fails until the next start.
    dead: bool,
    /// The current process has seen a disk error.
    failed: bool,
    /// Faults per thousand calls.
    kill: u64,
    write: u64,
    sync: u64,
    plant: Plant,
    counts: Counts,
}

#[derive(Clone)]
struct SimDisk(Rc<RefCell<Shared>>);

/// Reads the same files without faults.
struct Peek<'a>(&'a Dir);

fn missing() -> io::Error {
    io::ErrorKind::NotFound.into()
}

impl Shared {
    fn hit(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    fn roll(&mut self, rate: u64) -> bool {
        self.rng.range(0, 1000) < rate
    }

    fn fail<T>(&mut self, what: &'static str) -> io::Result<T> {
        self.failed = true;
        self.hit(what);
        Err(io::Error::other(what))
    }

    /// Before and after each call, the process may be killed.
    fn alive(&mut self) -> io::Result<()> {
        if self.dead {
            self.failed = true;
            return Err(io::Error::other("killed"));
        }
        if self.roll(self.kill) {
            self.dead = true;
            return self.fail("killed at a disk call");
        }
        Ok(())
    }
}

impl SimDisk {
    fn run<T>(&self, act: impl FnOnce(&mut Shared) -> io::Result<T>) -> io::Result<T> {
        let mut shared = self.0.borrow_mut();
        shared.alive()?;
        let value = act(&mut shared)?;
        shared.alive()?;
        Ok(value)
    }
}

impl Disk for SimDisk {
    fn list(&mut self) -> io::Result<Vec<String>> {
        self.run(|s| Ok(s.dir.list()))
    }

    fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        self.run(|s| Peek(&s.dir).read(name))
    }

    fn write(&mut self, name: &str, offset: u64, bytes: &[u8]) -> io::Result<()> {
        self.run(|s| {
            let part = s.rng.range(0, bytes.len() as u64) as usize;
            let (killed, failed) = (s.roll(s.kill), s.roll(s.write));
            let file = s.dir.create(name);
            if killed || failed {
                file.write(offset as usize, &bytes[..part]);
                s.dead |= killed;
                return s.fail(if killed {
                    "killed in a write"
                } else {
                    "write failed"
                });
            }
            file.write(offset as usize, bytes);
            Ok(())
        })
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        self.run(|s| {
            let file = s.dir.file_mut(name).ok_or_else(missing)?;
            file.truncate(len as usize);
            Ok(())
        })
    }

    fn sync(&mut self, name: &str) -> io::Result<()> {
        self.run(|s| {
            let failed = s.roll(s.sync);
            let lies = s.plant == Plant::SyncLies;
            let file = s.dir.file_mut(name).ok_or_else(missing)?;
            if failed {
                file.fail_sync();
                return s.fail("sync failed");
            }
            if !lies {
                file.sync();
            }
            Ok(())
        })
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.run(|s| s.dir.rename(from, to).then_some(()).ok_or_else(missing))
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.run(|s| s.dir.remove(name).then_some(()).ok_or_else(missing))
    }

    fn sync_dir(&mut self) -> io::Result<()> {
        self.run(|s| {
            if s.roll(s.sync) {
                return s.fail("directory sync failed");
            }
            if s.plant != Plant::DirSyncLies {
                s.dir.sync_names();
            }
            Ok(())
        })
    }
}

fn read_only<T>() -> io::Result<T> {
    Err(io::ErrorKind::PermissionDenied.into())
}

impl Disk for Peek<'_> {
    fn list(&mut self) -> io::Result<Vec<String>> {
        Ok(self.0.list())
    }
    fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        let file = self.0.file(name).ok_or_else(missing)?;
        Ok(file.read().to_vec())
    }
    fn write(&mut self, _: &str, _: u64, _: &[u8]) -> io::Result<()> {
        read_only()
    }
    fn truncate(&mut self, _: &str, _: u64) -> io::Result<()> {
        read_only()
    }
    fn sync(&mut self, _: &str) -> io::Result<()> {
        read_only()
    }
    fn rename(&mut self, _: &str, _: &str) -> io::Result<()> {
        read_only()
    }
    fn remove(&mut self, _: &str) -> io::Result<()> {
        read_only()
    }
    fn sync_dir(&mut self) -> io::Result<()> {
        read_only()
    }
}

/// The whole history on the disk: the log inside the snapshot, then the records.
fn history(dir: &Dir) -> Result<Vec<Event>, String> {
    let text = |e: &dyn std::fmt::Display| e.to_string();
    let recovery = zrig_store::read(&mut Peek(dir)).map_err(|e| text(&e))?;
    let mut events: Vec<Event> = Vec::new();
    if let Some(snapshot) = recovery.snapshot {
        #[derive(serde::Deserialize)]
        struct Saved {
            logic: Vec<Event>,
        }
        let saved: Saved = serde_json::from_slice(&snapshot.payload).map_err(|e| text(&e))?;
        events = saved.logic;
    }
    events.extend(stored_events(&mut Peek(dir)).map_err(|e| text(&e))?);
    Ok(events)
}

// ---- the stand-in session logic ----

/// What the logic was asked, and what it decided, since this was last taken. The
/// logic keeps it to itself, so the host under test cannot make it up.
#[derive(Default)]
struct Notes {
    causes: Vec<String>,
    events: Vec<EventBody>,
    effects: Vec<String>,
}

thread_local! {
    static NOTES: RefCell<Notes> = RefCell::default();
}

fn note_of(cause: &Cause<Provider>) -> String {
    match cause {
        Cause::Created => "created".into(),
        Cause::Restarted { .. } => "restarted".into(),
        Cause::Admit { actor, label, can } => format!("admit {actor} {label} {can:?}"),
        Cause::Revoke { actor } => format!("revoke {actor}"),
        Cause::Command { actor, command } => {
            let command = serde_json::to_string(command).expect("a command has string keys");
            format!("{actor} sent {command}")
        }
        Cause::Provider(provider) => format!("{provider:?}"),
        Cause::Tick => "tick".into(),
    }
}

/// Whether `stored` is all of `decided`, after some of what an earlier process
/// left unacknowledged. After a loss the host adds revocations of its own.
fn is_decided(stored: &[Event], left: &[EventBody], decided: &[EventBody], lost: bool) -> bool {
    let mut decided = decided.iter().rev();
    let mut left = left.iter().rev();
    let mut next = decided.next();
    for event in stored.iter().rev() {
        let Ok(body) = event.decode() else {
            return false;
        };
        let expected = match next {
            Some(expected) => *expected == body,
            None => {
                let mut rest = left.clone();
                let found = rest.any(|l| *l == body);
                if found {
                    left = rest;
                }
                found
            }
        };
        if expected {
            next = decided.next();
        } else if !(lost && matches!(body, EventBody::ActorRevoked(_))) {
            return false;
        }
    }
    next.is_none()
}

#[derive(Debug, Default)]
struct StandIn {
    state: State,
    log: Vec<Event>,
    receipts: BTreeMap<CommandId, (ActorId, Command, Outcome, u64)>,
    pending: BTreeMap<DispatchId, Target>,
}

#[derive(Debug)]
enum Provider {
    /// Something plausible happens, chosen by this number.
    Acts(u64),
    /// The provider takes a dispatch it was given.
    Took(DispatchId),
}

#[derive(Debug)]
enum Effect {
    Start(u64),
    Dispatch(DispatchId),
    /// Follows every dispatch, so that commits often have two effects and their
    /// order matters.
    Watch(DispatchId),
}

impl Logic for StandIn {
    type Provider = Provider;
    type Effect = Effect;

    fn new() -> Self {
        Self::default()
    }

    fn load(saved: &RawValue) -> Result<Self, String> {
        let log: Vec<Event> = serde_json::from_str(saved.get()).map_err(|e| e.to_string())?;
        let mut logic = Self::default();
        for event in &log {
            logic.apply(event);
        }
        Ok(logic)
    }

    fn save(&self) -> Result<Box<RawValue>, String> {
        serde_json::value::to_raw_value(&self.log).map_err(|e| e.to_string())
    }

    fn state(&self) -> &State {
        &self.state
    }

    fn apply(&mut self, event: &Event) {
        apply(&mut self.state, event);
        self.log.push(event.clone());
        match event.decode().expect("the stand-in wrote it") {
            EventBody::CommandRecorded(e) => {
                let receipt = (e.actor, e.command.clone(), e.outcome, event.cursor.sequence);
                self.receipts.insert(e.command.id, receipt);
            }
            EventBody::DispatchIntended(e) => {
                self.pending.insert(e.dispatch, e.target);
            }
            EventBody::DispatchUpdated(e) => {
                self.pending.remove(&e.dispatch);
            }
            _ => {}
        }
    }

    fn decide(&self, cause: Cause<Provider>, ids: &mut Ids) -> Decision<Effect> {
        NOTES.with_borrow_mut(|notes| notes.causes.push(note_of(&cause)));
        let out = self.answer(cause, ids);
        NOTES.with_borrow_mut(|notes| {
            notes.events.extend(out.events.iter().cloned());
            let effects = out.effects.iter().map(|e| format!("{e:?}"));
            notes.effects.extend(effects);
        });
        out
    }
}

impl StandIn {
    fn answer(&self, cause: Cause<Provider>, ids: &mut Ids) -> Decision<Effect> {
        let mut out = Decision::default();
        let known = |actor: &ActorId| self.state.actors.iter().find(|a| a.id == *actor);
        match cause {
            Cause::Created => {
                out.events.push(SessionCreated { title: None }.into());
                self.start_run(1, &mut out);
            }
            Cause::Restarted { .. } => {
                out.events.push(SessionRestarted {}.into());
                for (dispatch, target) in &self.pending {
                    let status = DispatchStatus::Unresolved;
                    out.events.push(update(dispatch, target, status, None));
                }
                self.end_turn(TurnOutcome::Lost, &mut out);
                let run = self.state.run.as_ref().map_or(0, |run| run.id);
                let reason = RunEnd::Exited;
                out.events.push(
                    RunEnded {
                        run,
                        reason,
                        exit_code: None,
                        detail: None,
                    }
                    .into(),
                );
                self.start_run(run + 1, &mut out);
            }
            Cause::Admit { actor, label, can } => {
                if known(&actor).is_none_or(|a| !a.revoked) {
                    out.events.push(ActorAdmitted { actor, label, can }.into());
                }
            }
            Cause::Revoke { actor } => {
                if known(&actor).is_some_and(|a| !a.revoked) {
                    out.events.push(ActorRevoked { actor }.into());
                }
            }
            Cause::Provider(Provider::Took(dispatch)) => self.took(&dispatch, ids, &mut out),
            Cause::Provider(Provider::Acts(roll)) => self.act(roll, ids, &mut out),
            Cause::Tick => {}
            Cause::Command { actor, command } => self.command(actor, command, ids, &mut out),
        }
        out
    }
}

fn update(
    dispatch: &DispatchId,
    target: &Target,
    status: DispatchStatus,
    turn: Option<TurnId>,
) -> EventBody {
    DispatchUpdated {
        dispatch: dispatch.clone(),
        target: target.clone(),
        status,
        detail: None,
        turn,
    }
    .into()
}

impl StandIn {
    fn turn(&self) -> Option<&TurnId> {
        let mut turns = self.state.turns.iter();
        turns.find(|t| t.outcome.is_none()).map(|t| &t.id)
    }

    fn start_run(&self, run: u64, out: &mut Decision<Effect>) {
        let label = "fake".into();
        out.events.push(RunStarting { run, label }.into());
        out.effects.push(Effect::Start(run));
    }

    fn end_turn(&self, outcome: TurnOutcome, out: &mut Decision<Effect>) {
        for request in &self.state.requests {
            if request.status == RequestStatus::Pending {
                out.events.push(
                    RequestWithdrawn {
                        request: request.id.clone(),
                        revision: request.revision,
                        reason: WithdrawReason::TurnEnded,
                    }
                    .into(),
                );
            }
        }
        if let Some(turn) = self.turn().cloned() {
            let detail = None;
            out.events.push(
                TurnEnded {
                    turn,
                    outcome,
                    detail,
                }
                .into(),
            );
        }
    }

    fn took(&self, dispatch: &DispatchId, ids: &mut Ids, out: &mut Decision<Effect>) {
        let Some(target) = self.pending.get(dispatch) else {
            return;
        };
        let mut turn = None;
        if let (Target::Item(_), Some(run)) = (target, &self.state.run) {
            let id = make!(TurnId, "{}", ids.text());
            turn = Some(id.clone());
            out.events.push(
                TurnStarted {
                    turn: id,
                    run: run.id,
                }
                .into(),
            );
        }
        let status = DispatchStatus::Acknowledged;
        out.events.push(update(dispatch, target, status, turn));
    }

    fn act(&self, roll: u64, ids: &mut Ids, out: &mut Decision<Effect>) {
        let Some(run) = &self.state.run else { return };
        if run.status == RunStatus::Starting {
            let (run, capabilities) = (run.id, BTreeMap::new());
            return out.events.push(RunReady { run, capabilities }.into());
        }
        let Some(turn) = self.turn().cloned() else {
            return;
        };
        match roll % 10 {
            0 => self.end_turn(TurnOutcome::Completed, out),
            1..4 => {
                let option = |id: &str, effect| ApprovalOption {
                    id: make!(OptionId, "{id}"),
                    label: id.into(),
                    effect,
                    scope: Scope::Once,
                    ends_turn: false,
                };
                let ask = Ask::Approval {
                    operation: Operation::Tool {
                        name: "tool".into(),
                        input: String::new(),
                    },
                    reason: None,
                    expands_access: Some(false),
                    options: vec![option("allow", zrig_core::proto::Effect::Allow)],
                };
                out.events.push(
                    RequestOpened {
                        request: make!(RequestId, "{}", ids.text()),
                        revision: 1,
                        turn: Some(turn),
                        item: None,
                        ask,
                        digest: "digest".into(),
                    }
                    .into(),
                );
            }
            _ => {
                for _ in 0..=roll / 10 % 3 {
                    out.events.push(
                        ItemAdded {
                            item: make!(ItemId, "{}", ids.text()),
                            turn: Some(turn.clone()),
                            kind: ItemKind::AgentMessage,
                            text: "x".repeat((roll / 100 % 90) as usize),
                            operation: None,
                            outcome: Some(ItemOutcome::Completed),
                            by: None,
                            command: None,
                        }
                        .into(),
                    );
                }
            }
        }
    }

    fn command(&self, actor: ActorId, command: Command, ids: &mut Ids, out: &mut Decision<Effect>) {
        if let Some((by, earlier, outcome, at)) = self.receipts.get(&command.id) {
            let same = *by == actor && *earlier == command;
            let reason = Reason::IdReused;
            out.reply = Some(Reply {
                outcome: if same {
                    outcome.clone()
                } else {
                    Outcome::Refused { reason }
                },
                recorded: same.then_some(*at),
            });
            return;
        }
        let checked = match &command.body {
            CommandBody::Submit(_) => check_submit(&self.state, &actor),
            CommandBody::Decide(d) => check_decide(&self.state, &actor, &d.request, d.revision),
            CommandBody::Interrupt(_) | CommandBody::Other(_) => Err(Reason::Unsupported),
        };
        let outcome = match checked {
            Err(reason) => Outcome::Rejected { reason },
            Ok(()) => {
                let (by, id) = (actor.clone(), command.id.clone());
                let target = if let CommandBody::Decide(d) = &command.body {
                    let (request, revision) = (d.request.clone(), d.revision);
                    out.events.push(
                        RequestDecided {
                            request: request.clone(),
                            revision,
                            answer: d.answer.clone(),
                            by,
                            command: id.clone(),
                        }
                        .into(),
                    );
                    Target::Request(request)
                } else {
                    let item = make!(ItemId, "{}", ids.text());
                    out.events.push(
                        ItemAdded {
                            item: item.clone(),
                            turn: None,
                            kind: ItemKind::UserMessage,
                            text: "go".into(),
                            operation: None,
                            outcome: Some(ItemOutcome::Completed),
                            by: Some(by),
                            command: Some(id.clone()),
                        }
                        .into(),
                    );
                    Target::Item(item)
                };
                let dispatch = make!(DispatchId, "{}", ids.text());
                out.effects.push(Effect::Dispatch(dispatch.clone()));
                out.effects.push(Effect::Watch(dispatch.clone()));
                out.events.push(
                    DispatchIntended {
                        dispatch,
                        command: id,
                        run: self.state.run.as_ref().map_or(0, |run| run.id),
                        target,
                    }
                    .into(),
                );
                Outcome::Accepted
            }
        };
        out.reply = Some(Reply {
            outcome: outcome.clone(),
            recorded: None,
        });
        out.events.push(
            CommandRecorded {
                actor,
                command,
                outcome,
            }
            .into(),
        );
    }
}

// ---- what is true ----

/// What the disk held when the host last said it had committed.
#[derive(Default)]
struct Truth {
    events: Vec<Event>,
    receipts: BTreeMap<CommandId, (ActorId, Outcome, u64)>,
    decided: BTreeSet<RequestId>,
    /// Dispatch intents, and whether the provider was given them.
    dispatches: BTreeMap<DispatchId, bool>,
    dispatched: BTreeSet<CommandId>,
    runs: BTreeMap<u64, bool>,
    /// Everyone ever admitted, and whether they were revoked.
    actors: BTreeMap<ActorId, bool>,
    /// Stored data was damaged since the host last opened.
    damaged: bool,
}

/// What a client must do about the history it knows.
#[derive(PartialEq, Eq)]
enum Kept {
    All,
    /// A new incarnation has begun.
    Part,
}

impl Truth {
    fn head(&self) -> u64 {
        self.events.len() as u64
    }

    fn admits(&self, actor: &ActorId) -> bool {
        self.actors.get(actor) == Some(&false)
    }

    fn replay(&self, upto: u64) -> State {
        let mut state = State::default();
        for event in &self.events[..upto as usize] {
            apply(&mut state, event);
        }
        state
    }

    fn has(&self, position: &Position) -> bool {
        let at = (position.cursor.sequence as usize).wrapping_sub(1);
        self.events
            .get(at)
            .is_some_and(|e| e.cursor == position.cursor && e.id == position.event)
    }

    /// The incarnation of the host that wrote last.
    fn incarnation(&self) -> Option<&IncarnationId> {
        self.events.last().map(|e| &e.cursor.incarnation)
    }

    /// Take over the history now on disk.
    fn advance(&mut self, disk: Vec<Event>) -> Result<Kept, (Rule, String)> {
        let kept = self.events.iter().zip(&disk).take_while(|(a, b)| a == b);
        let kept = kept.count();
        if let (true, Some(known)) = (self.damaged, self.incarnation()) {
            // Events that were stored but never acknowledged may have survived.
            let whole = kept == self.events.len();
            let mut rest = disk[kept..].iter();
            let survived = rest
                .position(|e| !whole || e.cursor.incarnation != *known)
                .filter(|n| disk[kept + n].cursor.incarnation != *known);
            if let Some(survived) = survived {
                return self.restart(disk, kept + survived);
            }
        }
        self.damaged = false;
        if kept < self.events.len() {
            let (had, has) = (self.events.len(), disk.len());
            let detail = format!("{had} events were committed, {has} are left, {kept} are equal");
            return Err((Rule::KeepsHistory, detail));
        }
        self.extend(disk, kept)?;
        Ok(Kept::All)
    }

    /// The host found damage and began a new incarnation after `kept` events.
    fn restart(&mut self, disk: Vec<Event>, kept: usize) -> Result<Kept, (Rule, String)> {
        let mut fresh = Truth::default();
        fresh.extend(disk[..kept].to_vec(), 0)?;
        let old = fresh.events.iter().map(|e| &e.cursor.incarnation);
        let old: BTreeSet<_> = old.chain(self.incarnation()).cloned().collect();
        let mut rest = disk[kept..].iter();
        if rest.any(|e| old.contains(&e.cursor.incarnation)) {
            let detail = format!("an old incarnation goes on after {kept} events");
            return Err((Rule::FencesAfterLoss, detail));
        }
        // The first event of the new incarnation may differ from those before.
        fresh.damaged = true;
        fresh.extend(disk, kept)?;
        fresh.damaged = false;
        if let Some((actor, _)) = fresh.actors.iter().find(|(_, revoked)| !**revoked) {
            let detail = format!("{actor} keeps its access after a loss");
            return Err((Rule::FencesAfterLoss, detail));
        }
        *self = fresh;
        Ok(Kept::Part)
    }

    fn extend(&mut self, disk: Vec<Event>, kept: usize) -> Result<(), (Rule, String)> {
        for event in disk.into_iter().skip(kept) {
            let at = self.head() + 1;
            if event.cursor.sequence != at {
                let detail = format!("event {} is at {at}", event.cursor.sequence);
                return Err((Rule::KeepsHistory, detail));
            }
            let same = self.events.last().is_none_or(|last| {
                let renewed = self.damaged && at == kept as u64 + 1;
                last.session == event.session
                    && (last.cursor.incarnation == event.cursor.incarnation || renewed)
            });
            if !same {
                let detail = format!("event {at} has another incarnation or session");
                return Err((Rule::KeepsIdentity, detail));
            }
            let body = event.decode().map_err(|e| {
                let detail = format!("event {at} cannot be read: {e:?}");
                (Rule::KeepsHistory, detail)
            })?;
            let mut once = true;
            match body {
                EventBody::ActorAdmitted(e) => {
                    self.actors.entry(e.actor).or_insert(false);
                }
                EventBody::ActorRevoked(e) => {
                    self.actors.insert(e.actor, true);
                }
                EventBody::RunStarting(e) => once = self.runs.insert(e.run, false).is_none(),
                EventBody::RequestDecided(e) => once = self.decided.insert(e.request),
                EventBody::DispatchIntended(e) => {
                    once = self.dispatches.insert(e.dispatch, false).is_none()
                        && self.dispatched.insert(e.command);
                }
                EventBody::CommandRecorded(e) => {
                    if !self.admits(&e.actor) {
                        let detail = format!("event {at} records a command without access");
                        return Err((Rule::OnlyAdmitted, detail));
                    }
                    let receipt = (e.actor, e.outcome, at);
                    once = self.receipts.insert(e.command.id, receipt).is_none();
                }
                _ => {}
            }
            if !once {
                let detail = format!("event {at}, {}, is a repetition", event.kind);
                return Err((Rule::Once, detail));
            }
            self.events.push(event);
        }
        Ok(())
    }
}

/// What one connection was told, as seen where the host hands over frames.
struct Conn {
    id: ConnId,
    client: usize,
    /// Its admission was not committed when it connected.
    unknown: bool,
    asked: Option<Option<Position>>,
    sent: Option<u64>,
    snapshot_due: bool,
    /// Command frames without a result yet, and whether they were made for an
    /// earlier incarnation.
    commands: Vec<(CommandId, bool)>,
    /// The driver broke this limit or rule, so the host may close.
    rude: Option<CloseReason>,
    closed: bool,
}

impl Conn {
    fn check(
        &mut self,
        truth: &Truth,
        actor: &ActorId,
        frame: &HostFrame,
        stopping: bool,
    ) -> Result<(), (Rule, String)> {
        let no = |rule, detail: String| Err((rule, detail));
        if self.closed {
            return no(Rule::TrueCloses, "a frame after `closed`".into());
        }
        if let HostFrame::Closed(Closed { reason }) = frame {
            self.closed = true;
            let fair = match reason {
                CloseReason::Revoked => truth.actors.get(actor) == Some(&true),
                CloseReason::Unauthorized => self.unknown,
                CloseReason::HostStopping => stopping,
                other => self.rude.as_ref() == Some(other),
            };
            return if fair {
                Ok(())
            } else {
                no(Rule::TrueCloses, format!("closed as {reason:?}"))
            };
        }
        if !truth.admits(actor) {
            return no(Rule::OnlyAdmitted, format!("{actor} was sent {frame:?}"));
        }
        match frame {
            HostFrame::Attached(a) => {
                let Some(asked) = self.asked.take() else {
                    return no(Rule::InOrder, "attached without asking".into());
                };
                let known = asked.as_ref().is_none_or(|p| {
                    truth.has(p) && Some(&p.cursor.incarnation) == truth.incarnation()
                });
                if known == (a.next == Next::Diverged) || a.head != truth.head() {
                    let detail = format!("{a:?} for {asked:?}, head is {}", truth.head());
                    return no(Rule::InOrder, detail);
                }
                self.sent = Some(asked.map_or(0, |p| p.cursor.sequence));
                self.snapshot_due = a.next != Next::Events;
            }
            HostFrame::Event(e) => {
                let at = e.cursor.sequence;
                if truth.events.get(at as usize - 1) != Some(e) {
                    return no(Rule::CommittedOnly, format!("event {at} is not committed"));
                }
                if Some(&e.cursor.incarnation) != truth.incarnation() {
                    return no(Rule::InOrder, format!("event {at} is from before a loss"));
                }
                if self.snapshot_due || self.sent.map(|s| s + 1) != Some(at) {
                    let detail = format!("event {at} after {:?}", self.sent);
                    return no(Rule::InOrder, detail);
                }
                self.sent = Some(at);
            }
            HostFrame::Snapshot(s) => {
                let at = s.cursor.sequence;
                if at > truth.head() {
                    return no(Rule::CommittedOnly, format!("a snapshot at {at}"));
                }
                let last = truth.events.get((at as usize).wrapping_sub(1));
                let same = last.map(|e| (&e.id, &e.cursor))
                    == s.event.as_ref().map(|e| (e, &s.cursor))
                    && s.state == truth.replay(at);
                if !same || self.sent.is_none_or(|sent| at < sent && !self.snapshot_due) {
                    let detail = format!("snapshot at {at} after {:?}, equal: {same}", self.sent);
                    return no(Rule::InOrder, detail);
                }
                self.sent = Some(at);
                self.snapshot_due = false;
            }
            HostFrame::Result(r) => {
                let asked = self.commands.iter().position(|(c, _)| *c == r.command);
                let stale = asked.is_some_and(|at| self.commands[at].1);
                let recorded = truth.receipts.get(&r.command);
                let same = if stale {
                    let reason = Reason::WrongIncarnation;
                    r.outcome == Outcome::Refused { reason } && r.sequence.is_none()
                } else {
                    // Another device's command ID gives nothing away.
                    let reused = Outcome::Refused {
                        reason: Reason::IdReused,
                    };
                    recorded.is_some_and(|(by, outcome, at)| {
                        let own = *outcome == r.outcome && Some(*at) == r.sequence;
                        let others = r.outcome == reused && r.sequence.is_none();
                        if by == actor { own } else { others }
                    })
                };
                let covered = |s| !self.snapshot_due && r.sequence.is_some_and(|at| at <= s);
                let foreign = recorded.is_some_and(|(by, ..)| by != actor);
                let explained = stale || foreign || self.sent.is_none_or(covered);
                if asked.is_none() || !same || !explained {
                    let detail = format!(
                        "{r:?}: asked {}, as recorded {same}, explained {explained}",
                        asked.is_some()
                    );
                    return no(Rule::TrueResults, detail);
                }
                asked.map(|at| self.commands.remove(at));
            }
            _ => {}
        }
        Ok(())
    }
}

fn frame_of(input: &Input<Provider>) -> Option<ConnId> {
    match input {
        Input::Frame { conn, .. } => Some(*conn),
        _ => None,
    }
}

// ---- the world ----

struct Client {
    actor: ActorId,
    replica: Option<Replica>,
    conn: Option<ConnId>,
    /// Sent by the host and not read yet. Lost with the connection.
    inbox: VecDeque<HostFrame>,
    /// Commands without an answer. They are sent again on every connection.
    waiting: Vec<Command>,
    /// Does not read.
    stalled: bool,
    /// Its access was taken away, though perhaps not committed yet.
    revoked: bool,
    /// The identity it gets when it is let in again after a loss. Until then it
    /// tries with the old one.
    renew: Option<ActorId>,
}

struct World {
    rng: Rng,
    disk: SimDisk,
    limits: Limits,
    host: Option<Host<StandIn, SimDisk>>,
    /// Chance in percent that a crash is a power loss.
    power: u64,
    session: Option<SessionId>,
    truth: Truth,
    conns: BTreeMap<ConnId, Conn>,
    clients: Vec<Client>,
    /// Damage still to be done, at most once per run. Never together with power
    /// loss: that pair can look like a tail that was never synced, which
    /// `docs/design/host.md` lists as not covered.
    damage: bool,
    /// The files before they were damaged.
    intact: BTreeMap<String, Vec<u8>>,
    /// The first event of the last commit but one, and of the last.
    commits: [Option<EventId>; 2],
    /// The host rightly refused to open what is left.
    over: bool,
    /// The key of every device that was ever let in.
    issued: BTreeMap<ActorId, Key>,
    /// What dead processes decided and nobody acknowledged.
    left: Vec<EventBody>,
    /// Effects of commits that the host has not handed over yet.
    owed: VecDeque<String>,
    /// Dispatches the provider holds. They die with the host.
    given: Vec<DispatchId>,
    stopping: bool,
    next: u64,
    breaches: Breaches,
    trail: VecDeque<String>,
}

const CLIENTS: usize = 3;

/// Run one seed. Returns the first breach of each rule, and what occurred.
pub fn run(seed: u64, plant: Plant) -> (Breaches, Counts) {
    let mut rng = Rng::new(seed);
    // Each seed has its own mix, as in the session simulator.
    let mut some = |max| {
        if rng.chance(50) { rng.range(1, max) } else { 0 }
    };
    let (kill, write, sync) = (some(15), some(15), some(25));
    let damage = rng.chance(35);
    let power = if damage { 0 } else { rng.range(0, 100) };
    let limits = Limits {
        history: rng.range(1, 40) as usize,
        history_bytes: rng.range(1, 20_000) as usize,
        records_per_snapshot: rng.range(1, 40),
        bytes_per_snapshot: rng.range(1, 40_000) as usize,
        replies: rng.range(1, 5) as usize,
    };
    let shared = Shared {
        dir: Dir::default(),
        rng: rng.fork(1),
        dead: false,
        failed: false,
        kill,
        write,
        sync,
        plant,
        counts: Counts::new(),
    };
    let client = |n| Client {
        actor: make!(ActorId, "device-{n}"),
        replica: None,
        conn: None,
        inbox: VecDeque::new(),
        waiting: vec![],
        stalled: false,
        revoked: false,
        renew: None,
    };
    let mut world = World {
        rng,
        disk: SimDisk(Rc::new(RefCell::new(shared))),
        limits,
        host: None,
        power,
        session: None,
        truth: Truth::default(),
        conns: BTreeMap::new(),
        clients: (0..CLIENTS).map(client).collect(),
        damage,
        intact: BTreeMap::new(),
        commits: [None, None],
        over: false,
        issued: BTreeMap::new(),
        left: vec![],
        owed: VecDeque::new(),
        given: vec![],
        stopping: false,
        next: 0,
        breaches: Breaches::new(),
        trail: VecDeque::new(),
    };
    NOTES.take();
    for _ in 0..300 {
        world.step();
        if world.over || !world.breaches.is_empty() {
            break; // Later findings would only follow from the first.
        }
    }
    if !world.over && world.breaches.is_empty() {
        world.finish();
    }
    let counts = std::mem::take(&mut world.disk.0.borrow_mut().counts);
    (world.breaches, counts)
}

impl World {
    fn note(&mut self, text: String) {
        if self.trail.len() == 24 {
            self.trail.pop_front();
        }
        self.trail.push_back(text);
    }

    fn hit(&mut self, what: &'static str) {
        self.disk.0.borrow_mut().hit(what);
    }

    fn breach(&mut self, rule: Rule, detail: String) {
        let trail: Vec<_> = self.trail.iter().map(String::as_str).collect();
        let text = format!("{detail}\n    after: {}", trail.join("\n           "));
        self.breaches.entry(rule).or_insert(text);
    }

    fn key(client: usize) -> Key {
        Key(Bytes32([client as u8 + 1; 32]))
    }

    fn open(&mut self) {
        {
            let mut disk = self.disk.0.borrow_mut();
            (disk.dead, disk.failed) = (false, false);
        }
        self.next += 1;
        let mut source = self.rng.fork(1000 + self.next);
        let ids = Ids::new(move || {
            let mut bytes = [0; 16];
            bytes[..8].copy_from_slice(&source.draw().to_be_bytes());
            bytes[8..].copy_from_slice(&source.draw().to_be_bytes());
            bytes
        });
        match Host::open(self.disk.clone(), ids, self.limits, self.next) {
            Ok(host) => {
                self.note(format!("open, {} events known", self.truth.head()));
                let session = host.session().clone();
                if self.session.get_or_insert_with(|| session.clone()) != &session {
                    self.breach(Rule::KeepsIdentity, "another session ID".into());
                }
                let before = self.truth.head();
                self.host = Some(host);
                self.stopping = false;
                self.advance();
                // The restart itself is at least two events.
                if before > 0 && self.truth.receipts.values().any(|(_, _, at)| *at > before) {
                    self.hit("unanswered command survived a crash");
                }
                self.check_keys();
            }
            Err(error) => {
                self.note(format!("open failed: {error}"));
                let refusal = match &error {
                    HostError::Store(StoreError::Unrecoverable(_)) => {
                        Some("refused to open after damage")
                    }
                    // The version byte and something else are damaged.
                    HostError::Store(StoreError::UnsupportedVersion { .. }) => {
                        Some("damage taken for another version")
                    }
                    _ => None,
                };
                if let (true, Some(what)) = (self.truth.damaged, refusal) {
                    self.hit(what);
                    self.over = true;
                    return self.judge_refusal(&error);
                }
                let io = matches!(&error, HostError::Store(StoreError::Io { .. }));
                if !io || !self.disk.0.borrow().failed {
                    self.breach(Rule::Reopens, format!("open refused: {error}"));
                }
                self.hit("open failed");
                self.crash();
            }
        }
    }

    /// Compares files with what they were, without decoding more than the length
    /// of the first record.
    fn judge_refusal(&mut self, error: &HostError) {
        const FIRST: &str = "log-00000000000000000001";
        const HEADERS: usize = 44 + 28;
        let disk = self.disk.0.borrow();
        let now = |name: &str| disk.dir.file(name).map(|file| file.read().to_vec());
        let snapshot = self
            .intact
            .iter()
            .find(|(name, bytes)| name.starts_with("snap-") && now(name).as_ref() == Some(*bytes));
        let first = self.intact.get(FIRST).is_some_and(|bytes| {
            let len = bytes.get(48..52).map_or(0, |len| {
                u32::from_le_bytes(len.try_into().expect("four bytes")) as usize
            });
            let record = bytes.get(..HEADERS + len).filter(|_| len > 0);
            record.is_some_and(|r| now(FIRST).is_some_and(|n| n.starts_with(r)))
        });
        let version = self.intact.iter().any(|(name, bytes)| {
            now(name).is_some_and(|n| n.len() > 7 && bytes.len() > 7 && n[7] != bytes[7])
        });
        let snapshot = snapshot.map(|(name, _)| name.clone());
        drop(disk);
        let readable = snapshot.is_some() || first;
        if matches!(
            error,
            HostError::Store(StoreError::UnsupportedVersion { .. })
        ) {
            if !version {
                let detail = format!("no version byte was changed: {error}");
                self.breach(Rule::RefusesOnlyLoss, detail);
            } else if readable {
                self.hit("refused for a version byte though older data is intact");
            }
        } else if readable {
            let detail = format!("{error}, but {snapshot:?} or the first record is intact");
            self.breach(Rule::RefusesOnlyLoss, detail);
        }
    }

    fn check_keys(&mut self) {
        let Some(host) = &self.host else { return };
        let kept = host.keys().iter().map(|(actor, key)| (actor.clone(), *key));
        let issued = self.issued.iter();
        let expected = issued
            .filter(|(actor, _)| self.truth.actors.contains_key(*actor))
            .map(|(actor, key)| (actor.clone(), *key));
        if !kept.eq(expected) {
            self.breach(Rule::KeepsKeys, "keys differ from admissions".into());
        }
    }

    /// The host said that it committed.
    fn advance(&mut self) {
        let before = self.truth.head() as usize;
        let read = history(&self.disk.0.borrow().dir);
        let advanced = match read {
            Ok(events) => self.truth.advance(events),
            Err(error) => Err((Rule::KeepsHistory, format!("cannot read the disk: {error}"))),
        };
        let notes = NOTES.take();
        if let Ok(kept) = &advanced {
            let events = &self.truth.events;
            let new = match (kept, self.truth.incarnation()) {
                (Kept::Part, Some(now)) => {
                    let old = |e: &&Event| e.cursor.incarnation != *now;
                    events.iter().take_while(old).count()
                }
                _ => before,
            };
            let lost = *kept == Kept::Part;
            if !is_decided(&events[new..], &self.left, &notes.events, lost) {
                let stored: Vec<_> = events[new..].iter().map(|e| e.kind.to_string()).collect();
                let detail = format!("stored {stored:?}, not what was decided");
                self.breach(Rule::Faithful, detail);
            }
            self.left.clear();
            if notes.effects.len() > 1 {
                self.hit("two effects in one commit");
            }
            self.owed.extend(notes.effects);
        }
        match advanced {
            Ok(Kept::All) => {
                if let Some(first) = self.truth.events.get(before) {
                    self.commits.swap(0, 1);
                    self.commits[1] = Some(first.id.clone());
                }
            }
            Ok(Kept::Part) => {
                self.note(format!("new incarnation, {} events", self.truth.head()));
                self.hit("new incarnation after damage");
                self.commits = [None, None];
                self.next += 1;
                // Everyone has to pair again, with what they had on their screens.
                for (n, client) in self.clients.iter_mut().enumerate() {
                    client.renew = Some(make!(ActorId, "device-{n}-{}", self.next));
                    client.revoked = true;
                }
            }
            Err((rule, detail)) => self.breach(rule, detail),
        }
    }

    /// Change, cut or delete one stored file.
    fn harm(&mut self) {
        self.damage = false;
        self.truth.damaged = true;
        self.hit("stored data damaged");
        let mut disk = self.disk.0.borrow_mut();
        let Shared { dir, rng, .. } = &mut *disk;
        let names = dir.list();
        let copy = |name: &String| Some((name.clone(), dir.file(name)?.read().to_vec()));
        self.intact = names.iter().filter_map(copy).collect();
        // The note of what was synced is gone, as after a power loss, and a
        // batch before the last one is damaged. The last batch still proves that
        // the damaged one had been synced.
        if let ([Some(earlier), Some(last)], true) = (&self.commits, rng.chance(25)) {
            let both = names.iter().find_map(|name| {
                let bytes = dir.file(name)?.read();
                let find = |id: &EventId| {
                    let id = id.as_str().as_bytes();
                    bytes.windows(id.len()).position(|w| w == id)
                };
                let found = name.starts_with("log-") && find(last).is_some();
                found.then(|| find(earlier))?.map(|at| (name.clone(), at))
            });
            if let Some((name, at)) = both {
                let file = dir.file_mut(&name).expect("it was listed");
                file.damage(at, 1, rng);
                dir.remove("mark");
                dir.sync_names();
                drop(disk);
                self.hit("older batch damaged and mark gone");
                return self.note(format!("{name} is changed at {at} and mark is gone"));
            }
        }
        let Some(name) = names.get(rng.range(0, names.len() as u64) as usize) else {
            return;
        };
        let file = dir.file_mut(name).expect("it was listed");
        let len = file.read().len() as u64;
        if rng.chance(15) && len > 7 {
            // The rest of the file proves that it is ours. This costs nothing, so
            // the rules for an undamaged disk still apply.
            file.damage(7, 1, rng);
            let text = format!("{name} has another version byte");
            drop(disk);
            self.truth.damaged = false;
            self.hit("only a version byte damaged");
            return self.note(text);
        }
        // Often near the end, where the newest events are.
        let from = if rng.chance(50) {
            len.saturating_sub(300)
        } else {
            0
        };
        let at = rng.range(from, len) as usize;
        let how = match rng.range(0, 5) {
            0 => {
                file.truncate(at);
                "cut"
            }
            1 => {
                dir.remove(name);
                dir.sync_names();
                "deleted"
            }
            _ => {
                let many = rng.range(1, 40) as usize;
                file.damage(at, many, rng);
                "changed"
            }
        };
        let text = format!("{name}, {len} bytes, is {how} at {at}");
        drop(disk);
        self.note(text);
    }

    /// The host process is gone, with everything it had not stored.
    fn crash(&mut self) {
        self.host = None;
        self.conns.clear();
        self.given.clear();
        self.owed.clear();
        self.left.extend(NOTES.take().events);
        for client in &mut self.clients {
            client.disconnect();
        }
        if self.rng.chance(self.power) {
            self.note("power loss".into());
            self.hit("power loss");
            let mut disk = self.disk.0.borrow_mut();
            let Shared { dir, rng, .. } = &mut *disk;
            dir.power_loss(rng);
        }
        if self.damage && self.truth.head() > 0 && self.rng.chance(30) {
            self.harm();
        }
    }

    fn input(&mut self, input: Input<Provider>) {
        let Some(host) = &mut self.host else { return };
        self.next += 1;
        // For a frame, the caller knows what it may cause.
        let expected = match &input {
            Input::Provider(Provider::Acts(roll)) => vec![format!("{:?}", Provider::Acts(*roll))],
            Input::Provider(Provider::Took(id)) => {
                vec![format!("{:?}", Provider::Took(id.clone()))]
            }
            Input::Tick => vec!["tick".into()],
            Input::Revoke { actor } => vec![format!("revoke {actor}")],
            Input::Admit {
                actor, label, can, ..
            } => vec![format!("admit {actor} {label} {can:?}")],
            Input::Frame { body, .. } => {
                let conn = self.conns.values().find(|c| Some(c.id) == frame_of(&input));
                let actor = conn.map(|c| self.clients[c.client].actor.clone());
                match (actor, serde_json::from_slice(body)) {
                    (Some(actor), Ok(ClientFrame::Command(command))) => {
                        vec![note_of(&Cause::Command { actor, command })]
                    }
                    _ => vec![],
                }
            }
            _ => vec![],
        };
        let optional = matches!(input, Input::Frame { .. });
        NOTES.with_borrow_mut(|notes| notes.causes.clear());
        let done = host.input(self.next, input);
        let causes = NOTES.with_borrow_mut(|notes| std::mem::take(&mut notes.causes));
        // A command may be refused before it gets to the logic. The answer to it
        // is checked elsewhere.
        if causes != expected && !(optional && causes.is_empty()) {
            let detail = format!("the logic was asked {causes:?}, not {expected:?}");
            self.breach(Rule::Faithful, detail);
        }
        if let Err(error) = done {
            let detail = format!("input failed: {error}");
            self.breach(Rule::CommitsWhenHealthy, detail);
        }
    }

    fn commit(&mut self) {
        let Some(host) = &mut self.host else { return };
        match host.commit() {
            Ok(()) => {
                let before = self.truth.head();
                self.advance();
                if self.truth.head() != before {
                    self.note(format!("commit up to {}", self.truth.head()));
                }
            }
            Err(error) => {
                self.note(format!("commit failed: {error}"));
                if !self.disk.0.borrow().failed {
                    let detail = format!("commit failed on a healthy disk: {error}");
                    self.breach(Rule::CommitsWhenHealthy, detail);
                }
                self.hit("commit failed");
                let conns: Vec<_> = self.conns.keys().copied().collect();
                let host = self.host.as_mut().expect("it was there above");
                let spoke = host.next_effect().is_some()
                    || conns.iter().any(|c| host.next_frame(*c).is_some());
                if spoke || host.commit().is_ok() {
                    let detail = "released something after a failed commit".into();
                    self.breach(Rule::SilentAfterFailure, detail);
                }
                self.crash();
            }
        }
    }

    fn step(&mut self) {
        if self.host.is_none() {
            return self.open();
        }
        let who = self.rng.range(0, CLIENTS as u64) as usize;
        match self.rng.range(0, 100) {
            0..5 => self.connect(who),
            5..8 => self.disconnect(who),
            8..22 => self.command(who),
            22..25 => self.again(who),
            25..45 => {
                let roll = self.rng.draw();
                self.input(Input::Provider(Provider::Acts(roll)));
            }
            45..50 => {
                if let Some(dispatch) = self.given.pop() {
                    self.input(Input::Provider(Provider::Took(dispatch)));
                }
            }
            50..53 => self.admit(who),
            53 if self.rng.chance(30) => {
                self.note(format!("revoke {who}"));
                self.clients[who].revoked = true;
                let actor = self.clients[who].actor.clone();
                self.input(Input::Revoke { actor });
            }
            54 => self.input(Input::Tick),
            55 => self.misbehave(who),
            56 => self.clients[who].stalled ^= true,
            57 if self.rng.chance(50) => {
                self.note("killed between calls".into());
                self.hit("killed between calls");
                self.crash();
            }
            58 if self.rng.chance(20) => {
                self.note("stop".into());
                self.stopping = true;
                self.input(Input::Stop);
                self.commit();
                (0..CLIENTS).for_each(|n| self.pull(n, 100));
                if self.host.is_some() {
                    self.crash();
                }
            }
            59..75 => self.commit(),
            75..80 => self.effects(),
            _ => {
                let many = self.rng.range(1, 12);
                self.pull(who, many);
                self.read(who);
            }
        }
    }

    fn admit(&mut self, who: usize) {
        self.note(format!("admit {who}"));
        if let Some(actor) = self.clients[who].renew.take() {
            self.disconnect(who);
            self.clients[who].actor = actor;
            self.clients[who].revoked = false;
        }
        let actor = self.clients[who].actor.clone();
        self.issued.insert(actor.clone(), Self::key(who));
        self.input(Input::Admit {
            actor,
            label: "device".into(),
            can: vec![CommandKind::Submit, CommandKind::Decide],
            key: Some(Self::key(who)),
        });
    }

    fn connect(&mut self, who: usize) {
        self.disconnect(who);
        let (Some(session), Some(_)) = (self.session.clone(), &self.host) else {
            return;
        };
        let unknown = !self.truth.actors.contains_key(&self.clients[who].actor);
        if unknown {
            self.hit("unknown device connected");
        }
        if self.clients[who].renew.is_some() {
            self.hit("device from before a loss connected");
        }
        self.next += 1;
        let conn = ConnId(self.next);
        let client = &mut self.clients[who];
        client.conn = Some(conn);
        client.replica.get_or_insert_with(|| Replica::new(session));
        let actor = client.actor.clone();
        let state = Conn {
            id: conn,
            client: who,
            unknown,
            asked: None,
            sent: None,
            snapshot_due: false,
            commands: vec![],
            rude: None,
            closed: false,
        };
        self.conns.insert(conn, state);
        self.note(format!("client {who} connects"));
        self.input(Input::Connected { conn, actor });
        let hello = Hello {
            schemas: vec![SCHEMA],
            client: "sim".into(),
            credential: None,
        };
        self.send(who, &ClientFrame::Hello(hello));
        self.attach(who);
        for command in self.clients[who].waiting.clone() {
            self.send(who, &ClientFrame::Command(command));
        }
    }

    fn disconnect(&mut self, who: usize) {
        if let Some(conn) = self.clients[who].conn {
            self.clients[who].disconnect();
            self.conns.remove(&conn);
            self.input(Input::Disconnected { conn });
        }
    }

    fn attach(&mut self, who: usize) {
        if let Some(replica) = &self.clients[who].replica {
            let attach = replica.attach();
            self.send(who, &ClientFrame::Attach(attach));
        }
    }

    /// Give the host a frame if it is willing to read one.
    fn send(&mut self, who: usize, frame: &ClientFrame) -> bool {
        let (Some(host), Some(id)) = (&self.host, self.clients[who].conn) else {
            return false;
        };
        let Some(conn) = self.conns.get_mut(&id) else {
            return false;
        };
        if !host.accepts_input(id) {
            return false;
        }
        // Every command so far has one answer, unless access ended meanwhile.
        let unread = conn.commands.len();
        if unread >= self.limits.replies && !self.clients[who].revoked {
            let detail = format!("{unread} answers unread, and the host still reads");
            self.breach(Rule::BoundedAnswers, detail);
            return false;
        }
        match frame {
            ClientFrame::Attach(attach) => conn.asked = Some(attach.after.clone()),
            ClientFrame::Detach(_) => {
                (conn.asked, conn.sent, conn.snapshot_due) = (None, None, false);
            }
            ClientFrame::Command(command) => {
                let stale = Some(&command.incarnation) != self.truth.incarnation();
                conn.commands.push((command.id.clone(), stale));
            }
            _ => {}
        }
        let body = serde_json::to_vec(frame).expect("a frame has string keys");
        self.input(Input::Frame { conn: id, body });
        true
    }

    fn command(&mut self, who: usize) {
        let client = &self.clients[who];
        let (Some(replica), Some(_)) = (&client.replica, client.conn) else {
            return;
        };
        let Some(cursor) = replica.cursor() else {
            return;
        };
        let requests = replica.state().requests.iter();
        let open: Vec<_> = requests
            .filter(|r| r.status == RequestStatus::Pending)
            .collect();
        // Any of them, so that one commit can hold two decisions.
        let one = self.rng.range(0, open.len() as u64) as usize;
        let body = match open.get(one) {
            Some(request) => CommandBody::Decide(Decide {
                request: request.id.clone(),
                revision: request.revision,
                digest: request.digest.clone(),
                answer: Answer::Option {
                    option: make!(OptionId, "allow"),
                },
            }),
            None => CommandBody::Submit(Submit { text: "go".into() }),
        };
        let command = Command {
            schema: SCHEMA,
            session: replica.session().clone(),
            incarnation: cursor.incarnation.clone(),
            id: make!(CommandId, "c{}", self.next),
            body,
        };
        self.next += 1;
        self.clients[who].waiting.push(command.clone());
        self.send(who, &ClientFrame::Command(command));
    }

    /// Repeat something on the same connection.
    fn again(&mut self, who: usize) {
        match self.rng.range(0, 6) {
            5 => {
                // The ID of a command that another device sent.
                let own = &self.clients[who].actor;
                let mut receipts = self.truth.receipts.iter();
                let other = receipts.find(|(_, (by, ..))| by != own);
                let at = self.truth.incarnation().cloned();
                if let (Some((id, _)), Some(incarnation), Some(session)) =
                    (other, at, self.session.clone())
                {
                    let command = Command {
                        schema: SCHEMA,
                        session,
                        incarnation,
                        id: id.clone(),
                        body: CommandBody::Submit(Submit { text: "go".into() }),
                    };
                    self.hit("another device's command ID used");
                    self.send(who, &ClientFrame::Command(command));
                }
            }
            4 => {
                // A position from a log that this host does not have.
                let replica = self.clients[who].replica.as_ref();
                let Some(mut attach) = replica.map(Replica::attach) else {
                    return;
                };
                if let Some(after) = &mut attach.after {
                    after.event = make!(EventId, "forged-{}", after.cursor.sequence);
                    self.hit("client named an unknown position");
                    self.send(who, &ClientFrame::Attach(attach));
                }
            }
            0 => {
                let session = self.session.clone();
                if let (Some(session), Some(_)) = (session, self.clients[who].conn) {
                    self.send(who, &ClientFrame::Detach(Detach { session }));
                    self.attach(who);
                }
            }
            1 => self.attach(who),
            _ => {
                if let Some(command) = self.clients[who].waiting.first().cloned() {
                    self.send(who, &ClientFrame::Command(command));
                }
            }
        }
    }

    /// Break a rule of the connection.
    fn misbehave(&mut self, who: usize) {
        let (Some(host), Some(id)) = (&self.host, self.clients[who].conn) else {
            return;
        };
        let Some(conn) = self.conns.get_mut(&id) else {
            return;
        };
        let reason = if host.accepts_input(id) {
            CloseReason::ProtocolError
        } else {
            CloseReason::TooSlow
        };
        conn.rude.get_or_insert(reason);
        self.hit("client broke the protocol");
        let body = b"{\"kind\":".to_vec();
        self.input(Input::Frame { conn: id, body });
    }

    fn effects(&mut self) {
        while let Some(effect) = self.host.as_mut().and_then(Host::next_effect) {
            let text = format!("{effect:?}");
            let owed = self.owed.pop_front();
            if owed.as_ref() != Some(&text) {
                let detail = format!("{text} handed over, but {owed:?} was next");
                self.breach(Rule::Faithful, detail);
            }
            let given = match &effect {
                // Its order and number are checked above.
                Effect::Watch(id) if self.truth.dispatches.contains_key(id) => continue,
                Effect::Watch(_) => None,
                Effect::Start(run) => self.truth.runs.get_mut(run),
                Effect::Dispatch(id) => self.truth.dispatches.get_mut(id),
            };
            match given {
                None => {
                    let detail = format!("{effect:?} is not committed");
                    self.breach(Rule::CommittedOnly, detail);
                }
                Some(true) => self.breach(Rule::Once, format!("{effect:?} given twice")),
                Some(given) => *given = true,
            }
            if let Effect::Dispatch(id) = effect {
                self.given.push(id);
            }
        }
        if let Some(kept) = self.owed.front() {
            let detail = format!("{kept} was committed and is not handed over");
            self.breach(Rule::Faithful, detail);
        }
    }

    /// Take frames from the host, as far as the transport has room.
    fn pull(&mut self, who: usize, many: u64) {
        let Some(id) = self.clients[who].conn else {
            return;
        };
        for _ in 0..many {
            if self.clients[who].inbox.len() >= 16 {
                return;
            }
            let Some(body) = self.host.as_mut().and_then(|h| h.next_frame(id)) else {
                return;
            };
            let frame: HostFrame = serde_json::from_slice(&body).expect("a frame is valid");
            let what = match &frame {
                HostFrame::Event(e) => format!("event {} {}", e.cursor.sequence, e.kind),
                HostFrame::Snapshot(s) => format!("snapshot at {}", s.cursor.sequence),
                other => format!("{other:?}"),
            };
            self.note(format!("client {who} is sent {what}"));
            if matches!(frame, HostFrame::Snapshot(_)) {
                self.hit("snapshot sent");
            }
            let actor = &self.clients[who].actor;
            let conn = self.conns.get_mut(&id).expect("a client's connection");
            debug_assert_eq!(conn.client, who);
            if let Err((rule, detail)) = conn.check(&self.truth, actor, &frame, self.stopping) {
                self.breach(rule, detail);
            }
            self.clients[who].inbox.push_back(frame);
        }
    }

    fn read(&mut self, who: usize) {
        let client = &mut self.clients[who];
        if client.stalled {
            return;
        }
        while let Some(frame) = client.inbox.pop_front() {
            if let HostFrame::Result(result) = &frame {
                client.waiting.retain(|c| c.id != result.command);
            }
            let closed = matches!(frame, HostFrame::Closed(_));
            let Some(replica) = &mut client.replica else {
                return;
            };
            replica.receive(frame);
            if let Sync::Resync { .. } | Sync::Gap { .. } = replica.sync() {
                let detail = format!("client {who} got to {:?}", replica.sync());
                return self.breach(Rule::Converges, detail);
            }
            if closed {
                return self.disconnect(who);
            }
        }
    }

    /// One last crash, then a healthy disk and patient clients.
    fn finish(&mut self) {
        self.crash();
        if self.damage && self.truth.head() > 0 {
            self.harm();
        }
        {
            let mut disk = self.disk.0.borrow_mut();
            (disk.kill, disk.write, disk.sync) = (0, 0, 0);
        }
        self.open();
        if self.over {
            return;
        }
        // A loss leaves nobody with access. Let some back in.
        (0..CLIENTS).for_each(|who| self.admit(who));
        self.commit();
        for who in 0..CLIENTS {
            self.clients[who].stalled = false;
            self.connect(who);
        }
        for _ in 0..200 {
            self.commit();
            self.effects();
            for who in 0..CLIENTS {
                self.pull(who, 16);
                self.read(who);
                // Answers that did not fit before.
                let conn = self.clients[who].conn.and_then(|c| self.conns.get(&c));
                let sent = conn.map(|c| c.commands.clone()).unwrap_or_default();
                let mut waiting = self.clients[who].waiting.iter();
                let unsent = waiting
                    .find(|c| !sent.iter().any(|(id, _)| *id == c.id))
                    .cloned();
                if let Some(command) = unsent {
                    self.send(who, &ClientFrame::Command(command));
                }
            }
            if !self.breaches.is_empty() {
                return;
            }
        }
        let state = self.truth.replay(self.truth.head());
        if !state.unsupported.is_empty() {
            let detail = format!("the stand-in wrote {:?}", state.unsupported);
            self.breach(Rule::Converges, detail);
        }
        for who in 0..CLIENTS {
            let client = &self.clients[who];
            if !self.truth.admits(&client.actor) {
                continue;
            }
            let conn = client.conn.and_then(|c| self.conns.get(&c));
            let sent = conn.and_then(|c| c.sent.filter(|_| !c.snapshot_due));
            if sent != Some(self.truth.head()) || !client.waiting.is_empty() {
                let detail = format!(
                    "client {who} was sent up to {sent:?} of {}, {} commands unanswered",
                    self.truth.head(),
                    client.waiting.len()
                );
                self.breach(Rule::Delivers, detail);
                continue;
            }
            let replica = client.replica.as_ref();
            let good = replica.is_some_and(|r| {
                *r.sync() == Sync::Live
                    && r.cursor().map(|c| c.sequence) == Some(self.truth.head())
                    && *r.state() == state
            });
            if !good {
                let detail = format!(
                    "client {who} ends in {:?} at {:?} of {}",
                    replica.map(Replica::sync),
                    replica.and_then(Replica::cursor).map(|c| c.sequence),
                    self.truth.head()
                );
                self.breach(Rule::Converges, detail);
            }
        }
    }
}

impl Client {
    fn disconnect(&mut self) {
        self.conn = None;
        self.inbox.clear();
        if let Some(replica) = &mut self.replica {
            replica.disconnected();
        }
    }
}
