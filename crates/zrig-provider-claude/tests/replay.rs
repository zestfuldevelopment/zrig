//! Replays reduced traces without Claude Code, an account or a network.
//!
//! `<name>.jsonl` holds what passed between host, adapter and provider, reduced
//! from a live probe. `<name>.events.jsonl` holds the events the adapter must
//! produce. To rewrite the expected events after an intended change, run with
//! `ZRIG_BLESS=1` and review the diff.

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use zrig_provider::{
    ApprovalPosture, Body, Checker, Connection, Event, Exit, Input, OpId, OpenSession, Operation,
    Output, Provider, ProviderSessionId, RunId,
};
use zrig_provider_claude::{ClaudeCode, TESTED_HOST};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// On the tested host, so results do not depend on where the tests run.
fn connect(run: u64, resume: Option<ProviderSessionId>) -> Box<dyn Connection> {
    let open = OpenSession {
        cwd: "/work".into(),
        resume,
        approvals: ApprovalPosture::AskFirst,
        trusted_workspace: false,
    };
    let provider = ClaudeCode {
        host: TESTED_HOST.into(),
        // The paths in a trace are not on this machine.
        resolve: |path| Some(path.into()),
        // Not the user's own folders, which the defaults name. The reduced
        // traces keep Claude Code's plans under this one.
        config_dirs: vec![],
        user_dir: Some("/work".into()),
        ..ClaudeCode::default()
    };
    let mut connection = provider.connect(RunId(run), &open);
    // The traces were recorded before the adapter added hooks. These stand for
    // runs in which one reported at the prompt.
    let report = json!({"jsonrpc": "2.0", "id": 0, "method": "tools/call", "params":
        {"name": "approve", "arguments": {"zrig_event": "UserPromptSubmit"}}});
    let line = format!("{report}\n").into_bytes();
    connection.receive(Input::Side(line), &mut Vec::new());
    connection
}

fn shown(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| json!(String::from_utf8_lossy(bytes).into_owned()))
}

struct Replay {
    connection: Option<Box<dyn Connection>>,
    checker: Checker,
    /// What the adapter asked the host to do and the trace has not shown yet.
    asked: Vec<Value>,
    events: Vec<Event>,
    session: Option<ProviderSessionId>,
}

impl Replay {
    fn take(&mut self, outputs: Vec<Output>) {
        for output in outputs {
            match output {
                Output::Write(bytes) => self.asked.push(json!({"host": shown(&bytes)})),
                Output::CloseInput => self.asked.push(json!({"close_input": true})),
                Output::WriteSide(bytes) => self.asked.push(json!({"reply": shown(&bytes)})),
                Output::CloseSide => self.asked.push(json!({"close_side": true})),
                Output::Kill => self.asked.push(json!({"kill": true})),
                // What a host does with this takes its clock, and no trace has one.
                Output::WakeAfter { .. } => {}
                Output::Event(event) => {
                    self.checker.observe(&event).expect("event rules");
                    if let Body::SessionReady { session, .. } = &event.body {
                        self.session.clone_from(session);
                    }
                    self.events.push(event);
                }
            }
        }
    }

    fn receive(&mut self, input: Input) {
        let mut out = Vec::new();
        let connection = self.connection.as_mut().expect("open");
        connection.receive(input, &mut out);
        self.take(out);
    }
}

/// The traces recorded so far were made while permission calls came as HTTP
/// requests. The messages in them are what comes over the side channel, so they
/// are read as that. The numbers of the requests are gone, and so is a reply
/// that only said that a message was taken. To be removed when the traces are
/// recorded again.
fn over_the_side_channel(mut line: Value) -> Option<Value> {
    if let Some(callback) = line.get_mut("callback") {
        return Some(json!({"side": callback["body"].take()}));
    }
    match line.get_mut("reply") {
        Some(reply) if reply.get("body").is_some() => {
            let body = reply["body"].take();
            (!body.is_null() && body != json!("")).then(|| json!({"reply": body}))
        }
        _ => Some(line),
    }
}

/// Replays one trace, delivering provider output `chunk` bytes at a time.
/// Adjacent provider messages are joined, so chunks also span messages.
fn replay(trace: &str, chunk: usize) -> Vec<Event> {
    let mut replay = Replay {
        connection: None,
        checker: Checker::default(),
        asked: Vec::new(),
        events: Vec::new(),
        session: None,
    };
    let mut unread = Vec::new();
    for line in trace.lines() {
        let line: Value = serde_json::from_str(line).expect("trace line");
        let Some(line) = over_the_side_channel(line) else {
            continue;
        };
        if let Some(message) = line.get("provider") {
            unread.extend(format!("{message}\n").bytes());
            continue;
        }
        for part in std::mem::take(&mut unread).chunks(chunk) {
            replay.receive(Input::Stdout(part.to_vec()));
        }
        if let Some(open) = line.get("open") {
            let resume = (open["resumed"] == json!(true))
                .then(|| replay.session.clone().expect("a session to resume"));
            let mut next = connect(open["run"].as_u64().expect("run"), resume);
            let mut out = Vec::new();
            next.start(&mut out);
            replay.connection = Some(next);
            replay.checker = Checker::default();
            replay.take(out);
        } else if let Some(operation) = line.get("operation") {
            let op = OpId(line["op"].as_str().expect("op").into());
            let operation: Operation =
                serde_json::from_value(operation.clone()).expect("operation");
            let mut out = Vec::new();
            let connection = replay.connection.as_mut().expect("open");
            replay.checker.operated(&op).expect("new operation");
            connection.operate(op, operation, &mut out);
            replay.take(out);
        } else if let Some(message) = line.get("side") {
            replay.receive(Input::Side(format!("{message}\n").into_bytes()));
        } else if line.get("side_closed").is_some() {
            replay.receive(Input::SideClosed);
        } else if let Some(number) = line.get("wake") {
            replay.receive(Input::Wake(number.as_u64().expect("wake")));
        } else if let Some(exit) = line.get("exit") {
            let exit: Exit = serde_json::from_value(exit.clone()).expect("exit");
            replay.receive(Input::Exited(exit));
        } else {
            assert!(!replay.asked.is_empty(), "the adapter did not do: {line}");
            assert_eq!(replay.asked.remove(0), line);
        }
    }
    for part in unread.chunks(chunk) {
        replay.receive(Input::Stdout(part.to_vec()));
    }
    assert_eq!(replay.asked, [] as [Value; 0], "not in the trace");
    replay.events
}

/// The probe writes these two. No recording has them yet.
#[test]
fn rig_prv_001_a_trace_with_a_wait_and_a_lost_side_channel_replays() {
    let trace = fs::read_to_string(fixtures().join("access.jsonl")).expect("trace");
    let without = replay(&trace, usize::MAX);
    // Nothing waits for that number, and after the exit the side channel is
    // nobody's concern.
    let with = format!(
        "{trace}{}\n{}\n",
        r#"{"wake":999}"#, r#"{"side_closed":true}"#
    );
    assert_eq!(replay(&with, usize::MAX), without);
}

#[test]
fn rig_prv_001_recorded_traces_replay_at_every_split() {
    let mut replayed = 0;
    for entry in fs::read_dir(fixtures()).expect("fixtures") {
        let path = entry.expect("entry").path();
        let name = path.file_name().and_then(|n| n.to_str()).expect("name");
        if name.ends_with(".events.jsonl") {
            continue;
        }
        let trace = fs::read_to_string(&path).expect("trace");
        let events = replay(&trace, usize::MAX);
        // Every recorded run was well formed and understood.
        for event in &events {
            assert!(
                !matches!(
                    event.body,
                    Body::Malformed { .. } | Body::Unrecognized { .. }
                ),
                "{name}: {event:?}"
            );
        }
        let lines: String = events
            .iter()
            .map(|event| format!("{}\n", serde_json::to_string(event).expect("event")))
            .collect();
        let expected = path.with_extension("events.jsonl");
        if std::env::var_os("ZRIG_BLESS").is_some() {
            fs::write(&expected, &lines).expect("write");
        }
        let wanted = fs::read_to_string(&expected).expect("expected events");
        assert_eq!(lines, wanted, "{name}");
        for chunk in [1, 7, 4096] {
            assert_eq!(replay(&trace, chunk), events, "{name} at {chunk}");
        }
        replayed += 1;
    }
    assert!(replayed >= 18, "only {replayed} traces");
}
