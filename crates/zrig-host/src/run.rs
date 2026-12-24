//! One run of a provider, without I/O or clock.
//!
//! Whoever drives it starts the process, moves the bytes and says what time it is.
//! The driver does what [`Run::next_act`] returns, in that order.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use zrig_core::{Call, Name, Signal, Task};
use zrig_proto::{DispatchId, DispatchStatus, RunEnd};
use zrig_provider::{
    Access, Approver, Ask, Body, CallbackReply, CapabilityRecord, Connection, Event, Exit, Input,
    Level, OpId, Operation, Output, Request, RequestId, Sandbox,
};

/// Translates between one connection and the session logic. It calls neither.
pub trait Bridge {
    /// The connection takes messages without having opened a session first.
    fn started(&mut self) -> Vec<Signal>;
    /// `record` is what the connection says about its capabilities now.
    fn event(&mut self, event: Event, record: &CapabilityRecord) -> Vec<Signal>;
    /// Without an operation, the signals say what became of the task.
    fn task(&mut self, task: Task) -> (Option<(OpId, Operation)>, Vec<Signal>);
    fn shutdown(&mut self) -> (OpId, Operation);
}

impl Bridge for zrig_bridge::Bridge {
    fn started(&mut self) -> Vec<Signal> {
        zrig_bridge::Bridge::started(self)
    }
    fn event(&mut self, event: Event, record: &CapabilityRecord) -> Vec<Signal> {
        zrig_bridge::Bridge::event(self, event, record)
    }
    fn task(&mut self, task: Task) -> (Option<(OpId, Operation)>, Vec<Signal>) {
        zrig_bridge::Bridge::task(self, task)
    }
    fn shutdown(&mut self) -> (OpId, Operation) {
        zrig_bridge::Bridge::shutdown(self)
    }
}

const PROGRAM_CHANGED: &str = "The provider's program file has changed or can no longer be \
    read, so zrig can't tell what its sandbox still limits until the provider is started again.";

/// Times are in milliseconds.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// How long the provider may take to open its session. The session is then told
    /// that it takes long, and nothing else happens.
    pub open: u64,
    /// How long a dispatch may go without news once the session is open. It is then
    /// unresolved, and what the provider says later still counts.
    pub news: u64,
    /// How long a turn may go on after an interrupt. The session is then told, whatever
    /// the provider has answered, and nothing else happens.
    pub interrupt: u64,
    /// How long the provider may take to exit after it was asked to.
    pub exit: u64,
    /// The most text that an item keeps, in bytes. The rest is left out, and the
    /// item says so.
    pub item: usize,
    /// The most that a run may add to the session, in bytes of JSON. The provider is
    /// then stopped. A session that is too large for one frame can't be attached to.
    pub run: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            open: 30_000,
            news: 30_000,
            interrupt: 10_000,
            exit: 5_000,
            item: 256 * 1024,
            run: 8 * 1024 * 1024,
        }
    }
}

/// What the driver has seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Bytes from the provider, or a request to the callback.
    /// [`Input::Exited`] is the last one, after the output was read to its end.
    Input(Input),
    /// The oldest [`Act::Write`] that has no answer yet is done.
    Written,
    /// It failed. Nothing more can be written.
    WriteFailed,
}

/// What the driver has to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Write and flush, after all earlier ones. This may take long, and reading
    /// must go on meanwhile. Then say [`Seen::Written`] or [`Seen::WriteFailed`].
    Write(Vec<u8>),
    /// After all earlier writes.
    CloseInput,
    Reply {
        id: u64,
        reply: CallbackReply,
    },
    /// Stop the process now, without waiting for writes.
    Kill,
    /// For the session.
    Report(Signal),
}

pub struct Run<B> {
    connection: Box<dyn Connection>,
    bridge: B,
    limits: Limits,
    now: u64,
    acts: VecDeque<Act>,
    /// Writes handed out so far, and those that are done.
    writes: u64,
    written: u64,
    /// Reports that hold only once an answer or message is written: that it was
    /// sent, and that the answer closed its request. Each has the number of writes
    /// that must have been done for it.
    unsent: VecDeque<(u64, Signal)>,
    broken: bool,
    /// Whether the adapter hands messages over at once. A run can be ready before that, if
    /// the provider is at work already.
    open: bool,
    /// When to say that opening takes long. Only while the provider may still open.
    delayed_at: Option<u64>,
    /// Messages from before then. The adapter holds them, so the provider can't have had
    /// them.
    held: BTreeSet<DispatchId>,
    /// When to give up waiting for news.
    waiting: BTreeMap<DispatchId, u64>,
    /// Interrupts of turns that have not ended, and when to say so.
    interrupts: BTreeMap<DispatchId, (Name, u64)>,
    /// Its program was replaced. What the adapter says about the sandbox is about the
    /// old one.
    doubted: bool,
    /// Who decides approvals, as the adapter said last.
    approver: Option<Approver>,
    /// Approvals that the provider waits for and the session has not ended.
    approvals: BTreeMap<RequestId, Request>,
    /// See [`warning`](Self::warning).
    warning: Option<String>,
    stopping: bool,
    kill_at: Option<u64>,
    /// How much text each open item has.
    items: BTreeMap<Name, usize>,
    added: usize,
    /// It has said too much. Only its end and news about dispatches still count.
    cut_off: bool,
    ended: bool,
}

impl<B: Bridge> Run<B> {
    /// Call this once the process has started, or its stream is connected.
    pub fn start(connection: Box<dyn Connection>, bridge: B, limits: Limits, now: u64) -> Self {
        let mut run = Self {
            connection,
            bridge,
            limits,
            now,
            acts: VecDeque::new(),
            writes: 0,
            written: 0,
            unsent: VecDeque::new(),
            broken: false,
            open: false,
            delayed_at: None,
            held: BTreeSet::new(),
            waiting: BTreeMap::new(),
            interrupts: BTreeMap::new(),
            doubted: false,
            approver: None,
            approvals: BTreeMap::new(),
            warning: None,
            stopping: false,
            kill_at: None,
            items: BTreeMap::new(),
            added: 0,
            cut_off: false,
            ended: false,
        };
        let mut out = Vec::new();
        run.connection.start(&mut out);
        run.perform(out);
        // It may be open by now, or the adapter has given up and closed the input.
        if !run.open && run.kill_at.is_none() {
            if run.connection.opening() {
                run.delayed_at = Some(now.saturating_add(limits.open));
            } else {
                run.opened();
                let signals = run.bridge.started();
                run.report(signals);
            }
        }
        run
    }

    /// Every task belongs to this run.
    pub fn task(&mut self, now: u64, task: Task) {
        self.now = now;
        if self.ended {
            // The end of the run has settled it.
            return;
        }
        if let Task::Dispatch { dispatch, call, .. } = &task {
            // The adapter keeps nothing but messages.
            if self.open || !matches!(call, Call::Submit { .. }) {
                self.expect_news(dispatch.clone());
            } else {
                self.held.insert(dispatch.clone());
            }
            if let Call::Interrupt { turn } = call {
                let until = now.saturating_add(self.limits.interrupt);
                self.interrupts.insert(dispatch.clone(), (*turn, until));
            }
        }
        let (operation, signals) = self.bridge.task(task);
        self.report(signals);
        if let Some((op, operation)) = operation {
            self.operate(op, operation);
        }
    }

    pub fn seen(&mut self, now: u64, seen: Seen) {
        self.now = now;
        match seen {
            Seen::Written => {
                self.written += 1;
                while let Some((_, signal)) = self
                    .unsent
                    .pop_front_if(|(writes, _)| *writes <= self.written)
                {
                    self.publish(signal);
                }
            }
            Seen::WriteFailed => {
                // Whether any of it arrived is not known. The end of the run
                // leaves these unresolved.
                self.unsent.clear();
                self.broken = true;
                self.kill_soon();
            }
            Seen::Input(input) => {
                let exited = matches!(input, Input::Exited(_)).then(|| exit_code(&input));
                let mut out = Vec::new();
                if !self.ended {
                    self.connection.receive(input, &mut out);
                }
                self.perform(out);
                if let Some(exit_code) = exited {
                    // The adapter has said so already, unless it has a bug.
                    self.report(vec![Signal::Ended {
                        reason: RunEnd::Exited,
                        exit_code,
                        detail: None,
                    }]);
                }
            }
        }
    }

    /// The file of the provider's program is not the one that was started. From now on the
    /// sandbox is unknown, and so is the access that any request gives. A new run starts
    /// afresh. RIG-AUTH-003.
    pub fn program_changed(&mut self, now: u64) {
        self.now = now;
        if self.ended || std::mem::replace(&mut self.doubted, true) {
            return;
        }
        let text = PROGRAM_CHANGED.into();
        let mut signals = vec![Signal::Notice { text }];
        let sandbox = Sandbox::Unknown;
        // Before the session is ready there is nothing to take back.
        let limits = self
            .approver
            .map(|approver| Body::LimitsChanged { sandbox, approver });
        // A new version of each request, so an answer to the old one fits nothing.
        let approvals = std::mem::take(&mut self.approvals).into_values();
        let run = self.connection.run();
        for mut body in limits.into_iter().chain(approvals.map(Body::RequestOpened)) {
            self.judge(&mut body);
            let event = Event { run, body };
            signals.extend(self.bridge.event(event, self.connection.capabilities()));
        }
        // The host says all this, so the limits for what a provider says don't count. The
        // session grows by the notice only: the rest takes the place of what it has.
        self.acts.extend(signals.into_iter().map(Act::Report));
    }

    /// Asks the provider to exit. [`has_ended`](Self::has_ended) says when it has.
    pub fn stop(&mut self, now: u64) {
        self.now = now;
        if self.ended || std::mem::replace(&mut self.stopping, true) {
            return;
        }
        self.kill_soon();
        let (op, operation) = self.bridge.shutdown();
        self.operate(op, operation);
    }

    /// When to call [`tick`](Self::tick), if nothing else happens before.
    pub fn wake(&self) -> Option<u64> {
        let news = self.waiting.values().copied();
        let interrupts = self.interrupts.values().map(|(_, until)| *until);
        let times = news.chain(interrupts);
        times.chain(self.kill_at).chain(self.delayed_at).min()
    }

    pub fn tick(&mut self, now: u64) {
        self.now = now;
        if self.kill_at.is_some_and(|at| at <= now) {
            self.kill_at = None;
            self.acts.push_back(Act::Kill);
        }
        if self.delayed_at.is_some_and(|at| at <= now) {
            self.delayed_at = None;
            self.publish(Signal::Delayed);
        }
        let late = self
            .interrupts
            .iter()
            .filter(|(_, (_, until))| *until <= now);
        let late: Vec<DispatchId> = late.map(|(dispatch, _)| dispatch.clone()).collect();
        for dispatch in late {
            self.interrupts.remove(&dispatch);
            self.publish(Signal::InterruptDelayed { dispatch });
        }
        let late = self.waiting.iter().filter(|(_, until)| **until <= now);
        let late: Vec<DispatchId> = late.map(|(dispatch, _)| dispatch.clone()).collect();
        for dispatch in late {
            self.publish(Signal::Dispatch {
                dispatch,
                status: DispatchStatus::Unresolved,
                detail: Some("The provider has not answered in time.".into()),
                turn: None,
            });
        }
    }

    pub fn next_act(&mut self) -> Option<Act> {
        self.acts.pop_front()
    }

    /// Whether the end of the run was reported. Nothing follows it.
    pub fn has_ended(&self) -> bool {
        self.ended
    }

    /// The last warning, if the provider has begun nothing since. Once the run has ended, it
    /// may be the reason.
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    /// Whether a message waits for the provider to open the session. What the run sees next
    /// can release it.
    pub fn is_holding(&self) -> bool {
        !self.held.is_empty()
    }

    fn opened(&mut self) {
        self.open = true;
        self.delayed_at = None;
        for dispatch in std::mem::take(&mut self.held) {
            self.expect_news(dispatch);
        }
    }

    fn expect_news(&mut self, dispatch: DispatchId) {
        let until = self.now.saturating_add(self.limits.news);
        self.waiting.insert(dispatch, until);
    }

    fn kill_soon(&mut self) {
        self.delayed_at = None;
        let at = self.now.saturating_add(self.limits.exit);
        self.kill_at = Some(self.kill_at.map_or(at, |before| before.min(at)));
    }

    fn operate(&mut self, op: OpId, operation: Operation) {
        // The session is done with it, also if the provider rejects the answer. The
        // provider may take a while to close it.
        if let Operation::Answer { request, .. } | Operation::Withdraw { request } = &operation {
            self.approvals.remove(request);
        }
        let mut out = Vec::new();
        self.connection.operate(op, operation, &mut out);
        self.perform(out);
    }

    fn perform(&mut self, out: Vec<Output>) {
        for output in out {
            match output {
                Output::Write(bytes) if !self.broken => {
                    self.writes += 1;
                    self.acts.push_back(Act::Write(bytes));
                }
                Output::Write(_) => {}
                Output::CloseInput => {
                    // It should exit now, whoever wanted this.
                    self.kill_soon();
                    self.acts.push_back(Act::CloseInput);
                }
                Output::CallbackReply { id, reply } => {
                    self.acts.push_back(Act::Reply { id, reply });
                }
                Output::Event(event) => self.event(event),
            }
        }
    }

    fn event(&mut self, mut event: Event) {
        // The bridge drops what another run says, so it opens nothing here.
        if event.run == self.connection.run() {
            self.judge(&mut event.body);
            self.hear(&event.body);
            if matches!(event.body, Body::SessionReady { .. }) {
                self.opened();
            }
        }
        let signals = self.bridge.event(event, self.connection.capabilities());
        self.report(signals);
    }

    /// A provider that begins something has not ended for what it said before.
    fn hear(&mut self, body: &Body) {
        match body {
            Body::Notice {
                level: Level::Warning | Level::Retrying,
                message,
            } => self.warning = Some(message.clone()),
            Body::TurnStarted { .. } | Body::ItemStarted { .. } | Body::RequestOpened(_) => {
                self.warning = None;
            }
            _ => {}
        }
    }

    /// Takes back what the adapter can't know once the program was replaced.
    fn judge(&mut self, body: &mut Body) {
        match body {
            Body::SessionReady {
                sandbox, approver, ..
            }
            | Body::LimitsChanged { sandbox, approver } => {
                self.approver = Some(*approver);
                if self.doubted {
                    *sandbox = Sandbox::Unknown;
                }
            }
            Body::RequestOpened(request) => {
                let Ask::Approval(approval) = &mut request.ask else {
                    // An answer to a question gives no access. It may have replaced an
                    // approval.
                    self.approvals.remove(&request.id);
                    return;
                };
                if self.doubted {
                    approval.access = Access::Unknown;
                } else {
                    self.approvals.insert(request.id.clone(), request.clone());
                }
            }
            Body::RequestClosed { request, .. } => {
                self.approvals.remove(request);
            }
            // That ends its requests for the session.
            Body::TurnEnded { turn, .. } => {
                let ended = Some(&*turn);
                self.approvals.retain(|_, it| it.turn.as_ref() != ended);
            }
            _ => {}
        }
    }

    fn report(&mut self, signals: Vec<Signal>) {
        for signal in signals {
            if matches!(signal, Signal::Ready { .. }) {
                self.delayed_at = None;
            }
            // An adapter without receipts says both as it asks for the write.
            let written_first = matches!(
                signal,
                Signal::Dispatch {
                    status: DispatchStatus::Sent,
                    ..
                } | Signal::RequestClosed {
                    after_answer: true,
                    ..
                }
            );
            if written_first && self.broken {
                continue;
            }
            if written_first && self.written < self.writes {
                self.unsent.push_back((self.writes, signal));
            } else {
                self.publish(signal);
            }
        }
    }

    /// Shortens what an item says beyond the limit. `None` if nothing is left.
    fn shorten(&mut self, signal: Signal) -> Option<Signal> {
        let limit = self.limits.item;
        match signal {
            Signal::ItemStarted {
                item,
                turn,
                kind,
                text,
                operation,
            } => {
                let text = cut(text, limit);
                self.items.insert(item, text.len());
                Some(Signal::ItemStarted {
                    item,
                    turn,
                    kind,
                    text,
                    operation,
                })
            }
            Signal::ItemOutput { item, text } => {
                let had = self.items.entry(item).or_default();
                if *had > limit {
                    return None;
                }
                let text = cut(text, limit - *had);
                *had += text.len();
                Some(Signal::ItemOutput { item, text })
            }
            Signal::ItemEnded {
                item,
                outcome,
                stopped_by,
                text,
                exit_code,
            } => {
                self.items.remove(&item);
                Some(Signal::ItemEnded {
                    item,
                    outcome,
                    stopped_by,
                    text: text.map(|text| cut(text, limit)),
                    exit_code,
                })
            }
            Signal::Notice { text } => Some(Signal::Notice {
                text: cut(text, limit),
            }),
            signal => Some(signal),
        }
    }

    fn publish(&mut self, signal: Signal) {
        if self.ended {
            return;
        }
        // Then there is no end of a turn left to wait for.
        match &signal {
            Signal::TurnEnded { turn, .. } => self.interrupts.retain(|_, (of, _)| of != turn),
            Signal::Dispatch {
                dispatch,
                status: DispatchStatus::Refused,
                ..
            } => {
                self.interrupts.remove(dispatch);
            }
            _ => {}
        }
        if !matches!(signal, Signal::Dispatch { .. } | Signal::Ended { .. }) {
            if self.cut_off {
                return;
            }
            let Some(signal) = self.shorten(signal) else {
                return;
            };
            self.added = self.added.saturating_add(size(&signal));
            if self.added > self.limits.run {
                self.cut_off = true;
                let text = String::from("The provider sent too much, so it was stopped.");
                self.warning = Some(text.clone());
                self.acts.push_back(Act::Report(Signal::Notice { text }));
                self.acts.push_back(Act::Kill);
            } else {
                self.acts.push_back(Act::Report(signal));
            }
            return;
        }
        match &signal {
            Signal::Dispatch { dispatch, .. } => {
                self.waiting.remove(dispatch);
                self.held.remove(dispatch);
            }
            Signal::Ended { .. } => {
                self.ended = true;
                self.waiting.clear();
                self.interrupts.clear();
                self.held.clear();
                self.unsent.clear();
                self.kill_at = None;
                self.delayed_at = None;
            }
            _ => {}
        }
        self.acts.push_back(Act::Report(signal));
    }
}

fn exit_code(input: &Input) -> Option<i64> {
    match input {
        Input::Exited(Exit { code }) => code.map(i64::from),
        _ => None,
    }
}

/// At most `limit` bytes of the text, and a remark if that is not all of it.
fn cut(mut text: String, limit: usize) -> String {
    if text.len() > limit {
        text.truncate(text.floor_char_boundary(limit));
        text.push_str("\n[The rest was left out because it is too long.]");
    }
    text
}

/// About how much this adds to the session.
fn size(signal: &Signal) -> usize {
    /// Names, IDs and the like.
    const REST: usize = 256;
    fn json(value: &impl serde::Serialize) -> usize {
        serde_json::to_vec(value).map_or(usize::MAX, |json| json.len())
    }
    match signal {
        Signal::ItemStarted {
            text, operation, ..
        } => REST + json(text) + json(operation),
        Signal::ItemOutput { text, .. } => json(text),
        // It replaces what the item has, but the log keeps both.
        Signal::ItemEnded { text, .. } => text.as_ref().map_or(0, json),
        Signal::RequestOpened { ask, .. } => REST + json(ask),
        Signal::Notice { text } | Signal::Limit { text, .. } => REST + json(text),
        Signal::TurnEnded { detail, .. } => json(detail),
        Signal::Ready { capabilities, .. } => REST + json(capabilities),
        Signal::Delayed
        | Signal::InterruptDelayed { .. }
        | Signal::TurnStarted { .. }
        // It replaces what the turn has, but the log keeps both.
        | Signal::Usage { .. }
        | Signal::RequestClosed { .. }
        | Signal::Dispatch { .. }
        | Signal::Ended { .. } => REST,
    }
}
