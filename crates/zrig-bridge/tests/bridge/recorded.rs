//! What the adapters of real providers reported in recorded sessions.
//!
//! RIG-PRV-001: this finds the recordings of every adapter and does not know whose they
//! are. The scripted provider goes through the same checks.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::Value;
use zrig_bridge::Bridge;
use zrig_core::proto::{self, CommandBody, DispatchId, DispatchStatus, Outcome, State};
use zrig_core::{Asked, Call, Name, Signal, Task};
use zrig_provider::*;

use crate::check::Passed;
use crate::link::{Does, Host, Link, Operations, decide, say, wants};

struct Recording {
    adapter: String,
    name: String,
    runs: Vec<Vec<Passed>>,
}

fn recordings() -> Vec<Recording> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut recordings = Vec::new();
    for adapter in fs::read_dir(crates).unwrap() {
        let adapter = adapter.unwrap();
        let Ok(files) = fs::read_dir(adapter.path().join("tests/fixtures")) else {
            continue;
        };
        for file in files {
            let path = file.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            let Some(name) = name.strip_suffix(".events.jsonl") else {
                continue;
            };
            let events = fs::read_to_string(&path).unwrap();
            let trace = path.with_file_name(format!("{name}.jsonl"));
            recordings.push(Recording {
                adapter: adapter.file_name().into_string().unwrap(),
                name: name.to_owned(),
                runs: runs(&events, &fs::read_to_string(trace).unwrap()),
            });
        }
    }
    recordings.sort_by(|a, b| (&a.adapter, &a.name).cmp(&(&b.adapter, &b.name)));
    let adapters: BTreeSet<_> = recordings.iter().map(|r| &r.adapter).collect();
    assert_eq!(adapters.len(), 2, "{adapters:?}");
    recordings
}

fn runs(events: &str, trace: &str) -> Vec<Vec<Passed>> {
    let mut runs: BTreeMap<u64, (Vec<Body>, Operations)> = BTreeMap::new();
    for line in events.lines() {
        let event: Event = serde_json::from_str(line).unwrap();
        runs.entry(event.run.0).or_default().0.push(event.body);
    }
    let mut run = 0;
    for line in trace.lines() {
        let line: Value = serde_json::from_str(line).unwrap();
        if let Some(open) = line.get("open") {
            run = open["run"].as_u64().unwrap();
        }
        if let Some(operation) = line.get("operation") {
            let op = OpId(line["op"].as_str().unwrap().to_owned());
            let operation = serde_json::from_value(operation.clone()).unwrap();
            runs.get_mut(&run).unwrap().1.push((op, operation));
        }
    }
    let runs = runs.into_values();
    runs.map(|(events, operations)| merge(events, operations))
        .collect()
}

/// The recordings do not say when the adapter got an operation. This puts each before the
/// first event that it can have led to.
fn merge(events: Vec<Body>, operations: Operations) -> Vec<Passed> {
    let mut merged: Vec<Passed> = events.iter().cloned().map(Passed::Event).collect();
    let mut at = events.len();
    for (op, operation) in operations.into_iter().rev() {
        let rejected = events
            .iter()
            .any(|event| matches!(event, Body::OpRejected { op: of, .. } if *of == op));
        let led_to = |event: &Body| match (event, &operation) {
            (
                Body::OpAcknowledged { op: of, .. }
                | Body::OpSent { op: of }
                | Body::OpRejected { op: of, .. }
                | Body::OpUnresolved { op: of },
                _,
            ) => *of == op,
            (
                Body::RequestClosed { request: of, .. },
                Operation::Answer { request, .. } | Operation::Withdraw { request },
            ) => of == request && !rejected,
            _ => false,
        };
        at = events[..at].iter().position(led_to).unwrap_or(at);
        merged.insert(at, Passed::Operation(op, operation));
    }
    merged
}

/// The recordings do not say either what the provider supported.
fn record() -> CapabilityRecord {
    let entry = |capability| {
        let entry = Entry {
            support: Support::Supported,
            stability: Stability::Documented,
            evidence: Evidence::Observed,
            note: String::new(),
        };
        (capability, entry)
    };
    CapabilityRecord {
        adapter: "recorded".into(),
        adapter_version: "0".into(),
        transport: "none".into(),
        provider_version: "0".into(),
        host: "here".into(),
        observed: vec![],
        entries: Capability::ALL.map(entry).into(),
    }
}

/// The answer in the protocol for one that the adapter got.
fn answer(request: &Request, shown: &proto::Ask, answer: &Answer) -> proto::Answer {
    match (&request.ask, shown, answer) {
        (Ask::Approval(approval), proto::Ask::Approval { options, .. }, Answer::Choice(id)) => {
            let mut choices = approval.choices.iter();
            let index = choices.position(|choice| choice.id == *id).unwrap();
            let option = options[index].id.clone();
            proto::Answer::Option { option }
        }
        (Ask::Question { fields }, proto::Ask::Question { questions }, Answer::Fields(values)) => {
            let answers = fields.iter().zip(questions).map(|(field, question)| {
                let values = values[&field.id].clone();
                let question = question.id.clone();
                proto::QuestionAnswer { question, values }
            });
            let answers = answers.collect();
            proto::Answer::Answers { answers }
        }
        other => panic!("{other:?}"),
    }
}

/// Whatever people did in the recordings, the bridge can ask the adapters for exactly
/// that. This leaves out the session logic, which refuses some of it.
#[test]
fn every_recorded_operation_leaves_the_bridge_as_it_was_recorded() {
    let mut same: BTreeMap<(String, &str), u32> = BTreeMap::new();
    for recording in recordings() {
        println!("{} {}", recording.adapter, recording.name);
        for (index, passed) in recording.runs.iter().enumerate() {
            let run = RunId(index as u64 + 1);
            let mut bridge = Bridge::new(run, &record());
            let mut turns: BTreeMap<&TurnId, Name> = BTreeMap::new();
            let mut asks: BTreeMap<&RequestId, (Asked, &Request, proto::Ask)> = BTreeMap::new();
            let mut closed = BTreeSet::new();
            for passed_now in passed {
                let (op, operation) = match passed_now {
                    Passed::Event(body) => {
                        let body_now = body.clone();
                        let event = Event {
                            run,
                            body: body_now,
                        };
                        for signal in bridge.event(event, &record()) {
                            match (body, signal) {
                                (
                                    Body::TurnStarted { turn },
                                    Signal::TurnStarted { turn: name },
                                ) => {
                                    turns.insert(turn, name);
                                }
                                (
                                    Body::RequestOpened(asked),
                                    Signal::RequestOpened { request, ask, .. },
                                ) => {
                                    asks.insert(&asked.id, (request, asked, ask));
                                    closed.remove(&asked.id);
                                }
                                (Body::RequestClosed { request, .. }, _) => {
                                    closed.insert(request);
                                }
                                _ => {}
                            }
                        }
                        continue;
                    }
                    Passed::Operation(op, operation) => (op, operation),
                };
                let call = match operation {
                    Operation::Submit { text } => Call::Submit { text: text.clone() },
                    Operation::Interrupt { turn } => Call::Interrupt { turn: turns[turn] },
                    Operation::Answer {
                        request,
                        answer: given,
                    } => {
                        let (asked, request, shown) = &asks[request];
                        Call::Answer {
                            request: *asked,
                            answer: answer(request, shown, given),
                        }
                    }
                    Operation::Withdraw { request } => {
                        let (request, _, _) = asks[request];
                        let run = run.0;
                        let (done, signals) = bridge.task(Task::Withdraw { run, request });
                        assert_eq!(done.unwrap().1, *operation);
                        assert_eq!(signals, []);
                        *same
                            .entry((recording.adapter.clone(), "withdraw"))
                            .or_default() += 1;
                        continue;
                    }
                    Operation::Shutdown => {
                        assert_eq!(bridge.shutdown().1, *operation);
                        continue;
                    }
                };
                let dispatch = DispatchId::new(op.0.as_str()).unwrap();
                let run = run.0;
                let task = Task::Dispatch {
                    run,
                    dispatch,
                    call,
                };
                let (done, signals) = bridge.task(task);
                if matches!(operation, Operation::Answer { request, .. } if closed.contains(request))
                {
                    // The adapter has refused this one too.
                    assert_eq!(done, None);
                    assert!(matches!(
                        &signals[..],
                        [Signal::Dispatch {
                            status: DispatchStatus::Refused,
                            ..
                        }]
                    ));
                    let refused = |passed: &Passed| matches!(passed, Passed::Event(Body::OpRejected { op: of, .. }) if of == op);
                    assert!(passed.iter().any(refused));
                    continue;
                }
                assert_eq!(done, Some((op.clone(), operation.clone())));
                assert_eq!(signals, []);
                let kind = match operation {
                    Operation::Submit { .. } => "submit",
                    Operation::Interrupt { .. } => "interrupt",
                    _ => "answer",
                };
                *same.entry((recording.adapter.clone(), kind)).or_default() += 1;
            }
        }
    }
    // Both adapters have some of each, except that one was never asked to withdraw.
    println!("{same:?}");
    let kinds = |kind: &str| same.keys().filter(|(_, of)| *of == kind).count();
    assert_eq!(["submit", "answer", "interrupt"].map(kinds), [2, 2, 2]);
    assert_eq!(kinds("withdraw"), 1);
}

/// Plays a recorded run to the session logic. People do what they did then.
struct Player {
    link: Link,
    /// What the adapter was asked for now, by what it was asked for then.
    stands_for: BTreeMap<OpId, OpId>,
}

impl Player {
    fn new(host: Host) -> Self {
        Self::on(Link::new(host, &record()))
    }

    fn on(link: Link) -> Self {
        Self {
            link,
            stands_for: BTreeMap::new(),
        }
    }

    fn play(&mut self, passed: &Passed) {
        match passed {
            Passed::Event(body) => {
                let mut body = body.clone();
                if let Body::OpAcknowledged { op, .. }
                | Body::OpSent { op }
                | Body::OpRejected { op, .. }
                | Body::OpUnresolved { op } = &mut body
                {
                    match self.stands_for.get(op) {
                        Some(now) => op.clone_from(now),
                        // Nobody has asked for that now.
                        None => return,
                    }
                }
                self.link.event(body, &record());
            }
            Passed::Operation(op, operation) => {
                let done = self.repeat(operation);
                if let [(now, done)] = &done[..] {
                    assert_eq!(done, operation, "exactly what it was then");
                    self.stands_for.insert(op.clone(), now.clone());
                } else {
                    assert_eq!(done, []);
                    // The host may have settled the request by itself.
                    if let Some(own) = self.own(operation) {
                        self.stands_for.insert(op.clone(), own);
                    }
                }
            }
        }
    }

    fn repeat(&mut self, operation: &Operation) -> Operations {
        let body = match operation {
            Operation::Submit { text } => say(text),
            Operation::Interrupt { turn } => {
                let mut turns: Vec<&TurnId> = Vec::new();
                for passed in &self.link.passed {
                    if let Passed::Event(Body::TurnStarted { turn }) = passed {
                        turns.push(turn);
                    }
                }
                let index = turns.iter().position(|known| *known == turn).unwrap();
                let run = self.link.run;
                let mut now = self.link.host.view.turns.iter().filter(|t| t.run == run);
                let turn = now.nth(index).unwrap().id.clone();
                CommandBody::Interrupt(proto::Interrupt { turn })
            }
            Operation::Answer {
                request,
                answer: given,
            } => {
                let mut asked = self.link.passed.iter().rev();
                let asked = asked.find_map(|passed| match passed {
                    Passed::Event(Body::RequestOpened(asked)) if asked.id == *request => {
                        Some(asked)
                    }
                    _ => None,
                });
                let asked = asked.unwrap();
                // The recordings have no two that wait at the same time and look alike.
                let mut shown = self.link.host.view.requests.iter().rev();
                let shown = shown.find(|now| is_shown(asked, now)).unwrap().clone();
                decide(&shown, answer(asked, &shown.ask, given))
            }
            // No person can do these.
            Operation::Withdraw { .. } => return Vec::new(),
            Operation::Shutdown => return vec![self.link.shutdown()],
        };
        let (outcome, operations) = self.link.send("phone", body);
        assert_eq!(outcome == Outcome::Accepted, !operations.is_empty());
        operations
    }

    /// Someone else does something that nobody did then.
    fn interfere(&mut self, does: Does) {
        if let Some(body) = wants(&self.link.host, does) {
            self.link.send("laptop", body);
        }
        self.link.arrive();
    }

    /// What the host did by itself about the request that this is about.
    fn own(&self, operation: &Operation) -> Option<OpId> {
        let about = |operation: &Operation| match operation {
            Operation::Answer { request, .. } | Operation::Withdraw { request } => {
                Some(request.clone())
            }
            _ => None,
        };
        let request = about(operation)?;
        let taken: BTreeSet<_> = self.stands_for.values().collect();
        let mut passed = self.link.passed.iter();
        passed.find_map(|passed| match passed {
            Passed::Operation(op, done)
                if about(done).as_ref() == Some(&request)
                    && DispatchId::new(op.0.as_str()).is_err()
                    && !taken.contains(op) =>
            {
                Some(op.clone())
            }
            _ => None,
        })
    }
}

fn is_shown(asked: &Request, now: &proto::Request) -> bool {
    match (&asked.ask, &now.ask) {
        (Ask::Approval(approval), proto::Ask::Approval { operation, .. }) => {
            match (&approval.subject, operation) {
                (
                    Subject::Command { command, .. },
                    proto::Operation::Command { command: c, .. },
                ) => command == c,
                (Subject::FileChange { changes }, proto::Operation::FileChange { changes: c }) => {
                    changes
                        .iter()
                        .map(|x| &x.diff)
                        .eq(c.iter().map(|x| &x.diff))
                }
                (Subject::OtherTool { input, .. }, proto::Operation::Tool { input: i, .. }) => {
                    input == i
                }
                _ => false,
            }
        }
        (Ask::Question { .. }, proto::Ask::Question { .. }) => true,
        _ => false,
    }
}

/// What a later run must not change: all that the view shows of the earlier ones.
fn unchanged(before: &State, now: &State) {
    assert_eq!(now.turns[..before.turns.len()], before.turns);
    assert_eq!(now.items[..before.items.len()], before.items);
    assert_eq!(now.requests[..before.requests.len()], before.requests);
}

/// RIG-CMD-006: events that come late, twice or in the wrong order do nothing to another
/// run, although it has the same IDs.
#[test]
fn a_disordered_run_changes_nothing_in_another() {
    for recording in recordings() {
        println!("{} {}", recording.adapter, recording.name);
        let of_run = |passed: &Vec<Passed>| {
            let events = passed.iter().filter_map(|passed| match passed {
                Passed::Event(body) => Some(body.clone()),
                Passed::Operation(..) => None,
            });
            events.collect::<Vec<_>>()
        };
        let mut host = Host::new();
        for passed in &recording.runs {
            let mut player = Player::new(host);
            passed.iter().for_each(|passed| player.play(passed));
            let before = player.link.host.view.clone();

            // The same again, from the last event to the first and each one twice. So the
            // provider works before it has opened its session.
            let mut link = Link::opening(player.link.host, &record());
            let mut events = of_run(passed);
            let end = events.pop().unwrap();
            for body in events.into_iter().rev().chain([end]) {
                let earlier = Event {
                    run: RunId(link.run - 1),
                    body: body.clone(),
                };
                assert_eq!(link.bridge.event(earlier, &record()), []);
                link.event(body.clone(), &record());
                link.event(body, &record());
            }
            host = link.host;
            unchanged(&before, &host.view);
            assert_eq!(host.view.unsupported, []);
            assert_eq!(&host.view, host.session.state());
        }
    }
}

/// RIG-PRV-001, RIG-CMD-006: a view shows each recorded session, and a later run with the
/// same IDs changes nothing in it.
#[test]
fn a_view_shows_what_was_recorded() {
    for recording in recordings() {
        println!("{} {}", recording.adapter, recording.name);
        let mut host = Host::new();
        // Everything twice, so the IDs of the provider come again in later runs. The second
        // time, the host waits until the provider has opened its session.
        let first = recording.runs.iter().map(|run| (run, false));
        for (passed, opens) in first.chain(recording.runs.iter().map(|run| (run, true))) {
            let before = host.view.clone();
            let start = if opens { Link::opening } else { Link::new };
            let mut player = Player::on(start(host, &record()));
            let status = player.link.host.view.run.as_ref().unwrap().status;
            assert_eq!(status == proto::RunStatus::Starting, opens);
            for passed in passed {
                player.play(passed);
            }
            player.link.check();
            host = player.link.host;
            unchanged(&before, &host.view);
            assert!(host.view.items.len() > before.items.len());
        }
    }
}

/// The same with someone who allows, denies, interrupts or says something at any moment,
/// while the session has not heard the last things yet.
fn interferes(does: Does) {
    let mut count = 0;
    for recording in recordings() {
        for passed in &recording.runs {
            let is_output =
                |passed: &Passed| matches!(passed, Passed::Event(Body::ItemOutput { .. }));
            for at in (0..passed.len()).filter(|at| !is_output(&passed[*at])) {
                println!("{} {} at {at}", recording.adapter, recording.name);
                let mut player = Player::new(Host::new());
                for (index, passed) in passed.iter().enumerate() {
                    if index == at {
                        player.interfere(does);
                    }
                    match passed {
                        // The last two things before that are still on their way then.
                        Passed::Event(_) => player.link.slow = index + 2 >= at && index < at,
                        // The people in the recording had seen everything.
                        Passed::Operation(..) => {
                            player.link.arrive();
                        }
                    }
                    player.play(passed);
                }
                player.link.check();
                count += 1;
            }
        }
    }
    println!("{count} runs");
}

#[test]
fn someone_allows_something_in_a_recording() {
    interferes(Does::Allow);
}

#[test]
fn someone_interrupts_a_recording() {
    interferes(Does::Interrupt);
}
