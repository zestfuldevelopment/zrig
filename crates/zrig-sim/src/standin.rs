//! A small host that stands in for zrig-host.
//!
//! It exists to test the harness: its planted bugs show that the checker can
//! fail. It says nothing about the real core or host.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{BuildHasher, RandomState};

use crate::fact::{self, Entry, Fact, Op, Outcome};
use crate::ports::{Conn, Device, Fatal, Host, Ports, Step, ToClient, ToHost, global, split};
use zrig_provider_fake::{AskKind, Call, Emitted, Op as ProviderOp, Output};

/// The device that may revoke others.
pub const OWNER: Device = 0;

/// A client this far behind a full buffer is disconnected.
const MAX_BEHIND: usize = 40;

macro_rules! plants {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        /// Bugs that can be planted. They exist only in this crate.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Plant { $($(#[$doc])* $name),* }

        impl Plant {
            pub const ALL: &'static [Plant] = &[$(Plant::$name),*];

            pub fn from_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|p| format!("{p:?}") == name)
            }
        }
    };
}

plants! {
    /// Send and dispatch before the log is synced.
    PublishBeforeSync,
    /// Dispatch before the log is synced, but publish after.
    DispatchBeforeSync,
    /// After a crash, say nothing about commands the provider did not confirm.
    ForgetIntents,
    /// After a crash, call them delivered.
    AssumeDelivered,
    /// Leave requests open when the provider exits.
    ExitKeepsRequests,
    /// Trust what was read back after a restart.
    SkipRecoverySync,
    /// Sync after a restart, but do not rewrite the bytes first.
    SyncWithoutRewrite,
    /// Carry on after a failed sync.
    IgnoreSyncFailure,
    /// Lose the command results on restart.
    ForgetCommands,
    /// Send unresolved commands again after a restart.
    Redispatch,
    /// Decide a request that is no longer open.
    DecideTwice,
    /// Accept a decision on an old revision.
    IgnoreRevision,
    /// Keep sending to a device after it is revoked.
    KeepRevokedConnection,
    /// Accept commands from a revoked device.
    AcceptRevokedCommand,
    /// Tell another device the result of a command that is not its own.
    RevealResult,
    /// Credit output to whatever turn is running now.
    IgnoreTurn,
    /// Record a repeated item again.
    RepeatItems,
    /// Leave requests open when their turn ends.
    LeaveRequestsOpen,
    /// Leave requests open when an interrupt commits.
    InterruptKeepsRequests,
    /// Discard provider output without a trace.
    DropOutput,
    /// Do not answer a retried command.
    SilentRetry,
    /// Skip an event when sending a backlog.
    SkipOnResume,
    /// Drop the last committed record on restart.
    LoseLastRecord,
    /// Say that a decision was accepted when it was not.
    AcceptStaleDecision,
    /// Withdraw a request that was decided, but still dispatch the answer.
    WithdrawInsteadOfDecide,
    /// Accept a revocation and do nothing, for every other command ID.
    ForgetRevocation,
    /// Send decisions to a run that does not exist.
    DispatchToWrongRun,
    /// Accept decisions and never dispatch them.
    DropDecisions,
    /// Start the provider before the log says so.
    StartBeforeLog,
    /// Record a failed tool as a success and the reverse.
    SwapToolOutcome,
    /// Offer an option the provider did not.
    InventOption,
    /// Discard a request without a trace.
    LoseRequest,
    /// Do not record that a turn ended.
    LoseTurnEnd,
    /// End the turn when a tool finishes.
    EndTurnEarly,
    /// Withdraw a request when somebody answers it wrongly.
    WithdrawUnasked,
    /// Call a command unresolved as soon as it is accepted.
    GiveUpAtOnce,
    /// Record an interrupt as acknowledged when it is requested.
    PretendAck,
    /// End the interrupted turn, but do not record the acknowledgement.
    LoseAck,
    /// Record an acknowledgement twice.
    RepeatAck,
    /// Record what a rejected prompt said.
    RecordRejectedPrompt,
    /// Record a secret answer.
    RecordSecret,
    /// Take event IDs from a source the seed does not control.
    Unseeded,
}

/// A host that believes it recorded everything, but its log lost every fact of
/// one kind, has each of them twice, or has one field of them wrong.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mangle {
    Drop(&'static str),
    Double(&'static str),
    Alter(&'static str, &'static str),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Bugs {
    pub plant: Option<Plant>,
    pub mangle: Option<Mangle>,
}

#[derive(Debug)]
struct Command {
    device: Device,
    digest: u64,
    outcome: Outcome,
}

#[derive(Debug)]
struct Request {
    revision: u64,
    options: u64,
    open: bool,
}

/// Everything rebuilt from the log.
#[derive(Debug, Default)]
struct State {
    commands: BTreeMap<u64, Command>,
    undelivered: BTreeSet<u64>,
    said: BTreeMap<u64, u64>,
    requests: BTreeMap<u64, Request>,
    items: BTreeSet<(u8, u64)>,
    revoked: BTreeSet<Device>,
    run: Option<u64>,
    last_run: u64,
    turn: Option<u64>,
    interrupting: bool,
}

impl State {
    fn apply(&mut self, fact: &Fact) {
        match *fact {
            Fact::Command {
                cmd,
                device,
                digest,
                outcome,
            } => {
                let outcome = Outcome::from_code(outcome).unwrap_or(Outcome::Conflict);
                self.commands.insert(
                    cmd,
                    Command {
                        device,
                        digest,
                        outcome,
                    },
                );
            }
            Fact::RunStarted { run } => {
                self.run = Some(run);
                self.last_run = run;
            }
            Fact::TurnStarted { turn, .. } => {
                self.turn = Some(turn);
                self.interrupting = false;
                self.undelivered.insert(turn);
            }
            Fact::Text { item, .. } => {
                self.items.insert((0, item));
            }
            Fact::ToolStarted { item, .. } => {
                self.items.insert((1, item));
            }
            Fact::ToolFinished { item, .. } => {
                self.items.insert((2, item));
            }
            Fact::Opened {
                request,
                revision,
                options,
                ..
            } => {
                let open = true;
                self.requests.insert(
                    request,
                    Request {
                        revision,
                        options,
                        open,
                    },
                );
            }
            Fact::Decided { request, .. } | Fact::Withdrawn { request, .. } => {
                if let Some(r) = self.requests.get_mut(&request) {
                    r.open = false;
                }
                if let Fact::Decided { cmd, .. } = *fact {
                    self.undelivered.insert(cmd);
                }
            }
            Fact::InterruptRequested { cmd, .. } => {
                self.interrupting = true;
                self.undelivered.insert(cmd);
            }
            Fact::TurnEnded { .. } => {
                self.turn = None;
                self.interrupting = false;
            }
            Fact::RunExited { .. } => self.run = None,
            Fact::Delivered { cmd } | Fact::Unresolved { cmd } => {
                self.undelivered.remove(&cmd);
            }
            Fact::Revoked { device, .. } => {
                self.revoked.insert(device);
            }
            Fact::Said { cmd, text } => {
                self.said.insert(cmd, text);
            }
            Fact::Malformed { .. } | Fact::InterruptAcked { .. } | Fact::Restarted {} => {}
        }
    }

    fn withdraw_open(&self) -> impl Iterator<Item = Fact> + '_ {
        self.requests
            .iter()
            .filter(|(_, r)| r.open)
            .map(|(id, r)| Fact::Withdrawn {
                request: *id,
                revision: r.revision,
            })
    }
}

#[derive(Debug)]
struct Subscriber {
    device: Device,
    /// Next log position to send. None until the client says where it is.
    next: Option<usize>,
    replies: Vec<ToClient>,
}

#[derive(Debug)]
enum Effect {
    Reply(Conn, ToClient),
    StartRun(u64),
    Dispatch(u64, Call),
    Drop(Device),
}

#[derive(Debug)]
pub struct Standin {
    plant: Option<Plant>,
    mangle: Option<Mangle>,
    state: State,
    log: Vec<Entry>,
    /// Events before this position are durable.
    synced: usize,
    log_len: usize,
    conns: BTreeMap<Conn, Subscriber>,
    /// Effects of events that are written but not synced.
    staged: Vec<Effect>,
}

impl Standin {
    fn has(&self, plant: Plant) -> bool {
        self.plant == Some(plant)
    }

    /// Write one atomic record. Nothing in it is visible until `sync`.
    fn write(&mut self, ports: &mut dyn Ports, facts: &[Fact]) -> Step {
        if facts.is_empty() {
            return Ok(());
        }
        for fact in facts {
            self.state.apply(fact);
        }
        let times = |fact: &Fact| match self.mangle {
            Some(Mangle::Drop(kind)) if kind == fact.kind() => 0,
            Some(Mangle::Double(kind)) if kind == fact.kind() => 2,
            _ => 1,
        };
        let entries: Vec<Entry> = facts
            .iter()
            .flat_map(|f| std::iter::repeat_n(*f, times(f)))
            .map(|f| match self.mangle {
                Some(Mangle::Alter(kind, field)) if kind == f.kind() => f.altered(field),
                _ => f,
            })
            .map(|f| {
                let id = if self.has(Plant::Unseeded) {
                    RandomState::new().hash_one(0)
                } else {
                    ports.random()
                };
                (id, f)
            })
            .collect();
        if entries.is_empty() {
            return Ok(());
        }
        let bytes = fact::encode(&entries);
        ports.log_write(self.log_len, &bytes)?;
        self.log_len += bytes.len();
        self.log.extend(entries);
        Ok(())
    }

    fn commit(&mut self, ports: &mut dyn Ports) -> Step {
        if self.has(Plant::PublishBeforeSync) {
            self.synced = self.log.len();
            self.release(ports);
        }
        let starts = |effect: &Effect| matches!(effect, Effect::StartRun(_));
        if self.has(Plant::DispatchBeforeSync) && !self.staged.iter().any(starts) {
            self.staged.retain(|effect| match effect {
                Effect::Dispatch(run, call) => {
                    ports.dispatch(*run, call.clone());
                    false
                }
                _ => true,
            });
        }
        if self.synced < self.log.len() || self.has(Plant::PublishBeforeSync) {
            let result = ports.log_sync();
            if !self.has(Plant::IgnoreSyncFailure) {
                result?;
            }
            self.synced = self.log.len();
        }
        self.release(ports);
        Ok(())
    }

    /// Act on what is now durable.
    fn release(&mut self, ports: &mut dyn Ports) {
        let staged = std::mem::take(&mut self.staged);
        // Revocation first, so that nothing below reaches the device.
        for effect in &staged {
            if let Effect::Drop(device) = effect
                && !self.has(Plant::KeepRevokedConnection)
            {
                let gone: Vec<Conn> = self
                    .conns
                    .iter()
                    .filter(|(_, s)| s.device == *device)
                    .map(|(c, _)| *c)
                    .collect();
                for conn in gone {
                    self.conns.remove(&conn);
                    ports.close(conn);
                }
            }
        }
        for effect in staged {
            match effect {
                Effect::Reply(conn, reply) => {
                    if let Some(s) = self.conns.get_mut(&conn) {
                        s.replies.push(reply);
                    }
                }
                Effect::StartRun(run) => ports.start_run(run),
                Effect::Dispatch(run, call) => ports.dispatch(run, call),
                Effect::Drop(_) => {}
            }
        }
        let conns: Vec<Conn> = self.conns.keys().copied().collect();
        for conn in conns {
            self.feed(ports, conn);
        }
    }

    fn feed(&mut self, ports: &mut dyn Ports, conn: Conn) {
        let Some(s) = self.conns.get_mut(&conn) else {
            return;
        };
        if self.plant == Some(Plant::AcceptRevokedCommand) && self.state.revoked.contains(&s.device)
        {
            return; // This plant is about commits, so it stays silent.
        }
        while ports.can_send(conn) {
            if !s.replies.is_empty() {
                ports.send(conn, s.replies.remove(0));
            } else if let Some(at) = s.next.filter(|n| *n < self.synced) {
                let (id, fact) = self.log[at];
                let seq = at as u64 + 1;
                ports.send(conn, ToClient::Event { seq, id, fact });
                s.next = Some(at + 1);
            } else {
                return;
            }
        }
        if s.next
            .is_some_and(|n| self.synced.saturating_sub(n) > MAX_BEHIND)
        {
            self.conns.remove(&conn);
            ports.close(conn);
        }
    }

    fn resume(&mut self, conn: Conn, seq: u64, id: u64) {
        let known = seq == 0
            || self.log[..self.synced]
                .get(seq as usize - 1)
                .is_some_and(|(have, _)| *have == id);
        let skip = usize::from(self.has(Plant::SkipOnResume) && seq > 0);
        if let Some(s) = self.conns.get_mut(&conn) {
            if known {
                s.next = Some(seq as usize + skip);
            } else {
                s.replies.push(ToClient::Reset);
                s.next = Some(0);
            }
        }
    }

    fn command(&mut self, ports: &mut dyn Ports, conn: Conn, cmd: u64, op: Op) -> Step {
        let Some(device) = self.conns.get(&conn).map(|s| s.device) else {
            return Ok(());
        };
        if let Some(first) = self.state.commands.get(&cmd) {
            let same = first.device == device && first.digest == op.digest();
            let outcome = if same || self.has(Plant::RevealResult) {
                first.outcome
            } else {
                Outcome::Conflict
            };
            if !self.has(Plant::SilentRetry) {
                self.staged
                    .push(Effect::Reply(conn, ToClient::Result { cmd, outcome }));
            }
            return Ok(());
        }
        let run = self.state.run.unwrap_or(self.state.last_run + 1);
        let mut facts = Vec::new();
        let mut effects = Vec::new();
        let outcome = match op {
            Op::Prompt { text } => {
                if self.state.turn.is_some() {
                    if self.has(Plant::RecordRejectedPrompt) {
                        facts.push(Fact::Said { cmd, text });
                    }
                    Outcome::Busy
                } else {
                    if self.state.run.is_none() {
                        if self.has(Plant::StartBeforeLog) {
                            ports.start_run(run);
                        }
                        facts.push(Fact::RunStarted { run });
                        effects.push(Effect::StartRun(run));
                    }
                    facts.push(Fact::Said { cmd, text });
                    facts.push(Fact::TurnStarted { run, turn: cmd });
                    let op = ProviderOp::Prompt(text.to_string());
                    effects.push(Effect::Dispatch(run, Call { id: cmd, op }));
                    Outcome::Accepted
                }
            }
            Op::Decide {
                request,
                revision,
                option,
                secret,
            } => {
                let valid = self.state.requests.get(&request).is_some_and(|r| {
                    (r.open || self.has(Plant::DecideTwice))
                        && (r.revision == revision || self.has(Plant::IgnoreRevision))
                        && option < r.options
                });
                if valid && self.state.run.is_some() {
                    facts.push(if self.has(Plant::WithdrawInsteadOfDecide) {
                        Fact::Withdrawn { request, revision }
                    } else {
                        Fact::Decided {
                            cmd,
                            request,
                            revision,
                            option,
                        }
                    });
                    if self.has(Plant::RecordSecret) && secret != 0 {
                        facts.push(Fact::Said { cmd, text: secret });
                    }
                    let run = if self.has(Plant::DispatchToWrongRun) {
                        99_999
                    } else {
                        run
                    };
                    let op = ProviderOp::Decide {
                        request: split(request).1,
                        revision: revision as u32,
                        option: option as u8,
                        secret: (secret != 0).then(|| secret.to_string()),
                    };
                    if !self.has(Plant::DropDecisions) {
                        effects.push(Effect::Dispatch(run, Call { id: cmd, op }));
                    }
                    Outcome::Accepted
                } else if self.has(Plant::AcceptStaleDecision) {
                    Outcome::Accepted
                } else {
                    if self.has(Plant::WithdrawUnasked) {
                        facts.extend(self.state.withdraw_open());
                    }
                    Outcome::Stale
                }
            }
            Op::Interrupt => match self.state.turn {
                Some(turn) if !self.state.interrupting => {
                    facts.push(Fact::InterruptRequested { turn, cmd });
                    if self.has(Plant::PretendAck) {
                        facts.push(Fact::InterruptAcked { turn });
                    }
                    if !self.has(Plant::InterruptKeepsRequests) {
                        facts.extend(self.state.withdraw_open());
                    }
                    let op = ProviderOp::Interrupt;
                    effects.push(Effect::Dispatch(run, Call { id: cmd, op }));
                    Outcome::Accepted
                }
                _ => Outcome::NoTurn,
            },
            Op::Revoke { device: target } => {
                if device == OWNER && target != OWNER {
                    let forget = self.has(Plant::ForgetRevocation) && cmd % 2 == 1;
                    if !self.state.revoked.contains(&target) && !forget {
                        facts.push(Fact::Revoked {
                            device: target,
                            cmd,
                        });
                        effects.push(Effect::Drop(target));
                    }
                    Outcome::Accepted
                } else {
                    Outcome::Forbidden
                }
            }
        };
        if self.has(Plant::GiveUpAtOnce) && !effects.is_empty() {
            facts.push(Fact::Unresolved { cmd });
        }
        facts.insert(
            0,
            Fact::Command {
                cmd,
                device,
                digest: op.digest(),
                outcome: outcome.code(),
            },
        );
        self.write(ports, &facts)?;
        self.staged.extend(effects);
        self.staged
            .push(Effect::Reply(conn, ToClient::Result { cmd, outcome }));
        Ok(())
    }

    /// The facts recorded for one provider output.
    fn observe(&self, run: u64, emitted: Emitted) -> Vec<Fact> {
        let s = &self.state;
        let active = s.turn == Some(emitted.turn);
        let turn = match s.turn {
            Some(now) if self.has(Plant::IgnoreTurn) => now,
            _ => emitted.turn,
        };
        let active = active || turn != emitted.turn;
        let fresh = |kind, item| self.has(Plant::RepeatItems) || !s.items.contains(&(kind, item));
        match emitted.output {
            Output::Received { call } if s.undelivered.contains(&call) => {
                vec![Fact::Delivered { cmd: call }]
            }
            Output::Received { .. } => vec![],
            Output::Text { item, .. } => {
                let item = global(run, item);
                let fact = Fact::Text { run, turn, item };
                Vec::from_iter(fresh(0, item).then_some(fact))
            }
            Output::ToolStarted { item, .. } => {
                let item = global(run, item);
                let fact = Fact::ToolStarted { run, turn, item };
                Vec::from_iter(fresh(1, item).then_some(fact))
            }
            Output::ToolFinished { item, ok } => {
                let item = global(run, item);
                let ok = u64::from(ok != self.has(Plant::SwapToolOutcome));
                let fact = Fact::ToolFinished {
                    run,
                    turn,
                    item,
                    ok,
                };
                let mut facts = Vec::from_iter(fresh(2, item).then_some(fact));
                if active && self.has(Plant::EndTurnEarly) {
                    facts.extend(self.end_turn());
                }
                facts
            }
            Output::Request { .. } if self.has(Plant::LoseRequest) => vec![],
            Output::Request {
                request,
                revision,
                options,
                kind,
            } => {
                let request = global(run, request);
                let revision = u64::from(revision);
                let old = s.requests.get(&request);
                if old.is_some_and(|r| r.revision >= revision) {
                    return vec![];
                }
                let mut facts = Vec::new();
                if let Some(r) = old.filter(|r| r.open) {
                    facts.push(Fact::Withdrawn {
                        request,
                        revision: r.revision,
                    });
                }
                facts.push(Fact::Opened {
                    run,
                    turn,
                    request,
                    revision,
                    options: options.len() as u64 + u64::from(self.has(Plant::InventOption)),
                    secret: u64::from(kind == AskKind::Secret),
                });
                if !active || (s.interrupting && !self.has(Plant::InterruptKeepsRequests)) {
                    facts.push(Fact::Withdrawn { request, revision });
                }
                facts
            }
            Output::InterruptAcked if active => {
                let times = match self.plant {
                    Some(Plant::LoseAck) => 0,
                    Some(Plant::RepeatAck) => 2,
                    _ => 1,
                };
                let mut facts = vec![Fact::InterruptAcked { turn }; times];
                facts.extend(self.end_turn());
                facts
            }
            Output::InterruptAcked => vec![],
            Output::TurnEnded if active && !self.has(Plant::LoseTurnEnd) => self.end_turn(),
            Output::TurnEnded => vec![],
            Output::Malformed(_) => vec![Fact::Malformed { run, turn }],
            Output::Exited => self.end_run(run),
        }
    }

    fn end_turn(&self) -> Vec<Fact> {
        let Some(turn) = self.state.turn else {
            return vec![];
        };
        let mut facts = Vec::new();
        if !self.has(Plant::LeaveRequestsOpen) {
            facts.extend(self.state.withdraw_open());
        }
        facts.push(Fact::TurnEnded { turn });
        facts
    }

    fn end_run(&self, run: u64) -> Vec<Fact> {
        let undelivered = self.state.undelivered.iter();
        let mut facts: Vec<Fact> = undelivered
            .map(|cmd| Fact::Unresolved { cmd: *cmd })
            .collect();
        facts.extend(self.end_turn());
        if self.has(Plant::ExitKeepsRequests) {
            facts.retain(|f| !matches!(f, Fact::Withdrawn { .. }));
        }
        facts.push(Fact::RunExited { run });
        facts
    }

    /// Commands the last process never saw the provider receive.
    fn redispatch(&mut self) {
        let run = self.state.last_run + 1;
        self.staged.push(Effect::StartRun(run));
        for cmd in &self.state.undelivered {
            if let Some(text) = self.state.said.get(cmd) {
                let op = ProviderOp::Prompt(text.to_string());
                self.staged
                    .push(Effect::Dispatch(run, Call { id: *cmd, op }));
            }
        }
    }
}

impl Host for Standin {
    type Config = Bugs;

    fn open(bugs: &Self::Config, ports: &mut dyn Ports) -> Result<Self, Fatal> {
        let image = ports.log_read();
        let (mut log, mut valid) = fact::decode(&image);
        if bugs.plant == Some(Plant::LoseLastRecord) {
            (log, valid) = fact::decode(&image[..valid.saturating_sub(1)]);
        }
        let mut host = Self {
            plant: bugs.plant,
            mangle: bugs.mangle,
            state: State::default(),
            synced: log.len(),
            log_len: valid,
            log,
            conns: BTreeMap::new(),
            staged: Vec::new(),
        };
        if valid < image.len() {
            ports.log_truncate(valid)?;
        }
        if !host.has(Plant::SkipRecoverySync) && valid > 0 {
            // Reading a record back does not prove it is durable, and after a
            // failed sync neither does syncing it. Write it again first.
            if !host.has(Plant::SyncWithoutRewrite) {
                ports.log_write(0, &image[..valid])?;
            }
            ports.log_sync()?;
        }
        for (_, fact) in &host.log {
            host.state.apply(fact);
        }
        if host.has(Plant::ForgetCommands) {
            host.state.commands.clear();
        }
        if host.has(Plant::Redispatch) && !host.log.is_empty() {
            host.redispatch();
        }
        if !host.log.is_empty() {
            let mut facts = match host.state.run {
                Some(run) => host.end_run(run),
                None => vec![],
            };
            if host.has(Plant::ForgetIntents) {
                facts.retain(|f| !matches!(f, Fact::Unresolved { .. }));
            }
            if host.has(Plant::AssumeDelivered) {
                for fact in &mut facts {
                    if let Fact::Unresolved { cmd } = *fact {
                        *fact = Fact::Delivered { cmd };
                    }
                }
            }
            facts.push(Fact::Restarted {});
            if host.has(Plant::Redispatch) {
                let run = host.state.last_run + 1;
                facts.push(Fact::RunStarted { run });
            }
            // With this plant the restart record is synced late as well, so
            // that the recovered tail is really published unsynced.
            host.write(ports, &facts)?;
            if !host.has(Plant::SkipRecoverySync) {
                host.commit(ports)?;
            }
        }
        Ok(host)
    }

    fn connect(&mut self, ports: &mut dyn Ports, conn: Conn, device: Device) -> Step {
        if self.state.revoked.contains(&device)
            && !self.has(Plant::KeepRevokedConnection)
            && !self.has(Plant::AcceptRevokedCommand)
        {
            ports.close(conn);
            return Ok(());
        }
        self.conns.insert(
            conn,
            Subscriber {
                device,
                next: None,
                replies: vec![],
            },
        );
        Ok(())
    }

    fn message(&mut self, ports: &mut dyn Ports, conn: Conn, message: ToHost) -> Step {
        match message {
            ToHost::Resume { seq, id } => {
                self.resume(conn, seq, id);
                self.feed(ports, conn);
                Ok(())
            }
            ToHost::Command { cmd, op } => {
                self.command(ports, conn, cmd, op)?;
                self.commit(ports)
            }
        }
    }

    fn writable(&mut self, ports: &mut dyn Ports, conn: Conn) -> Step {
        self.feed(ports, conn);
        Ok(())
    }

    fn closed(&mut self, conn: Conn) {
        self.conns.remove(&conn);
    }

    fn provider(&mut self, ports: &mut dyn Ports, run: u64, emitted: Emitted) -> Step {
        if self.state.run != Some(run) {
            return Ok(());
        }
        let batch = matches!(emitted.output, Output::Text { .. });
        let facts = self.observe(run, emitted);
        if batch && self.has(Plant::DropOutput) {
            return Ok(());
        }
        self.write(ports, &facts)?;
        // Text waits for the next commit or tick.
        if batch { Ok(()) } else { self.commit(ports) }
    }

    fn tick(&mut self, ports: &mut dyn Ports) -> Step {
        self.commit(ports)
    }

    fn decode(image: &[u8]) -> Vec<Entry> {
        fact::decode(image).0
    }
}
