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
use zrig_provider_fake::{Call, Emitted, Op as ProviderOp, Output};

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
    /// RIG-CMD-002: a decision names an open request, its current revision and
    /// an offered option.
    ValidDecision,
    /// RIG-CMD-001: the provider receives each command at most once.
    OneDispatch,
    /// RIG-CMD-001: each command has one durable result, and a direct answer
    /// tells it only to the device that sent it.
    OneResult,
    /// RIG-CMD-001/002, RIG-AUTH-002: every accepted command has the change it
    /// asked for, recorded in the same commit.
    Effective,
    /// Every other recorded change has a cause: an accepted command, provider
    /// output or a restart.
    Justified,
    /// RIG-CMD-001/002: a command accepted by a host that survives is
    /// dispatched, and ends as delivered, or as unresolved if its run is over.
    Settled,
    /// A provider starts once for each recorded run, after it is recorded.
    OneStart,
    /// Nothing is sent to a client or the provider before it is durable.
    DurableFirst,
    /// Durable events are never changed or removed.
    HistoryKept,
    /// RIG-AUTH-002: nothing is sent to a device after its revocation commits.
    SilentAfterRevocation,
    /// RIG-AUTH-002: a revoked device commits nothing.
    NoCommandAfterRevocation,
    /// A request does not outlive its turn, or an interrupt of that turn.
    RequestsEnd,
    /// Output is recorded once, as the provider produced it, against its run
    /// and turn.
    TrueOutput,
    /// Output given to a host that survives is in the log.
    OutputKept,
    /// Once faults stop, every command gets a result.
    Progress,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    pub invariant: Invariant,
    pub detail: String,
}

#[derive(Debug)]
struct Recorded {
    device: Device,
    op: [u64; 4],
    outcome: u64,
    /// The run it has to be dispatched to.
    run: Option<u64>,
    /// Recorded as delivered or unresolved.
    settled: bool,
}

#[derive(Debug)]
struct Request {
    turn: u64,
    options: u64,
    open: bool,
    decided: bool,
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
    runs: BTreeSet<u64>,
    /// Effects of accepted commands that are not recorded yet.
    owed: BTreeMap<u64, Fact>,
    /// Changes in this commit whose cause depends on how the commit ends.
    unproven: Vec<Fact>,
    restarts: usize,
    submitted: BTreeMap<(Device, u64), BTreeSet<[u64; 4]>>,
    /// What the providers really did.
    produced: Produced,
    started: BTreeSet<u64>,
    dispatched: BTreeSet<u64>,
    received: BTreeSet<u64>,
    /// Output handed to the current host process.
    handed: Produced,
    /// Commands accepted by the current host process.
    accepted: BTreeSet<u64>,
    exits: usize,
    violation: Option<Violation>,
}

/// The kind of item and its number.
type Item = (u8, u64);

#[derive(Debug, Default)]
struct Produced {
    /// The run and turn of each item, and how a tool ended.
    items: BTreeMap<Item, (u64, u64, Option<bool>)>,
    /// The run, turn and number of options of each request and revision.
    requests: BTreeMap<(u64, u64), (u64, u64, u64)>,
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
                ..
            } => {
                let key = (global(run, *request), u64::from(*revision));
                self.requests.insert(key, (run, turn, options.len() as u64));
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
        if let Some((cmd, fact)) = self.owed.pop_first() {
            let detail = format!("command {cmd} was accepted without {fact:?}");
            self.fail(Invariant::Effective, detail);
        }
        for fact in std::mem::take(&mut self.unproven) {
            let caused = match fact {
                Fact::TurnEnded { turn } => {
                    let run = self.commands.get(&turn).and_then(|c| c.run);
                    run.is_some_and(|run| {
                        self.run != Some(run) || self.produced.ends.contains(&(run, turn))
                    })
                }
                Fact::Withdrawn { request, revision } => {
                    let later = (request, revision + 1)..=(request, u64::MAX);
                    let r = &self.requests[&(request, revision)];
                    self.interrupted
                        || self.turn != Some(r.turn)
                        || self.requests.range(later).next().is_some()
                }
                Fact::Unresolved { cmd } => self.run != self.commands[&cmd].run,
                _ => false,
            };
            if !caused {
                self.fail(Invariant::Justified, format!("{fact:?} has no cause"));
            }
        }
    }

    /// `fact` is the effect of command `cmd`.
    fn effect(&mut self, cmd: u64, fact: Fact) {
        if self.owed.remove(&cmd) != Some(fact) {
            let detail = format!("{fact:?} is not what command {cmd} asked for");
            self.fail(Invariant::Justified, detail);
        }
        let command = self.commands.get_mut(&cmd);
        // A revocation does not go to the provider.
        if let Some(command) = command.filter(|c| c.op[0] != 4) {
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
        match fact {
            Fact::Command {
                cmd,
                device,
                op,
                a,
                b,
                c,
                outcome,
            } => self.command(cmd, device, [op, a, b, c], outcome),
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
            Fact::InterruptRequested { cmd, .. } => {
                self.interrupted = true;
                self.effect(cmd, fact);
            }
            Fact::InterruptAcked { turn } => {
                let said = |run| self.produced.acks.contains(&(run, turn));
                let true_ack = self.run.is_some_and(said) && self.turn == Some(turn);
                if !true_ack || !self.interrupted {
                    let detail = format!("no interrupt of turn {turn} was acknowledged");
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
            } => {
                let offered = self.produced.requests.get(&(request, revision));
                if offered != Some(&(run, turn, options)) || self.run != Some(run) {
                    let detail = format!("{fact:?}, but the provider asked {offered:?}");
                    self.fail(Invariant::TrueOutput, detail);
                }
                let new = Request {
                    turn,
                    options,
                    open: true,
                    decided: false,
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
                if !self.received.contains(&cmd) {
                    let detail = format!("command {cmd} recorded as delivered, but it was not");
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
                if self.restarts > self.exits {
                    let detail = "a restart is recorded, but there was none".into();
                    self.fail(Invariant::Justified, detail);
                }
                // The last process accepted these, and may not have got further.
                self.accepted.clear();
            }
        }
    }

    fn command(&mut self, cmd: u64, device: Device, op: [u64; 4], outcome: u64) {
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
        if !asked.is_some_and(|ops| ops.contains(&op)) {
            let detail = format!("device {device} never sent command {cmd} as {op:?}");
            self.fail(Invariant::OneResult, detail);
        }
        let expected = match op {
            [1, ..] if self.turn.is_some() => Outcome::Busy,
            [2, request, revision, option] if !self.decidable(request, revision, option) => {
                Outcome::Stale
            }
            [3, ..] if self.turn.is_none() || self.interrupted => Outcome::NoTurn,
            [4, target, ..] if device != OWNER || target == OWNER => Outcome::Forbidden,
            _ => Outcome::Accepted,
        };
        let accepted = outcome == Outcome::Accepted.code();
        if outcome != expected.code() {
            let got = Outcome::from_code(outcome);
            let detail = format!("command {cmd} {op:?} got {got:?}, expected {expected:?}");
            let decided = |r: &Request| r.decided;
            let invariant = match self.requests.get(&(op[1], op[2])).map(decided) {
                _ if op[0] != 2 || !accepted => Invariant::OneResult,
                Some(true) => Invariant::OneDecision,
                _ => Invariant::ValidDecision,
            };
            self.fail(invariant, detail);
        }
        if accepted {
            let effect = match op {
                // The run may only be recorded after the command, so it is judged there.
                [1, ..] => Some(Fact::TurnStarted { run: 0, turn: cmd }),
                [2, request, revision, option] => Some(Fact::Decided {
                    cmd,
                    request,
                    revision,
                    option,
                }),
                [3, ..] => self.turn.map(|turn| Fact::InterruptRequested { turn, cmd }),
                [_, device, ..] => {
                    let new = !self.revoked.contains(&device);
                    new.then_some(Fact::Revoked { device, cmd })
                }
            };
            self.owed.extend(effect.map(|effect| (cmd, effect)));
            if op[0] != 4 {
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
        let named = self.commands.get(&cmd).map(|c| c.op);
        if named != Some([2, request, revision, option]) {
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
        let ops = self.submitted.entry((device, cmd)).or_default();
        ops.insert(op.words());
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
                let at = usize::try_from(*seq).unwrap_or(0).wrapping_sub(1);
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
            !owns || asked.is_some_and(|ops| ops.iter().any(|op| *op != first.op))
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
            (ProviderOp::Prompt(text), [1, t, ..]) => *text == t.to_string(),
            (
                ProviderOp::Decide {
                    request,
                    revision,
                    option,
                },
                [2, r, v, o],
            ) => r == global(run, *request) && v == u64::from(*revision) && o == u64::from(*option),
            (ProviderOp::Interrupt, [3, ..]) => true,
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
        if self.run == Some(run) {
            self.handed.add(run, emitted);
        }
    }

    /// The host process ended. What it had not made durable may be gone.
    pub fn on_host_exit(&mut self) {
        self.handed = Produced::default();
        self.exits += 1;
    }

    /// A client applied `entry` as its event number `at + 1`.
    pub fn on_apply(&mut self, device: Device, at: usize, entry: &Entry) {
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
