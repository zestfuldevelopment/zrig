//! RIG-CMD-003, RIG-REN-001: what the terminal says about a command that someone
//! interrupts while it runs, after everything that a real provider reported.
//!
//! One provider lets the command run on, and says later how it ended. The other one says
//! that it stopped the command, or that the command never started. The recordings are from
//! Linux ARM64. The
//! replay test of each adapter shows that it reports the events that are read here. They
//! go through the bridge, the session and the view, as in a host.

use std::fs;
use std::path::Path;

use zrig_bridge::Bridge;
use zrig_core::proto::*;
use zrig_core::{Input, Session, Start, Task};
use zrig_provider::{self as provider, Body, CapabilityRecord, OpId, RunId};
use zrig_terminal::{App, Client};

const RUN: u64 = 1;

/// A session with one run, and someone at a terminal. No I/O.
struct Chain {
    session: Session,
    bridge: Bridge,
    record: CapabilityRecord,
    screen: App,
    /// Makes the person's commands. It makes none that a view does not offer.
    person: Client,
    events: u64,
    ids: u32,
    /// What the adapter was asked for, in that order.
    asked: Vec<OpId>,
}

fn session() -> SessionId {
    SessionId::new("ses_1").unwrap()
}

fn incarnation() -> IncarnationId {
    IncarnationId::new("inc_1").unwrap()
}

fn person() -> ActorId {
    ActorId::new("act_1").unwrap()
}

fn client() -> Client {
    let mut made = 0;
    Client::new(session(), move || {
        made += 1;
        CommandId::new(format!("cmd_{made}")).unwrap()
    })
}

impl Chain {
    fn new() -> Self {
        // Only what a person needs here.
        let supported = [
            provider::Capability::CommandApproval,
            provider::Capability::Interrupt,
        ];
        let entry = provider::Entry {
            support: provider::Support::Supported,
            stability: provider::Stability::Documented,
            evidence: provider::Evidence::Observed,
            note: String::new(),
        };
        let record = CapabilityRecord {
            adapter: "recorded".into(),
            adapter_version: "0".into(),
            transport: "none".into(),
            provider_version: "0".into(),
            host: "here".into(),
            observed: vec![],
            entries: supported.map(|one| (one, entry.clone())).into(),
        };
        let mut chain = Self {
            session: Session::new(),
            bridge: Bridge::new(RunId(RUN), &record),
            record,
            screen: App::new(client(), (100, 40)),
            person: client(),
            events: 0,
            ids: 0,
            asked: Vec::new(),
        };
        chain.show(HostFrame::Welcome(Welcome {
            schema: SCHEMA,
            actor: person(),
        }));
        chain.show(HostFrame::Attached(Attached {
            session: session(),
            attach: 1,
            incarnation: incarnation(),
            head: 0,
            next: Next::Events,
        }));
        chain.step(Input::Created);
        let can = ["submit", "decide", "interrupt"];
        chain.step(Input::Admit {
            actor: person(),
            label: "Terminal".into(),
            can: can.map(CommandKind::from).into(),
        });
        let label = "Provider".into();
        chain.step(Input::StartRun(Start {
            label,
            ..Start::default()
        }));
        for signal in chain.bridge.started() {
            chain.step(Input::Signal { run: RUN, signal });
        }
        chain
    }

    fn show(&mut self, frame: HostFrame) {
        self.screen.receive(frame.clone());
        self.person.receive(frame);
    }

    /// The view gets what this commits, and the adapter what it asks for.
    fn step(&mut self, input: Input) {
        let ids = &mut self.ids;
        let step = self.session.decide(input, &mut || {
            *ids += 1;
            format!("id_{ids}")
        });
        if let Some(reply) = step.reply {
            assert_eq!(reply.outcome, Outcome::Accepted);
        }
        for (index, body) in step.events.iter().enumerate() {
            self.events += 1;
            let event = Event::new(
                session(),
                Cursor {
                    incarnation: incarnation(),
                    sequence: self.events,
                },
                EventId::new(format!("evt_{}", self.events)).unwrap(),
                0,
                body,
                index + 1 == step.events.len(),
            );
            self.session.apply(&event);
            self.show(HostFrame::Event(event));
        }
        for task in step.tasks {
            if matches!(task, Task::StartRun { .. }) {
                continue;
            }
            let (operation, signals) = self.bridge.task(task);
            self.asked.extend(operation.map(|(op, _)| op));
            for signal in signals {
                self.step(Input::Signal { run: RUN, signal });
            }
        }
    }

    fn command(&mut self, frame: Option<ClientFrame>) {
        let Some(ClientFrame::Command(command)) = frame else {
            panic!("the view does not offer it");
        };
        let digest = serde_json::to_string(&command).unwrap();
        self.step(Input::Command {
            actor: person(),
            command,
            digest,
        });
    }

    fn allow(&mut self) {
        let request = self.person.state().requests.last().unwrap().clone();
        let Ask::Approval { options, .. } = &request.ask else {
            panic!("it is a question");
        };
        let allows = |option: &&ApprovalOption| option.effect == zrig_core::proto::Effect::Allow;
        let option = options.iter().find(allows).unwrap().id.clone();
        let answer = Answer::Option { option };
        let decision =
            self.person
                .decide(request.id, request.revision, request.digest.clone(), answer);
        self.command(decision);
    }

    /// The adapter reports what it reported then.
    fn event(&mut self, mut body: Body) {
        match &mut body {
            // The recordings number what the adapter was asked for from 1.
            Body::OpAcknowledged { op, .. } | Body::OpSent { op } => {
                let number: usize = op.0.strip_prefix("op-").unwrap().parse().unwrap();
                op.clone_from(&self.asked[number - 1]);
            }
            // The probe that recorded this allowed the command by itself. A person can only
            // do that if the adapter knows that it adds no access.
            Body::RequestOpened(request) => {
                let provider::Ask::Approval(approval) = &mut request.ask else {
                    panic!("it is a question");
                };
                let probed = provider::Probed {
                    provider_version: "0".into(),
                    host: "here".into(),
                };
                approval.access = provider::Access::Within(provider::Basis::NoMarker(probed));
            }
            _ => {}
        }
        let run = RunId(RUN);
        let event = provider::Event { run, body };
        for signal in self.bridge.event(event, &self.record) {
            self.step(Input::Signal { run: RUN, signal });
        }
    }

    /// What the screen says about the command, and about the interrupt.
    fn says(&mut self) -> [String; 2] {
        let rows = self.screen.frame().rows;
        let after = |start: &str| {
            let mut rows = rows.iter().filter_map(|row| row.text.strip_prefix(start));
            let said = rows.next().unwrap_or("").to_owned();
            assert_eq!(rows.next(), None, "said twice");
            said
        };
        let tool = after("tool [");
        let status = tool.split(']').next().unwrap();
        [status.to_owned(), after("! Interrupt ")]
    }
}

/// Plays the recording by this name. Returns each thing after which the screen says
/// something else, with what it says then.
fn play(name: &str) -> Vec<(String, [String; 2])> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = fs::read_dir(crates).unwrap().filter_map(|one| {
        let file = format!("tests/fixtures/{name}.events.jsonl");
        fs::read_to_string(one.unwrap().path().join(file)).ok()
    });
    let recording = files.next().unwrap();
    assert_eq!(files.next(), None, "two adapters have {name}");

    let mut chain = Chain::new();
    let mut said = vec![("start".to_owned(), chain.says())];
    let mut note = |chain: &mut Chain, what: &str| {
        let now = chain.says();
        if said.last().unwrap().1 != now {
            said.push((what.to_owned(), now));
        }
    };
    for line in recording.lines() {
        let event: provider::Event = serde_json::from_str(line).unwrap();
        // A person does what the probe did then, at the same place.
        match &event.body {
            Body::OpAcknowledged { op, .. } if op.0 == "op-3" => {
                let interrupt = chain.person.interrupt();
                chain.command(interrupt);
                note(&mut chain, "a person interrupts");
            }
            Body::OpSent { op } if op.0 == "op-4" => {
                let (op, _) = chain.bridge.shutdown();
                chain.asked.push(op);
            }
            _ => {}
        }
        let body = event.body;
        let opened = matches!(body, Body::SessionReady { .. });
        let asks = matches!(body, Body::RequestOpened(_));
        let line: serde_json::Value = serde_json::from_str(line).unwrap();
        chain.event(body);
        note(&mut chain, line["type"].as_str().unwrap());
        if opened {
            let message = chain.person.submit("Run it".into());
            chain.command(message);
            note(&mut chain, "a person writes");
        }
        if asks {
            chain.allow();
            note(&mut chain, "a person allows it");
        }
    }
    assert_eq!(chain.asked.len(), 4);
    let state = chain.person.state();
    assert_eq!(state.unsupported, []);
    assert_eq!(state.run.as_ref().unwrap().status, RunStatus::Ended);
    said
}

fn expect(name: &str, expected: &[(&str, &str, &str)]) {
    let said = play(name);
    let said: Vec<_> = said
        .iter()
        .map(|(what, [tool, interrupt])| (what.as_str(), tool.as_str(), interrupt.as_str()))
        .collect();
    assert_eq!(said, expected);
}

const REQUESTED: &str = "requested, not acknowledged; the turn has not ended.";
const ACKNOWLEDGED: &str = "acknowledged; the turn has not ended.";
const INTERRUPTED: &str = "acknowledged; the turn was interrupted.";
const MAY_RUN: &str = "acknowledged; the turn was interrupted; tools may still be running.";

/// The command went on for about six seconds after the turn, and nothing was stopped.
#[test]
fn a_command_that_outlives_its_turn_is_said_to_run_until_it_has_completed() {
    expect(
        "interrupt-running",
        &[
            ("start", "", ""),
            ("item_started", "running", ""),
            ("request_opened", "waiting for approval", ""),
            ("a person allows it", "running", ""),
            ("a person interrupts", "running", REQUESTED),
            ("op_acknowledged", "running", ACKNOWLEDGED),
            ("turn_ended", "still running, turn ended", MAY_RUN),
            (
                "item_ended",
                "completed · exit 0",
                "acknowledged; the turn was interrupted.",
            ),
        ],
    );
}

/// The provider says that it stopped the command while it ran.
#[test]
fn a_command_the_provider_says_it_stopped_is_shown_as_stopped() {
    expect(
        "interrupt-tool",
        &[
            ("start", "", ""),
            ("item_started", "running", ""),
            ("request_opened", "waiting for approval", ""),
            ("a person allows it", "running", ""),
            ("a person interrupts", "running", REQUESTED),
            ("op_acknowledged", "running", ACKNOWLEDGED),
            ("item_ended", "stopped by a person", ACKNOWLEDGED),
            ("turn_ended", "stopped by a person", INTERRUPTED),
        ],
    );
}
