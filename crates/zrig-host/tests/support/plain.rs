//! A provider without receipts, and a bridge that knows only what it says.
#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;

use zrig_core::{Call, Name, Signal, Task};
use zrig_host::run::Bridge;
use zrig_proto::{DispatchId, DispatchStatus, ItemOutcome, RunEnd};
use zrig_provider::*;

pub const TURN: &str = "works on an early turn";
pub const OPEN: &str = "opens the session";
pub const COMMAND: &str = "runs a command";

/// A message at which the adapter panics.
pub const BUG: &str = "planted bug";

/// Writes what it is told and confirms nothing, like a provider without receipts.
pub struct Silent {
    pub record: CapabilityRecord,
    /// Shows all output as notices.
    pub loud: bool,
    /// Says that the provider owes an answer, which never comes.
    pub waits: bool,
    /// Never comes back when it is asked to shut down.
    pub sticks: bool,
    /// Says nothing when the provider has exited, as an adapter with a bug might.
    pub forgets_the_exit: bool,
    /// Expects a receipt for everything but a message, and says nothing until it comes.
    pub expects_receipts: bool,
    /// Its program says when it works on a turn, opens the session or runs a command, in
    /// the words [`TURN`], [`OPEN`] and [`COMMAND`].
    pub tells: bool,
    /// Says that an answer closed its request, as it writes it.
    pub closes_answers: bool,
    /// What it does with its next input.
    pub next: Rc<RefCell<Vec<Output>>>,
}

impl Default for Silent {
    fn default() -> Self {
        let record = CapabilityRecord {
            adapter: "test".into(),
            adapter_version: "0".into(),
            transport: "test".into(),
            provider_version: "0".into(),
            host: "test".into(),
            observed: vec![],
            entries: Default::default(),
        };
        Self {
            record,
            loud: false,
            waits: false,
            sticks: false,
            forgets_the_exit: false,
            expects_receipts: false,
            tells: false,
            closes_answers: false,
            next: Rc::default(),
        }
    }
}

impl Connection for Silent {
    fn run(&self) -> RunId {
        RunId(1)
    }
    fn capabilities(&self) -> &CapabilityRecord {
        &self.record
    }
    fn start(&mut self, _: &mut Vec<Output>) {}
    fn opening(&self) -> bool {
        self.waits
    }
    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>) {
        if operation == Operation::Shutdown {
            if self.sticks {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(1));
                }
            }
            out.push(Output::CloseInput);
            return;
        }
        // The provider closes the request or ends the turn later, when the test says so.
        let line = match &operation {
            Operation::Answer { .. } | Operation::Withdraw { .. } => Some(format!("{op}\n")),
            Operation::Interrupt { turn } => Some(format!("{op} {turn}\n")),
            _ => None,
        };
        if let Some(line) = line {
            out.push(Output::Write(line.into_bytes()));
            if let (Operation::Answer { request, .. }, true) = (&operation, self.closes_answers) {
                let close = RequestClose::AfterAnswer;
                let request = request.clone();
                out.push(event(Body::RequestClosed { request, close }));
            }
            if !self.expects_receipts {
                out.push(event(Body::OpSent { op }));
            }
            return;
        }
        let Operation::Submit { text } = operation else {
            panic!("{operation:?}");
        };
        assert_ne!(text, BUG, "a planted bug");
        out.push(Output::Write(format!("{op} {text}\n").into_bytes()));
        out.push(event(Body::OpSent { op }));
    }
    fn receive(&mut self, input: Input, out: &mut Vec<Output>) {
        out.append(&mut self.next.borrow_mut());
        if let (Input::Stdout(bytes), true) = (&input, self.tells) {
            let text = String::from_utf8_lossy(bytes);
            if text.contains(TURN) {
                let turn = || "early".into();
                let end = TurnEnd::Completed;
                out.push(event(Body::TurnStarted { turn: turn() }));
                out.push(event(Body::TurnEnded { turn: turn(), end }));
            }
            if text.contains(COMMAND) {
                let kind = ItemKind::OtherTool {
                    name: COMMAND.into(),
                    input: String::new(),
                };
                out.push(event(Body::ItemStarted {
                    turn: "t".into(),
                    item: "i1".into(),
                    kind,
                }));
            }
            if text.contains(OPEN) {
                out.push(session_ready());
            }
        }
        match input {
            Input::Exited(_) if self.forgets_the_exit => {}
            Input::Exited(exit) => out.push(event(Body::RunEnded {
                exit,
                resumable: None,
            })),
            Input::Stdout(bytes) if self.loud => out.push(event(Body::Notice {
                level: Level::Info,
                message: String::from_utf8_lossy(&bytes).into_owned(),
            })),
            _ => {}
        }
    }
}

/// What [`Holding`] says when it keeps a message.
pub const HELD: &str = "kept until the session opens";

/// An adapter that keeps every early message, and hands all of them over when the
/// session opens. That is at the first `SessionReady` from the inner one. It says so when
/// it keeps one.
pub struct Holding {
    inner: Silent,
    open: bool,
    held: Vec<(OpId, Operation)>,
}

impl Holding {
    pub fn new(inner: Silent) -> Box<Self> {
        let (open, held) = (false, vec![]);
        Box::new(Self { inner, open, held })
    }
}

impl Connection for Holding {
    fn run(&self) -> RunId {
        self.inner.run()
    }
    fn capabilities(&self) -> &CapabilityRecord {
        self.inner.capabilities()
    }
    fn start(&mut self, _: &mut Vec<Output>) {}
    fn opening(&self) -> bool {
        !self.open
    }
    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>) {
        if !self.open && matches!(operation, Operation::Submit { .. }) {
            self.held.push((op, operation));
            out.push(event(Body::Notice {
                level: Level::Info,
                message: HELD.into(),
            }));
        } else {
            self.inner.operate(op, operation, out);
        }
    }
    fn receive(&mut self, input: Input, out: &mut Vec<Output>) {
        self.inner.receive(input, out);
        let opens = |output: &Output| {
            let Output::Event(event) = output else {
                return false;
            };
            event.run == self.run() && matches!(event.body, Body::SessionReady { .. })
        };
        if !self.open && out.iter().any(opens) {
            self.open = true;
            for (op, operation) in std::mem::take(&mut self.held) {
                self.inner.operate(op, operation, out);
            }
        }
    }
}

pub fn event(body: Body) -> Output {
    let run = RunId(1);
    Output::Event(Event { run, body })
}

pub fn session_ready() -> Output {
    event(Body::SessionReady {
        session: None,
        resumed: false,
        provider_version: None,
        sandbox: Sandbox::Active,
        approver: Approver::User,
    })
}

/// Knows only what these tests need.
pub struct Words;

/// The item `i`.
pub const ITEM: Name = Name(1);

/// The items `i1`, `i2` and so on have names of their own.
fn name(item: &ItemId) -> Name {
    let number = item.to_string()[1..].parse::<u64>();
    Name(ITEM.0 + number.unwrap_or(0))
}

impl Bridge for Words {
    fn started(&mut self) -> Vec<Signal> {
        vec![
            Signal::Ready {
                capabilities: Default::default(),
                sandbox: None,
                approver: None,
                provider: None,
                continues: false,
            },
            notice("started"),
        ]
    }
    fn event(&mut self, event: Event, _: &CapabilityRecord) -> Vec<Signal> {
        let dispatch = |op: OpId, status| {
            vec![Signal::Dispatch {
                dispatch: DispatchId::new(op.0).unwrap(),
                status,
                detail: None,
                turn: None,
            }]
        };
        match event.body {
            Body::OpSent { op } => dispatch(op, DispatchStatus::Sent),
            Body::OpAcknowledged { op, .. } => dispatch(op, DispatchStatus::Acknowledged),
            Body::Notice { message, .. } => vec![notice(&message)],
            Body::ItemStarted { item, kind, .. } => {
                let ItemKind::OtherTool { name: text, .. } = kind else {
                    panic!("{kind:?}");
                };
                vec![Signal::ItemStarted {
                    item: name(&item),
                    turn: None,
                    kind: zrig_proto::ItemKind::Tool,
                    text,
                    operation: None,
                }]
            }
            Body::ItemOutput { item, text } => {
                let item = name(&item);
                vec![Signal::ItemOutput { item, text }]
            }
            Body::ItemEnded {
                item, end, text, ..
            } => {
                let (outcome, stopped_by) = match end {
                    ItemEnd::Completed => (ItemOutcome::Completed, None),
                    ItemEnd::Cancelled(StoppedBy::Person) => {
                        let person = zrig_proto::StoppedBy::Person;
                        (ItemOutcome::Cancelled, Some(person))
                    }
                    end => panic!("{end:?}"),
                };
                vec![Signal::ItemEnded {
                    item: name(&item),
                    outcome,
                    stopped_by,
                    text,
                    exit_code: None,
                }]
            }
            Body::RunEnded { exit, .. } => vec![ended(exit.code.map(i64::from))],
            // The run itself looks at them, and nothing here tells a session.
            Body::SessionReady { .. } | Body::TurnStarted { .. } | Body::TurnEnded { .. } => vec![],
            body => panic!("{body:?}"),
        }
    }
    fn task(&mut self, task: Task) -> (Option<(OpId, Operation)>, Vec<Signal>) {
        match task {
            Task::Dispatch {
                dispatch,
                call: Call::Submit { text },
                ..
            } => {
                let op = OpId(dispatch.as_str().to_owned());
                (Some((op, Operation::Submit { text })), vec![])
            }
            // Something that can no longer be handed over.
            Task::Dispatch { dispatch, .. } => (None, dispatch_news(dispatch)),
            task => panic!("{task:?}"),
        }
    }
    fn shutdown(&mut self) -> (OpId, Operation) {
        ("host-1".into(), Operation::Shutdown)
    }
}

pub fn notice(text: &str) -> Signal {
    let text = text.to_owned();
    Signal::Notice { text }
}

pub fn ended(exit_code: Option<i64>) -> Signal {
    Signal::Ended {
        reason: RunEnd::Exited,
        exit_code,
        detail: None,
    }
}

fn dispatch_news(dispatch: DispatchId) -> Vec<Signal> {
    vec![Signal::Dispatch {
        dispatch,
        status: DispatchStatus::Refused,
        detail: None,
        turn: None,
    }]
}
