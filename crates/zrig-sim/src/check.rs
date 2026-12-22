//! The invariants, judged from outside the host.
//!
//! The checker sees only what crosses [`crate::ports`], what is durable on
//! disk, and what the provider and the clients did. It keeps its own small
//! model and never asks the host what it thinks. It is deliberately not
//! derived from the host's code.

use std::collections::{BTreeMap, BTreeSet};

use crate::fact::{Entry, Fact, Op, Outcome};
use crate::ports::{Device, ToClient, global};
use crate::standin::OWNER;
use zrig_provider_fake::{AskKind, Call, Emitted, Op as ProviderOp, Output};

macro_rules! invariants {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Invariant { $($(#[$doc])* $name),* }

        impl Invariant {
            pub const ALL: &'static [Invariant] = &[$(Invariant::$name),*];
        }
    };
}

invariants! {
    /// RIG-EVT-002: a client always holds a prefix of the durable log, and an
    /// unrevoked one ends with all of it.
    Converges,
    /// RIG-CMD-002: one decision per request revision.
    OneDecision,
    /// RIG-CMD-002/006: a decision names an open request, its current revision and
    /// an offered option.
    ValidDecision,
    /// RIG-CMD-001/004: the provider receives each command at most once, and one
    /// is called delivered only if a running host was told so.
    OneDispatch,
    /// RIG-CMD-001/005: each command has one durable result. The shared log shows it
    /// to every device, but a direct answer gives it only to the sender.
    OneResult,
    /// The shared log never holds what a rejected command said, or a secret
    /// answer.
    Private,
    /// RIG-CMD-001/002, RIG-AUTH-002: every accepted command has the change it
    /// asked for, recorded in the same commit.
    Effective,
    /// Every other recorded change has a cause: an accepted command, provider
    /// output or a restart.
    Justified,
    /// RIG-CMD-001/002/004: a command accepted by a host that survives is
    /// dispatched, and ends as delivered, or as unresolved if its run is over.
    Settled,
    /// A provider starts once for each recorded run, after it is recorded.
    OneStart,
    /// RIG-EVT-004, RIG-CMD-004: nothing is sent to a client or the provider
    /// before it is durable.
    DurableFirst,
    /// RIG-EVT-001/004: durable events are never changed or removed.
    HistoryKept,
    /// RIG-AUTH-002: nothing is sent to a device after its revocation commits.
    SilentAfterRevocation,
    /// RIG-AUTH-002: a revoked device commits nothing.
    NoCommandAfterRevocation,
    /// RIG-CMD-006: a request does not outlive its turn, or an interrupt of that turn.
    RequestsEnd,
    /// Output is recorded once, as the provider produced it, against its run
    /// and turn.
    TrueOutput,
    /// Output given to a host that survives is in the log.
    OutputKept,
    /// Once faults stop, every command gets a result.
    Progress,
}

macro_rules! cases {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        /// Situations that a requirement names. A rule that holds says little
        /// if one of them never came up.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Case { $($(#[$doc])* $name),* }

        impl Case {
            pub const ALL: &'static [Case] = &[$(Case::$name),*];
        }
    };
}

cases! {
    // RIG-EVT-004: the power was cut with a write not synced, with a synced
    // event sent to nobody, and with the newest event at a client.
    PowerCutBeforeSync,
    PowerCutBeforePublish,
    PowerCutAfterDelivery,
    /// RIG-CMD-004: it stopped with an intent recorded and not sent.
    CrashBeforeSend,
    /// RIG-CMD-004: it stopped with an intent sent and not confirmed.
    CrashAfterSend,
    /// RIG-CMD-005: the sender of a dispatched command got no answer before a
    /// restart, sent it again and got the first result.
    RetryAfterRestart,
    // RIG-CMD-006: the request was withdrawn first, and a decision came later.
    // An exit is one that the provider made while the host was running.
    TurnEndThenDecision,
    InterruptThenDecision,
    ExitThenDecision,
    // RIG-CMD-006: the decision was first.
    DecisionThenTurnEnd,
    DecisionThenInterrupt,
    DecisionThenExit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub invariant: Invariant,
    pub detail: String,
}

#[derive(Debug)]
struct Recorded {
    device: Device,
    /// What the client sent. The log has only its digest.
    op: Op,
    outcome: u64,
    /// The run it has to be dispatched to.
    run: Option<u64>,
    /// Recorded as delivered or unresolved.
    settled: bool,
    /// How many restarts came before it.
    restarts: usize,
    /// Its crash window has been counted.
    crashed: bool,
}

#[derive(Debug)]
struct Request {
    turn: u64,
    options: u64,
    open: bool,
    decided: bool,
    /// What a late decision on it would show.
    withdrawn_by: Option<Case>,
}

/// What a client holds at the end.
pub struct View<'a> {
    pub device: Device,
    pub entries: &'a [Entry],
    pub unanswered: usize,
}

#[derive(Debug, Default)]
pub struct Checker {
    durable: Vec<Entry>,
    ids: BTreeSet<u64>,
    commands: BTreeMap<u64, Recorded>,
    requests: BTreeMap<(u64, u64), Request>,
    revoked: BTreeSet<Device>,
    run: Option<u64>,
    turn: Option<u64>,
    interrupted: bool,
    items: BTreeSet<Item>,
    malformed: BTreeMap<(u64, u64), u64>,
    /// The run and turn of each recorded acknowledgement.
    acks: BTreeSet<(u64, u64)>,
    runs: BTreeSet<u64>,
    /// Effects of accepted commands that are not recorded yet.
    owed: BTreeMap<u64, Fact>,
    /// Changes in this commit whose cause depends on how the commit ends.
    unproven: Vec<Fact>,
    restarts: usize,
    /// The commit has a restart.
    restarted: bool,
    said: BTreeSet<u64>,
    /// Every form of a command that a device sent, by digest.
    submitted: BTreeMap<(Device, u64), BTreeMap<u64, Op>>,
    /// Texts and secret answers that clients sent. They are random, so finding
    /// one in the log means that it was recorded.
    contents: BTreeSet<u64>,
    /// The texts of accepted prompts.
    public: BTreeSet<u64>,
    /// What the providers really did.
    produced: Produced,
    started: BTreeSet<u64>,
    dispatched: BTreeSet<u64>,
    received: BTreeSet<u64>,
    /// The provider's confirmation reached a running host.
    confirmed: BTreeSet<u64>,
    /// Output handed to the current host process.
    handed: Produced,
    /// Commands accepted by the current host process.
    accepted: BTreeSet<u64>,
    exits: usize,
    /// The newest event sent, and the newest that a client has applied.
    published: usize,
    delivered: usize,
    /// The newest event that the last power cut of each kind was counted for.
    cut_unpublished: usize,
    cut_delivered: usize,
    /// How many restarts were recorded when a command was last sent.
    asked: BTreeMap<(Device, u64), usize>,
    cases: BTreeMap<Case, u64>,
    violation: Option<Violation>,
}

/// The kind of item and its number.
type Item = (u8, u64);

#[derive(Debug, Default)]
struct Produced {
    /// The run and turn of each item, and how a tool ended.
    items: BTreeMap<Item, (u64, u64, Option<bool>)>,
    /// The run, turn and number of options of each request and revision, and
    /// whether it asks for a secret.
    requests: BTreeMap<(u64, u64), (u64, u64, u64, bool)>,
    malformed: BTreeMap<(u64, u64), u64>,
    acks: BTreeSet<(u64, u64)>,
    /// Turns that ended, acknowledged interrupts included.
    ends: BTreeSet<(u64, u64)>,
    exits: BTreeSet<u64>,
}

impl Produced {
    fn add(&mut self, run: u64, emitted: &Emitted) {
        let turn = emitted.turn;
        let mut item = |kind, item: &u64, ok| {
            let item = (kind, global(run, *item));
            self.items.insert(item, (run, turn, ok));
        };
        match &emitted.output {
            Output::Text { item: id, .. } => item(0, id, None),
            Output::ToolStarted { item: id, .. } => item(1, id, None),
            Output::ToolFinished { item: id, ok } => item(2, id, Some(*ok)),
            Output::Request {
                request,
                revision,
                options,
                kind,
            } => {
                let key = (global(run, *request), u64::from(*revision));
                let secret = *kind == AskKind::Secret;
                let request = (run, turn, options.len() as u64, secret);
                self.requests.insert(key, request);
            }
            Output::Malformed(_) => *self.malformed.entry((run, turn)).or_default() += 1,
            Output::InterruptAcked => {
                self.acks.insert((run, turn));
                self.ends.insert((run, turn));
            }
            Output::TurnEnded => {
                self.ends.insert((run, turn));
            }
            Output::Exited => {
                self.exits.insert(run);
            }
            Output::Received { .. } => {}
        }
    }
}

impl Checker {
    pub fn violation(&self) -> Option<&Violation> {
        self.violation.as_ref()
    }

    pub fn durable(&self) -> &[Entry] {
        &self.durable
    }

    /// How often each case came up.
    pub fn cases(&self) -> &BTreeMap<Case, u64> {
        &self.cases
    }

    fn came_up(&mut self, case: Case) {
        *self.cases.entry(case).or_default() += 1;
    }

    /// Count `case` if a request of the active turn has been decided.
    fn after_decision(&mut self, turn: u64, case: Case) {
        if self.requests.values().any(|r| r.turn == turn && r.decided) {
            self.came_up(case);
        }
    }

    /// The provider of `run` ended by itself, and no restart is recorded here.
    fn provider_left(&self, run: u64) -> bool {
        !self.restarted && self.produced.exits.contains(&run)
    }

    /// How many devices are durably revoked.
    pub fn revocations(&self) -> usize {
        self.revoked.len()
    }

    /// Keep the first violation. Later ones are usually its consequences.
    fn fail(&mut self, invariant: Invariant, detail: String) {
        self.violation
            .get_or_insert(Violation { invariant, detail });
    }

    /// The durable log as it is now.
    pub fn on_durable(&mut self, log: Vec<Entry>) {
        if !log.starts_with(&self.durable) {
            let detail = format!(
                "{} durable events are no longer a prefix of the {} on disk",
                self.durable.len(),
                log.len()
            );
            return self.fail(Invariant::HistoryKept, detail);
        }
        let new = log[self.durable.len()..].to_vec();
        for (id, fact) in new {
            if !self.ids.insert(id) {
                self.fail(Invariant::HistoryKept, format!("event ID {id} used twice"));
            }
            self.durable.push((id, fact));
            self.absorb(fact);
        }
        self.end_commit();
        if (self.turn.is_none() || self.interrupted)
            && let Some((request, _)) = self.requests.iter().find(|(_, r)| r.open)
        {
            let detail = format!("request {request:?} is open with no turn waiting for it");
            self.fail(Invariant::RequestsEnd, detail);
        }
    }

    /// Judge what could only be judged with the whole commit.
    fn end_commit(&mut self) {
        let mut accepted = self.commands.iter();
        let mute = accepted.find(|(cmd, c)| {
            let accepted = c.outcome == Outcome::Accepted.code();
            accepted && matches!(c.op, Op::Prompt { .. }) && !self.said.contains(*cmd)
        });
        if let Some((cmd, _)) = mute {
            let detail = format!("command {cmd} was accepted without its text");
            self.fail(Invariant::Effective, detail);
        }
        if let Some((cmd, fact)) = self.owed.pop_first() {
            let detail = format!("command {cmd} was accepted without {fact:?}");
            self.fail(Invariant::Effective, detail);
        }
        for fact in std::mem::take(&mut self.unproven) {
            let caused = match fact {
                Fact::TurnEnded { turn } => {
                    let run = self.commands.get(&turn).and_then(|c| c.run);
                    if self.run != run {
                        if run.is_some_and(|run| self.provider_left(run)) {
                            self.after_decision(turn, Case::DecisionThenExit);
                        }
                    } else if !self.interrupted {
                        self.after_decision(turn, Case::DecisionThenTurnEnd);
                    }
                    run.is_some_and(|run| {
                        self.run != Some(run) || self.produced.ends.contains(&(run, turn))
                    })
                }
                Fact::Withdrawn { request, revision } => {
                    let later = (request, revision + 1)..=(request, u64::MAX);
                    let replaced = self.requests.range(later).next().is_some();
                    let turn = self.requests[&(request, revision)].turn;
                    let run = self.commands.get(&turn).and_then(|c| c.run);
                    let by = if replaced {
                        None
                    } else if self.run != run {
                        let left = run.is_some_and(|run| self.provider_left(run));
                        left.then_some(Case::ExitThenDecision)
                    } else if self.interrupted {
                        Some(Case::InterruptThenDecision)
                    } else {
                        Some(Case::TurnEndThenDecision)
                    };
                    if let Some(r) = self.requests.get_mut(&(request, revision)) {
                        r.withdrawn_by = by;
                    }
                    self.interrupted || self.turn != Some(turn) || replaced
                }
                Fact::Unresolved { cmd } => self.run != self.commands[&cmd].run,
                _ => false,
            };
            if !caused {
                self.fail(Invariant::Justified, format!("{fact:?} has no cause"));
            }
        }
        self.restarted = false;
    }

    /// `fact` is the effect of command `cmd`.
    fn effect(&mut self, cmd: u64, fact: Fact) {
        if self.owed.remove(&cmd) != Some(fact) {
            let detail = format!("{fact:?} is not what command {cmd} asked for");
            self.fail(Invariant::Justified, detail);
        }
        let command = self.commands.get_mut(&cmd);
        // A revocation does not go to the provider.
        if let Some(command) = command.filter(|c| !matches!(c.op, Op::Revoke { .. })) {
            command.run = self.run;
        }
    }

    fn settle(&mut self, cmd: u64) {
        let command = self.commands.get_mut(&cmd);
        let open = command.filter(|c| c.run.is_some() && !c.settled);
        let Some(command) = open else {
            let detail = format!("command {cmd} settled twice, or never dispatched");
            return self.fail(Invariant::Settled, detail);
        };
        command.settled = true;
    }

    fn absorb(&mut self, fact: Fact) {
        let mut values = fact.values().into_iter();
        if values.any(|v| self.contents.contains(&v) && !self.public.contains(&v)) {
            let detail = format!("{fact:?} shows a rejected command or a secret answer");
            self.fail(Invariant::Private, detail);
        }
        match fact {
            Fact::Command {
                cmd,
                device,
                digest,
                outcome,
            } => self.command(cmd, device, digest, outcome),
            Fact::Said { cmd, text } => {
                let command = self.commands.get(&cmd);
                let said = command.is_some_and(|c| c.op == Op::Prompt { text });
                if !said || !self.said.insert(cmd) {
                    let detail = format!("{fact:?} is not what command {cmd} says, or twice");
                    self.fail(Invariant::Justified, detail);
                }
            }
            Fact::RunStarted { run } => {
                if self.run.is_some() || !self.runs.insert(run) {
                    let detail = format!("run {run} recorded over another, or twice");
                    self.fail(Invariant::OneStart, detail);
                }
                self.run = Some(run);
            }
            Fact::RunExited { run } => {
                // A restart is recorded together with the end of the old run.
                let restarted = self.restarts < self.exits;
                if self.run != Some(run) || !(restarted || self.produced.exits.contains(&run)) {
                    self.fail(Invariant::Justified, format!("{fact:?} has no cause"));
                }
                self.run = None;
            }
            Fact::TurnStarted { run, turn } => {
                if self.run != Some(run) || self.turn.is_some() {
                    let detail = format!("turn {turn} started in run {run}, or over another");
                    self.fail(Invariant::Justified, detail);
                }
                self.turn = Some(turn);
                self.interrupted = false;
                self.effect(turn, Fact::TurnStarted { run: 0, turn });
            }
            Fact::TurnEnded { turn } => {
                if self.turn != Some(turn) {
                    let detail = format!("turn {turn} ended, but it was not active");
                    self.fail(Invariant::Justified, detail);
                }
                self.turn = None;
                self.unproven.push(fact);
            }
            Fact::InterruptRequested { cmd, turn } => {
                self.interrupted = true;
                self.after_decision(turn, Case::DecisionThenInterrupt);
                self.effect(cmd, fact);
            }
            Fact::InterruptAcked { turn } => {
                let said = |run| self.produced.acks.contains(&(run, turn));
                let true_ack = self.run.is_some_and(said) && self.turn == Some(turn);
                if !true_ack || !self.interrupted {
                    let detail = format!("no interrupt of turn {turn} was acknowledged");
                    self.fail(Invariant::TrueOutput, detail);
                }
                if !self.acks.insert((self.run.unwrap_or(0), turn)) {
                    let detail = format!("interrupt of turn {turn} acknowledged twice");
                    self.fail(Invariant::TrueOutput, detail);
                }
            }
            Fact::Text { run, turn, item } => self.item(run, turn, (0, item), None),
            Fact::ToolStarted { run, turn, item } => self.item(run, turn, (1, item), None),
            Fact::ToolFinished {
                run,
                turn,
                item,
                ok,
            } => self.item(run, turn, (2, item), Some(ok != 0)),
            Fact::Malformed { run, turn } => {
                let n = self.malformed.entry((run, turn)).or_default();
                *n += 1;
                if self.produced.malformed.get(&(run, turn)).unwrap_or(&0) < n {
                    let detail = format!("malformed output {n} of turn {turn} never came");
                    self.fail(Invariant::TrueOutput, detail);
                }
            }
            Fact::Opened {
                run,
                turn,
                request,
                revision,
                options,
                secret,
            } => {
                let secret = secret != 0;
                let offered = self.produced.requests.get(&(request, revision));
                if offered != Some(&(run, turn, options, secret)) || self.run != Some(run) {
                    let detail = format!("{fact:?}, but the provider asked {offered:?}");
                    self.fail(Invariant::TrueOutput, detail);
                }
                let new = Request {
                    turn,
                    options,
                    open: true,
                    decided: false,
                    withdrawn_by: None,
                };
                let older = self.requests.range((request, 0)..(request, u64::MAX));
                if older.clone().any(|(k, r)| k.1 >= revision || r.open) {
                    let detail =
                        format!("request {request} revision {revision} opened over another");
                    self.fail(Invariant::RequestsEnd, detail);
                }
                self.requests.insert((request, revision), new);
            }
            Fact::Withdrawn { request, revision } => {
                match self.requests.get_mut(&(request, revision)) {
                    Some(r) if r.open => {
                        r.open = false;
                        self.unproven.push(fact);
                    }
                    _ => {
                        let detail = format!("{fact:?}, but it was not open");
                        self.fail(Invariant::Justified, detail);
                    }
                }
            }
            Fact::Decided {
                cmd,
                request,
                revision,
                option,
            } => {
                self.decided(cmd, request, revision, option);
                self.effect(cmd, fact);
            }
            Fact::Delivered { cmd } => {
                // That the provider has it is not enough. The host must know.
                if !self.confirmed.contains(&cmd) {
                    let detail =
                        format!("command {cmd} recorded as delivered, but no host was told so");
                    self.fail(Invariant::OneDispatch, detail);
                }
                self.settle(cmd);
            }
            Fact::Unresolved { cmd } => {
                self.settle(cmd);
                if self.commands.contains_key(&cmd) {
                    self.unproven.push(fact);
                }
            }
            Fact::Revoked { device, cmd } => {
                self.revoked.insert(device);
                self.effect(cmd, fact);
            }
            Fact::Restarted {} => {
                self.restarts += 1;
                self.restarted = true;
                if self.restarts > self.exits {
                    let detail = "a restart is recorded, but there was none".into();
                    self.fail(Invariant::Justified, detail);
                }
                // The last process accepted these, and may not have got further.
                self.accepted.clear();
            }
        }
    }

    fn command(&mut self, cmd: u64, device: Device, digest: u64, outcome: u64) {
        if self.revoked.contains(&device) {
            let detail = format!("command {cmd} from revoked device {device}");
            self.fail(Invariant::NoCommandAfterRevocation, detail);
        }
        if self.commands.contains_key(&cmd) {
            self.fail(
                Invariant::OneResult,
                format!("command {cmd} has two results"),
            );
        }
        let asked = self.submitted.get(&(device, cmd));
        let Some(op) = asked.and_then(|ops| ops.get(&digest)).copied() else {
            let detail = format!("device {device} never sent command {cmd} like that");
            return self.fail(Invariant::OneResult, detail);
        };
        let expected = match op {
            Op::Prompt { .. } if self.turn.is_some() => Outcome::Busy,
            Op::Decide {
                request,
                revision,
                option,
                ..
            } if !self.decidable(request, revision, option) => Outcome::Stale,
            Op::Interrupt if self.turn.is_none() || self.interrupted => Outcome::NoTurn,
            Op::Revoke { device: target } if device != OWNER || target == OWNER => {
                Outcome::Forbidden
            }
            _ => Outcome::Accepted,
        };
        let accepted = outcome == Outcome::Accepted.code();
        if let Op::Decide {
            request, revision, ..
        } = op
            && !accepted
            && let Some(r) = self.requests.get(&(request, revision))
            && let Some(case) = r.withdrawn_by
        {
            self.came_up(case);
        }
        if outcome != expected.code() {
            let got = Outcome::from_code(outcome);
            let detail = format!("command {cmd} {op:?} got {got:?}, expected {expected:?}");
            let invariant = match op {
                Op::Decide {
                    request, revision, ..
                } if accepted => match self.requests.get(&(request, revision)) {
                    Some(r) if r.decided => Invariant::OneDecision,
                    _ => Invariant::ValidDecision,
                },
                _ => Invariant::OneResult,
            };
            self.fail(invariant, detail);
        }
        if accepted {
            let effect = match op {
                // The run may only be recorded after the command, so it is judged there.
                Op::Prompt { text } => {
                    self.public.insert(text);
                    Some(Fact::TurnStarted { run: 0, turn: cmd })
                }
                Op::Decide {
                    request,
                    revision,
                    option,
                    ..
                } => Some(Fact::Decided {
                    cmd,
                    request,
                    revision,
                    option,
                }),
                Op::Interrupt => self.turn.map(|turn| Fact::InterruptRequested { turn, cmd }),
                Op::Revoke { device } => {
                    let new = !self.revoked.contains(&device);
                    new.then_some(Fact::Revoked { device, cmd })
                }
            };
            self.owed.extend(effect.map(|effect| (cmd, effect)));
            if !matches!(op, Op::Revoke { .. }) {
                self.accepted.insert(cmd);
            }
        }
        self.commands.insert(
            cmd,
            Recorded {
                device,
                op,
                outcome,
                run: None,
                settled: false,
                restarts: self.restarts,
                crashed: false,
            },
        );
    }

    fn decidable(&self, request: u64, revision: u64, option: u64) -> bool {
        self.requests
            .get(&(request, revision))
            .is_some_and(|r| r.open && option < r.options)
    }

    fn decided(&mut self, cmd: u64, request: u64, revision: u64, option: u64) {
        let what = format!("command {cmd} on request {request} revision {revision}");
        let named = self.commands.get(&cmd).is_some_and(|c| {
            let Op::Decide { secret, .. } = c.op else {
                return false;
            };
            let asked = Op::Decide {
                request,
                revision,
                option,
                secret,
            };
            c.op == asked
        });
        if !named {
            let detail = format!("{what}: the decision is not what the command asked for");
            self.fail(Invariant::ValidDecision, detail);
        }
        let ok = self.decidable(request, revision, option);
        match self.requests.get_mut(&(request, revision)) {
            Some(r) if r.decided => {
                self.fail(Invariant::OneDecision, format!("{what}: already decided"))
            }
            Some(r) if ok => {
                r.decided = true;
                r.open = false;
            }
            _ => self.fail(
                Invariant::ValidDecision,
                format!("{what}: not open for option {option}"),
            ),
        }
    }

    fn item(&mut self, run: u64, turn: u64, item: Item, ok: Option<bool>) {
        let problem = if self.run != Some(run) {
            "recorded for a run that is not alive"
        } else if self.produced.items.get(&item) != Some(&(run, turn, ok)) {
            "not what the run and turn produced"
        } else if !self.items.insert(item) {
            "recorded twice"
        } else {
            return;
        };
        let detail = format!("item {item:?} of turn {turn}: {problem}");
        self.fail(Invariant::TrueOutput, detail);
    }

    pub fn on_submit(&mut self, device: Device, cmd: u64, op: Op) {
        match op {
            Op::Prompt { text: content }
            | Op::Decide {
                secret: content @ 1..,
                ..
            } => {
                self.contents.insert(content);
            }
            _ => {}
        }
        let ops = self.submitted.entry((device, cmd)).or_default();
        ops.insert(op.digest(), op);
        self.asked.insert((device, cmd), self.restarts);
    }

    /// A device read the first answer to its command. The rules have already
    /// judged the answer when it was sent.
    pub fn on_answer(&mut self, device: Device, cmd: u64, outcome: Outcome) {
        let Some(first) = self.commands.get(&cmd) else {
            return;
        };
        let again = self.asked.get(&(device, cmd)) > Some(&first.restarts);
        let original = first.device == device && first.outcome == outcome.code();
        if again && original && self.dispatched.contains(&cmd) {
            self.came_up(Case::RetryAfterRestart);
        }
    }

    /// The host wrote `message` to a client's transport.
    pub fn on_send(&mut self, device: Device, message: &ToClient) {
        if self.revoked.contains(&device) {
            let detail = format!("device {device} was sent {message:?}");
            return self.fail(Invariant::SilentAfterRevocation, detail);
        }
        match message {
            ToClient::Reset => {}
            ToClient::Event { seq, id, fact } => {
                let seq_end = usize::try_from(*seq).unwrap_or(0);
                self.published = self.published.max(seq_end);
                let at = seq_end.wrapping_sub(1);
                if self.durable.get(at) != Some(&(*id, *fact)) {
                    let detail = format!("event {seq} sent, but it is not durable");
                    self.fail(Invariant::DurableFirst, detail);
                }
            }
            ToClient::Result { cmd, outcome } => self.result(device, *cmd, *outcome),
        }
    }

    fn result(&mut self, device: Device, cmd: u64, outcome: Outcome) {
        let Some(first) = self.commands.get(&cmd) else {
            let detail = format!("result of command {cmd} sent, but it is not durable");
            return self.fail(Invariant::DurableFirst, detail);
        };
        let asked = self.submitted.get(&(device, cmd));
        let owns = first.device == device;
        let ok = if outcome == Outcome::Conflict {
            // Right if this device sent something other than what was recorded.
            !owns || asked.is_some_and(|ops| ops.values().any(|op| *op != first.op))
        } else {
            owns && first.outcome == outcome.code()
        };
        if !ok {
            let detail = format!("device {device} was told {outcome:?} for command {cmd}");
            self.fail(Invariant::OneResult, detail);
        }
    }

    /// The host started a provider process.
    pub fn on_start(&mut self, run: u64) {
        if self.run != Some(run) || !self.started.insert(run) {
            let detail = format!("run {run} started before it was durable, or twice");
            self.fail(Invariant::OneStart, detail);
        }
    }

    /// The host handed `call` to the transport of provider `run`.
    pub fn on_dispatch(&mut self, run: u64, call: &Call) {
        let accepted = self
            .commands
            .get(&call.id)
            .filter(|c| c.outcome == Outcome::Accepted.code());
        let Some(command) = accepted else {
            let detail = format!("command {} dispatched, but it is not durable", call.id);
            return self.fail(Invariant::DurableFirst, detail);
        };
        if command.run != Some(run) || !self.dispatched.insert(call.id) {
            let detail = format!(
                "command {} dispatched to run {run}, was for {:?}, or twice",
                call.id, command.run
            );
            return self.fail(Invariant::OneDispatch, detail);
        }
        let same = match (&call.op, command.op) {
            (ProviderOp::Prompt(said), Op::Prompt { text }) => *said == text.to_string(),
            (
                ProviderOp::Decide {
                    request,
                    revision,
                    option,
                    secret,
                },
                asked @ Op::Decide { .. },
            ) => {
                let secret = secret.as_ref().map_or(Some(0), |s| s.parse().ok());
                secret.is_some_and(|secret| {
                    let given = Op::Decide {
                        request: global(run, *request),
                        revision: u64::from(*revision),
                        option: u64::from(*option),
                        secret,
                    };
                    given == asked
                })
            }
            (ProviderOp::Interrupt, Op::Interrupt) => true,
            _ => false,
        };
        if !same {
            let detail = format!("command {} dispatched as {:?}", call.id, call.op);
            self.fail(Invariant::OneDispatch, detail);
        }
    }

    /// The provider received `call`.
    pub fn on_receive(&mut self, call: &Call) {
        if !self.received.insert(call.id) {
            let detail = format!("the provider received command {} twice", call.id);
            self.fail(Invariant::OneDispatch, detail);
        }
    }

    /// The provider produced this, whether or not it reaches a host.
    pub fn on_produce(&mut self, run: u64, emitted: &Emitted) {
        self.produced.add(run, emitted);
    }

    /// A live host was given this output.
    pub fn on_hand(&mut self, run: u64, emitted: &Emitted) {
        if let Output::Received { call } = emitted.output {
            self.confirmed.insert(call);
        }
        if self.run == Some(run) {
            self.handed.add(run, emitted);
        }
    }

    /// The host process ended. What it had not made durable may be gone.
    pub fn on_host_exit(&mut self) {
        self.handed = Produced::default();
        self.exits += 1;
        let mut windows = Vec::new();
        for (cmd, command) in &mut self.commands {
            let open = command.run.is_some() && !command.settled && !command.crashed;
            if open && !self.confirmed.contains(cmd) {
                command.crashed = true;
                windows.push(if self.dispatched.contains(cmd) {
                    Case::CrashAfterSend
                } else {
                    Case::CrashBeforeSend
                });
            }
        }
        for case in windows {
            self.came_up(case);
        }
    }

    /// The power is about to go. `unsynced` says whether the disk may lose
    /// something. Each event counts for one cut of each kind at most.
    pub fn on_power_cut(&mut self, unsynced: bool) {
        let newest = self.durable.len();
        if unsynced {
            self.came_up(Case::PowerCutBeforeSync);
        }
        if newest > self.published.max(self.cut_unpublished) {
            self.cut_unpublished = newest;
            self.came_up(Case::PowerCutBeforePublish);
        }
        if self.delivered == newest && newest > self.cut_delivered {
            self.cut_delivered = newest;
            self.came_up(Case::PowerCutAfterDelivery);
        }
    }

    /// A client applied `entry` as its event number `at + 1`.
    pub fn on_apply(&mut self, device: Device, at: usize, entry: &Entry) {
        self.delivered = self.delivered.max(at + 1);
        if self.durable.get(at) != Some(entry) {
            let detail = format!("device {device} applied {entry:?} as event {}", at + 1);
            self.fail(Invariant::Converges, detail);
        }
    }

    /// The run did not go quiet.
    pub fn stuck(&mut self, handled: u64) {
        let detail = format!("still busy after {handled} steps");
        self.fail(Invariant::Progress, detail);
    }

    fn lost_output(&self) -> Vec<String> {
        let mut lost = Vec::new();
        let handed = &self.handed;
        let items = handed.items.keys().filter(|i| !self.items.contains(i));
        lost.extend(items.map(|item| format!("item {item:?}")));
        let requests = handed.requests.keys();
        let requests = requests.filter(|r| !self.requests.contains_key(r));
        lost.extend(requests.map(|request| format!("request {request:?}")));
        let malformed = handed.malformed.iter();
        let malformed = malformed.filter(|(k, n)| self.malformed.get(k).unwrap_or(&0) < n);
        lost.extend(malformed.map(|(turn, _)| format!("malformed output of {turn:?}")));
        let acks = handed.acks.difference(&self.acks);
        lost.extend(acks.map(|turn| format!("the acknowledged interrupt of {turn:?}")));
        if let (Some(run), Some(turn)) = (self.run, self.turn)
            && handed.ends.contains(&(run, turn))
        {
            lost.push(format!("the end of turn {turn}"));
        }
        if let Some(run) = self.run.filter(|run| handed.exits.contains(run)) {
            lost.push(format!("the exit of run {run}"));
        }
        lost
    }

    /// Everything is quiet, connected and working.
    pub fn finish(&mut self, views: &[View]) {
        for problem in self.lost_output() {
            let detail = format!("{problem} reached the host and is not in the log");
            self.fail(Invariant::OutputKept, detail);
        }
        let undone = |cmd: &&u64| !self.dispatched.contains(*cmd);
        if let Some(cmd) = self.accepted.iter().find(undone) {
            let detail = format!("command {cmd} was accepted and never dispatched");
            self.fail(Invariant::Settled, detail);
        }
        let mut commands = self.commands.iter();
        if let Some((cmd, _)) = commands.find(|(_, c)| c.run.is_some() && !c.settled) {
            let detail = format!("command {cmd} is neither delivered nor unresolved");
            self.fail(Invariant::Settled, detail);
        }
        for view in views {
            let device = view.device;
            let (have, all) = (view.entries.len(), self.durable.len());
            if !self.durable.starts_with(view.entries)
                || (have < all && !self.revoked.contains(&device))
            {
                let detail = format!("device {device} holds {have} events, the log has {all}");
                self.fail(Invariant::Converges, detail);
            }
            if view.unanswered > 0 && !self.revoked.contains(&device) {
                let detail = format!("device {device} has {} unanswered", view.unanswered);
                self.fail(Invariant::Progress, detail);
            }
        }
    }
}
