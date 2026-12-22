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
    /// RIG-CMD-001: each command has one durable result, given only to the
    /// device that sent it.
    OneResult,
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
    /// Output is recorded once, against the run and turn that produced it.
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
}

#[derive(Debug)]
struct Request {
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
    items: BTreeSet<(u8, u64)>,
    submitted: BTreeMap<(Device, u64), BTreeSet<[u64; 4]>>,
    /// Every item the provider really produced, with its turn.
    produced: BTreeMap<(u8, u64), u64>,
    received: BTreeSet<u64>,
    /// Items handed to the current host process.
    handed: BTreeSet<(u8, u64)>,
    violation: Option<Violation>,
}

fn item_of(run: u64, output: &Output) -> Option<(u8, u64)> {
    match output {
        Output::Text { item, .. } => Some((0, global(run, *item))),
        Output::ToolStarted { item, .. } => Some((1, global(run, *item))),
        Output::ToolFinished { item, .. } => Some((2, global(run, *item))),
        _ => None,
    }
}

impl Checker {
    pub fn violation(&self) -> Option<&Violation> {
        self.violation.as_ref()
    }

    pub fn durable(&self) -> &[Entry] {
        &self.durable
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
        if (self.turn.is_none() || self.interrupted)
            && let Some((request, _)) = self.requests.iter().find(|(_, r)| r.open)
        {
            let detail = format!("request {request:?} is open with no turn waiting for it");
            self.fail(Invariant::RequestsEnd, detail);
        }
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
            Fact::RunStarted { run } => self.run = Some(run),
            Fact::RunExited { .. } => self.run = None,
            Fact::TurnStarted { turn, .. } => {
                self.turn = Some(turn);
                self.interrupted = false;
            }
            Fact::TurnEnded { .. } => self.turn = None,
            Fact::InterruptRequested { .. } => self.interrupted = true,
            Fact::InterruptAcked { turn } if !self.interrupted || self.turn != Some(turn) => {
                let detail = format!("interrupt of turn {turn} acknowledged but not requested");
                self.fail(Invariant::TrueOutput, detail);
            }
            Fact::Text { run, turn, item } => self.item(run, turn, (0, item), true),
            Fact::Late { run, turn, item } => self.item(run, turn, (0, item), false),
            Fact::ToolStarted { run, turn, item } => {
                self.item(run, turn, (1, item), self.turn == Some(turn))
            }
            Fact::ToolFinished {
                run, turn, item, ..
            } => self.item(run, turn, (2, item), self.turn == Some(turn)),
            Fact::Opened {
                request,
                revision,
                options,
                ..
            } => {
                let new = Request {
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
                if let Some(r) = self.requests.get_mut(&(request, revision)) {
                    r.open = false;
                }
            }
            Fact::Decided {
                cmd,
                request,
                revision,
                option,
            } => self.decided(cmd, request, revision, option),
            Fact::Delivered { cmd } if !self.received.contains(&cmd) => {
                let detail = format!("command {cmd} recorded as delivered, but it was not");
                self.fail(Invariant::OneDispatch, detail);
            }
            Fact::Revoked { device, .. } => {
                self.revoked.insert(device);
            }
            Fact::InterruptAcked { .. }
            | Fact::Delivered { .. }
            | Fact::Unresolved { .. }
            | Fact::Malformed { .. }
            | Fact::Restarted {} => {}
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
        // An invalid decision that was accepted is judged at its Decided fact.
        let judged_later = op[0] == 2 && outcome == Outcome::Accepted.code();
        if outcome != expected.code() && !judged_later {
            let got = Outcome::from_code(outcome);
            let detail = format!("command {cmd} {op:?} got {got:?}, expected {expected:?}");
            self.fail(Invariant::OneResult, detail);
        }
        self.commands.insert(
            cmd,
            Recorded {
                device,
                op,
                outcome,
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

    fn item(&mut self, run: u64, turn: u64, item: (u8, u64), current: bool) {
        let problem = if self.run != Some(run) {
            "recorded for a run that is not alive"
        } else if self.produced.get(&item) != Some(&turn) {
            "recorded for a turn that did not produce it"
        } else if current != (self.turn == Some(turn)) {
            "wrongly marked as late or on time"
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

    /// The host handed `call` to the provider's transport.
    pub fn on_dispatch(&mut self, call: &Call) {
        let accepted = self
            .commands
            .get(&call.id)
            .filter(|c| c.outcome == Outcome::Accepted.code());
        let Some(command) = accepted else {
            let detail = format!("command {} dispatched, but it is not durable", call.id);
            return self.fail(Invariant::DurableFirst, detail);
        };
        let same = match (&call.op, command.op) {
            (ProviderOp::Prompt(text), [1, t, ..]) => *text == t.to_string(),
            (
                ProviderOp::Decide {
                    request,
                    revision,
                    option,
                },
                [2, r, v, o],
            ) => {
                r & 0xFFFF_FFFF == *request && v == u64::from(*revision) && o == u64::from(*option)
            }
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
        if let Some(item) = item_of(run, &emitted.output) {
            self.produced.insert(item, emitted.turn);
        }
    }

    /// A live host was given this output.
    pub fn on_hand(&mut self, run: u64, emitted: &Emitted) {
        if self.run == Some(run) {
            self.handed.extend(item_of(run, &emitted.output));
        }
    }

    /// The host process ended. What it had not made durable may be gone.
    pub fn on_host_exit(&mut self) {
        self.handed.clear();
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

    /// Everything is quiet, connected and working.
    pub fn finish(&mut self, views: &[View]) {
        if let Some(item) = self.handed.iter().find(|i| !self.items.contains(i)) {
            let detail = format!("item {item:?} reached the host and is not in the log");
            self.fail(Invariant::OutputKept, detail);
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
