//! A provider process that follows a plan. It owns time and does no I/O.

use std::collections::BTreeMap;

use zrig_provider::{Approver, Capability, Exit, LaunchSpec, Sandbox};

pub use crate::wire::About;
use crate::wire::{FromProcess, ToProcess};
use crate::{Micros, OnInterrupt};

/// A delay that does not end.
pub const NEVER: Micros = Micros::MAX;

/// How one provider behaves, in every run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Absent for a provider that has no sessions to resume.
    pub session: Option<String>,
    pub sandbox: Sandbox,
    pub approver: Approver,
    /// Whether it confirms what it was sent.
    pub confirms: bool,
    /// Acknowledged after [`NEVER`], an interrupt waits for [`Told::Confirm`].
    pub on_interrupt: OnInterrupt,
    /// How long it takes to say that it is ready. [`NEVER`] if it never does.
    pub start_after: Micros,
    /// How long it goes on after its input was closed.
    pub exit_after: Micros,
    /// Resumes this session, whichever it was asked for.
    pub resumes_instead: Option<String>,
    /// Every so many receipts, one has nothing but the ID.
    pub blank_receipt: Option<u64>,
    /// What each turn does. Used again from the start when they run out.
    pub turns: Vec<Vec<Step>>,
}

/// What somebody outside can tell the provider while it runs, so that the order of
/// things doesn't depend on how fast the machine is. It holds from then on until the
/// process ends, so also for what comes later, such as another turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Told {
    /// Confirm the interrupts that wait for it.
    Confirm,
    /// Go on with a turn that has come to [`Act::Hold`].
    GoOn,
}

/// One thing that happens in a turn, `delay` after the one before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub delay: Micros,
    pub act: Act,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Text(String),
    /// Runs a command that has its effect after `takes`. An interrupt does not
    /// stop it.
    Run {
        command: String,
        takes: Micros,
    },
    Ask(Ask),
    /// Waits for [`Told::GoOn`], unless it was told so before.
    Hold,
    /// Reports this many tokens as the total so far.
    Used(u64),
    Lose(Capability),
    /// Writes the last line once more.
    RepeatLast,
    /// Writes these bytes and a newline.
    Garbage(Vec<u8>),
    Exit(i32),
}

/// Asks, waits, and runs the command only if it was allowed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub about: About,
    pub command: String,
    pub expands: Option<bool>,
    pub item: AskItem,
    /// What happens while it waits, by time since it asked.
    pub during: Vec<(Micros, During)>,
    /// When the turn is interrupted, closes the request only after this time.
    pub outlives: Option<Micros>,
    /// After a refusal, asks once more in these words. Not for a question.
    pub again: Option<String>,
}

/// The item that a request belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AskItem {
    None,
    Open,
    /// It has ended before the request is made.
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum During {
    /// Asks again for this command, under the same number.
    Replace(String),
    /// Turns the operation of the item into this one, without asking again. A
    /// question has no operation, so this does nothing to it.
    Alter(String),
    EndItem,
    /// Ends the turn as if it were complete, without an interrupt. The request stays
    /// open until it is answered or cancelled.
    EndTurn,
    /// Reports that its settings have changed to these.
    Settings(Sandbox, Approver),
    Lose(Capability),
}

#[derive(Debug)]
enum Due {
    Ready,
    Step { turn: u64 },
    Effect { item: u64, command: String },
    During { request: u64, what: During },
    Close { request: u64 },
    Exit,
    Interrupted { id: String, turn: u64 },
    Late { turn: u64 },
}

#[derive(Debug)]
struct Open {
    turn: u64,
    request: u64,
    /// An answer to an older version is for another command.
    version: u32,
    item: Option<u64>,
    item_open: bool,
    ask: Ask,
}

#[derive(Debug)]
pub struct Process {
    plan: Plan,
    resumed: bool,
    now: Micros,
    /// By time, then in the order they were planned.
    due: BTreeMap<(Micros, u64), Due>,
    planned: u64,
    input: Vec<u8>,
    output: Vec<u8>,
    last: Vec<u8>,
    exit: Option<Exit>,
    turns: u64,
    /// The active turn and its next step.
    turn: Option<(u64, usize)>,
    items: u64,
    requests: u64,
    open: Option<Open>,
    received: Vec<String>,
    effects: Vec<String>,
    receipts: u64,
    input_closed: bool,
    told: Vec<Told>,
    /// The turn that has come to [`Act::Hold`].
    held: Option<u64>,
    /// Interrupts that wait for [`Told::Confirm`].
    unconfirmed: Vec<(String, u64)>,
}

/// Gap between items written after an interrupt was confirmed.
const LATE_GAP: Micros = 300;

impl Process {
    /// Start it as the launch says, at `now`.
    pub fn launch(plan: Plan, spec: &LaunchSpec, now: Micros) -> Self {
        let mut args = spec.args.iter();
        let resume = args
            .find(|arg| *arg == "--resume")
            .and_then(|_| args.next());
        let known = plan.session.as_deref().map(std::ffi::OsStr::new);
        let refused = resume.is_some_and(|wanted| Some(wanted.as_os_str()) != known);
        let mut process = Self {
            resumed: resume.is_some(),
            exit: None,
            now,
            due: BTreeMap::new(),
            planned: 0,
            input: vec![],
            output: vec![],
            last: vec![],
            turns: 0,
            turn: None,
            items: 0,
            requests: 0,
            open: None,
            received: vec![],
            effects: vec![],
            receipts: 0,
            input_closed: false,
            told: Vec::new(),
            held: None,
            unconfirmed: Vec::new(),
            plan,
        };
        if refused {
            process.stop(Some(2));
        }
        process.after(process.plan.start_after, Due::Ready);
        process
    }

    /// IDs of the submits, answers and interrupts that arrived, in order.
    /// Repeats are kept: this is the evidence for counting dispatches.
    pub fn received(&self) -> &[String] {
        &self.received
    }

    /// Commands that took effect, in order.
    pub fn effects(&self) -> &[String] {
        &self.effects
    }

    /// Bytes for its standard input. Lost if it has exited.
    pub fn write(&mut self, now: Micros, bytes: &[u8]) {
        self.run_to(now);
        if self.input_closed {
            return;
        }
        self.input.extend_from_slice(bytes);
        while let Some(end) = self.input.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.input.drain(..=end).collect();
            if self.exit.is_none()
                && let Ok(message) = serde_json::from_slice(&line)
            {
                self.take(message);
            }
        }
    }

    /// Somebody outside tells it something.
    pub fn tell(&mut self, now: Micros, told: Told) {
        self.run_to(now);
        if self.exit.is_some() {
            return;
        }
        self.told.push(told);
        match told {
            Told::Confirm => {
                for (id, turn) in std::mem::take(&mut self.unconfirmed) {
                    self.happen(Due::Interrupted { id, turn });
                }
            }
            Told::GoOn => {
                if self.held.take().is_some_and(|turn| self.active(turn)) {
                    self.go_on();
                }
            }
        }
    }

    /// Its standard input was closed.
    pub fn close_input(&mut self, now: Micros) {
        self.run_to(now);
        self.input_closed = true;
        match self.plan.exit_after {
            0 => self.stop(Some(0)),
            time => self.after(time, Due::Exit),
        }
    }

    /// Stop it at once. What it had written can still be read.
    pub fn kill(&mut self, now: Micros) {
        self.run_to(now);
        self.stop(None);
    }

    /// When it next does something without being asked.
    pub fn next_wake(&self) -> Option<Micros> {
        self.due.keys().next().map(|(at, _)| *at)
    }

    /// What it wrote up to `now`.
    pub fn read(&mut self, now: Micros) -> Vec<u8> {
        self.run_to(now);
        std::mem::take(&mut self.output)
    }

    /// Set once it has exited. Read its output first.
    pub fn exit(&self) -> Option<Exit> {
        self.exit
    }

    fn stop(&mut self, code: Option<i32>) {
        self.exit.get_or_insert(Exit { code });
        self.due.clear();
    }

    fn after(&mut self, delay: Micros, due: Due) {
        if self.exit.is_none()
            && let Some(at) = self.now.checked_add(delay)
        {
            self.planned += 1;
            self.due.insert((at, self.planned), due);
        }
    }

    fn say(&mut self, message: &FromProcess) {
        self.last = serde_json::to_vec(message).expect("messages have string keys");
        self.last.push(b'\n');
        self.output.extend_from_slice(&self.last);
    }

    fn run_to(&mut self, now: Micros) {
        while let Some(entry) = self.due.first_entry().filter(|e| e.key().0 <= now) {
            self.now = entry.key().0;
            let due = entry.remove();
            self.happen(due);
        }
        self.now = self.now.max(now);
    }

    fn happen(&mut self, due: Due) {
        match due {
            Due::Ready => {
                let other = self.plan.resumes_instead.clone();
                let ready = FromProcess::Ready {
                    session: other.filter(|_| self.resumed).or(self.plan.session.clone()),
                    resumed: self.resumed,
                    sandbox: self.plan.sandbox,
                    approver: self.plan.approver,
                };
                self.say(&ready);
            }
            Due::Step { turn } => {
                if let Some((active, step)) = self.turn
                    && active == turn
                {
                    self.step(turn, step);
                }
            }
            Due::Effect { item, command } => {
                self.effects.push(command);
                self.done(item, false);
            }
            Due::During { request, what } => self.during(request, what),
            Due::Close { request } => {
                if self.open.as_ref().is_some_and(|o| o.request == request) {
                    self.refuse();
                }
            }
            Due::Exit => self.stop(Some(0)),
            Due::Interrupted { id, turn } => {
                // A turn that finished first makes the interrupt moot, but it
                // was still taken.
                self.took(id);
                if self.active(turn) {
                    let open = self.open.as_ref().filter(|o| o.turn == turn);
                    match open.map(|o| (o.request, o.ask.outlives)) {
                        Some((request, Some(time))) => self.after(time, Due::Close { request }),
                        Some((_, None)) => {
                            self.refuse();
                        }
                        None => {}
                    }
                    self.end(true);
                    if let OnInterrupt::Ack { late, .. } = self.plan.on_interrupt {
                        for n in 1..=u64::from(late) {
                            self.after(n * LATE_GAP, Due::Late { turn });
                        }
                    }
                }
            }
            Due::Late { turn } => self.text(turn, "late".into()),
        }
    }

    fn took(&mut self, id: String) {
        if self.plan.confirms {
            self.receipts += 1;
            let every = self.plan.blank_receipt;
            let blank = every.is_some_and(|every| self.receipts.is_multiple_of(every));
            let ok = (!blank).then_some(true);
            self.say(&FromProcess::Took { id, ok });
        }
    }

    fn active(&self, turn: u64) -> bool {
        self.turn.is_some_and(|(active, _)| active == turn)
    }

    fn during(&mut self, request: u64, what: During) {
        let active = self.turn.map(|(turn, _)| turn);
        let Some(open) = self.open.as_mut().filter(|o| o.request == request) else {
            return;
        };
        match what {
            During::Replace(command) if active == Some(open.turn) => {
                open.version += 1;
                open.ask.command = command;
                self.say_open();
            }
            During::Alter(command) => {
                if let (Some(item), true) = (open.item, open.item_open)
                    && open.ask.about != About::Question
                {
                    open.version += 1;
                    open.ask.command = command.clone();
                    self.say(&FromProcess::Altered { item, command });
                }
            }
            During::EndItem => {
                if let (Some(item), true) = (open.item, open.item_open) {
                    open.item_open = false;
                    self.done(item, false);
                }
            }
            During::EndTurn if active == Some(open.turn) => self.end(false),
            During::Settings(sandbox, approver) => {
                self.say(&FromProcess::Settings { sandbox, approver });
            }
            During::Lose(capability) => self.say(&FromProcess::Lost { capability }),
            During::Replace(_) | During::EndTurn => {}
        }
    }

    fn done(&mut self, item: u64, declined: bool) {
        self.say(&FromProcess::Done { item, declined });
    }

    fn text(&mut self, turn: u64, text: String) {
        let item = self.item();
        self.say(&FromProcess::Text { turn, item, text });
    }

    fn item(&mut self) -> u64 {
        self.items += 1;
        self.items - 1
    }

    fn end(&mut self, interrupted: bool) {
        if let Some((turn, _)) = self.turn.take() {
            self.say(&FromProcess::Ended { turn, interrupted });
        }
    }

    fn close(&mut self) -> Option<Open> {
        let open = self.open.take()?;
        let request = open.request;
        self.say(&FromProcess::Closed { request });
        Some(open)
    }

    /// Close the request and run nothing.
    fn refuse(&mut self) -> Option<Open> {
        let open = self.close()?;
        if let (Some(item), true) = (open.item, open.item_open) {
            self.done(item, true);
        }
        Some(open)
    }

    fn steps(&self, turn: u64) -> &[Step] {
        let turns = &self.plan.turns;
        match turns.len() {
            0 => &[],
            n => &turns[turn as usize % n],
        }
    }

    /// Plan the step after the one that has just happened.
    fn go_on(&mut self) {
        if let Some((turn, step)) = &mut self.turn {
            *step += 1;
            let (turn, step) = (*turn, *step);
            let delay = self.steps(turn).get(step).map_or(0, |s| s.delay);
            self.after(delay, Due::Step { turn });
        }
    }

    fn step(&mut self, turn: u64, step: usize) {
        let Some(Step { act, .. }) = self.steps(turn).get(step).cloned() else {
            return self.end(false);
        };
        match act {
            Act::Text(text) => self.text(turn, text),
            Act::Run { command, takes } => self.run(turn, command, takes),
            Act::Ask(ask) => return self.ask(turn, ask),
            Act::Hold if !self.told.contains(&Told::GoOn) => {
                self.held = Some(turn);
                return;
            }
            Act::Hold => {}
            Act::Used(tokens) => self.say(&FromProcess::Used { turn, tokens }),
            Act::Lose(capability) => self.say(&FromProcess::Lost { capability }),
            Act::RepeatLast => {
                let last = self.last.clone();
                self.output.extend(last);
            }
            Act::Garbage(bytes) => {
                self.output.extend(bytes);
                self.output.push(b'\n');
            }
            Act::Exit(code) => return self.stop(Some(code)),
        }
        self.go_on();
    }

    fn run(&mut self, turn: u64, command: String, takes: Micros) {
        let item = self.tool(turn, About::Command, command.clone());
        self.after(takes, Due::Effect { item, command });
    }

    fn tool(&mut self, turn: u64, about: About, command: String) -> u64 {
        let item = self.item();
        self.say(&FromProcess::Tool {
            turn,
            item,
            about,
            command,
        });
        item
    }

    fn ask(&mut self, turn: u64, ask: Ask) {
        // One from an earlier turn may still be open.
        self.refuse();
        let request = self.requests;
        self.requests += 1;
        let item =
            (ask.item != AskItem::None).then(|| self.tool(turn, ask.about, ask.command.clone()));
        if let (Some(item), AskItem::Ended) = (item, ask.item) {
            self.done(item, false);
        }
        for (delay, what) in ask.during.clone() {
            self.after(delay, Due::During { request, what });
        }
        self.open = Some(Open {
            turn,
            request,
            version: 1,
            item,
            item_open: ask.item == AskItem::Open,
            ask,
        });
        self.say_open();
    }

    fn say_open(&mut self) {
        if let Some(open) = &self.open {
            let ask = FromProcess::Ask {
                turn: open.turn,
                item: open.item,
                request: open.request,
                version: open.version,
                about: open.ask.about,
                command: open.ask.command.clone(),
                expands: open.ask.expands,
            };
            self.say(&ask);
        }
    }

    fn take(&mut self, message: ToProcess) {
        match message {
            ToProcess::Submit { id, .. } => {
                self.received.push(id.clone());
                if self.turn.is_none() {
                    let turn = self.turns;
                    self.turns += 1;
                    self.turn = Some((turn, 0));
                    self.say(&FromProcess::Turn { turn });
                    self.took(id);
                    let delay = self.steps(turn).first().map_or(0, |s| s.delay);
                    self.after(delay, Due::Step { turn });
                }
            }
            ToProcess::Answer {
                id,
                request,
                version,
                allow,
            } => {
                self.received.push(id.clone());
                let open = self.open.as_ref();
                if open.is_some_and(|o| o.request == request && o.version == version) {
                    self.took(id);
                    self.settle(allow);
                }
            }
            ToProcess::Cancel { request } => {
                if self.open.as_ref().is_some_and(|o| o.request == request)
                    && let Some(open) = self.refuse()
                    && self.active(open.turn)
                {
                    self.go_on();
                }
            }
            ToProcess::Interrupt { id, turn } => {
                self.received.push(id.clone());
                match self.plan.on_interrupt {
                    OnInterrupt::Ack { after: NEVER, .. }
                        if !self.told.contains(&Told::Confirm) =>
                    {
                        self.unconfirmed.push((id, turn));
                    }
                    OnInterrupt::Ack { after: NEVER, .. } => {
                        self.after(0, Due::Interrupted { id, turn });
                    }
                    OnInterrupt::Ack { after, .. } => {
                        self.after(after, Due::Interrupted { id, turn });
                    }
                    OnInterrupt::Ignore => {}
                }
            }
        }
    }

    /// It does not check whether the turn or item has ended, so an answer that an
    /// adapter should have refused has an effect.
    fn settle(&mut self, allow: bool) {
        let allow = allow
            && self
                .open
                .as_ref()
                .is_some_and(|o| o.ask.about != About::Question);
        let open = if allow { self.close() } else { self.refuse() };
        let Some(Open {
            turn,
            item,
            item_open,
            ask,
            ..
        }) = open
        else {
            return;
        };
        if allow {
            match item.filter(|_| item_open) {
                Some(item) => {
                    let command = ask.command;
                    self.after(0, Due::Effect { item, command });
                }
                None => self.run(turn, ask.command, 0),
            }
        } else if let (Some(command), true) = (ask.again.clone(), self.active(turn))
            && ask.about != About::Question
        {
            return self.ask(
                turn,
                Ask {
                    command,
                    again: None,
                    during: vec![],
                    ..ask
                },
            );
        }
        if self.active(turn) {
            self.go_on();
        }
    }
}
