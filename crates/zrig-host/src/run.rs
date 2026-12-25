//! One run of a provider, without I/O or clock.
//!
//! Whoever drives it starts the process, moves the bytes and says what time it is.
//! The driver does what [`Run::next_act`] returns, in that order.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use zrig_core::{Call, Name, Signal, Task};
use zrig_proto::{DispatchId, DispatchStatus, RunEnd};
use zrig_provider::{
    Access, Approver, Ask, Body, CallbackReply, CapabilityRecord, Connection, Event, Exit, Input,
    Level, OpId, Operation, Output, ProviderSessionId, Request, RequestId, Sandbox,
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
    /// The most text that an item keeps, in bytes. That is its beginning while it goes on.
    /// Once it has ended, that is its beginning and its end, and between them how much was
    /// left out.
    pub item: usize,
    /// The most that a run may have in the session, in bytes of JSON. The provider is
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
    session: Option<ProviderSessionId>,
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
    /// What each open item has said, and what was said outside one.
    items: BTreeMap<Name, Said>,
    /// Every item that has started, also those that have ended.
    started: BTreeSet<Name>,
    /// How much of this run is in the session, in bytes of JSON.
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
            session: None,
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
            started: BTreeSet::new(),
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

    /// The provider's name for the session that was opened, if it has said one.
    pub fn session(&self) -> Option<&ProviderSessionId> {
        self.session.as_ref()
    }

    /// The names are of programs that zrig has ended outside the provider's session.
    pub fn has_ended_apart(&mut self, names: &[String]) {
        self.says(
            "zrig has ended programs that were still running apart from the provider.",
            names,
        );
    }

    /// Call this before the exit is seen if what the provider has started may not all have
    /// ended. `names` are those of their programs, as far as the host has them.
    /// Returns what it says.
    pub fn leaves_something(&mut self, names: &[String]) -> String {
        let text =
            "Something that the provider has started may still be running. zrig did not end it.";
        self.says(text, names)
    }

    fn says(&mut self, what: &str, names: &[String]) -> String {
        let mut text = String::from(what);
        if !names.is_empty() {
            text = format!("{text} By name: {}.", names.join(", "));
        }
        let said = Signal::Notice { text: text.clone() };
        self.acts.push_back(Act::Report(said));
        text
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
            if let Body::SessionReady { session, .. } = &event.body {
                self.session.clone_from(session);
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

    /// What the session gets of what an item says. `None` if that is nothing.
    fn shorten(&mut self, signal: Signal) -> Option<Signal> {
        let most = self.limits.item;
        match signal {
            Signal::ItemStarted {
                item,
                turn,
                kind,
                text,
                operation,
            } => {
                // The session has it by now, so another start is no news.
                if !self.started.insert(item) {
                    return None;
                }
                let mut said = Said {
                    open: true,
                    ..Said::default()
                };
                let text = said.add(text, most).unwrap_or_default();
                self.items.insert(item, said);
                Some(Signal::ItemStarted {
                    item,
                    turn,
                    kind,
                    text,
                    operation,
                })
            }
            Signal::ItemOutput { item, text } => {
                let said = self.items.entry(item).or_default();
                let text = said.add(text, most)?;
                if !said.open {
                    self.added += REST;
                }
                Some(Signal::ItemOutput { item, text })
            }
            Signal::ItemEnded {
                item,
                outcome,
                stopped_by,
                text,
                exit_code,
            } => {
                let said = self.items.remove(&item).unwrap_or_default();
                let (open, shown) = (said.open, said.shown);
                let text = match text {
                    Some(text) => Some(ends(text, most)),
                    // What came in pieces stays as it is, unless some of it was left out.
                    None => said.start.is_some().then(|| said.text(most)),
                };
                if text.is_some() {
                    if open {
                        self.added -= shown;
                    } else {
                        self.added += REST;
                    }
                }
                Some(Signal::ItemEnded {
                    item,
                    outcome,
                    stopped_by,
                    text,
                    exit_code,
                })
            }
            Signal::Notice { text } => Some(Signal::Notice {
                text: ends(text, most),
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

/// What an item has said.
#[derive(Default)]
struct Said {
    /// Whether the item goes on. Then the text of its end replaces all this. Before its start
    /// and after its end, the session makes an entry of its own of everything that is said.
    open: bool,
    /// All of it, in bytes.
    total: usize,
    /// What the session shows of it, in bytes of JSON.
    shown: usize,
    /// Its beginning, once not all of it can stay.
    start: Option<String>,
    /// What follows. Of a very long text it is only the end, but more than can stay.
    rest: String,
}

impl Said {
    /// Returns what people see of the next piece while the item goes on. That ends after
    /// `most` bytes of the whole text.
    fn add(&mut self, mut text: String, most: usize) -> Option<String> {
        let before = self.total;
        self.total += text.len();
        self.rest.push_str(&text);
        if self.start.is_none() && self.total > most {
            // The end is worth more. In a build log it has the errors.
            let rest = self.rest.split_off(line_before(&self.rest, most / 4));
            self.start = Some(std::mem::replace(&mut self.rest, rest));
        }
        // Seldom, because everything that stays is moved.
        if self.rest.len() > 2 * most {
            let gone = self.rest.ceil_char_boundary(self.rest.len() - most);
            self.rest.drain(..gone);
        }
        if before > most {
            return None;
        }
        if self.total > most {
            text.truncate(text.floor_char_boundary(most - before));
            // This may be the last word. If the host dies now, nobody knows the end.
            text.push_str("\n[More came after this. It's left out here.]");
        }
        self.shown += json(&text);
        Some(text)
    }

    /// All of it, or its beginning and its end.
    fn text(self, most: usize) -> String {
        let Some(start) = self.start else {
            return self.rest;
        };
        let least = self.rest.len().saturating_sub(most - start.len());
        let end = &self.rest[line_after(&self.rest, least)..];
        // The provider may have left out a part before this one was cut.
        let left_out = match self.total - start.len() - end.len() {
            1 => "At least 1 byte is".into(),
            bytes => format!("At least {} bytes are", with_commas(bytes)),
        };
        let next = if start.ends_with('\n') { "" } else { "\n" };
        format!("{start}{next}[{left_out} left out here.]\n{end}")
    }
}

/// All of a text, or its beginning and its end if it is longer than `most` bytes.
fn ends(text: String, most: usize) -> String {
    if text.len() <= most {
        return text;
    }
    let mut said = Said::default();
    said.add(text, most);
    said.text(most)
}

/// Where the beginning of a text ends that may have `most` bytes. That is after a whole
/// line if one ends nearby, and never inside a character.
fn line_before(text: &str, most: usize) -> usize {
    let at = text.floor_char_boundary(most);
    let line = text[..at].rfind('\n').map(|line| line + 1);
    line.filter(|line| at - line <= at / 8).unwrap_or(at)
}

/// The same for where the end of a text begins.
fn line_after(text: &str, least: usize) -> usize {
    let at = text.ceil_char_boundary(least);
    // A line may begin right here.
    let from = at.saturating_sub(1);
    let line = text.as_bytes()[from..].iter().position(|b| *b == b'\n');
    let line = line.map(|line| from + line + 1);
    line.filter(|line| line - at <= (text.len() - at) / 8)
        .unwrap_or(at)
}

/// With a comma before every three digits.
fn with_commas(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// What an entry has besides its text: names, IDs and the like. In bytes.
const REST: usize = 256;

/// About how much this adds to the session.
fn size(signal: &Signal) -> usize {
    match signal {
        Signal::ItemStarted {
            text, operation, ..
        } => REST + json(text) + json(operation),
        Signal::ItemOutput { text, .. } => json(text),
        // It replaces what the item had, which no longer counts.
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

fn json(value: &impl serde::Serialize) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |json| json.len())
}
