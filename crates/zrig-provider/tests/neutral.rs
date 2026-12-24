//! Small providers that share almost nothing, behind one host that does not know
//! which it has. `Plain` has no process, session ID, approvals, resume or
//! receipts. `Asking` has all of them, needs a "cancelled" reply for each open
//! request, changes a request while it is open, and loses a capability. `Calling`
//! asks over a side channel and cannot safely run without it.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;
use zrig_provider::*;

type Server = fn(&str) -> Vec<&'static str>;

/// Runs any provider. It uses only the interface.
struct Host {
    connection: Box<dyn Connection>,
    server: Server,
    checker: Checker,
    launched: bool,
    /// Whether the process stays for a while after its input is closed.
    lingers: bool,
    /// What the adapter asked to be woken for.
    waits: Vec<u64>,
    sent: Vec<String>,
    events: Vec<Body>,
}

impl Host {
    fn open(provider: &dyn Provider, server: Server, resume: Option<&str>) -> Self {
        let open = OpenSession {
            cwd: "/work".into(),
            resume: resume.map(ProviderSessionId::from),
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let mut host = Self {
            launched: provider.launch(&open, None).is_some(),
            connection: provider.connect(RunId(1), &open),
            server,
            checker: Checker::default(),
            lingers: false,
            waits: Vec::new(),
            sent: Vec::new(),
            events: Vec::new(),
        };
        let mut out = Vec::new();
        host.connection.start(&mut out);
        host.perform(out);
        // Both are open at once, or have given up.
        assert!(!host.connection.opening());
        host
    }

    /// What arrives from whatever the provider started.
    fn receive(&mut self, input: Input) {
        let mut out = Vec::new();
        self.connection.receive(input, &mut out);
        self.perform(out);
    }

    fn operate(&mut self, op: &str, operation: Operation) {
        self.checker.operated(&op.into()).expect("new operation");
        let mut out = Vec::new();
        self.connection.operate(op.into(), operation, &mut out);
        self.perform(out);
    }

    fn perform(&mut self, out: Vec<Output>) {
        let mut queue = VecDeque::from(out);
        while let Some(output) = queue.pop_front() {
            let mut out = Vec::new();
            match output {
                Output::Write(bytes) => {
                    let line = String::from_utf8(bytes)
                        .expect("text")
                        .trim_end()
                        .to_owned();
                    for reply in (self.server)(&line) {
                        let bytes = format!("{reply}\n").into_bytes();
                        self.connection.receive(Input::Stdout(bytes), &mut out);
                    }
                    self.sent.push(line);
                }
                Output::CloseInput if self.lingers => {}
                Output::CloseInput => {
                    self.connection
                        .receive(Input::Exited(Exit { code: None }), &mut out);
                }
                Output::WriteSide(bytes) => {
                    let line = String::from_utf8(bytes).expect("text");
                    self.sent.push(format!("side: {}", line.trim_end()));
                }
                Output::CloseSide => self.connection.receive(Input::SideClosed, &mut out),
                // No clock here: a test says when the time is over.
                Output::WakeAfter { number, .. } => self.waits.push(number),
                Output::Kill => {
                    self.sent.push("killed".into());
                    self.connection
                        .receive(Input::Exited(Exit { code: None }), &mut out);
                }
                Output::Event(event) => {
                    self.checker.observe(&event).expect("event rules");
                    self.events.push(event.body);
                }
            }
            queue.extend(out);
        }
    }

    /// Ends the run. The checker then knows whether every operation settled.
    fn finish(mut self) -> (Vec<Body>, Vec<String>) {
        self.operate("shutdown", Operation::Shutdown);
        assert!(matches!(self.events.last(), Some(Body::RunEnded { .. })));
        (self.events, self.sent)
    }

    fn outcome(&self, op: &str) -> &Body {
        let is = |body: &&Body| settled(body).is_some_and(|settled| settled.0 == op);
        self.events.iter().find(is).expect("settled")
    }
}

fn settled(body: &Body) -> Option<&OpId> {
    match body {
        Body::OpAcknowledged { op, .. }
        | Body::OpSent { op }
        | Body::OpRejected { op, .. }
        | Body::OpUnresolved { op } => Some(op),
        _ => None,
    }
}

fn submit(text: &str) -> Operation {
    Operation::Submit { text: text.into() }
}

fn withdraw() -> Operation {
    Operation::Withdraw {
        request: "1-r1".into(),
    }
}

fn record(supported: &[Capability]) -> CapabilityRecord {
    let entry = |capability| Entry {
        support: if supported.contains(&capability) {
            Support::Supported
        } else {
            Support::Unsupported
        },
        stability: Stability::NotApplicable,
        evidence: Evidence::None,
        note: "test provider".into(),
    };
    CapabilityRecord {
        adapter: "test".into(),
        adapter_version: "0".into(),
        transport: "test".into(),
        provider_version: "0".into(),
        host: "test".into(),
        observed: Vec::new(),
        entries: Capability::ALL.map(|c| (c, entry(c))).into_iter().collect(),
    }
}

/// One adapter for both, because it is only a test. `full` is `Asking`.
struct Fake {
    full: bool,
}

impl Provider for Fake {
    fn capabilities(&self) -> CapabilityRecord {
        use Capability::{CommandApproval, Interrupt, Resume, StreamText};
        record(if self.full {
            &[StreamText, Interrupt, CommandApproval, Resume]
        } else {
            &[StreamText]
        })
    }

    fn launch(&self, open: &OpenSession, _: Option<&SideChannel>) -> Option<LaunchSpec> {
        self.full.then(|| LaunchSpec {
            program: "asking".into(),
            args: Vec::new(),
            cwd: open.cwd.clone(),
            pass_env: Vec::new(),
            set_env: Vec::new(),
        })
    }

    fn connect(&self, run: RunId, open: &OpenSession) -> Box<dyn Connection> {
        Box::new(FakeConnection {
            run,
            full: self.full,
            resume: open.resume.clone(),
            capabilities: self.capabilities(),
            framer: LineFramer::new(1024),
            turn: None,
            turns: 0,
            request: None,
            submitted: None,
        })
    }
}

struct FakeConnection {
    run: RunId,
    full: bool,
    resume: Option<ProviderSessionId>,
    capabilities: CapabilityRecord,
    framer: LineFramer,
    turn: Option<TurnId>,
    turns: u32,
    /// The open request, its version, and whether "cancelled" was sent.
    request: Option<(RequestId, u32, bool)>,
    submitted: Option<OpId>,
}

impl FakeConnection {
    fn emit(&self, out: &mut Vec<Output>, body: Body) {
        out.push(Output::Event(Event {
            run: self.run,
            body,
        }));
    }

    fn reject(&self, out: &mut Vec<Output>, op: OpId, reason: Rejection) {
        self.emit(
            out,
            Body::OpRejected {
                op,
                reason,
                message: String::new(),
            },
        );
    }

    /// Sends the reply the provider needs, at most once.
    fn cancel_request(&mut self, out: &mut Vec<Output>) -> bool {
        match &mut self.request {
            Some((_, _, cancelled @ false)) => {
                *cancelled = true;
                out.push(Output::Write(b"cancelled\n".to_vec()));
                true
            }
            _ => false,
        }
    }

    fn begin_turn(&mut self, out: &mut Vec<Output>) {
        self.turns += 1;
        let turn = TurnId(format!("{}-t{}", self.run.0, self.turns));
        self.turn = Some(turn.clone());
        self.emit(out, Body::TurnStarted { turn });
    }

    fn end_turn(&mut self, out: &mut Vec<Output>, end: TurnEnd) {
        if let Some(turn) = self.turn.take() {
            self.emit(out, Body::TurnEnded { turn, end });
        }
    }

    fn close_request(&mut self, out: &mut Vec<Output>, close: RequestClose) {
        if let Some((request, ..)) = self.request.take() {
            self.emit(out, Body::RequestClosed { request, close });
        }
    }
}

impl Connection for FakeConnection {
    fn run(&self) -> RunId {
        self.run
    }

    fn capabilities(&self) -> &CapabilityRecord {
        &self.capabilities
    }

    fn start(&mut self, out: &mut Vec<Output>) {
        if self.resume.is_some() && !self.full {
            let message = "this provider cannot resume".into();
            self.emit(
                out,
                Body::Notice {
                    level: Level::Warning,
                    message,
                },
            );
            return out.push(Output::CloseInput);
        }
        let ready = Body::SessionReady {
            session: self.full.then(|| "provider-session".into()),
            resumed: self.resume.is_some(),
            provider_version: None,
            sandbox: Sandbox::Unknown,
            approver: Approver::Unknown,
        };
        self.emit(out, ready);
    }

    /// It is open as soon as it was started.
    fn opening(&self) -> bool {
        false
    }

    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>) {
        match operation {
            Operation::Submit { text } => {
                out.push(Output::Write(format!("say {text}\n").into_bytes()));
                if self.full {
                    self.submitted = Some(op);
                } else {
                    self.emit(out, Body::OpSent { op });
                    self.begin_turn(out);
                }
            }
            Operation::Interrupt { .. }
                if self.capabilities.support(Capability::Interrupt) != Support::Supported =>
            {
                self.reject(out, op, Rejection::Unsupported);
            }
            Operation::Interrupt { .. } => {
                out.push(Output::Write(b"stop\n".to_vec()));
                self.cancel_request(out);
                self.emit(out, Body::OpSent { op });
            }
            Operation::Withdraw { .. } => {
                if self.cancel_request(out) {
                    self.emit(out, Body::OpSent { op });
                } else {
                    self.reject(out, op, Rejection::RequestNotPending);
                }
            }
            // This test never answers.
            Operation::Answer { .. } => self.reject(out, op, Rejection::RequestNotPending),
            Operation::Shutdown => {
                self.cancel_request(out);
                self.emit(out, Body::OpSent { op });
                out.push(Output::CloseInput);
            }
        }
    }

    fn receive(&mut self, input: Input, out: &mut Vec<Output>) {
        let bytes = match input {
            Input::Stdout(bytes) => bytes,
            Input::Side(_) | Input::SideClosed => panic!("no side channel was offered"),
            Input::Wake(_) => panic!("never asked for"),
            Input::Exited(exit) => {
                if let Some(op) = self.submitted.take() {
                    self.emit(out, Body::OpUnresolved { op });
                }
                self.close_request(out, RequestClose::RunEnded);
                self.end_turn(out, TurnEnd::Lost);
                let resumable = self.full.then(|| "provider-session".into());
                return self.emit(out, Body::RunEnded { exit, resumable });
            }
        };
        for frame in self.framer.push(&bytes) {
            let Frame::Line(line) = frame else {
                panic!("bad line")
            };
            match line.as_str() {
                "ok" => {
                    let op = self.submitted.take().expect("submitted");
                    self.begin_turn(out);
                    let turn = self.turn.clone();
                    self.emit(out, Body::OpAcknowledged { op, turn });
                }
                "ask" => {
                    let version = self
                        .request
                        .as_ref()
                        .map_or(1, |(_, version, _)| version + 1);
                    let id = RequestId(format!("{}-r1", self.run.0));
                    self.request = Some((id.clone(), version, false));
                    let command = format!("make v{version}");
                    let request = Request {
                        id,
                        turn: self.turn.clone(),
                        item: None,
                        reason: None,
                        ask: Ask::Approval(Approval {
                            subject: Subject::Command { command, cwd: None },
                            access: Access::Unknown,
                            choices: vec![Choice {
                                id: ChoiceId(format!("v{version}-allow")),
                                label: "Allow once".into(),
                                allows: true,
                                scope: Scope::Once,
                                ends_turn: false,
                            }],
                        }),
                    };
                    self.emit(out, Body::RequestOpened(request));
                }
                "closed" => self.close_request(out, RequestClose::WithoutAnswer),
                "cannot stop" => {
                    self.capabilities
                        .withdraw(Capability::Interrupt, "lost during the run");
                    let support = self.capabilities.support_by_capability();
                    self.emit(out, Body::CapabilitiesChanged { support });
                }
                "end" => self.end_turn(out, TurnEnd::Completed),
                "stopped" => self.end_turn(out, TurnEnd::Interrupted),
                other => panic!("{other}"),
            }
        }
    }
}

fn asking(line: &str) -> Vec<&'static str> {
    match line {
        "say work" => vec!["ok", "ask"],
        "say change" => vec!["ok", "ask", "ask"],
        "say fail" => vec!["ok", "cannot stop"],
        "cancelled" => vec!["closed", "end"],
        "stop" => vec!["stopped"],
        other => panic!("{other}"),
    }
}

#[test]
fn rig_prv_001_a_provider_with_almost_nothing_fits_the_same_host() {
    let mut host = Host::open(&Fake { full: false }, |_| vec!["end"], None);
    assert!(!host.launched);
    assert_eq!(host.connection.capabilities().unstated(), []);
    host.operate("say", submit("hi"));
    assert!(matches!(host.outcome("say"), Body::OpSent { .. }));
    host.operate(
        "stop",
        Operation::Interrupt {
            turn: "1-t1".into(),
        },
    );
    assert!(matches!(
        host.outcome("stop"),
        Body::OpRejected {
            reason: Rejection::Unsupported,
            ..
        }
    ));
    host.operate("withdraw", withdraw());
    let (events, sent) = host.finish();
    assert_eq!(sent, ["say hi"]);
    assert!(matches!(
        events[0],
        Body::SessionReady {
            session: None,
            resumed: false,
            ..
        }
    ));
    assert!(matches!(
        events.last(),
        Some(Body::RunEnded {
            resumable: None,
            ..
        })
    ));
}

#[test]
fn a_provider_that_cannot_resume_closes_instead_of_starting_again() {
    let host = Host::open(&Fake { full: false }, |_| vec![], Some("old"));
    assert!(matches!(
        host.events[..],
        [Body::Notice { .. }, Body::RunEnded { .. }]
    ));
}

#[test]
fn a_withdrawal_becomes_the_reply_the_provider_needs() {
    let mut host = Host::open(&Fake { full: true }, asking, None);
    assert!(host.launched);
    host.operate("say", submit("work"));
    assert!(matches!(host.outcome("say"), Body::OpAcknowledged { .. }));
    host.operate("withdraw", withdraw());
    let (_, sent) = host.finish();
    assert_eq!(sent, ["say work", "cancelled"]);

    // The interrupt already sent it, so the host's own withdrawal sends nothing.
    let mut host = Host::open(&Fake { full: true }, asking, None);
    host.operate("say", submit("work"));
    host.operate(
        "stop",
        Operation::Interrupt {
            turn: "1-t1".into(),
        },
    );
    host.operate("withdraw", withdraw());
    assert!(matches!(
        host.outcome("withdraw"),
        Body::OpRejected {
            reason: Rejection::RequestNotPending,
            ..
        }
    ));
    let (_, sent) = host.finish();
    assert_eq!(sent, ["say work", "stop", "cancelled"]);
}

#[test]
fn a_changed_request_keeps_its_id() {
    let mut host = Host::open(&Fake { full: true }, asking, None);
    host.operate("say", submit("change"));
    let (events, _) = host.finish();
    let mut versions = BTreeMap::new();
    for event in &events {
        if let Body::RequestOpened(request) = event {
            let choices: Vec<_> = request
                .approval()
                .expect("approval")
                .choices
                .iter()
                .map(|c| c.id.0.as_str())
                .collect();
            versions
                .entry(&request.id)
                .or_insert_with(Vec::new)
                .push(choices);
        }
    }
    let expected = vec![vec!["v1-allow"], vec!["v2-allow"]];
    assert_eq!(versions.into_values().collect::<Vec<_>>(), [expected]);
}

#[test]
fn a_capability_can_be_lost_during_a_run() {
    let mut host = Host::open(&Fake { full: true }, asking, None);
    host.operate("say", submit("fail"));
    let Some(Body::CapabilitiesChanged { support }) = host.events.last() else {
        panic!("{:?}", host.events)
    };
    assert_eq!(support[&Capability::Interrupt], Support::Unsupported);
    assert_eq!(support.len(), Capability::ALL.len());
    // It survives the log.
    let event = host.events.last().expect("event");
    let text = serde_json::to_string(event).expect("write");
    assert_eq!(&serde_json::from_str::<Body>(&text).expect("read"), event);
    host.operate(
        "stop",
        Operation::Interrupt {
            turn: "1-t1".into(),
        },
    );
    assert!(matches!(
        host.outcome("stop"),
        Body::OpRejected {
            reason: Rejection::Unsupported,
            ..
        }
    ));
    host.finish();
}

struct Calling;

impl Provider for Calling {
    fn capabilities(&self) -> CapabilityRecord {
        record(&[Capability::CommandApproval])
    }

    fn needs_side_channel(&self) -> bool {
        true
    }

    fn launch(&self, open: &OpenSession, side: Option<&SideChannel>) -> Option<LaunchSpec> {
        side.map(|side| LaunchSpec {
            program: "calling".into(),
            args: vec![side.program.clone()],
            cwd: open.cwd.clone(),
            pass_env: Vec::new(),
            set_env: side.set_env.clone(),
        })
    }

    fn connect(&self, run: RunId, _: &OpenSession) -> Box<dyn Connection> {
        Box::new(CallingConnection {
            run,
            capabilities: self.capabilities(),
            framer: LineFramer::new(16),
            request: None,
            lost: false,
            held: false,
            closing: false,
        })
    }
}

struct CallingConnection {
    run: RunId,
    capabilities: CapabilityRecord,
    framer: LineFramer,
    request: Option<RequestId>,
    /// The side channel is lost.
    lost: bool,
    /// Something is asked that nothing shows.
    held: bool,
    closing: bool,
}

impl CallingConnection {
    fn emit(&self, out: &mut Vec<Output>, body: Body) {
        out.push(Output::Event(Event {
            run: self.run,
            body,
        }));
    }

    fn close_request(&mut self, out: &mut Vec<Output>, close: RequestClose) {
        if let Some(request) = self.request.take() {
            self.emit(out, Body::RequestClosed { request, close });
        }
    }

    fn lose_side(&mut self, out: &mut Vec<Output>) {
        if std::mem::replace(&mut self.lost, true) {
            return;
        }
        self.close_request(out, RequestClose::WithoutAnswer);
        if self.closing {
            return;
        }
        self.capabilities
            .withdraw(Capability::CommandApproval, "the side channel closed");
        let support = self.capabilities.support_by_capability();
        self.emit(out, Body::CapabilitiesChanged { support });
        out.push(Output::Kill);
    }
}

impl Connection for CallingConnection {
    fn run(&self) -> RunId {
        self.run
    }

    fn capabilities(&self) -> &CapabilityRecord {
        &self.capabilities
    }

    fn start(&mut self, out: &mut Vec<Output>) {
        let ready = Body::SessionReady {
            session: None,
            resumed: false,
            provider_version: None,
            sandbox: Sandbox::Unknown,
            approver: Approver::Unknown,
        };
        self.emit(out, ready);
    }

    fn opening(&self) -> bool {
        false
    }

    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>) {
        match operation {
            Operation::Answer { request, .. } if self.request.as_ref() == Some(&request) => {
                out.push(Output::WriteSide(b"allow\n".to_vec()));
                self.emit(out, Body::OpSent { op });
                self.close_request(out, RequestClose::AfterAnswer);
            }
            // Refused before the input is closed, and nothing is allowed after.
            Operation::Shutdown => {
                if self.request.is_some() {
                    out.push(Output::WriteSide(b"deny\n".to_vec()));
                    self.close_request(out, RequestClose::WithoutAnswer);
                }
                self.emit(out, Body::OpSent { op });
                self.closing = true;
                out.push(Output::CloseInput);
            }
            _ => {
                let reason = Rejection::RequestNotPending;
                let message = String::new();
                self.emit(
                    out,
                    Body::OpRejected {
                        op,
                        reason,
                        message,
                    },
                );
            }
        }
    }

    fn receive(&mut self, input: Input, out: &mut Vec<Output>) {
        match input {
            Input::Side(bytes) => {
                for frame in self.framer.push(&bytes) {
                    if self.lost {
                        break;
                    }
                    if frame == Frame::Line("hold".into()) {
                        self.held = true;
                        out.push(Output::WakeAfter {
                            number: 1,
                            after: Duration::from_secs(1),
                        });
                        continue;
                    }
                    if frame != Frame::Line("ask".into()) {
                        out.push(Output::CloseSide);
                        self.lose_side(out);
                        continue;
                    }
                    let id = RequestId(format!("{}-r1", self.run.0));
                    self.request = Some(id.clone());
                    let command = "make".into();
                    let request = Request {
                        id,
                        turn: None,
                        item: None,
                        reason: None,
                        ask: Ask::Approval(Approval {
                            subject: Subject::Command { command, cwd: None },
                            access: Access::Unknown,
                            choices: vec![Choice {
                                id: ChoiceId("allow".into()),
                                label: "Allow once".into(),
                                allows: true,
                                scope: Scope::Once,
                                ends_turn: false,
                            }],
                        }),
                    };
                    self.emit(out, Body::RequestOpened(request));
                }
            }
            Input::SideClosed => self.lose_side(out),
            Input::Wake(number) => {
                if number == 1 && std::mem::take(&mut self.held) && !self.lost {
                    out.push(Output::WriteSide(b"deny\n".to_vec()));
                }
            }
            Input::Exited(exit) => {
                self.close_request(out, RequestClose::RunEnded);
                let resumable = None;
                self.emit(out, Body::RunEnded { exit, resumable });
            }
            Input::Stdout(_) => {}
        }
    }
}

fn allow() -> Operation {
    Operation::Answer {
        request: "1-r1".into(),
        answer: Answer::Choice(ChoiceId("allow".into())),
    }
}

/// A host that has a request from the side channel, one byte at a time.
fn called() -> Host {
    let mut host = Host::open(&Calling, |_| vec![], None);
    for byte in *b"ask\n" {
        assert!(host.events.len() == 1, "nothing before the whole line");
        host.receive(Input::Side(vec![byte]));
    }
    host
}

#[test]
fn rig_prv_001_a_provider_that_asks_over_a_side_channel_fits_the_same_host() {
    let mut host = called();
    host.operate("allow", allow());
    assert!(matches!(host.outcome("allow"), Body::OpSent { .. }));
    let (_, sent) = host.finish();
    assert_eq!(sent, ["side: allow"]);
}

#[test]
fn rig_auth_003_a_request_dies_with_the_side_channel() {
    // Closed from outside, and by the adapter on a line it cannot read, with which
    // nothing more is read.
    for input in [Input::SideClosed, Input::Side(b"nonsense\nask\n".to_vec())] {
        let mut host = called();
        host.receive(input);
        assert!(host.events.contains(&Body::RequestClosed {
            request: "1-r1".into(),
            close: RequestClose::WithoutAnswer,
        }));
        let support = host.connection.capabilities();
        assert_eq!(
            support.support(Capability::CommandApproval),
            Support::Unsupported
        );
        assert_eq!(host.sent, ["killed"]);
        let opened = |body: &&Body| matches!(body, Body::RequestOpened(_));
        assert_eq!(host.events.iter().filter(opened).count(), 1);
        assert!(matches!(host.events.last(), Some(Body::RunEnded { .. })));
        host.operate("allow", allow());
        assert!(matches!(host.outcome("allow"), Body::OpRejected { .. }));
        assert_eq!(host.sent, ["killed"]);
    }
}

#[test]
fn rig_prv_004_a_shutdown_refuses_on_the_side_channel_before_the_input_closes() {
    let mut host = called();
    host.operate("shutdown", Operation::Shutdown);
    assert_eq!(host.sent, ["side: deny"]);
    assert!(matches!(host.events.last(), Some(Body::RunEnded { .. })));
    host.operate("allow", allow());
    assert!(matches!(host.outcome("allow"), Body::OpRejected { .. }));
    assert_eq!(host.sent, ["side: deny"]);
}

#[test]
fn rig_prv_004_a_side_channel_that_closes_during_a_shutdown_ends_nothing() {
    let mut host = called();
    host.lingers = true;
    host.operate("shutdown", Operation::Shutdown);
    // The program goes before the process does.
    host.receive(Input::SideClosed);
    assert_eq!(host.sent, ["side: deny"]);
    let support = host.connection.capabilities();
    assert_eq!(
        support.support(Capability::CommandApproval),
        Support::Supported
    );
    host.receive(Input::Exited(Exit { code: Some(0) }));
    assert!(matches!(host.events.last(), Some(Body::RunEnded { .. })));
}

#[test]
fn rig_auth_003_an_adapter_is_woken_to_end_a_wait_that_nothing_shows() {
    let mut host = Host::open(&Calling, |_| vec![], None);
    host.receive(Input::Side(b"hold\n".to_vec()));
    assert_eq!(host.waits, [1]);
    assert!(host.sent.is_empty());
    host.receive(Input::Wake(1));
    host.receive(Input::Wake(1));
    assert_eq!(host.sent, ["side: deny"], "refused once");
}
