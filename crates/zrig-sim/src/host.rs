//! The real `zrig-host` and `zrig-store`, driven under crashes and disk faults.
//!
//! With the stand-in for the session logic ([`run`]) this is evidence about
//! storage and delivery only. [`run_real`] uses the real one. Both save the whole
//! event log, which lets the checker read the full history from the disk without
//! asking the host.
//! Clients are real `zrig-core` replicas.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::rc::Rc;

use serde_json::value::RawValue;
use zrig_client::auth::{Bytes32, Key};
use zrig_core::proto::*;
use zrig_core::{
    Asked, Delivery, Name, Replica, Settled, Signal, Start, Sync, apply, check_decide, check_submit,
};
use zrig_host::host::{Cause, ConnId, Decision, Host, HostError, Ids, Input, Limits, Logic, Reply};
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
    /// A client is told `diverged` only when its new fence is in the log. No
    /// command that it made before then gets to the session logic again, also
    /// after a reconnect, a restart or compaction. Other clients keep their
    /// fences (RIG-EVT-005).
    Fences,
    /// Exactly the last event of each record is marked as the end of a commit
    /// (RIG-EVT-004).
    MarksCommits,
    /// A command always has the same digest, and no other command has it.
    OneDigest,
    /// Someone without access gets only a `closed` frame (RIG-AUTH-002).
    OnlyAdmitted,
    /// A connection is closed only for a reason that is true.
    TrueCloses,
    /// A host stops reading from a client that leaves its answers unread.
    BoundedAnswers,
    /// Events wait for a client one by one only up to the limit in number and size,
    /// or up to the latest commit. Past that it gets a snapshot. What the host says
    /// is waiting is what the client has not been sent (RIG-EVT-006).
    Bounded,
    /// Once all is committed, a client that takes frames is given everything it is
    /// owed, also while others do not read (RIG-EVT-006).
    Independent,
    /// Nothing is released after a failed commit.
    SilentAfterFailure,
    /// Device keys are stored together with the admission they belong to.
    KeepsKeys,
    /// Without faults, every client is sent everything up to the last event and
    /// an answer to every command.
    Delivers,
    /// A careful client says once what became of each of its commands. Accepted or
    /// rejected is what the host recorded. Refused means that it never had an effect,
    /// also later. Unknown is said only after something that makes it so, and once all
    /// events are here. A command in such doubt is not sent again. This is about
    /// `zrig-core`, not the host (RIG-CMD-001, RIG-EVT-005).
    Settles,
    /// Each client's replica gets to the same state as ordered replay. This is
    /// about `zrig-core`, not the host.
    Converges,
    /// Only with the real session logic. Each command has the outcome and the
    /// effect that the contract gives it, once, and nothing else has one. What a
    /// crash leaves in doubt is unresolved. No approval that may add access stays
    /// open. A turn that goes on after an interrupt shows, and another attempt is
    /// possible (RIG-CMD-001/002/003/004/005/006, RIG-AUTH-003).
    Follows,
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

mod fake;
mod real;
use fake::Fake;
use real::{Ending, Model, Offer, Outside, Scripted, carries, refuses, written};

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
    /// Calls that may have changed a file, also those that failed.
    changes: u64,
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
        self.0.borrow_mut().changes += 1;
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
        self.0.borrow_mut().changes += 1;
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
        self.0.borrow_mut().changes += 1;
        self.run(|s| s.dir.rename(from, to).then_some(()).ok_or_else(missing))
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.0.borrow_mut().changes += 1;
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
fn history(dir: &Dir) -> Result<Vec<Event>, (Rule, String)> {
    #[derive(serde::Deserialize)]
    struct Saved {
        logic: Box<RawValue>,
    }
    /// The real logic saves more than the log.
    #[derive(serde::Deserialize)]
    struct Real {
        log: Vec<Event>,
    }
    #[derive(serde::Deserialize)]
    struct Record {
        events: Vec<Event>,
    }
    fn text(error: impl std::fmt::Display) -> (Rule, String) {
        (Rule::KeepsHistory, format!("cannot read the disk: {error}"))
    }
    let recovery = zrig_store::read(&mut Peek(dir)).map_err(text)?;
    let mut events: Vec<Event> = Vec::new();
    if let Some(snapshot) = recovery.snapshot {
        let saved: Saved = serde_json::from_slice(&snapshot.payload).map_err(text)?;
        let logic = saved.logic.get();
        events = if logic.starts_with('[') {
            serde_json::from_str(logic).map_err(text)?
        } else {
            serde_json::from_str::<Real>(logic).map_err(text)?.log
        };
    }
    for record in recovery.records {
        let record: Record = serde_json::from_slice(&record.payload).map_err(text)?;
        let last = record.events.len();
        for (at, event) in record.events.iter().enumerate() {
            if event.ends_commit != (at + 1 == last) {
                let sequence = event.cursor.sequence;
                let detail = format!("event {sequence}, {} of {last} in its record", at + 1);
                return Err((Rule::MarksCommits, detail));
            }
        }
        events.extend(record.events);
    }
    Ok(events)
}

// ---- the stand-in session logic ----

/// What the logic was asked, and what it decided, since this was last taken. The
/// logic keeps it to itself, so the host under test cannot make it up.
#[derive(Default)]
struct Notes {
    causes: Vec<String>,
    /// Together with the fences that the host has to write itself.
    events: Vec<EventBody>,
    effects: Vec<String>,
    /// Each revision of a request, turn and item that began.
    shown: Vec<(RequestId, u64)>,
    turns: Vec<TurnId>,
    items: Vec<ItemId>,
    /// What must not follow from its cause.
    wrong: Vec<String>,
    /// Situations that only the logic can tell, because the log says nothing of them.
    seen: Vec<&'static str>,
    ends: Vec<(ItemId, Ending)>,
    /// Each command, and the digest that the host gave it.
    digests: Vec<(String, String)>,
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
        Cause::Command { actor, command, .. } => {
            let command = serde_json::to_string(command).expect("a command has string keys");
            format!("{actor} sent {command}")
        }
        Cause::Provider(provider) => format!("{provider:?}"),
        Cause::Tick => "tick".into(),
    }
}

/// Whether `stored` is all of `decided`, after some of what an earlier process
/// left unacknowledged. After a loss the host adds `history.lost` itself.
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
        } else if !(lost && matches!(body, EventBody::HistoryLost(_))) {
            return false;
        }
    }
    next.is_none()
}

/// Session logic that this world can drive.
trait Driven: Logic<Provider = Provider, Effect = Effect> {
    /// Whether it is the product's.
    const REAL: bool;
}

impl Driven for StandIn {
    const REAL: bool = false;
}

#[derive(Debug, Default)]
struct StandIn {
    state: State,
    log: Vec<Event>,
    /// With the end of the commit that recorded it.
    receipts: BTreeMap<CommandId, (ActorId, String, Outcome, u64)>,
    /// Recorded by the commit that is being applied.
    recorded: Option<CommandId>,
    pending: BTreeMap<DispatchId, Target>,
}

#[derive(Debug)]
enum Provider {
    /// Something plausible happens, chosen by this number.
    Acts(u64),
    /// The provider takes a dispatch it was given.
    Took(DispatchId),
    /// For the real logic: somebody starts a run.
    StartRun(Start),
    /// For the real logic: what this run says.
    Says(u64, Signal),
}

#[derive(Debug)]
enum Effect {
    Start(u64),
    Dispatch(DispatchId),
    /// Follows every dispatch, so that commits often have two effects and their
    /// order matters.
    Watch(DispatchId),
    /// From the real logic: a dispatch to this run.
    Call(u64, DispatchId, zrig_core::Call),
    /// Something else for the provider.
    Tell(zrig_core::Task),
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
                self.recorded = Some(e.command.clone());
                let receipt = (e.actor, e.digest, e.outcome, event.cursor.sequence);
                self.receipts.insert(e.command, receipt);
            }
            EventBody::DispatchIntended(e) => {
                self.pending.insert(e.dispatch, e.target);
            }
            EventBody::DispatchUpdated(e) => {
                self.pending.remove(&e.dispatch);
            }
            _ => {}
        }
        if event.ends_commit
            && let Some(id) = self.recorded.take()
            && let Some(receipt) = self.receipts.get_mut(&id)
        {
            receipt.3 = event.cursor.sequence;
        }
    }

    fn decide(&self, cause: Cause<Provider>, ids: &mut Ids) -> Decision<Effect> {
        noting(cause, |cause| self.answer(cause, ids))
    }
}

/// Decides, and notes what was asked and what came of it.
fn noting(
    cause: Cause<Provider>,
    answer: impl FnOnce(Cause<Provider>) -> Decision<Effect>,
) -> Decision<Effect> {
    NOTES.with_borrow_mut(|notes| {
        notes.causes.push(note_of(&cause));
        if let Cause::Command {
            command, digest, ..
        } = &cause
        {
            let command = serde_json::to_string(command).expect("a command has string keys");
            notes.digests.push((command, digest.clone()));
        }
    });
    let out = answer(cause);
    NOTES.with_borrow_mut(|notes| {
        notes.events.extend(out.events.iter().cloned());
        let effects = out.effects.iter().map(|e| format!("{e:?}"));
        notes.effects.extend(effects);
    });
    out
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
            Cause::Provider(Provider::StartRun(_) | Provider::Says(..)) | Cause::Tick => {}
            Cause::Command {
                actor,
                command,
                digest,
            } => self.command(actor, command, digest, ids, &mut out),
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
        out.events.push(
            RunStarting {
                run,
                label,
                directory: None,
                mode: None,
                continues: false,
            }
            .into(),
        );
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
            let ready = RunReady {
                run: run.id,
                capabilities: BTreeMap::new(),
                sandbox: None,
                approver: None,
                provider: None,
                continues: false,
            };
            return out.events.push(ready.into());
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
                    access: Some(Access::NeverSandboxed),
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
                // Sometimes a commit that is too long for any client.
                let many = if (roll / 1000).is_multiple_of(10) {
                    MAX_COMMIT as u64 + roll / 10 % 3
                } else {
                    roll / 10 % 3
                };
                for _ in 0..=many {
                    out.events.push(
                        ItemAdded {
                            item: make!(ItemId, "{}", ids.text()),
                            turn: Some(turn.clone()),
                            kind: ItemKind::AgentMessage,
                            text: "x".repeat((roll / 100 % 90) as usize),
                            operation: None,
                            outcome: Some(ItemOutcome::Completed),
                            resets_at: None,
                            by: None,
                            command: None,
                        }
                        .into(),
                    );
                }
            }
        }
    }

    fn command(
        &self,
        actor: ActorId,
        command: Command,
        digest: String,
        ids: &mut Ids,
        out: &mut Decision<Effect>,
    ) {
        if let Some((by, earlier, outcome, at)) = self.receipts.get(&command.id) {
            let same = *by == actor && *earlier == digest;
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
                            resets_at: None,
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
        // Not the last event of its commit, if there are others.
        let at = out.events.len().min(1);
        out.events.insert(
            at,
            CommandRecorded {
                actor,
                command: command.id,
                digest,
                outcome,
            }
            .into(),
        );
    }
}

// ---- what is true ----

/// What the disk held when the host last said it had committed.
#[derive(Clone, Default)]
struct Truth {
    events: Vec<Event>,
    /// Ordered replay of all of them.
    state: State,
    /// With the end of the commit that recorded it.
    receipts: BTreeMap<CommandId, (ActorId, Outcome, u64)>,
    decided: BTreeSet<RequestId>,
    /// The command behind each dispatch, and the run it is for.
    intents: BTreeMap<DispatchId, (CommandId, u64)>,
    /// Why a revision was withdrawn.
    withdrawn: BTreeMap<(RequestId, u64), WithdrawReason>,
    /// Dispatch intents, and whether the provider was given them.
    dispatches: BTreeMap<DispatchId, bool>,
    dispatched: BTreeSet<CommandId>,
    runs: BTreeMap<u64, bool>,
    /// Everyone admitted since history was last lost, and whether they were
    /// revoked.
    actors: BTreeMap<ActorId, bool>,
    /// Everyone ever admitted.
    known: BTreeSet<ActorId>,
    /// The fence of each actor, and where it was set.
    fences: BTreeMap<ActorId, (EventId, u64)>,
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

    /// Whether a commit ends at `sequence`, or nothing comes before it.
    fn ends_at(&self, sequence: u64) -> bool {
        sequence == 0 || self.events[sequence as usize - 1].ends_commit
    }

    /// The number of events in the commit that `sequence` is in.
    fn commit_len(&self, sequence: u64) -> usize {
        let (before, after) = self.events.split_at(sequence as usize - 1);
        let before = before.iter().rev().take_while(|e| !e.ends_commit).count();
        before + after.iter().take_while(|e| !e.ends_commit).count() + 1
    }

    fn replay(&self, upto: u64) -> State {
        if upto == self.head() {
            return self.state.clone();
        }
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
        if disk[kept].kind != "history.lost" {
            let detail = format!("the new incarnation starts with {}", disk[kept].kind);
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
        let mut recorded = None;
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
                EventBody::HistoryLost(_) => {
                    once = self.damaged && at == kept as u64 + 1;
                    self.actors.clear();
                    self.fences.clear();
                }
                EventBody::ActorAdmitted(e) => {
                    self.known.insert(e.actor.clone());
                    // New rights do not change the fence.
                    let fence = (event.id.clone(), at);
                    self.fences.entry(e.actor.clone()).or_insert(fence);
                    self.actors.entry(e.actor).or_insert(false);
                }
                EventBody::ActorFenced(e) => {
                    self.fences.insert(e.actor, (event.id.clone(), at));
                }
                EventBody::ActorRevoked(e) => {
                    self.actors.insert(e.actor, true);
                }
                EventBody::RunStarting(e) => once = self.runs.insert(e.run, false).is_none(),
                EventBody::RequestDecided(e) => once = self.decided.insert(e.request),
                EventBody::InterruptRequested(e) => {
                    self.withdraw(&e.turn, &WithdrawReason::Interrupted);
                }
                EventBody::TurnEnded(e) => {
                    self.withdraw(&e.turn, &WithdrawReason::TurnEnded);
                }
                EventBody::RequestWithdrawn(e) => {
                    self.withdrawn.insert((e.request, e.revision), e.reason);
                }
                EventBody::DispatchIntended(e) => {
                    let intent = (e.command.clone(), e.run);
                    self.intents.insert(e.dispatch.clone(), intent);
                    once = self.dispatches.insert(e.dispatch, false).is_none()
                        && self.dispatched.insert(e.command);
                }
                EventBody::CommandRecorded(e) => {
                    if !self.admits(&e.actor) {
                        let detail = format!("event {at} records a command without access");
                        return Err((Rule::OnlyAdmitted, detail));
                    }
                    let receipt = (e.actor, e.outcome, at);
                    recorded = Some(e.command.clone());
                    once = self.receipts.insert(e.command, receipt).is_none();
                }
                _ => {}
            }
            if !once {
                let detail = format!("event {at}, {}, is a repetition", event.kind);
                return Err((Rule::Once, detail));
            }
            if event.ends_commit
                && let Some(receipt) = recorded.take().and_then(|c| self.receipts.get_mut(&c))
            {
                receipt.2 = at;
            }
            apply(&mut self.state, &event);
            self.events.push(event);
        }
        Ok(())
    }

    /// Whether the provider refused the answer to this revision of a request.
    fn refused_answer(&self, (id, revision): &(RequestId, u64)) -> bool {
        let mut requests = self.state.requests.iter();
        let request = requests.find(|known| (&known.id, &known.revision) == (id, revision));
        let decision = request.and_then(|request| request.decision.as_ref());
        let dispatch = decision.and_then(|decision| decision.dispatch.as_ref());
        dispatch.is_some_and(|dispatch| dispatch.status == DispatchStatus::Refused)
    }

    /// The end of a turn, or an interrupt, ends what the turn asks. There is no event
    /// for each request.
    fn withdraw(&mut self, turn: &TurnId, reason: &WithdrawReason) {
        for request in &self.state.requests {
            if request.status == RequestStatus::Pending && request.turn.as_ref() == Some(turn) {
                let at = (request.id.clone(), request.revision);
                self.withdrawn.insert(at, reason.clone());
            }
        }
    }
}

/// A command frame without a result yet.
struct Unanswered {
    id: CommandId,
    /// The host must refuse it for this reason and leave no trace of it.
    refused: Option<Reason>,
}

/// An attach frame without an answer yet.
struct Attaching {
    number: u64,
    after: Option<Position>,
    /// The head when it was sent. A fence that it causes comes later.
    head: u64,
}

/// What one connection was told, as seen where the host hands over frames.
struct Conn {
    id: ConnId,
    client: usize,
    /// Its admission was not committed when it connected.
    unknown: bool,
    asked: Option<Attaching>,
    /// The number of the last attach that was answered.
    answered: u64,
    sent: Option<u64>,
    snapshot_due: bool,
    commands: Vec<Unanswered>,
    /// Pings without an answer.
    pings: VecDeque<u64>,
    /// The driver broke this limit or rule, so the host has to close.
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
        if let Some(reason) = &self.rude {
            let detail = format!("{frame:?} and not closed as {reason:?}");
            return no(Rule::TrueCloses, detail);
        }
        match frame {
            HostFrame::Attached(a) => {
                let Some(asked) = self.asked.take() else {
                    return no(Rule::InOrder, "attached without asking".into());
                };
                let after = asked.after.as_ref();
                let known = after.is_none_or(|p| {
                    truth.has(p) && Some(&p.cursor.incarnation) == truth.incarnation()
                });
                let from = after.map_or(0, |p| p.cursor.sequence);
                let head = truth.head();
                let right = match a.next {
                    Next::Diverged => !known,
                    // A client is never continued from inside a commit.
                    Next::Events => known && truth.ends_at(from),
                    // The latest commit is always kept, unless it is too long.
                    Next::Snapshot => {
                        let one = after.is_some() && truth.ends_at(from) && {
                            let rest = &truth.events[from as usize..];
                            rest.iter().filter(|e| e.ends_commit).count() <= 1
                                && rest.len() <= MAX_COMMIT
                        };
                        known && !one
                    }
                };
                let same = a.attach == asked.number && Some(&a.incarnation) == truth.incarnation();
                if !right || !same || a.head != head {
                    let detail = format!("{a:?} for {after:?}, head is {head}");
                    return no(Rule::InOrder, detail);
                }
                let fence = truth.fences.get(actor).map_or(0, |(_, at)| *at);
                if a.next == Next::Diverged && fence <= asked.head {
                    let detail = format!("{actor} is told to start again, its fence is at {fence}");
                    return no(Rule::Fences, detail);
                }
                self.answered = asked.number;
                self.sent = Some(from);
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
                if truth.commit_len(at) > MAX_COMMIT {
                    return no(Rule::InOrder, format!("event {at} is in a commit too long"));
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
                let actors = s.state.actors.iter();
                let mut fences = actors.map(|a| (&a.id, &a.fence));
                let same = last.map(|e| (&e.id, &e.cursor)) == Some((&s.event, &s.cursor))
                    && s.attach == self.answered
                    && truth.ends_at(at)
                    && s.state == truth.replay(at);
                if at == truth.head()
                    && let Some((actor, _)) = fences
                        .find(|(actor, fence)| truth.fences.get(actor).map(|f| &f.0) != Some(fence))
                {
                    let detail = format!("a snapshot has another fence for {actor}");
                    return no(Rule::Fences, detail);
                }
                if !same || self.sent.is_none_or(|sent| at < sent && !self.snapshot_due) {
                    let detail = format!("snapshot at {at} after {:?}, equal: {same}", self.sent);
                    return no(Rule::InOrder, detail);
                }
                self.sent = Some(at);
                self.snapshot_due = false;
            }
            HostFrame::Result(r) => {
                // The same command can be there twice, from before and after a fence.
                // An answer without events to wait for can then come first.
                let same = |c: &&Unanswered| c.id == r.command;
                let expects = |c: &Unanswered| {
                    let reason = c.refused.clone();
                    same(&c)
                        && reason.is_some_and(|reason| r.outcome == Outcome::Refused { reason })
                };
                let mut sent = self.commands.iter();
                let asked = sent.position(expects);
                let asked = asked.or_else(|| self.commands.iter().position(|c| same(&c)));
                let refused = asked.and_then(|at| self.commands[at].refused.clone());
                let recorded = truth.receipts.get(&r.command);
                let stale = refused.is_some();
                let same = if let Some(reason) = refused {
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
            HostFrame::Pong(pong) => {
                let asked = self.pings.pop_front();
                if asked != Some(pong.n) {
                    return no(Rule::TrueResults, format!("{pong:?} was not asked for"));
                }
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
    /// Commands without an answer. They are sent again on every connection. For a
    /// careful client, only what its replica wants to send and the host has not read.
    waiting: Vec<Command>,
    /// Leaves its commands to its replica, which sends them again only once the host
    /// has confirmed the position, as the protocol says. The others show that the host
    /// does not rely on it.
    careful: bool,
    /// Commands that were open when the host did not confirm the position, or of which
    /// a repeated copy was refused. Nobody can know what became of them.
    doubted: BTreeSet<CommandId>,
    /// Those sent more than once.
    repeated: BTreeSet<CommandId>,
    /// Those that it has not heard about.
    open: BTreeSet<CommandId>,
    /// The number of its latest attach, and whether that named a position.
    attach: Option<(u64, bool)>,
    /// The latest event whose sequence the host named to it.
    told: Option<Position>,
    /// It has to attach again, once the host reads from it.
    lost: bool,
    /// The log went back behind that, so the client may find a contradiction.
    rewound: bool,
    /// Does not read.
    stalled: bool,
    /// Its access was taken away, though perhaps not committed yet.
    revoked: bool,
    /// The identity it gets when it is let in again after a loss. Until then it
    /// tries with the old one.
    renew: Option<ActorId>,
}

struct World<L: Driven> {
    rng: Rng,
    disk: SimDisk,
    limits: Limits,
    host: Option<Host<L, SimDisk>>,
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
    /// Those that it has said something about.
    heard: BTreeMap<DispatchId, Vec<DispatchStatus>>,
    /// The provider of the real logic, once it was started.
    fake: Option<Fake>,
    /// The run of each dispatch, whether it is a message, and whether the driver left
    /// it out because the provider asked for something else by then.
    calls: BTreeMap<DispatchId, (u64, bool, bool)>,
    /// When the driver's time for an interrupt is over, with its run.
    due: Vec<(u64, u64, DispatchId)>,
    /// Interrupts whose time was over.
    late: BTreeSet<DispatchId>,
    /// How many providers were started.
    starts: u64,
    /// What the provider asked, for each revision that people saw.
    shown: BTreeMap<(RequestId, u64), Offer>,
    /// All that the provider has said about what each of its turns has used, as the
    /// contract has it written.
    used: BTreeMap<(u64, Name), Vec<Usage>>,
    /// What the provider calls each turn and item, with its start.
    turns: BTreeMap<TurnId, (u64, Name)>,
    items: BTreeMap<ItemId, (u64, Name)>,
    /// How each of them ended, as the provider said it first.
    ends: BTreeMap<ItemId, Ending>,
    /// Versions that the host refused or cancelled by itself. Whether the last thing it
    /// said was a denial.
    refused: BTreeMap<(u64, Name, u64), bool>,
    /// The provider has said something that is not committed.
    unheard: bool,
    /// The host has had no input since its last commit.
    settled: bool,
    /// The next input is a command frame, already noted for its connection.
    sending: bool,
    /// The host's clock, in milliseconds.
    clock: u64,
    /// Everyone let in, including what is staged, and whether they were revoked.
    staged: BTreeMap<ActorId, bool>,
    /// Those with a new fence that is staged.
    fencing: BTreeSet<ActorId>,
    /// When this process fenced each actor.
    fenced: BTreeMap<ActorId, Vec<u64>>,
    /// Every command that a client made, with its actor.
    made: BTreeMap<CommandId, (ActorId, Command)>,
    /// Everything that was ever recorded about a command. No restore takes this back.
    /// With the number of older copies put back by then.
    recorded: BTreeMap<CommandId, Vec<(Outcome, u64)>>,
    /// What careful clients said about their commands, with the same number.
    settlements: BTreeMap<CommandId, (Option<Outcome>, u64)>,
    /// Those made before their client was told `diverged` by this log.
    outdated: BTreeSet<CommandId>,
    digests: BTreeMap<String, String>,
    /// Commands that the provider was given, and how often an older copy had been
    /// put back by then. No restore can take this back.
    carried: BTreeMap<CommandId, u64>,
    restores: u64,
    /// The changes to the disk when it was last read.
    seen: u64,
    /// An older copy was put back and the host has not started since.
    restored: bool,
    /// Whether this seed puts older copies back.
    restoring: bool,
    copies: Vec<(Dir, Truth)>,
    /// Steps left in which the latest copy is likely to be put back.
    soon: u64,
    stopping: bool,
    next: u64,
    breaches: Breaches,
    trail: VecDeque<String>,
}

const CLIENTS: usize = 3;
/// From `docs/design/host.md`: how long a turn may go on after an interrupt, in
/// milliseconds, before the driver says so.
const LATE: u64 = 10_000;
/// From `docs/design/host.md`: new fences for one actor in this time.
const FENCES: usize = 8;
const FENCE_WINDOW: u64 = 60_000;

/// Run one seed. Returns the first breach of each rule, and what occurred.
pub fn run(seed: u64, plant: Plant) -> (Breaches, Counts) {
    drive(World::<StandIn>::new(seed, plant))
}

/// The same with the real session logic of `zrig-core`.
pub fn run_real(seed: u64) -> (Breaches, Counts) {
    drive(real_world(seed))
}

fn real_world(seed: u64) -> World<Scripted> {
    let world = World::<Scripted>::new(seed, Plant::None);
    if seed.is_multiple_of(3) {
        // A healthy disk, so that a run lives long enough for people to race.
        let mut disk = world.disk.0.borrow_mut();
        (disk.kill, disk.write, disk.sync) = (0, 0, 0);
    }
    world
}

fn drive<L: Driven>(mut world: World<L>) -> (Breaches, Counts) {
    for _ in 0..if L::REAL { 600 } else { 300 } {
        world.step();
        if world.over || !world.breaches.is_empty() {
            break; // Later findings would only follow from the first.
        }
    }
    if !world.over && world.breaches.is_empty() {
        world.finish();
    }
    if world.breaches.is_empty() {
        world.judge();
        world.check_settlements();
    }
    let counts = std::mem::take(&mut world.disk.0.borrow_mut().counts);
    (world.breaches, counts)
}

impl<L: Driven> World<L> {
    fn new(seed: u64, plant: Plant) -> Self {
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
            changes: 0,
        };
        let careful = rng.draw();
        let restoring = rng.chance(40);
        let client = |n| Client {
            careful: careful >> n & 1 == 1,
            actor: make!(ActorId, "device-{n}"),
            replica: None,
            conn: None,
            inbox: VecDeque::new(),
            waiting: vec![],
            doubted: BTreeSet::new(),
            repeated: BTreeSet::new(),
            open: BTreeSet::new(),
            attach: None,
            told: None,
            lost: false,
            rewound: false,
            stalled: false,
            revoked: false,
            renew: None,
        };
        let world = World {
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
            heard: BTreeMap::new(),
            fake: None,
            calls: BTreeMap::new(),
            due: vec![],
            late: BTreeSet::new(),
            starts: 0,
            shown: BTreeMap::new(),
            used: BTreeMap::new(),
            turns: BTreeMap::new(),
            items: BTreeMap::new(),
            ends: BTreeMap::new(),
            refused: BTreeMap::new(),
            unheard: false,
            settled: false,
            sending: false,
            clock: 1_000_000,
            staged: BTreeMap::new(),
            fencing: BTreeSet::new(),
            fenced: BTreeMap::new(),
            made: BTreeMap::new(),
            recorded: BTreeMap::new(),
            settlements: BTreeMap::new(),
            outdated: BTreeSet::new(),
            digests: BTreeMap::new(),
            carried: BTreeMap::new(),
            restores: 0,
            seen: 0,
            restored: false,
            restoring,
            copies: vec![],
            soon: 0,
            stopping: false,
            next: 0,
            breaches: Breaches::new(),
            trail: VecDeque::new(),
        };
        NOTES.take();
        world
    }

    fn outside(&self) -> Outside<'_> {
        Outside {
            made: &self.made,
            heard: &self.heard,
            late: &self.late,
            shown: &self.shown,
            turns: &self.turns,
            items: &self.items,
            used: &self.used,
            ends: &self.ends,
        }
    }

    /// Compares the whole history with the contract.
    fn judge(&mut self) {
        if !L::REAL {
            return;
        }
        let mut model = Model::default();
        let judged = model.judge(&self.truth.events, &self.truth.state, &self.outside());
        model.seen.into_iter().for_each(|what| self.hit(what));
        if let Err(detail) = judged {
            self.breach(Rule::Follows, detail);
        }
    }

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
        self.fenced.clear();
        match Host::open(self.disk.clone(), ids, self.limits, self.clock) {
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
                self.staged = self.truth.actors.clone();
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
        // Under its temporary name it is an unfinished write, which nobody relies on.
        let is_snapshot = |name: &str| name.starts_with("snap-") && !name.ends_with(".tmp");
        let snapshot = self
            .intact
            .iter()
            .find(|(name, bytes)| is_snapshot(name) && now(name).as_ref() == Some(*bytes));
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
            .filter(|(actor, _)| self.truth.known.contains(*actor))
            .map(|(actor, key)| (actor.clone(), *key));
        if !kept.eq(expected) {
            self.breach(Rule::KeepsKeys, "keys differ from admissions".into());
        }
    }

    /// The host said that it committed.
    fn advance(&mut self) {
        let changes = self.disk.0.borrow().changes;
        let idle = NOTES.with_borrow(|n| n.events.is_empty() && n.effects.is_empty());
        if idle && changes == self.seen {
            return; // Nothing was written, so the files say what they said.
        }
        self.seen = changes;
        let before = self.truth.head() as usize;
        let read = history(&self.disk.0.borrow().dir);
        let advanced = match read {
            Ok(events) => self.truth.advance(events),
            Err(breach) => Err(breach),
        };
        self.fencing.clear();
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
            for event in events.iter().skip(before.min(new)) {
                if let Ok(EventBody::CommandRecorded(e)) = event.decode() {
                    let known = self.recorded.entry(e.command).or_default();
                    known.push((e.outcome, self.restores));
                }
            }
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
                let new = self.truth.events.len();
                if new > before && self.truth.commit_len(new as u64) > MAX_COMMIT {
                    self.hit("commit too long for clients");
                }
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
                // The same name may be used again.
                let same = self.rng.draw();
                for (n, client) in self.clients.iter_mut().enumerate() {
                    client.renew = Some(if same >> n & 1 == 1 {
                        client.actor.clone()
                    } else {
                        make!(ActorId, "device-{n}-{}", self.next)
                    });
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
    fn stop(&mut self) {
        self.host = None;
        self.fake = None;
        self.unheard = false;
        self.conns.clear();
        self.given.clear();
        self.due.clear();
        self.owed.clear();
        self.fencing.clear();
        self.left.extend(NOTES.take().events);
        for client in &mut self.clients {
            client.disconnect();
        }
    }

    /// It stops, and perhaps something happens to the files.
    fn crash(&mut self) {
        self.stop();
        if self.rng.chance(self.power) {
            self.note("power loss".into());
            self.hit("power loss");
            let mut disk = self.disk.0.borrow_mut();
            let Shared { dir, rng, .. } = &mut *disk;
            dir.power_loss(rng);
        }
        if self.restoring && !self.copies.is_empty() && self.rng.chance(20) {
            self.restore();
        } else if self.damage && self.truth.head() > 0 && self.rng.chance(30) {
            self.harm();
        }
    }

    /// Someone copies the whole directory, for a backup.
    fn copy(&mut self) {
        let copy = (self.disk.0.borrow().dir.copy(), self.truth.clone());
        if self.copies.len() == 2 {
            self.copies.remove(0);
        }
        self.copies.push(copy);
        self.soon = 40;
        for client in &mut self.clients {
            client.stalled |= self.rng.chance(50);
        }
        self.note(format!("copied at {}", self.truth.head()));
    }

    /// Someone puts an older copy back while the host is stopped. Nothing in the
    /// directory shows it. What the provider was given stays done.
    fn restore(&mut self) {
        self.judge();
        let at = self.rng.range(0, self.copies.len() as u64) as usize;
        let (dir, truth) = &self.copies[at];
        let (dir, truth) = (dir.copy(), truth.clone());
        self.note(format!("a copy at {} is put back", truth.head()));
        self.hit("older copy put back");
        if truth.incarnation() != self.truth.incarnation() {
            self.hit("copy from before a loss put back");
        }
        self.disk.0.borrow_mut().dir = dir;
        self.truth = truth;
        self.restores += 1;
        self.restored = true;
        self.left.clear();
        self.commits = [None, None];
        // What was made before a fence that this log does not have can count
        // again, until its client is told that it diverged.
        self.outdated.clear();
        for client in &mut self.clients {
            client.stalled = false;
            // Access that was taken away after the copy is back. Nothing can
            // notice that (`docs/design/host.md`).
            client.revoked = self.truth.actors.get(&client.actor) == Some(&true);
            client.rewound |= client.told.take_if(|told| !self.truth.has(told)).is_some();
        }
    }

    fn input(&mut self, input: Input<Provider>) {
        let Some(host) = &mut self.host else { return };
        self.settled = false;
        self.next += 1;
        // The host must refuse the command in this frame.
        let conn = frame_of(&input).and_then(|id| self.conns.get(&id));
        let command = conn
            .filter(|_| self.sending)
            .and_then(|c| c.commands.last());
        let refused = command.and_then(|c| c.refused.clone());
        let by = conn.map(|c| &self.clients[c.client].actor);
        // Another device may use the same ID for something new.
        let own = |id| self.made.get(id).map(|(actor, _)| actor) == by;
        let outdated = command.filter(|c| self.outdated.contains(&c.id) && own(&c.id));
        let outdated = outdated.map(|c| c.id.clone());
        // For a frame, the caller knows what it may cause.
        let expected = match &input {
            Input::Provider(told) => vec![format!("{told:?}")],
            Input::Tick => vec!["tick".into()],
            Input::Revoke { actor } => vec![format!("revoke {actor}")],
            Input::Admit {
                actor, label, can, ..
            } => vec![format!("admit {actor} {label} {can:?}")],
            Input::Frame { body, .. } => {
                let conn = self.conns.values().find(|c| Some(c.id) == frame_of(&input));
                let actor = conn.map(|c| self.clients[c.client].actor.clone());
                match (actor, serde_json::from_slice(body)) {
                    (Some(actor), Ok(ClientFrame::Command(command))) if refused.is_none() => {
                        let digest = String::new();
                        vec![note_of(&Cause::Command {
                            actor,
                            command,
                            digest,
                        })]
                    }
                    _ => vec![],
                }
            }
            _ => vec![],
        };
        let optional = matches!(input, Input::Frame { .. });
        NOTES.with_borrow_mut(|notes| notes.causes.clear());
        let said = match &input {
            Input::Provider(Provider::Says(run, signal)) => Some((*run, signal.clone())),
            _ => None,
        };
        let done = host.input(self.clock, input);
        self.name(said);
        let (causes, digests, wrong, seen) = NOTES.with_borrow_mut(|notes| {
            (
                std::mem::take(&mut notes.causes),
                std::mem::take(&mut notes.digests),
                std::mem::take(&mut notes.wrong),
                std::mem::take(&mut notes.seen),
            )
        });
        seen.into_iter().for_each(|what| self.hit(what));
        if let Some(what) = wrong.first() {
            self.breach(Rule::Follows, what.clone());
        }
        for (command, digest) in digests {
            let known = self.digests.get(&command);
            let others = known.is_none() && self.digests.values().any(|d| *d == digest);
            if others || known.is_some_and(|known| *known != digest) {
                self.breach(Rule::OneDigest, format!("{digest} for {command}"));
            }
            self.digests.insert(command, digest);
        }
        if let (false, Some(what)) = (
            causes.is_empty(),
            outdated.or(refused.as_ref().map(|_| make!(CommandId, "it"))),
        ) {
            let detail =
                format!("{what} got to the logic, to be refused as {refused:?}: {causes:?}");
            self.breach(Rule::Fences, detail);
        }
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
                self.unheard = false;
                self.advance();
                if self.truth.head() != before {
                    self.note(format!("commit up to {}", self.truth.head()));
                    if self.restoring && self.breaches.is_empty() && self.rng.chance(6) {
                        self.copy();
                    }
                }
                self.settled = self.host.is_some();
                self.check_queues();
                self.check_interrupts();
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
            self.open();
            if self.host.is_some() && std::mem::take(&mut self.restored) {
                // Clients come back some time after that, when the provider runs.
                if L::REAL {
                    // The run starts, and says that it supports everything.
                    for _ in 0..2 {
                        self.provider(24 * 82);
                        self.commit();
                        self.effects();
                    }
                } else {
                    self.input(Input::Provider(Provider::Acts(0)));
                    self.commit();
                }
            }
            return;
        }
        self.clock += self.rng.range(0, 3_000);
        let over = self.due.iter().position(|(at, ..)| *at <= self.clock);
        if let Some(over) = over {
            let (_, run, dispatch) = self.due.remove(over);
            self.takes_long(run, dispatch);
        }
        // Some clients have seen nothing newer by then.
        self.soon = self.soon.saturating_sub(1);
        if self.soon > 0 && self.rng.chance(3) {
            self.note("stopped to put a copy back".into());
            self.stop();
            return self.restore();
        }
        let who = self.rng.range(0, CLIENTS as u64) as usize;
        if self.soon > 0 && self.rng.chance(20) {
            // Work that the copy does not have, while some clients sleep.
            self.command(who);
            self.commit();
            return self.effects();
        }
        match self.rng.range(0, 100) {
            0..5 => self.connect(who),
            5..8 => self.disconnect(who),
            8..22 => self.command(who),
            22..26 => self.again(who),
            26..45 => {
                for _ in 0..=u64::from(L::REAL) {
                    let roll = self.rng.draw();
                    self.provider(roll);
                }
            }
            45..50 => {
                if let Some(dispatch) = self.given.pop() {
                    self.news(dispatch);
                }
            }
            50..53 => self.admit(who),
            53 if self.rng.chance(30) => {
                self.note(format!("revoke {who}"));
                self.clients[who].revoked = true;
                let actor = self.clients[who].actor.clone();
                if let Some(revoked) = self.staged.get_mut(&actor) {
                    *revoked = true;
                }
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
            75..80 => {
                self.cross();
                self.effects();
            }
            _ => {
                let many = self.rng.range(1, 12);
                self.pull(who, many);
                self.read(who);
            }
        }
    }

    /// Notes what the provider asked behind each revision that this input opened, and
    /// its names for the turns and items that began.
    fn name(&mut self, said: Option<(u64, Signal)>) {
        let (shown, turns, items, ends) = NOTES.with_borrow_mut(|notes| {
            (
                std::mem::take(&mut notes.shown),
                std::mem::take(&mut notes.turns),
                std::mem::take(&mut notes.items),
                std::mem::take(&mut notes.ends),
            )
        });
        let start = self.fake.as_ref().map_or(0, |fake| fake.start);
        let (turn, item) = match said.as_ref().map(|(_, signal)| signal) {
            Some(Signal::TurnStarted { turn } | Signal::TurnEnded { turn, .. }) => {
                (Some(*turn), None)
            }
            Some(Signal::Dispatch { turn, .. }) => (*turn, None),
            Some(Signal::RequestOpened { turn, item, .. }) => (*turn, *item),
            Some(Signal::ItemStarted { item, turn, .. }) => (*turn, Some(*item)),
            Some(Signal::ItemOutput { item, .. } | Signal::ItemEnded { item, .. }) => {
                (None, Some(*item))
            }
            _ => (None, None),
        };
        for id in turns {
            let known = turn.map(|turn| self.turns.insert(id.clone(), (start, turn)));
            if known != Some(None) {
                self.breach(Rule::Follows, format!("{id} begins after {said:?}"));
            }
        }
        for id in items {
            let known = item.map(|item| self.items.insert(id.clone(), (start, item)));
            if known != Some(None) {
                self.breach(Rule::Follows, format!("{id} begins after {said:?}"));
            }
        }
        // The first end of an item that began is recorded as it was said, and nothing else.
        let expected = said.as_ref().and_then(|(_, signal)| {
            let Signal::ItemEnded {
                item,
                outcome,
                stopped_by,
                exit_code,
                ..
            } = signal
            else {
                return None;
            };
            let mut known = self.items.iter();
            let (id, _) = known.find(|(_, name)| **name == (start, *item))?;
            let ending = Ending {
                outcome: outcome.clone(),
                stopped_by: stopped_by.clone(),
                exit_code: *exit_code,
            };
            (!self.ends.contains_key(id)).then(|| (id.clone(), ending))
        });
        if ends != Vec::from_iter(expected.clone()) {
            self.breach(
                Rule::Follows,
                format!("{ends:?} is recorded after {said:?}"),
            );
        }
        self.ends.extend(expected);
        let offer = said
            .as_ref()
            .and_then(|(run, signal)| Offer::of(start, *run, signal));
        let once = shown.len() < 2;
        for (id, revision) in shown {
            let known = offer
                .clone()
                .map(|offer| self.shown.insert((id.clone(), revision), offer));
            if known != Some(None) || !once {
                let detail = format!("revision {revision} of {id} opens after {said:?}");
                self.breach(Rule::Follows, detail);
            }
        }
    }

    /// The provider does something.
    fn provider(&mut self, roll: u64) {
        let told = if !L::REAL {
            Provider::Acts(roll)
        } else if let Some(fake) = self.fake.as_mut().filter(|fake| !fake.ended) {
            // Mostly it waits for an answer, or nobody would come to give one.
            if fake.waits().next().is_some() && self.rng.chance(60) {
                return;
            }
            let Some((run, signal)) = fake.act(roll) else {
                return;
            };
            if let Signal::Usage { turn, usage } = &signal {
                // It counts from the start of its turn on, and only from the turn's run.
                let turn = (fake.start, *turn);
                if run == fake.run && self.turns.values().any(|known| *known == turn) {
                    let said = self.used.entry(turn).or_default();
                    said.push(written(*usage));
                }
            }
            if let Some(dispatch) = fake.closed.take() {
                let heard = self.heard.entry(dispatch).or_default();
                heard.push(DispatchStatus::Closed);
            }
            Provider::Says(run, signal)
        } else {
            Provider::StartRun(fake::start(roll))
        };
        self.unheard = true;
        self.note(format!("{told:?}"));
        self.input(Input::Provider(told));
    }

    /// The provider may change what it asks while an answer is on its way.
    fn cross(&mut self) {
        if !L::REAL || !self.owed.iter().any(|e| e.contains("Answer")) || self.rng.chance(50) {
            return;
        }
        let fake = self.fake.as_mut().filter(|fake| !fake.ended);
        if let Some((run, signal)) = fake.and_then(Fake::repeat) {
            let told = Provider::Says(run, signal);
            self.hit("request repeated while an answer was on its way");
            self.unheard = true;
            self.note(format!("{told:?}"));
            self.input(Input::Provider(told));
        }
    }

    /// The provider says what became of a dispatch.
    fn news(&mut self, dispatch: DispatchId) {
        let mut status = DispatchStatus::Acknowledged;
        if !L::REAL {
            return self.input(Input::Provider(Provider::Took(dispatch)));
        }
        let (.., left_out) = self.calls[&dispatch];
        // Few get as far as an answer, so more of these are refused.
        let fake = self.fake.as_ref();
        let answers = fake.is_some_and(|fake| fake.has_answer(&dispatch));
        if left_out || (answers && self.rng.chance(40)) {
            status = DispatchStatus::Refused;
        } else {
            status = [
                DispatchStatus::Sent,
                DispatchStatus::Refused,
                DispatchStatus::Unresolved,
                status,
                status,
            ][self.rng.range(0, 5) as usize];
            // It may say something else later.
            if self.rng.chance(40) {
                self.given.push(dispatch.clone());
            }
        }
        self.says_of(dispatch, status);
    }

    fn says_of(&mut self, dispatch: DispatchId, status: DispatchStatus) {
        let (run, message, _) = self.calls[&dispatch];
        let heard = self.heard.get(&dispatch);
        let is_final = heard.is_some_and(|heard| {
            heard.contains(&DispatchStatus::Acknowledged)
                || heard.contains(&DispatchStatus::Refused)
        });
        if let (Some(fake), DispatchStatus::Refused, false) = (&mut self.fake, status, is_final)
            && fake.run == run
            && fake.refuses(&dispatch)
        {
            self.hit("provider waits on after it refused an answer");
        }
        let starts = message && status == DispatchStatus::Acknowledged;
        let fake = self.fake.as_mut();
        let fake = fake.filter(|fake| starts && fake.run == run && !fake.ended);
        let turn = fake.map(Fake::turn);
        self.heard.entry(dispatch.clone()).or_default().push(status);
        let signal = Signal::Dispatch {
            dispatch,
            status,
            detail: None,
            turn,
        };
        self.unheard = true;
        self.note(format!("run {run}: {signal:?}"));
        self.input(Input::Provider(Provider::Says(run, signal)));
    }

    /// The driver's time for an interrupt is over, whatever the provider has said by
    /// then. A real driver says so once, and not of one that was refused or whose turn
    /// has ended. This one may, because the two can cross.
    fn takes_long(&mut self, run: u64, dispatch: DispatchId) {
        match self.rng.range(0, 4) {
            0 => self.says_of(dispatch.clone(), DispatchStatus::Refused),
            1 => self.news(dispatch.clone()),
            _ => {}
        }
        if self.rng.chance(30) {
            self.due.push((self.clock, run, dispatch.clone()));
        }
        self.late.insert(dispatch.clone());
        let signal = Signal::InterruptDelayed { dispatch };
        self.note(format!("run {run}: {signal:?}"));
        self.input(Input::Provider(Provider::Says(run, signal)));
    }

    /// Hands an answer to the provider if it still asks this. It must then be the
    /// version that the person saw. Returns whether it was left out.
    fn deliver(&mut self, run: u64, id: &DispatchId, asked: Asked, sent: &CommandBody) -> bool {
        let fake = self.fake.as_mut();
        let Some(fake) = fake.filter(|fake| fake.run == run && !fake.ended) else {
            return true;
        };
        let start = fake.start;
        if !fake.takes(asked, Some(id.clone())) {
            self.hit("answer left out, because the request changed");
            return true;
        }
        if let CommandBody::Decide(sent) = sent {
            let saw = self.shown.get(&(sent.request.clone(), sent.revision));
            if saw.is_none_or(|saw| (saw.start, saw.run, saw.asked) != (start, run, asked)) {
                let detail = format!("an answer to {saw:?} reaches {asked:?}");
                self.breach(Rule::Follows, detail);
            }
        }
        false
    }

    /// The host refuses or cancels a request by itself, for the reason in the log and in
    /// the way that the contract names for it. It may cancel one after a denial, which the
    /// adapter may not take, and one whose answer was refused. It does each only once.
    fn told(&mut self, task: &zrig_core::Task) {
        let (run, asked, option) = match task {
            zrig_core::Task::Decline {
                run,
                request,
                option,
            } => (*run, *request, Some(option)),
            zrig_core::Task::Withdraw { run, request } => (*run, *request, None),
            _ => return self.breach(Rule::Follows, format!("{task:?} is not for telling")),
        };
        let Some(fake) = self.fake.as_mut().filter(|fake| fake.run == run) else {
            return self.breach(Rule::Follows, format!("{task:?} is for another run"));
        };
        let start = fake.start;
        // An adapter does not take every denial. The provider then goes on waiting.
        if option.is_none() || self.rng.chance(70) {
            fake.takes(asked, None);
        }
        let mut shown = self.shown.iter();
        let found = shown.find(|(_, offer)| (offer.start, offer.asked) == (start, asked));
        let reason = found.and_then(|(at, _)| self.truth.withdrawn.get(at));
        let version = (start, asked.name, asked.version);
        let before = self.refused.insert(version, option.is_some());
        let good = found.is_some_and(|(at, offer)| match (before, reason) {
            (None, Some(reason)) => refuses(&offer.ask, reason, option),
            (None, None) => option.is_none() && self.truth.refused_answer(at),
            (Some(denial), _) => denial && option.is_none(),
        });
        let late = reason.is_none();
        if !good {
            let ask = found.map(|(_, offer)| &offer.ask);
            let detail = format!("{task:?} after {before:?}, for {reason:?} of {ask:?}");
            self.breach(Rule::Follows, detail);
        }
        if option.is_some() {
            self.hit("request refused by the host with a denial");
        } else if late {
            self.hit("request withdrawn after its answer was refused");
        }
    }

    /// People see exactly the requests that the provider waits for, and what it said last
    /// about what each turn has used.
    fn compare(&mut self) {
        let live = self.truth.state.run.as_ref();
        let live = live.filter(|run| run.status != RunStatus::Ended);
        let Some((fake, _)) = self.fake.as_ref().zip(live).filter(|(fake, live)| {
            fake.run == live.id && !fake.ended && !self.unheard && self.host.is_some()
        }) else {
            return;
        };
        let key = |start: u64, asked: Asked| Some((start, asked.name, asked.version));
        let waits: Vec<_> = fake.waits().map(|asked| key(fake.start, asked)).collect();
        let requests = self.truth.state.requests.iter();
        let open = requests.filter(|r| r.status == RequestStatus::Pending);
        // One that nobody asked is `None`, and one that is shown twice stays twice.
        let offer = |r: &Request| self.shown.get(&(r.id.clone(), r.revision));
        let open = open.map(|r| offer(r).and_then(|offer| key(offer.start, offer.asked)));
        let mut open: Vec<_> = open.collect();
        open.sort_unstable();
        if waits != open {
            let detail = format!("the provider waits for {waits:?}, and people see {open:?}");
            return self.breach(Rule::Follows, detail);
        }
        let wrong = self.truth.state.turns.iter().find_map(|turn| {
            let of_it = self.turns.get(&turn.id);
            let of_it = of_it.filter(|(start, _)| *start == fake.start)?;
            let said = self.used.get(of_it).and_then(|said| said.last());
            (said != turn.usage.as_ref()).then(|| format!("{said:?} is shown as {turn:?}"))
        });
        if let Some(detail) = wrong {
            self.breach(Rule::Follows, detail);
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
        self.staged.entry(actor.clone()).or_insert(false);
        self.input(Input::Admit {
            actor,
            label: "device".into(),
            can: vec![
                CommandKind::Submit,
                CommandKind::Decide,
                CommandKind::Interrupt,
            ],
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
        let reason = CloseReason::Revoked;
        let admitted = self.staged.get(&client.actor) == Some(&false);
        let ended = |r: &Replica| *r.sync() == Sync::Closed { reason };
        if admitted && client.replica.as_ref().is_some_and(ended) {
            // An older copy gave it access again. It is final for a replica, so
            // this device has started again.
            client.replica = None;
            client.waiting.clear();
            client.open.clear();
        }
        client.replica.get_or_insert_with(|| Replica::new(session));
        let actor = client.actor.clone();
        let state = Conn {
            id: conn,
            client: who,
            unknown,
            asked: None,
            answered: 0,
            sent: None,
            snapshot_due: false,
            commands: vec![],
            pings: VecDeque::new(),
            rude: None,
            closed: false,
        };
        self.conns.insert(conn, state);
        self.note(format!("client {who} connects"));
        self.input(Input::Connected { conn, actor });
        let hello = Hello {
            schemas: vec![SCHEMA],
            client: "sim".into(),
        };
        self.send(who, &ClientFrame::Hello(hello));
        self.attach(who);
        if self.clients[who].careful {
            return;
        }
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
        if let Some(replica) = &mut self.clients[who].replica {
            let attach = replica.attach();
            if self.send(who, &ClientFrame::Attach(attach)) {
                self.clients[who].lost = false;
            }
        }
    }

    /// Give the host a frame if it is willing to read one.
    fn send(&mut self, who: usize, frame: &ClientFrame) -> bool {
        if let ClientFrame::Attach(attach) = frame {
            // Also a forged one, because its replica counts it too.
            self.clients[who].attach = Some((attach.attach, attach.after.is_some()));
        }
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
        let unread = conn.commands.len() + conn.pings.len();
        if unread >= self.limits.replies && !self.clients[who].revoked {
            let detail = format!("{unread} answers unread, and the host still reads");
            self.breach(Rule::BoundedAnswers, detail);
            return false;
        }
        match frame {
            ClientFrame::Attach(attach) => {
                conn.asked = Some(Attaching {
                    number: attach.attach,
                    after: attach.after.clone(),
                    head: self.truth.head(),
                });
                let lost = attach.after.as_ref().is_some_and(|p| {
                    !self.truth.has(p) || Some(&p.cursor.incarnation) != self.truth.incarnation()
                });
                let actor = &self.clients[who].actor;
                if lost && self.staged.get(actor) == Some(&false) {
                    let times = self.fenced.entry(actor.clone()).or_default();
                    times.retain(|at| self.clock - at < FENCE_WINDOW);
                    if times.len() < FENCES {
                        times.push(self.clock);
                        let actor = actor.clone();
                        self.fencing.insert(actor.clone());
                        let fence = ActorFenced { actor }.into();
                        NOTES.with_borrow_mut(|notes| notes.events.push(fence));
                    } else {
                        conn.rude = Some(CloseReason::ProtocolError);
                        self.disk.0.borrow_mut().hit("too many fences");
                    }
                }
            }
            ClientFrame::Ping(ping) => conn.pings.push_back(ping.n),
            ClientFrame::Detach(_) => {
                (conn.asked, conn.sent, conn.snapshot_due) = (None, None, false);
            }
            ClientFrame::Command(command) => {
                let actor = &self.clients[who].actor;
                let fence = self.truth.fences.get(actor).map(|(fence, _)| fence);
                let refused = if Some(&command.session) != self.session.as_ref() {
                    Some(Reason::WrongSession)
                } else if Some(&command.incarnation) != self.truth.incarnation() {
                    Some(Reason::WrongIncarnation)
                } else if fence != Some(&command.fence) || self.fencing.contains(actor) {
                    self.disk.0.borrow_mut().hit("command with an old fence");
                    Some(Reason::Fenced)
                } else {
                    None
                };
                let id = command.id.clone();
                conn.commands.push(Unanswered { id, refused });
                self.sending = true;
            }
            _ => {}
        }
        let body = serde_json::to_vec(frame).expect("a frame has string keys");
        self.input(Input::Frame { conn: id, body });
        self.sending = false;
        true
    }

    fn command(&mut self, who: usize) {
        let client = &mut self.clients[who];
        let (Some(replica), Some(_)) = (&mut client.replica, client.conn) else {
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
        let body = if L::REAL {
            vary(body, replica.state(), &mut self.rng)
        } else {
            body
        };
        let id = make!(CommandId, "c{}", self.next);
        let command = if client.careful {
            replica.command(&client.actor, id, body)
        } else {
            // Also while it is not live.
            let mut actors = replica.state().actors.iter();
            let actor = actors.find(|a| a.id == client.actor);
            actor.map(|actor| Command {
                schema: SCHEMA,
                session: replica.session().clone(),
                incarnation: cursor.incarnation.clone(),
                fence: actor.fence.clone(),
                id,
                body,
            })
        };
        let Some(command) = command else { return };
        let made = (client.actor.clone(), command.clone());
        self.made.insert(command.id.clone(), made);
        self.next += 1;
        self.clients[who].waiting.push(command.clone());
        if self.clients[who].careful {
            self.clients[who].open.insert(command.id);
            // It names a wrong position first, and asks again at once with its own. So it
            // never hears of the new fence, and the command from between is refused.
            let again = self.rng.chance(5) && self.forge(who);
            self.flush(who);
            self.clients[who].lost |= again;
        } else {
            self.send(who, &ClientFrame::Command(command));
        }
    }

    /// Names a position from a log that this host does not have. Whether the host read it.
    fn forge(&mut self, who: usize) -> bool {
        let replica = self.clients[who].replica.as_mut();
        let Some(mut attach) = replica.map(Replica::attach) else {
            return false;
        };
        if let Some(after) = &mut attach.after {
            after.event = make!(EventId, "forged-{}", after.cursor.sequence);
            self.hit("client named an unknown position");
        }
        self.send(who, &ClientFrame::Attach(attach))
    }

    /// Sends what the replica of a careful client wants to send, as far as the host reads.
    fn flush(&mut self, who: usize) {
        while let Some(command) = self.clients[who].waiting.first().cloned() {
            if !self.send(who, &ClientFrame::Command(command)) {
                return;
            }
            self.clients[who].waiting.remove(0);
        }
    }

    /// What a careful client says about a command, against what the host did.
    /// `unfounded` is why "unknown" would be wrong.
    fn settled(&mut self, who: usize, said: Settled, unfounded: Option<&'static str>) {
        let Settled { command, outcome } = said;
        let id = command.id.clone();
        let client = &self.clients[who];
        let recorded = self.recorded.get(&id).map_or(&[][..], Vec::as_slice);
        let was_accepted = recorded.iter().any(|(o, _)| *o == Outcome::Accepted);
        let wrong = if self.made.get(&id).map(|(_, made)| made) != Some(&command) {
            Some("never made it like that")
        } else {
            match &outcome {
                // Whether it had an effect is checked at the end.
                Some(Outcome::Refused { .. }) => {
                    let again = client.repeated.contains(&id);
                    again.then_some("another copy may have run")
                }
                Some(outcome) => {
                    let is_true = recorded.iter().any(|(known, _)| known == outcome);
                    (!is_true).then_some("nothing like that was recorded")
                }
                None => unfounded,
            }
        };
        self.hit(match &outcome {
            Some(Outcome::Accepted) => "client told: accepted",
            Some(Outcome::Rejected { .. }) => "client told: rejected",
            Some(Outcome::Refused { .. }) => "client told: refused",
            None if was_accepted => "client told: unknown, and it was accepted",
            None => "client told: unknown, and it was not accepted",
        });
        let said = format!("client {who} says that {id} is {outcome:?}");
        self.note(said.clone());
        self.clients[who].open.remove(&id);
        if let Some(wrong) = wrong {
            self.breach(Rule::Settles, format!("{said}, but {wrong}"));
        }
        if let Some(before) = self.settlements.insert(id, (outcome, self.restores)) {
            self.breach(Rule::Settles, format!("{said}, and before {before:?}"));
        }
    }

    /// Someone who hears that a command had no effect may do it again. So it must not have
    /// one later either.
    fn check_settlements(&mut self) {
        let (mut wrong, mut limit) = (None, false);
        for (id, (outcome, said)) in &self.settlements {
            let accepted = self.recorded.get(id).into_iter().flatten();
            let accepted = accepted.filter(|(outcome, _)| *outcome == Outcome::Accepted);
            let mut effects = accepted.map(|(_, at)| at).chain(self.carried.get(id));
            match outcome {
                // Another copy was decided anew by an older log, and its client could not
                // notice. A documented limit.
                Some(Outcome::Rejected { .. }) => {
                    if effects.clone().any(|at| at >= said) {
                        wrong = Some(id);
                    }
                    limit |= effects.next().is_some();
                }
                // There was only one copy.
                Some(Outcome::Refused { .. }) if effects.next().is_some() => wrong = Some(id),
                _ => {}
            }
        }
        let wrong = wrong.map(|id| format!("{id} had an effect, and its client heard of none"));
        if limit {
            self.hit("known limit: rejected after an older copy, and it had run");
        }
        if let Some(detail) = wrong {
            self.breach(Rule::Settles, detail);
        }
    }

    /// Repeat something on the same connection.
    fn again(&mut self, who: usize) {
        match self.rng.range(0, 10) {
            9 => {
                self.next += 1;
                self.send(who, &ClientFrame::Ping(Ping { n: self.next }));
            }
            8 => {
                // Something it sent long ago, perhaps before it was fenced.
                let own = &self.clients[who].actor;
                let made = self.made.values().filter(|(by, _)| by == own);
                let made: Vec<_> = made.map(|(_, command)| command).collect();
                let at = self.rng.range(0, made.len() as u64) as usize;
                if let (Some(command), false) = (made.get(at), self.clients[who].careful) {
                    let command = (*command).clone();
                    self.send(who, &ClientFrame::Command(command));
                }
            }
            7 => {
                // A command for another session. The connection stays open.
                let made = self.made.values().next_back();
                if let Some((_, mut command)) = made.cloned() {
                    command.session = make!(SessionId, "elsewhere");
                    command.id = make!(CommandId, "e{}", self.next);
                    self.hit("command for another session");
                    self.send(who, &ClientFrame::Command(command));
                }
            }
            6 => {
                // A position inside a commit, which no correct client names.
                let now = self.truth.incarnation();
                let events = self.truth.events.iter();
                let inside =
                    events.filter(|e| !e.ends_commit && Some(&e.cursor.incarnation) == now);
                let inside: Vec<_> = inside.map(|e| (e.cursor.clone(), e.id.clone())).collect();
                let at = self.rng.range(0, inside.len() as u64) as usize;
                let replica = self.clients[who].replica.as_mut();
                if let (Some((cursor, event)), Some(replica)) = (inside.get(at).cloned(), replica) {
                    let mut attach = replica.attach();
                    // Its own copy has to be from this incarnation too, or the
                    // answer cannot fit it.
                    let own = |p: &Position| {
                        self.truth.has(p) && p.cursor.incarnation == cursor.incarnation
                    };
                    if attach.after.as_ref().is_some_and(own) {
                        attach.after = Some(Position { cursor, event });
                        self.hit("client named a position inside a commit");
                    }
                    self.send(who, &ClientFrame::Attach(attach));
                }
            }
            5 => {
                // The ID of a command that another device sent.
                let own = &self.clients[who].actor;
                let mut receipts = self.truth.receipts.iter();
                let other = receipts.find(|(_, (by, ..))| by != own);
                let at = self.truth.incarnation().cloned();
                let fence = self.truth.fences.get(own).map(|(fence, _)| fence.clone());
                if let (Some((id, _)), Some(incarnation), Some(session), Some(fence)) =
                    (other, at, self.session.clone(), fence)
                {
                    let command = Command {
                        schema: SCHEMA,
                        session,
                        incarnation,
                        fence,
                        id: id.clone(),
                        body: CommandBody::Submit(Submit { text: "go".into() }),
                    };
                    self.hit("another device's command ID used");
                    self.send(who, &ClientFrame::Command(command));
                }
            }
            4 => {
                // A position from a log that this host does not have. Sometimes
                // more often than the host allows.
                let many = if self.rng.chance(30) { 12 } else { 1 };
                for _ in 0..many {
                    if !self.forge(who) {
                        return;
                    }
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
                if self.clients[who].careful {
                    self.flush(who);
                } else if let Some(command) = self.clients[who].waiting.first().cloned() {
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
                Effect::Tell(task) => {
                    self.note(format!("the provider is told {task:?}"));
                    self.told(task);
                    continue;
                }
                Effect::Call(run, id, call) => {
                    self.note(format!("run {run} is asked for {call:?}"));
                    let intent = self.truth.intents.get(id);
                    let sent = intent.filter(|(_, meant)| meant == run);
                    let sent = sent.and_then(|(command, _)| self.made.get(command));
                    let sent = sent.map(|(_, sent)| sent.body.clone());
                    let start = self.fake.as_ref().filter(|fake| fake.run == *run);
                    let start = start.map(|fake| fake.start);
                    // What the provider calls this turn.
                    let turn = |turn: &TurnId| {
                        let (by, name) = self.turns.get(turn)?;
                        (Some(*by) == start).then_some(*name)
                    };
                    let mut left_out = false;
                    match (&sent, call) {
                        (Some(sent), _) if !carries(call, sent, turn) => {
                            let detail = format!("run {run} is asked for {call:?}, not {sent:?}");
                            self.breach(Rule::Follows, detail);
                        }
                        (Some(sent), zrig_core::Call::Answer { request, .. }) => {
                            left_out = self.deliver(*run, id, *request, sent);
                        }
                        (Some(_), _) => {}
                        (None, _) => {
                            let detail = format!("run {run} is asked for {call:?} by {intent:?}");
                            self.breach(Rule::Follows, detail);
                        }
                    }
                    let message = matches!(call, zrig_core::Call::Submit { .. });
                    self.calls.insert(id.clone(), (*run, message, left_out));
                    if matches!(call, zrig_core::Call::Interrupt { .. }) {
                        self.due.push((self.clock + LATE, *run, id.clone()));
                    }
                    self.truth.dispatches.get_mut(id)
                }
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
            if let (Effect::Start(run), true) = (&effect, L::REAL) {
                self.starts += 1;
                self.fake = Some(Fake::new(self.starts, *run));
            }
            if let Effect::Dispatch(id) | Effect::Call(_, id, _) = effect {
                if let Some((command, _)) = self.truth.intents.get(&id).cloned() {
                    let now = self.restores;
                    match self.carried.insert(command.clone(), now) {
                        Some(before) if before == now => {
                            let detail = format!("the provider was given {command} twice");
                            self.breach(Rule::Once, detail);
                        }
                        // The copy has neither the receipt nor the fence, and its
                        // client could not notice. A documented limit.
                        Some(_) => self.hit("known limit: run twice after an older copy"),
                        None => {}
                    }
                }
                self.given.push(id);
            }
        }
        if let Some(kept) = self.owed.front() {
            let detail = format!("{kept} was committed and is not handed over");
            self.breach(Rule::Faithful, detail);
        }
        self.compare();
    }

    /// What a client has not been sent of the events that it gets one by one: their
    /// number, their size and whether the host has to drop them for a snapshot.
    /// Counted from the files.
    fn unsent(&self, conn: &Conn) -> Option<(usize, usize, bool)> {
        let sent = conn.sent.filter(|_| !conn.snapshot_due)?;
        let events = self.truth.events.get(sent as usize..)?;
        let size = |e| serde_json::to_vec(e).expect("it was read as JSON").len();
        let bytes = events.iter().map(size).sum();
        let over = events.len() > self.limits.history || bytes > self.limits.history_bytes;
        // The latest commit is always kept.
        let several = events.iter().filter(|e| e.ends_commit).count() > 1;
        Some((events.len(), bytes, over && several))
    }

    /// What the driver said of a turn that goes on is stored, so people can see it. Of
    /// an interrupt that was refused there is nothing to say (RIG-CMD-003).
    fn check_interrupts(&mut self) {
        let turns = self
            .truth
            .state
            .turns
            .iter()
            .filter(|t| t.outcome.is_none());
        let mut attempts = turns.flat_map(|turn| &turn.interrupts);
        let silent = attempts.find(|attempt| {
            let dispatch = attempt
                .dispatch
                .as_ref()
                .filter(|d| self.late.contains(&d.id));
            !attempt.delayed && dispatch.is_some_and(|d| d.status != DispatchStatus::Refused)
        });
        if let Some(attempt) = silent {
            let detail = format!("the turn goes on, and nobody can see it: {attempt:?}");
            self.breach(Rule::Follows, detail);
        }
    }

    /// Compare what the host says is waiting with what was not sent.
    fn check_queues(&mut self) {
        // One that stops drops all answers and closes.
        let Some(host) = self.host.as_ref().filter(|_| !self.stopping) else {
            return;
        };
        let mut wrong = None;
        for (id, conn) in &self.conns {
            let actor = &self.clients[conn.client].actor;
            // Nothing but the reason is sent to these.
            if conn.closed || conn.rude.is_some() || conn.unknown || !self.truth.admits(actor) {
                continue;
            }
            let said = host.waiting(*id);
            let answers = conn.commands.len() + conn.pings.len();
            let (events, bytes, over) = self.unsent(conn).unwrap_or_default();
            // It can have dropped them earlier than it had to, after a restart.
            let all = !over && (said.events, said.bytes) == (events, bytes);
            let none = (said.events, said.bytes) == (0, 0);
            if said.answers != answers || !(all || none) {
                wrong = Some(format!(
                    "client {} waits for {events} events of {bytes} bytes, over the limit: {over}, \
                     and {answers} answers, and the host says {said:?}",
                    conn.client
                ));
            }
        }
        if let Some(detail) = wrong {
            self.breach(Rule::Bounded, detail);
        }
    }

    /// The host had nothing more for this client.
    fn check_rest(&mut self, who: usize, id: ConnId) {
        let (true, Some(conn)) = (self.settled, self.conns.get(&id)) else {
            return;
        };
        let head = self.truth.head();
        let behind = conn.sent.is_some_and(|sent| sent < head) || conn.snapshot_due;
        let owed = conn.asked.is_some()
            || conn.rude.is_some()
            || !(conn.commands.is_empty() && conn.pings.is_empty());
        if !conn.closed && (behind || owed) {
            let detail = format!(
                "client {who} was sent up to {:?} of {head}, is owed an answer: {owed}, \
                 and gets nothing",
                conn.sent
            );
            return self.breach(Rule::Independent, detail);
        }
        let mut others = self.conns.values().filter(|c| c.client != who && !c.closed);
        let past = others.any(|c| self.unsent(c).is_some_and(|(_, _, over)| over));
        if conn.sent == Some(head) && past {
            self.hit("client up to date while another is past its limit");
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
                return self.check_rest(who, id);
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
            let over = self.conns.get(&id).and_then(|conn| self.unsent(conn));
            if let Some((events, bytes, true)) = over {
                match &frame {
                    HostFrame::Event(_) => {
                        let detail = format!(
                            "client {who} still gets {events} events of {bytes} bytes one by one"
                        );
                        self.breach(Rule::Bounded, detail);
                    }
                    HostFrame::Snapshot(_) => self.hit("snapshot for a client past its limit"),
                    _ => {}
                }
            }
            let actor = &self.clients[who].actor;
            let conn = self.conns.get_mut(&id).expect("a client's connection");
            debug_assert_eq!(conn.client, who);
            let checked = conn.check(&self.truth, actor, &frame, self.stopping);
            if matches!(&frame, HostFrame::Attached(a) if a.next == Next::Diverged) {
                let made = self.made.iter().filter(|(_, (by, _))| by == actor);
                self.outdated.extend(made.map(|(id, _)| id.clone()));
            }
            if let Err((rule, detail)) = checked {
                self.breach(rule, detail);
            }
            self.clients[who].inbox.push_back(frame);
        }
    }

    fn read(&mut self, who: usize) {
        if self.clients[who].stalled {
            return;
        }
        if self.clients[who].lost {
            self.attach(who);
        }
        let client = &mut self.clients[who];
        let mut settled = vec![];
        let (mut again, mut ended) = (false, false);
        while let Some(frame) = client.inbox.pop_front() {
            if let HostFrame::Result(result) = &frame {
                client.waiting.retain(|c| c.id != result.command);
                let refused = matches!(result.outcome, Outcome::Refused { .. });
                if refused && client.repeated.contains(&result.command) {
                    client.doubted.insert(result.command.clone());
                }
            }
            let closed = matches!(frame, HostFrame::Closed(_));
            let named = match &frame {
                HostFrame::Attached(a) => a.head,
                HostFrame::Event(e) => e.cursor.sequence,
                HostFrame::Snapshot(s) => s.cursor.sequence,
                HostFrame::Result(r) => r.sequence.unwrap_or(0),
                _ => 0,
            };
            let told = client.told.as_ref().map_or(0, |told| told.cursor.sequence);
            if let Some(event) = self.truth.events.get((named as usize).wrapping_sub(1))
                && named > told
            {
                client.told = Some(Position {
                    cursor: event.cursor.clone(),
                    event: event.id.clone(),
                });
            }
            let Some(replica) = &mut client.replica else {
                return;
            };
            // By the contract, not by what the replica says about it.
            let is_known = match &frame {
                HostFrame::Attached(a) if client.careful => {
                    let named = client.attach.filter(|(number, _)| *number == a.attach);
                    named.map(|(_, named)| named && a.next != Next::Diverged)
                }
                _ => None,
            };
            if let (Delivery::Attached { confirmed }, Some(is_known)) =
                (replica.receive(frame), is_known)
            {
                if confirmed != is_known {
                    let detail = format!(
                        "client {who} takes its position as confirmed: {confirmed}, \
                         and the host confirmed it: {is_known}"
                    );
                    return self.breach(Rule::Settles, detail);
                }
                if !confirmed {
                    // Their outcome is unknown, and they are never sent again.
                    client.waiting.clear();
                    client.doubted.extend(client.open.iter().cloned());
                }
            }
            // As the terminal does it, after every frame.
            let more = replica.resend();
            if let Some(command) = more.iter().find(|c| client.doubted.contains(&c.id)) {
                let detail = format!("client {who} sends {} again, which is in doubt", command.id);
                return self.breach(Rule::Settles, detail);
            }
            client.repeated.extend(more.iter().map(|c| c.id.clone()));
            client.waiting.extend(more);
            // Judged now, because a later frame excuses nothing.
            for said in replica.settled() {
                let in_doubt = client.doubted.contains(&said.command.id);
                let unfounded = match replica.sync() {
                    // Any other close is no reason. The client connects again and asks.
                    Sync::Closed { reason } if reason.is_final() => None,
                    _ if !in_doubt => Some("nothing had put it in doubt"),
                    Sync::Live => None,
                    // The rest of the events can still show it.
                    _ => Some("it is still catching up"),
                };
                settled.push((said, unfounded));
            }
            if client.rewound && matches!(replica.sync(), Sync::Resync { .. }) {
                // It was told of events that are gone, and starts from nothing.
                client.rewound = false;
                client.lost = true;
                again = true;
                break;
            }
            if let Sync::Resync { .. } | Sync::Gap { .. } = replica.sync() {
                let detail = format!("client {who} got to {:?}", replica.sync());
                return self.breach(Rule::Converges, detail);
            }
            if closed {
                ended = true;
                break;
            }
        }
        for (said, unfounded) in settled {
            self.settled(who, said, unfounded);
        }
        if ended {
            let client = &self.clients[who];
            let sync = client.replica.as_ref().map(Replica::sync);
            let is_final = matches!(sync, Some(Sync::Closed { reason }) if reason.is_final());
            if let (true, Some(id)) = (is_final, client.open.first()) {
                let detail = format!("client {who} lost its access and hears nothing of {id}");
                self.breach(Rule::Settles, detail);
            }
            return self.disconnect(who);
        }
        if again {
            self.hit("client saw a contradiction after an older copy");
            return;
        }
        if self.clients[who].careful {
            self.flush(who);
        }
    }

    /// One last crash, then a healthy disk and patient clients.
    fn finish(&mut self) {
        self.crash();
        self.restoring = false;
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
                if self.clients[who].careful {
                    self.flush(who);
                    continue;
                }
                let conn = self.clients[who].conn.and_then(|c| self.conns.get(&c));
                let sent = conn.map(|c| c.commands.as_slice()).unwrap_or_default();
                let mut waiting = self.clients[who].waiting.iter();
                let unsent = waiting
                    .find(|c| !sent.iter().any(|s| s.id == c.id))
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
            let open = client.waiting.len().max(client.open.len());
            if sent != Some(self.truth.head()) || open > 0 {
                let detail = format!(
                    "client {who} was sent up to {sent:?} of {}, {open} commands unanswered",
                    self.truth.head(),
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

/// People also interrupt, refuse, and act on what is out of date.
fn vary(body: CommandBody, state: &State, rng: &mut Rng) -> CommandBody {
    let turn = state.turns.last();
    // A message is refused while a turn runs. So people often stop the turn instead, and
    // often once more if it goes on.
    let runs = turn.is_some_and(|turn| turn.outcome.is_none());
    let often = match body {
        CommandBody::Submit(_) if runs => 50,
        _ => 20,
    };
    if let (Some(turn), true) = (turn, rng.chance(often)) {
        let turn = turn.id.clone();
        return CommandBody::Interrupt(Interrupt { turn });
    }
    let CommandBody::Decide(mut decide) = body else {
        return body;
    };
    match rng.range(0, 12) {
        0 | 7 => decide.digest.push('x'),
        1 => decide.revision += 1,
        2 => {
            // One that may have ended, as it was shown.
            let at = rng.range(0, state.requests.len() as u64) as usize;
            let request = &state.requests[at];
            decide.request = request.id.clone();
            decide.revision = request.revision;
            decide.digest.clone_from(&request.digest);
        }
        n @ 3..7 => {
            let option = if n == 3 { "always" } else { "deny" };
            decide.answer = Answer::Option {
                option: make!(OptionId, "{option}"),
            };
        }
        _ => {}
    }
    CommandBody::Decide(decide)
}

impl Client {
    fn disconnect(&mut self) {
        self.conn = None;
        self.inbox.clear();
        if self.careful {
            // The replica gives them again.
            self.waiting.clear();
        }
        if let Some(replica) = &mut self.replica {
            replica.disconnected();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client acts, the provider is given the work, and an older copy is put
    /// back. The client then sends the same command again.
    fn acts_and_goes_back(careful: bool, reads: bool) -> (World<StandIn>, CommandId) {
        let mut world = World::<StandIn>::new(1, Plant::None);
        {
            let mut disk = world.disk.0.borrow_mut();
            (disk.kill, disk.write, disk.sync) = (0, 0, 0);
        }
        (world.power, world.damage, world.restoring) = (0, false, false);
        world.limits = Limits::default();
        world.open();
        for who in 0..2 {
            world.clients[who].careful = careful;
            world.admit(who);
        }
        world.input(Input::Provider(Provider::Acts(0)));
        world.commit();
        for who in 0..2 {
            world.connect(who);
            world.see(who);
        }
        world.copy();
        world.clients.iter_mut().for_each(|c| c.stalled = false);

        world.command(0);
        let id = world.made.keys().next().expect("a command").clone();
        world.commit();
        world.effects();
        assert_eq!(world.carried.get(&id), Some(&0));
        if reads {
            // It sees the event of its command. The result is lost on the way.
            world.pull(0, 1);
            world.pull(0, 100);
            let result = |f: &HostFrame| matches!(f, HostFrame::Result(_));
            world.clients[0].inbox.retain(|f| !result(f));
            world.read(0);
        }
        world.stop();
        world.restore();
        world.open();
        world.input(Input::Provider(Provider::Acts(0)));
        world.commit();
        for who in 0..2 {
            world.connect(who);
            for _ in 0..3 {
                world.commit();
                world.see(who);
            }
        }
        world.effects();
        (world, id)
    }

    impl<L: Driven> World<L> {
        fn see(&mut self, who: usize) {
            self.pull(who, 100);
            self.read(who);
        }

        fn times(&self, what: &str) -> u64 {
            let disk = self.disk.0.borrow();
            disk.counts.get(what).copied().unwrap_or(0)
        }
    }

    const TWICE: &str = "known limit: run twice after an older copy";

    /// RIG-EVT-005, RIG-CMD-001. The client saw an event that the copy does not
    /// have, so nothing that it made before can run again. This also holds for a
    /// client that sends again without asking.
    #[test]
    fn a_client_that_saw_a_lost_event_cannot_run_its_command_twice() {
        for careful in [true, false] {
            let (mut world, id) = acts_and_goes_back(careful, true);
            assert!(world.breaches.is_empty(), "{:#?}", world.breaches);
            assert!(world.outdated.contains(&id));
            assert_eq!((world.carried[&id], world.times(TWICE)), (0, 0));
            assert!(world.truth.receipts.is_empty());

            // The other client keeps its fence and goes on.
            world.command(1);
            world.commit();
            world.effects();
            assert!(world.breaches.is_empty(), "{:#?}", world.breaches);
            assert_eq!(world.carried.len(), 2);
        }
    }

    /// RIG-EVT-004. No client takes a commit that is so long, not even one that is
    /// up to date, so it has to come as a snapshot.
    #[test]
    fn a_commit_too_long_for_clients_comes_as_a_snapshot() {
        let (mut world, _) = acts_and_goes_back(true, true);
        world.command(1);
        world.commit();
        world.effects();
        let given = world.given.pop().expect("a dispatch");
        world.input(Input::Provider(Provider::Took(given)));
        world.commit();
        world.see(1);
        let conn = world.clients[1].conn.expect("connected");
        assert_eq!(world.conns[&conn].sent, Some(world.truth.head()));

        let before = world.times("snapshot sent");
        world.input(Input::Provider(Provider::Acts(4)));
        world.commit();
        assert_eq!(world.times("commit too long for clients"), 1);
        world.see(1);
        assert!(world.breaches.is_empty(), "{:#?}", world.breaches);
        assert_eq!(world.times("snapshot sent"), before + 1);
        let replica = world.clients[1].replica.as_ref().expect("connected");
        assert_eq!(*replica.sync(), Sync::Live);
    }

    /// The limit that `docs/design/host.md` gives: nobody names a newer event, so
    /// nothing shows that the log went back.
    #[test]
    fn known_limit_a_client_that_saw_nothing_newer_runs_its_command_twice() {
        for careful in [true, false] {
            let (world, id) = acts_and_goes_back(careful, false);
            assert!(world.breaches.is_empty(), "{:#?}", world.breaches);
            assert!(!world.outdated.contains(&id));
            assert_eq!((world.carried[&id], world.times(TWICE)), (1, 1));
        }
    }
}
