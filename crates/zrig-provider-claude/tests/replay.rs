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
    ApprovalPosture, Body, CallbackReply, Checker, Connection, Event, Exit, Input, ItemId, OpId,
    OpenSession, Operation, Output, Provider, ProviderSessionId, RunId,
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
    let body = report.to_string().into_bytes();
    connection.receive(Input::Callback { id: 0, body }, &mut Vec::new());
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
                Output::CallbackReply { id, reply } => {
                    let body = match reply {
                        CallbackReply::Json(body) => Some(shown(&body)),
                        CallbackReply::Accepted => Some(json!("")),
                        CallbackReply::Refused => None,
                    };
                    self.asked.push(json!({"reply": {"id": id, "body": body}}));
                }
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
        } else if let Some(callback) = line.get("callback") {
            replay.receive(Input::Callback {
                id: callback["id"].as_u64().expect("callback ID"),
                body: callback["body"].to_string().into_bytes(),
            });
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

/// The host shortens a long output, and needs all of it to show people its end
/// (RIG-REN-001).
#[test]
fn a_long_output_is_passed_on_in_full() {
    let log: String = (0..40_000).map(|n| format!("caf\u{e9} {n}\n")).collect();
    let trace = fs::read_to_string(fixtures().join("approve.jsonl")).expect("trace");
    let mut lines = Vec::new();
    let mut command = None;
    for line in trace.lines() {
        let mut line: Value = serde_json::from_str(line).expect("trace line");
        let block = line.pointer_mut("/provider/message/content/0");
        if let Some(block) = block.filter(|block| block["type"] == "tool_result") {
            let item = block["tool_use_id"].as_str().expect("tool call");
            command = Some(ItemId::from(item));
            block["content"] = log.as_str().into();
        }
        lines.push(line.to_string());
    }
    let command = command.expect("a command with a result");
    let events = replay(&lines.join("\n"), 65_536);
    let whole = events.into_iter().find_map(|event| match event.body {
        Body::ItemEnded { item, text, .. } if item == command => text,
        _ => None,
    });
    // Compared without printing them.
    let length = whole.as_ref().map(String::len);
    assert!(whole == Some(log), "{length:?} bytes");
}
