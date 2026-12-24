//! Replays reduced traces without Codex, an account or a network.
//!
//! `<name>.jsonl` holds what the host and provider sent, reduced from a live
//! probe. `<name>.events.jsonl` holds the events the adapter must produce. To
//! rewrite the expected events after an intended change, run with
//! `ZRIG_BLESS=1` and review the diff.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use zrig_provider::{
    Access, Answer, ApprovalPosture, Approver, Basis, Body, Checker, ChoiceId, Connection, Event,
    Exit, Input, ItemEnd, ItemId, Level, OpId, OpenSession, Operation, Output, Probed, Provider,
    ProviderSessionId, Rejection, RequestClose, RunId, Sandbox, Scope, Subject, Support,
};
use zrig_provider_codex::{Codex, TESTED_HOST, TESTED_HOSTS, TESTED_VERSION};

#[path = "replay/links.rs"]
mod links;
#[path = "replay/reads.rs"]
mod reads;
#[path = "support/recording.rs"]
mod recording;
#[path = "replay/work.rs"]
mod work;

use recording::{
    all_off, fixtures, servers_off, with_network, with_sandbox_check, with_settings_check,
};

/// Where tests may write, with no link in the path. On Windows a drive is written as
/// people write it.
fn resolved_tmp() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).canonicalize();
    let path = path.expect("folder");
    let usual = path.to_str().and_then(|text| text.strip_prefix(r"\\?\"));
    let usual = usual.filter(|text| text[1..].starts_with(':'));
    usual.map(PathBuf::from).unwrap_or(path)
}

/// A folder that Codex must not read.
fn private() -> PathBuf {
    let folder = resolved_tmp().join("private");
    fs::create_dir_all(&folder).expect("folder");
    folder
}

/// On the tested host, so results do not depend on where the tests run.
fn codex() -> Codex {
    Codex {
        host: TESTED_HOST.into(),
        private: vec![private()],
        ..Codex::default()
    }
}

/// As the probe opens a session: also where nothing shows that the sandbox holds.
fn examining() -> Codex {
    Codex {
        examines: true,
        ..codex()
    }
}

fn connect(run: u64, resume: Option<&str>, approvals: ApprovalPosture) -> Box<dyn Connection> {
    let open = OpenSession {
        cwd: "/work".into(),
        resume: resume.map(ProviderSessionId::from),
        approvals,
        trusted_workspace: false,
    };
    work::connect(&codex(), RunId(run), &open)
}

/// Replays one trace, delivering provider output `chunk` bytes at a time.
/// Adjacent provider messages are joined, so chunks also span messages.
fn replay(trace: &str, chunk: usize) -> Vec<Event> {
    let mut connection: Option<Box<dyn Connection>> = None;
    let mut checker = Checker::default();
    let mut written: Vec<Value> = Vec::new();
    let mut events = Vec::new();
    let mut unread = Vec::new();
    let mut session = None;
    let mut input_closed = false;
    let mut opening = false;
    for line in trace.lines() {
        let line: Value = serde_json::from_str(line).expect("trace line");
        if let Some(message) = line.get("provider") {
            unread.extend(work::located(&message.to_string()).bytes());
            continue;
        }
        let mut out = Vec::new();
        if let Some(connection) = &mut connection {
            for part in std::mem::take(&mut unread).chunks(chunk) {
                connection.receive(Input::Stdout(part.to_vec()), &mut out);
            }
        }
        if let Some(open) = line.get("open") {
            assert_eq!(
                written,
                [] as [Value; 0],
                "host messages the trace does not have"
            );
            let resume =
                (open["resumed"] == json!(true)).then(|| session.clone().expect("session"));
            let approvals = if open["ask_first"] == json!(true) {
                ApprovalPosture::AskFirst
            } else {
                ApprovalPosture::ProviderDefault
            };
            let run = open["run"].as_u64().expect("run");
            let mut next = connect(run, resume.as_deref(), approvals);
            next.start(&mut out);
            connection = Some(next);
            checker = Checker::default();
            input_closed = false;
            opening = true;
        } else if let Some(operation) = line.get("operation") {
            let op = OpId(line["op"].as_str().expect("op").into());
            let operation: Operation =
                serde_json::from_value(operation.clone()).expect("operation");
            checker.operated(&op).expect("new operation");
            connection
                .as_mut()
                .expect("open")
                .operate(op, operation, &mut out);
        } else if let Some(exit) = line.get("exit") {
            let exit: Exit = serde_json::from_value(exit.clone()).expect("exit");
            connection
                .as_mut()
                .expect("open")
                .receive(Input::Exited(exit), &mut out);
            opening = false;
        }
        for output in out {
            match output {
                Output::Write(bytes) => {
                    assert!(!input_closed, "wrote to a closed input");
                    let mut message: Value = serde_json::from_slice(&bytes).expect("host JSON");
                    if let Some(text) = message.pointer_mut("/params/input/0/text") {
                        *text = json!("synthetic text");
                    }
                    as_recorded(&mut message);
                    written.push(message);
                }
                Output::CloseInput => (input_closed, opening) = (true, false),
                Output::CallbackReply { .. } => panic!("no callback was made"),
                Output::Event(event) => {
                    checker.observe(&event).expect("event rules");
                    if let Body::SessionReady { session: id, .. } = &event.body {
                        session = id.as_ref().map(|id| id.0.clone());
                        opening = false;
                    }
                    events.push(event);
                }
            }
        }
        if let Some(connection) = &connection {
            assert_eq!(connection.opening(), opening, "after {line}");
        }
        if let Some(message) = line.get("host") {
            assert!(
                !written.is_empty(),
                "the trace has a host message we did not send: {message}"
            );
            let mut sent = written.remove(0);
            name_nobody(&mut sent, message);
            assert_eq!(sent, *message);
        }
    }
    assert_eq!(
        written,
        [] as [Value; 0],
        "host messages the trace does not have"
    );
    events
}

/// The recordings are from before the adapter turned agents and the network off. These
/// settings, with exactly these values, are all that may be new in what it sends.
///
/// A session that goes on names its policy since it can have been in another mode.
fn as_recorded(message: &mut Value) {
    let resumes = message["method"] == "thread/resume";
    let Some(params) = message.get_mut("params").and_then(Value::as_object_mut) else {
        return;
    };
    let Some(config) = params.get_mut("config").and_then(Value::as_object_mut) else {
        return;
    };
    let network = config.remove("sandbox_workspace_write");
    assert_eq!(network, Some(json!({"network_access": false})));
    if config.is_empty() {
        // Codex's own policy, for which the adapter had no other setting.
        params.remove("config");
    } else {
        assert_eq!(config.remove("agents"), Some(json!({"enabled": false})));
        if resumes {
            assert_eq!(params.remove("approvalPolicy"), Some(json!("untrusted")));
        }
    }
}

/// The same for who decides. Sessions that did not ask first named nobody then.
fn name_nobody(sent: &mut Value, recorded: &Value) {
    let opens = ["thread/start", "thread/resume"].map(Value::from);
    if opens.contains(&sent["method"]) && recorded["params"].get("approvalsReviewer").is_none() {
        let params = sent["params"].as_object_mut().expect("an object");
        assert_eq!(params.remove("approvalsReviewer"), Some(json!("user")));
    }
}

/// The oldest recording is from before the probe kept who decides. Its first reply got
/// the field by hand on 2026-12-22, and its second one still lacks it. Every other
/// recording has it.
fn with_reviewer(name: &str, trace: String) -> String {
    if name != "expand-access-marked" {
        return trace;
    }
    let complete = |line: &str| {
        let mut line: Value = serde_json::from_str(line).expect("trace line");
        let opened = line["provider"]["result"]["thread"].is_object();
        if opened && line["provider"]["result"]["approvalsReviewer"].is_null() {
            line["provider"]["result"]["approvalsReviewer"] = json!("user");
        }
        line.to_string()
    };
    let lines: Vec<String> = trace.lines().map(complete).collect();
    lines.join("\n")
}

/// A new one does not compile until it is listed here.
fn every_mode() -> [ApprovalPosture; 3] {
    use ApprovalPosture::{AskFirst, AskToEdit, ProviderDefault};
    let all = [AskFirst, AskToEdit, ProviderDefault];
    for mode in all {
        match mode {
            AskFirst | AskToEdit | ProviderDefault => {}
        }
    }
    all
}

/// The policy and the sandbox with which a session in this mode opens.
fn agreed(mode: ApprovalPosture) -> (&'static str, &'static str) {
    match mode {
        ApprovalPosture::AskToEdit => ("on-request", "readOnly"),
        ApprovalPosture::AskFirst | ApprovalPosture::ProviderDefault => {
            ("untrusted", "workspaceWrite")
        }
    }
}

fn traces() -> Vec<(String, String)> {
    let mut traces: Vec<_> = fs::read_dir(fixtures())
        .expect("fixtures")
        .map(|entry| entry.expect("entry").path())
        .filter_map(|path| {
            let name = path
                .file_name()?
                .to_str()?
                .strip_suffix(".jsonl")?
                .to_owned();
            let trace = fs::read_to_string(&path).expect("trace");
            (!name.ends_with(".events")).then(|| {
                let trace = with_network(&name, &trace);
                let trace = with_settings_check(&with_sandbox_check(&trace));
                let trace = with_reviewer(&name, trace);
                (name, trace)
            })
        })
        .collect();
    traces.sort();
    // One for each recorded probe, an older one with a marked retry, two with a
    // stand-in for the model, one more opening whose sandbox cannot start, and a change
    // that is refused after it has begun, with the stand-in too.
    assert_eq!(traces.len(), 24);
    // Codex asks for this in some runs only, so a new recording can lose it.
    let marked = |(_, trace): &(String, String)| trace.contains("sandbox-retry:");
    assert!(traces.iter().any(marked), "no trace has a marked retry");
    traces
}

#[test]
fn rig_prv_001_traces_replay_to_the_expected_events() {
    for (name, trace) in traces() {
        let actual: String = replay(&trace, usize::MAX)
            .iter()
            .map(|event| serde_json::to_string(event).expect("event") + "\n")
            .collect();
        let path = fixtures().join(format!("{name}.events.jsonl"));
        if std::env::var_os("ZRIG_BLESS").is_some() {
            fs::write(&path, &actual).expect("write");
        }
        let expected = fs::read_to_string(&path)
            .expect("expected events")
            .replace("\r\n", "\n");
        assert_eq!(actual, expected, "{name}");
    }
}

/// The host shortens a long output, and needs all of it to show people its end
/// (RIG-REN-001).
#[test]
fn a_long_output_is_passed_on_in_full() {
    let log: String = (0..40_000).map(|n| format!("caf\u{e9} {n}\n")).collect();
    let trace = fs::read_to_string(fixtures().join("expand-access.jsonl")).expect("trace");
    let mut lines = Vec::new();
    let mut command = None;
    for line in with_settings_check(&with_sandbox_check(&trace)).lines() {
        let mut line: Value = serde_json::from_str(line).expect("trace line");
        if line["provider"]["method"] == "item/commandExecution/outputDelta" {
            let item = line["provider"]["params"]["itemId"].as_str().expect("item");
            command = Some(ItemId::from(item));
            for piece in log.split_inclusive("999\n") {
                line["provider"]["params"]["delta"] = piece.into();
                lines.push(line.to_string());
            }
            continue;
        }
        let whole = line.pointer_mut("/provider/params/item/aggregatedOutput");
        if let Some(whole) = whole.filter(|whole| whole.is_string()) {
            *whole = log.as_str().into();
        }
        lines.push(line.to_string());
    }
    let command = command.expect("a command that printed something");
    let (mut pieces, mut whole) = (String::new(), None);
    for event in replay(&lines.join("\n"), 65_536) {
        match event.body {
            Body::ItemOutput { item, text } if item == command => pieces.push_str(&text),
            Body::ItemEnded { item, text, .. } if item == command => whole = text,
            _ => {}
        }
    }
    // Compared without printing them.
    assert!(pieces == log, "{} bytes in pieces", pieces.len());
    let length = whole.as_ref().map(String::len);
    assert!(whole == Some(log), "{length:?} bytes as a whole");
}

#[test]
fn rig_prv_001_read_boundaries_do_not_change_events() {
    for (name, trace) in traces() {
        let whole = replay(&trace, usize::MAX);
        for chunk in [1, 2, 3, 7, 64, 4096] {
            assert_eq!(replay(&trace, chunk), whole, "{name} in {chunk}-byte reads");
        }
    }
}

/// Text a model, a person or a tool wrote must have been replaced.
fn check_text(trace: &str, key: &str, value: &Value) {
    const COMMANDS: &[&str] = &[
        "touch made.txt",
        "sleep 5",
        "sleep 8; touch late.txt; echo finished",
        "touch ~/zrig-probe.txt 2>/dev/null",
    ];
    match value {
        Value::Object(fields) => {
            fields
                .iter()
                .for_each(|(name, field)| check_text(trace, name, field));
        }
        Value::Array(items) => items.iter().for_each(|item| check_text(trace, key, item)),
        Value::String(text) => {
            let allowed = match key {
                "aggregatedOutput" | "delta" | "diff" | "message" | "summary" | "text" => {
                    text.starts_with("synthetic")
                }
                "reason" => {
                    text.starts_with("synthetic")
                        || text == "command failed; retry without sandbox?"
                }
                "command" => {
                    text == "true"
                        || COMMANDS
                            .iter()
                            .any(|known| *text == format!("/bin/sh -lc '{known}'"))
                }
                "cwd" | "path" | "move_path" => text.starts_with("/work"),
                _ => true,
            };
            assert!(allowed, "{trace} has {key}: {text}");
        }
        _ => {}
    }
}

#[test]
fn traces_hold_only_synthetic_values() {
    for (name, trace) in traces() {
        for private in [
            "/home/", "/Users/", "/tmp/", "@", "http", "msg_", "exec-", "req_",
        ] {
            assert!(!trace.contains(private), "{name} contains {private}");
        }
        for line in trace.lines() {
            check_text(&name, "", &serde_json::from_str(line).expect("trace line"));
        }
        // Codex IDs are UUIDs. The reducer replaces them with short names.
        let long_id = trace
            .split(|c: char| !c.is_ascii_hexdigit() && c != '-')
            .find(|word| word.len() >= 32);
        assert_eq!(long_id, None, "{name}");
    }
}

/// Feeds messages and returns the events and the messages written. The checks of the
/// settings and of the sandbox succeed and are left out.
fn feed(connection: &mut dyn Connection, messages: &[Value]) -> (Vec<Body>, Vec<Value>) {
    let (mut events, mut written) = (Vec::new(), Vec::new());
    for message in messages {
        let (mut seen, mut sent) = feed_exactly(connection, message);
        if sent.last().is_some_and(is_settings_check) {
            sent.retain(|sent| !is_settings_check(sent));
            for answer in all_off() {
                let (more, opens) = feed_exactly(connection, &answer);
                seen.extend(more);
                sent.extend(opens);
            }
        }
        if sent.last().is_some_and(is_sandbox_check) {
            sent.pop();
            let (more, held) = feed_exactly(connection, &sandbox_check(json!({"exitCode": 0})));
            seen.extend(more);
            sent.extend(held);
        }
        events.extend(seen);
        written.extend(sent);
    }
    (events, written)
}

/// Before Codex has said its version, nobody knows which evidence counts. Everything that
/// a recording has, and the same without a thread's ID, comes here before that answer.
#[test]
fn rig_auth_003_nothing_counts_as_tested_before_codex_has_said_its_version() {
    for host in [TESTED_HOST, "windows-x86_64"] {
        for (name, trace) in traces() {
            let mut codex = codex();
            codex.host = host.into();
            let open = OpenSession {
                cwd: "/work".into(),
                resume: None,
                approvals: ApprovalPosture::AskFirst,
                trusted_workspace: false,
            };
            let mut connection = work::connect(&codex, RunId(1), &open);
            assert_eq!(codex.capabilities().host, host);
            connection.start(&mut Vec::new());
            for line in trace.lines() {
                let line: Value = serde_json::from_str(line).expect("JSON");
                let message = &line["provider"];
                if message.is_null() || message["result"]["userAgent"].is_string() {
                    continue;
                }
                let mut unnamed = message.clone();
                if let Some(params) = unnamed["params"].as_object_mut() {
                    params.remove("threadId");
                }
                for message in [message, &unnamed] {
                    // Taken as the answer to `initialize` otherwise, which it is not.
                    if message["id"] == 1 && message.get("method").is_none() {
                        continue;
                    }
                    for event in feed_exactly(&mut *connection, message).0 {
                        let says = matches!(
                            event,
                            Body::SessionReady { .. }
                                | Body::LimitsChanged { .. }
                                | Body::CapabilitiesChanged { .. }
                                | Body::RequestOpened(_)
                                | Body::ItemEnded {
                                    end: ItemEnd::NotRun,
                                    ..
                                }
                        );
                        assert!(!says, "{name} on {host}: {event:?}");
                    }
                    let record = connection.capabilities();
                    assert_eq!(record.host, host, "{name}");
                    assert!(!record.is_fully_observed(), "{name}");
                    let support = record.support_by_capability();
                    assert!(support.values().all(|s| *s != Support::Supported), "{name}");
                    for limit in [
                        zrig_provider::Limit::Sandbox,
                        zrig_provider::Limit::Approver,
                        zrig_provider::Limit::FileChange,
                    ] {
                        assert!(!record.holds(limit), "{name}: {limit:?}");
                    }
                }
            }
        }
    }
}

/// Only the question about the person's MCP servers is answered and left out.
fn feed_exactly(connection: &mut dyn Connection, message: &Value) -> (Vec<Body>, Vec<Value>) {
    let (mut events, mut written) = feed_only(connection, message);
    if written.last().is_some_and(is_servers_check) {
        written.pop();
        let (more, sent) = feed_only(connection, &servers_off(&[]));
        events.extend(more);
        written.extend(sent);
    }
    (events, written)
}

fn feed_only(connection: &mut dyn Connection, message: &Value) -> (Vec<Body>, Vec<Value>) {
    let mut out = Vec::new();
    connection.receive(Input::Stdout(format!("{message}\n").into_bytes()), &mut out);
    split(out)
}

fn is_settings_check(message: &Value) -> bool {
    let method = message["method"].as_str().unwrap_or_default();
    ["config/read", "experimentalFeature/list"].contains(&method)
}

fn is_servers_check(message: &Value) -> bool {
    message["method"] == json!("mcpServerStatus/list")
}

fn is_sandbox_check(message: &Value) -> bool {
    message["method"] == json!("command/exec")
}

fn sandbox_check(result: Value) -> Value {
    json!({"id": "sandbox-check", "result": result})
}

fn split(out: Vec<Output>) -> (Vec<Body>, Vec<Value>) {
    let mut events = Vec::new();
    let mut written = Vec::new();
    for output in out {
        match output {
            Output::Event(event) => events.push(event.body),
            Output::Write(bytes) => written.push(serde_json::from_slice(&bytes).expect("JSON")),
            Output::CloseInput | Output::CallbackReply { .. } => {}
        }
    }
    (events, written)
}

fn operate(
    connection: &mut dyn Connection,
    op: &str,
    operation: Operation,
) -> (Vec<Body>, Vec<Value>) {
    let mut out = Vec::new();
    connection.operate(op.into(), operation, &mut out);
    split(out)
}

/// A session with one running turn, asking first in a writable workspace.
fn running(run: u64, version: &str) -> Box<dyn Connection> {
    running_as(
        run,
        version,
        ApprovalPosture::AskFirst,
        "untrusted",
        "workspaceWrite",
    )
}

fn running_as(
    run: u64,
    version: &str,
    approvals: ApprovalPosture,
    policy: &str,
    sandbox: &str,
) -> Box<dyn Connection> {
    let mut connection = connect(run, None, approvals);
    connection.start(&mut Vec::new());
    let turn = json!({"method": "turn/started",
        "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}});
    let command = json!({"method": "item/started", "params": {"threadId": "thread-1",
        "turnId": "turn-1", "item": {"id": "command-1", "type": "commandExecution",
            "command": "make"}}});
    let messages = [
        json!({"id": 1, "result": {"userAgent": format!("zrig/{version} (test)")}}),
        opened(policy, sandbox),
        turn,
        command,
    ];
    feed(&mut *connection, &messages);
    connection
}

fn opened(policy: &str, sandbox: &str) -> Value {
    let mut reply = json!({"id": 3, "result": {"thread": {"id": "thread-1"},
        "approvalPolicy": policy, "sandbox": {"type": sandbox, "networkAccess": false},
        "approvalsReviewer": "user", "cwd": "/work"}});
    if (policy, sandbox) == agreed(ApprovalPosture::AskToEdit) {
        reply["result"]["activePermissionProfile"] = json!({"id": "zrig-reads"});
    }
    reply
}

/// What the adapter says when it knows that a request stays in the sandbox.
fn within() -> Access {
    Access::Within(Basis::ProbedCase(Probed {
        provider_version: TESTED_VERSION.into(),
        host: TESTED_HOST.into(),
    }))
}

/// What the adapter says about one command request.
fn access(connection: &mut dyn Connection, extra: Value) -> Access {
    let (events, _) = feed(connection, &[approval(json!(0), extra)]);
    match events.last() {
        Some(Body::RequestOpened(request)) => request.approval().expect("approval").access.clone(),
        other => panic!("{other:?}"),
    }
}

fn approval(rpc_id: Value, extra: Value) -> Value {
    let mut params = json!({"threadId": "thread-1", "turnId": "turn-1", "itemId": "command-1",
        "command": "make", "cwd": "/work"});
    params
        .as_object_mut()
        .expect("object")
        .extend(extra.as_object().expect("object").clone());
    json!({"id": rpc_id, "method": "item/commandExecution/requestApproval", "params": params})
}

fn choose(request: &str, choice: &str) -> Operation {
    Operation::Answer {
        request: request.into(),
        answer: Answer::Choice(ChoiceId::from(choice)),
    }
}

#[test]
fn a_decision_for_a_dead_run_does_not_reach_the_next_one() {
    // Codex numbers requests from 0 in every process.
    let mut first = running(1, TESTED_VERSION);
    feed(&mut *first, &[approval(json!(0), json!({}))]);
    let mut second = running(2, TESTED_VERSION);
    feed(&mut *second, &[approval(json!(0), json!({}))]);

    let (events, written) = operate(&mut *second, "late", choose("1-1", "c0"));
    assert!(matches!(
        events[..],
        [Body::OpRejected {
            reason: Rejection::RequestNotPending,
            ..
        }]
    ));
    assert_eq!(written, [] as [Value; 0]);
}

#[test]
fn interleaved_requests_keep_their_own_answers() {
    let mut connection = running(1, TESTED_VERSION);
    feed(
        &mut *connection,
        &[
            approval(json!(0), json!({})),
            approval(json!("0"), json!({})),
        ],
    );
    let (_, text_id) = operate(&mut *connection, "a", choose("1-2", "c2"));
    let (_, number_id) = operate(&mut *connection, "b", choose("1-1", "c0"));
    assert_eq!(
        text_id,
        [json!({"id": "0", "result": {"decision": "decline"}})]
    );
    assert_eq!(
        number_id,
        [json!({"id": 0, "result": {"decision": "accept"}})]
    );

    let resolved = json!({"method": "serverRequest/resolved",
        "params": {"threadId": "thread-1", "requestId": "0"}});
    let (events, _) = feed(&mut *connection, &[resolved]);
    assert_eq!(
        events,
        [
            Body::OpSent { op: "a".into() },
            Body::RequestClosed {
                request: "1-2".into(),
                close: RequestClose::AfterAnswer
            }
        ]
    );
}

#[test]
fn an_unexpected_exit_closes_everything_and_names_the_cut_line() {
    let mut connection = running(1, TESTED_VERSION);
    feed(&mut *connection, &[approval(json!(0), json!({}))]);
    operate(&mut *connection, "answer", choose("1-1", "c0"));
    operate(
        &mut *connection,
        "stop",
        Operation::Interrupt {
            turn: "turn-1".into(),
        },
    );

    let mut out = Vec::new();
    connection.receive(Input::Stdout(b"{\"method\":\"turn/comp".to_vec()), &mut out);
    connection.receive(Input::Exited(Exit { code: None }), &mut out);
    let (events, _) = split(out);
    let names: Vec<_> = events
        .iter()
        .map(|event| serde_json::to_value(event).expect("event")["type"].clone())
        .collect();
    let expected = [
        "malformed",
        "op_unresolved",
        "op_unresolved",
        "request_closed",
        "item_ended",
        "turn_ended",
        "run_ended",
    ];
    assert_eq!(names, expected);
    let (after, _) = operate(
        &mut *connection,
        "more",
        Operation::Submit { text: "x".into() },
    );
    assert!(matches!(
        after[..],
        [Body::OpRejected {
            reason: Rejection::NotReady,
            ..
        }]
    ));
}

/// Codex answers a message a moment before its turn begins, and refuses an interrupt until
/// then. The session offers one as soon as it knows the turn.
#[test]
fn rig_cmd_003_an_interrupt_waits_until_its_turn_has_begun() {
    let stop = |turn: &str| Operation::Interrupt { turn: turn.into() };
    let about = |method: &str, status: &str| {
        json!({"method": method, "params": {"threadId": "thread-1",
            "turn": {"id": "turn-2", "status": status}}})
    };
    let refused = |events: &[Body], ops: &[&str]| {
        let not_active = |body: &Body| match body {
            Body::OpRejected { op, reason, .. } => {
                assert_eq!(*reason, Rejection::TurnNotActive);
                Some(op.0.clone())
            }
            _ => None,
        };
        let found: Vec<_> = events.iter().filter_map(not_active).collect();
        assert_eq!(found, ops, "{events:?}");
    };
    // Codex has named the turn, and it has not begun. Two people want to stop it.
    let named = || {
        let mut connection = running(1, TESTED_VERSION);
        feed(
            &mut *connection,
            &[json!({"method": "turn/completed",
            "params": {"threadId": "thread-1", "turn": {"id": "turn-1", "status": "completed"}}})],
        );
        let text = "hello".into();
        let (_, written) = operate(&mut *connection, "say", Operation::Submit { text });
        let (early, _) = operate(&mut *connection, "too early", stop("turn-2"));
        refused(&early, &["too early"]);
        let answer = json!({"id": written[0]["id"], "result": {"turn": {"id": "turn-2"}}});
        feed(&mut *connection, &[answer]);
        for op in ["one", "two"] {
            let nothing = operate(&mut *connection, op, stop("turn-2"));
            assert_eq!(nothing, (vec![], vec![]));
        }
        let (other, _) = operate(&mut *connection, "other", stop("turn-1"));
        refused(&other, &["other"]);
        connection
    };

    let mut connection = named();
    let (events, written) = feed(&mut *connection, &[about("turn/started", "inProgress")]);
    let turn = "turn-2".into();
    assert_eq!(events, [Body::TurnStarted { turn }]);
    let sent: Vec<_> = written
        .iter()
        .map(|m| (&m["method"], &m["params"]))
        .collect();
    let interrupt = (
        &json!("turn/interrupt"),
        &json!({"threadId": "thread-1", "turnId": "turn-2"}),
    );
    assert_eq!(sent, [interrupt, interrupt]);
    let replies: Vec<_> = written
        .iter()
        .map(|m| json!({"id": m["id"], "result": {}}))
        .collect();
    let (events, _) = feed(&mut *connection, &replies);
    let taken = |op: &str| Body::OpAcknowledged {
        op: op.into(),
        turn: None,
    };
    assert_eq!(events, [taken("one"), taken("two")]);

    // The turn ends without a beginning, the session closes, or Codex exits.
    let mut connection = named();
    let (events, written) = feed(&mut *connection, &[about("turn/completed", "failed")]);
    refused(&events, &["one", "two"]);
    assert!(written.is_empty(), "{written:?}");
    let (events, _) = operate(&mut *connection, "late", stop("turn-2"));
    refused(&events, &["late"]);

    // Codex's answer comes only after that end. Nothing is left to wait for.
    let mut connection = running(1, TESTED_VERSION);
    let text = "hello".into();
    let (_, written) = operate(&mut *connection, "say", Operation::Submit { text });
    let answer = json!({"id": written[0]["id"], "result": {"turn": {"id": "turn-2"}}});
    feed(
        &mut *connection,
        &[about("turn/completed", "failed"), answer],
    );
    let (events, _) = operate(&mut *connection, "late", stop("turn-2"));
    refused(&events, &["late"]);

    let mut connection = named();
    let (events, _) = operate(&mut *connection, "close", Operation::Shutdown);
    refused(&events, &["one", "two"]);
    let (events, written) = feed(&mut *connection, &[about("turn/started", "inProgress")]);
    refused(&events, &[]);
    assert!(written.is_empty(), "{written:?}");

    let mut connection = named();
    let mut out = Vec::new();
    connection.receive(Input::Exited(Exit { code: None }), &mut out);
    refused(&split(out).0, &["one", "two"]);
}

#[test]
fn input_before_the_session_opens_is_held_then_sent_once() {
    let mut connection = connect(1, None, ApprovalPosture::AskFirst);
    connection.start(&mut Vec::new());
    let submit = || Operation::Submit {
        text: "hello".into(),
    };
    assert_eq!(
        operate(&mut *connection, "early", submit()),
        (vec![], vec![])
    );
    let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
    let (_, written) = feed(&mut *connection, &[agent]);
    assert!(
        written
            .iter()
            .all(|message| message["method"] != json!("turn/start"))
    );
    let ready = opened("untrusted", "workspaceWrite");
    let (_, written) = feed(&mut *connection, &[ready]);
    assert_eq!(written.len(), 1);
    assert_eq!(written[0]["params"]["input"][0]["text"], json!("hello"));

    // Exit first: the input was never sent, which is not the same as unresolved.
    let mut connection = connect(2, None, ApprovalPosture::AskFirst);
    connection.start(&mut Vec::new());
    operate(&mut *connection, "early", submit());
    let mut out = Vec::new();
    connection.receive(Input::Exited(Exit { code: Some(1) }), &mut out);
    let (events, _) = split(out);
    assert!(
        matches!(
            events[..],
            [
                Body::OpRejected { .. },
                Body::RunEnded {
                    resumable: None,
                    ..
                }
            ]
        ),
        "{events:?}"
    );
}

#[test]
fn shutdown_withdraws_open_requests_before_closing_input() {
    let mut connection = running(1, TESTED_VERSION);
    feed(&mut *connection, &[approval(json!(0), json!({}))]);
    let mut out = Vec::new();
    connection.operate("stop".into(), Operation::Shutdown, &mut out);
    let withdrawal = b"{\"id\":0,\"result\":{\"decision\":\"cancel\"}}\n".to_vec();
    assert_eq!(out[..2], [Output::Write(withdrawal), Output::CloseInput]);

    let (events, written) = operate(&mut *connection, "late", choose("1-1", "c0"));
    assert!(matches!(
        events[..],
        [Body::OpRejected {
            reason: Rejection::NotReady,
            ..
        }]
    ));
    assert_eq!(written, [] as [Value; 0]);
}

#[test]
fn a_withdrawal_is_sent_once_and_only_while_the_request_is_open() {
    let mut connection = running(1, TESTED_VERSION);
    let withdraw = || Operation::Withdraw {
        request: "1-1".into(),
    };
    let rejected = |events: &[Body]| {
        matches!(
            events,
            [Body::OpRejected {
                reason: Rejection::RequestNotPending,
                ..
            }]
        )
    };
    feed(&mut *connection, &[approval(json!(0), json!({}))]);
    let (events, written) = operate(&mut *connection, "first", withdraw());
    assert_eq!(events, []);
    assert_eq!(
        written,
        [json!({"id": 0, "result": {"decision": "decline"}})]
    );
    for (op, late) in [("again", withdraw()), ("late", choose("1-1", "c0"))] {
        let (events, written) = operate(&mut *connection, op, late);
        assert!(rejected(&events) && written.is_empty(), "{events:?}");
    }

    let resolved = json!({"method": "serverRequest/resolved",
        "params": {"threadId": "thread-1", "requestId": 0}});
    let (events, _) = feed(&mut *connection, &[resolved]);
    let closed = Body::RequestClosed {
        request: "1-1".into(),
        close: RequestClose::WithoutAnswer,
    };
    assert_eq!(events, [Body::OpSent { op: "first".into() }, closed]);
    let (events, written) = operate(&mut *connection, "closed", withdraw());
    assert!(rejected(&events) && written.is_empty(), "{events:?}");
}

#[test]
fn rig_auth_003_a_choice_that_adds_a_rule_is_never_offered() {
    // A rule lets later commands out of the sandbox without a request.
    let command = json!({"acceptWithExecpolicyAmendment":
        {"execpolicy_amendment": ["touch"]}});
    let network = json!({"applyNetworkPolicyAmendment":
        {"network_policy_amendment": {"host": "example.com", "action": "allow"}}});
    for rule in [command, network] {
        let mut connection = running(1, TESTED_VERSION);
        let offered = json!({"availableDecisions": [rule, "accept", "cancel"]});
        let (events, _) = feed(&mut *connection, &[approval(json!(0), offered)]);
        let Some(Body::RequestOpened(request)) = events.last() else {
            panic!("{events:?}")
        };
        let approval = request.approval().expect("approval");
        assert!(approval.choices.iter().all(|c| c.scope == Scope::Once));
        let allowing: Vec<_> = approval.choices.iter().filter(|c| c.allows).collect();
        assert_eq!(allowing.len(), 1, "{rule}");

        // What is sent for it is the plain answer, without a rule.
        let answer = Operation::Answer {
            request: request.id.clone(),
            answer: Answer::Choice(allowing[0].id.clone()),
        };
        let (_, written) = operate(&mut *connection, "allow", answer);
        assert_eq!(
            written,
            [json!({"id": 0, "result": {"decision": "accept"}})]
        );
    }
}

#[test]
fn rig_auth_003_an_active_sandbox_comes_with_a_note_about_the_users_rules() {
    use ApprovalPosture::{AskFirst, ProviderDefault};
    for (version, posture, sandbox, noted) in [
        (TESTED_VERSION, AskFirst, "workspaceWrite", true),
        (TESTED_VERSION, ProviderDefault, "readOnly", true),
        (TESTED_VERSION, ProviderDefault, "dangerFullAccess", false),
        ("0.180.0", AskFirst, "workspaceWrite", false),
    ] {
        let mut connection = connect(1, None, posture);
        connection.start(&mut Vec::new());
        let agent = json!({"id": 1, "result": {"userAgent": format!("zrig/{version}")}});
        let (events, _) = feed(&mut *connection, &[agent, opened("untrusted", sandbox)]);
        let note = |body: &Body| {
            matches!(body, Body::Notice { level: Level::Info, message }
                if message.contains("Your own Codex rules and hooks"))
        };
        assert_eq!(events.iter().any(note), noted, "{version} {sandbox}");
    }
}

#[test]
fn lasting_choices_are_not_offered() {
    let mut connection = running(1, TESTED_VERSION);
    let rule = json!({"acceptWithExecpolicyAmendment": {"execpolicy_amendment": ["rm"]}});
    let offered = json!({"availableDecisions": ["accept", "acceptForSession", rule]});
    let (events, _) = feed(&mut *connection, &[approval(json!(0), offered)]);
    let [
        Body::Unrecognized { .. },
        Body::Unrecognized { label },
        Body::RequestOpened(request),
    ] = &events[..]
    else {
        panic!("{events:?}")
    };
    // The label names the choice and leaves out the command.
    assert_eq!(
        label,
        "approval choice not offered: acceptWithExecpolicyAmendment"
    );
    let labels: Vec<_> = request
        .approval()
        .expect("approval")
        .choices
        .iter()
        .map(|choice| choice.label.as_str())
        .collect();
    assert_eq!(labels, ["Allow once", "Deny"]);
}

#[test]
fn unknown_and_broken_input_is_reported_and_the_session_continues() {
    let mut connection = running(1, TESTED_VERSION);
    let mut out = Vec::new();
    connection.receive(Input::Stdout(b"not json\n".to_vec()), &mut out);
    let (broken, _) = split(out);
    assert!(matches!(broken[..], [Body::Malformed { .. }]));

    let done = json!({"method": "turn/completed", "params": {"threadId": "thread-1",
        "turn": {"id": "turn-1", "status": "completed"}}});
    let (events, _) = feed(
        &mut *connection,
        &[
            json!({"method": "future/thing", "params": {}}),
            done.clone(),
            done,
        ],
    );
    assert!(
        matches!(
            events[..],
            [
                Body::Unrecognized { .. },
                Body::TurnEnded { .. },
                Body::Malformed { .. }
            ]
        ),
        "{events:?}"
    );
}

#[test]
fn what_cannot_be_shown_in_full_is_refused() {
    let mut connection = running(1, TESTED_VERSION);
    let file = json!({"id": 5, "method": "item/fileChange/requestApproval", "params":
        {"threadId": "thread-1", "turnId": "turn-1", "itemId": "never-seen"}});
    let question = json!({"id": 6, "method": "item/tool/requestUserInput", "params":
        {"threadId": "thread-1", "turnId": "turn-1", "itemId": "item-1", "questions": []}});
    let mut other = approval(json!(7), json!({}));
    other["params"]["threadId"] = json!("thread-2");
    let (events, written) = feed(&mut *connection, &[file, question, other]);
    assert!(
        matches!(
            events[..],
            [
                Body::Unrecognized { .. },
                Body::Unrecognized { .. },
                Body::Notice { .. }
            ]
        ),
        "{events:?}"
    );
    assert_eq!(written.len(), 3);
    assert!(
        written
            .iter()
            .all(|message| message["error"]["code"] == json!(-32601))
    );
}

/// Whatever an agent does and asks, the person reads one sentence about it in a turn.
#[test]
fn rig_auth_003_another_conversation_is_refused_and_mentioned_once_a_turn() {
    let mut connection = running(1, TESTED_VERSION);
    let of_another = |method: &str, turn: &str| {
        json!({"method": method, "params": {"threadId": "thread-2", "turnId": turn,
            "turn": {"id": turn, "status": "completed"},
            "item": {"id": "item-9", "type": "commandExecution"}}})
    };
    let mut asks = approval(json!(7), json!({}));
    asks["params"]["threadId"] = json!("thread-2");
    let mut asks_again = asks.clone();
    asks_again["id"] = json!(8);
    let all = [
        of_another("turn/started", "turn-9"),
        of_another("item/started", "turn-9"),
        asks,
        asks_again,
        of_another("item/completed", "turn-9"),
        of_another("turn/completed", "turn-9"),
    ];
    let mentioned = |events: &[Body]| {
        let [Body::Notice { level, message }] = events else {
            panic!("{events:?}");
        };
        assert_eq!(*level, Level::Warning);
        assert!(message.contains("zrig refuses that"), "{message}");
    };
    let (events, written) = feed(&mut *connection, &all);
    mentioned(&events);
    let refused: Vec<_> = written.iter().map(|message| &message["id"]).collect();
    assert_eq!(refused, [7, 8]);
    assert!(written.iter().all(|m| m["error"]["code"] == -32601));

    let ours = |method: &str, turn: &str| {
        json!({"method": method, "params": {"threadId": "thread-1",
            "turn": {"id": turn, "status": "completed"}}})
    };
    let next = [
        ours("turn/completed", "turn-1"),
        ours("turn/started", "turn-2"),
    ];
    let (events, _) = feed(&mut *connection, &next);
    assert!(
        matches!(
            events[..],
            [Body::TurnEnded { .. }, Body::TurnStarted { .. }]
        ),
        "{events:?}"
    );
    let (events, _) = feed(&mut *connection, &all[..2]);
    mentioned(&events);
}

/// An agent's requests can't be shown, so a session that asks first has no agents.
#[test]
fn rig_auth_003_a_session_that_asks_first_turns_agents_off() {
    for resume in [None, Some("thread-1")] {
        for (approvals, agents) in [
            (ApprovalPosture::AskFirst, json!({"enabled": false})),
            (ApprovalPosture::ProviderDefault, Value::Null),
        ] {
            let mut connection = connect(1, resume, approvals);
            connection.start(&mut Vec::new());
            let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
            let (_, written) = feed(&mut *connection, &[agent]);
            let open = written.last().expect("a thread is opened");
            assert_eq!(open["params"]["config"]["agents"], agents, "{open}");
        }
    }
}

/// Whatever the person's own configuration allows, and also when a session goes on.
#[test]
fn rig_auth_003_every_session_has_the_network_switched_off() {
    for approvals in every_mode() {
        for resume in [None, Some("thread-1")] {
            let mut connection = connect(1, resume, approvals);
            connection.start(&mut Vec::new());
            let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
            let (_, written) = feed(&mut *connection, &[agent]);
            let open = written.last().expect("a thread is opened");
            let config = &open["params"]["config"];
            // Codex takes the one or the other. What the second one stands for is on its
            // command line.
            if approvals == ApprovalPosture::AskToEdit {
                assert_eq!(config["sandbox_workspace_write"], Value::Null, "{open}");
                assert_eq!(config["default_permissions"], "zrig-reads", "{open}");
                let open = OpenSession {
                    cwd: "/work".into(),
                    resume: resume.map(ProviderSessionId::from),
                    approvals,
                    trusted_workspace: false,
                };
                let args = codex().launch(&open, None).expect("a program").args;
                let named = args.last().and_then(|arg| arg.to_str()).expect("UTF-8");
                let off =
                    r#"permissions.zrig-reads={extends=":read-only",network={enabled=false},"#;
                assert!(named.starts_with(off), "{named}");
            } else {
                let network = &config["sandbox_workspace_write"];
                assert_eq!(*network, json!({"network_access": false}), "{open}");
            }
        }
    }
}

#[test]
fn a_choice_with_an_unknown_meaning_is_not_offered() {
    let mut connection = running(1, TESTED_VERSION);
    let decisions = json!({"availableDecisions": ["accept", "acceptForever", {"new": {}}]});
    let (events, _) = feed(&mut *connection, &[approval(json!(0), decisions)]);
    let Some(Body::RequestOpened(request)) = events.last() else {
        panic!("{events:?}")
    };
    // The known one, and the refusal the adapter always adds.
    assert_eq!(request.approval().expect("approval").choices.len(), 2);
    assert!(
        request
            .approval()
            .expect("approval")
            .refusal()
            .is_some_and(|refusal| !refusal.ends_turn)
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Body::Unrecognized { .. }))
            .count(),
        2
    );
}

#[test]
fn rig_auth_003_a_command_is_never_known_to_stay_in_the_sandbox() {
    // Codex sent exactly this for a command in the sandbox, and for one that then
    // wrote outside it.
    let same = json!({"kind": "command", "environmentId": "local", "startedAtMs": 1,
        "commandActions": [{"type": "unknown", "command": "echo hi > /outside"}],
        "proposedExecpolicyAmendment": ["/bin/sh", "-lc", "echo hi > /outside"]});
    for extra in [same, json!({}), json!({"kind": "humanCommand"})] {
        let label = extra.to_string();
        let found = access(&mut *running(1, TESTED_VERSION), extra);
        assert_eq!(found, Access::Unknown, "{label}");
    }
    let network = json!({"networkApprovalContext": {"host": "example.com"}});
    let found = access(&mut *running(1, TESTED_VERSION), network);
    assert_eq!(found, Access::Expands);
}

/// Recorded with a stand-in for the model, which asked to leave the sandbox in
/// one of the two and gave no reason.
#[test]
fn rig_auth_003_two_requests_that_look_the_same_are_both_unknown() {
    let recorded = |name: &str| -> Vec<Value> {
        let trace = fs::read_to_string(fixtures().join(name)).expect("a trace");
        let lines = trace
            .lines()
            .map(|line| serde_json::from_str(line).expect("JSON"));
        lines.collect()
    };
    let plain = recorded("stand-in-plain.jsonl");
    let escalated = recorded("stand-in-escalated.jsonl");
    let method = |line: &Value| line["provider"]["method"].clone();
    let exit = |line: &Value| line["provider"]["params"]["item"]["exitCode"].clone();
    let asked = |line: &Value| method(line) == "item/commandExecution/requestApproval";
    assert!(plain.iter().any(asked));

    // Only the result differs, once the command has run.
    assert_eq!(plain.len(), escalated.len());
    let differs = |(a, b): &(&Value, &Value)| a != b;
    let different: Vec<_> = plain.iter().zip(&escalated).filter(differs).collect();
    let [(inside, outside)] = different[..] else {
        panic!("{different:?}")
    };
    assert_eq!(method(inside), "item/completed");
    assert_eq!((exit(inside), exit(outside)), (json!(1), json!(0)));

    for name in ["stand-in-plain", "stand-in-escalated"] {
        let opened: Vec<_> = recorded(&format!("{name}.events.jsonl"))
            .into_iter()
            .filter(|event| event["type"] == "request_opened")
            .collect();
        assert_eq!(opened.len(), 1, "{name}");
        assert_eq!(opened[0]["ask"]["approval"]["access"], "unknown", "{name}");
    }
}

#[test]
fn only_a_plain_file_change_in_a_probed_setup_stays_in_the_sandbox() {
    use ApprovalPosture::{AskFirst, ProviderDefault};
    let ask = |version, posture, policy, sandbox, extra: Value| {
        let mut request = file_request();
        for (key, value) in extra.as_object().expect("an object") {
            request["params"][key] = value.clone();
        }
        let change = json!([{"path": "/work/a", "kind": {"type": "add"}, "diff": "x"}]);
        let mut connection = running_as(1, version, posture, policy, sandbox);
        let (events, _) = feed(&mut *connection, &[file_item(change), request]);
        match events.last() {
            Some(Body::RequestOpened(request)) => {
                request.approval().expect("approval").access.clone()
            }
            other => panic!("{other:?}"),
        }
    };
    let (writable, none) = ("workspaceWrite", || json!({}));
    let known = ask(TESTED_VERSION, AskFirst, "untrusted", writable, none());
    assert_eq!(known, within());

    // Each of these differs from the known case in one way.
    let full = "dangerFullAccess";
    for (version, posture, policy, sandbox, extra) in [
        ("0.180.0", AskFirst, "untrusted", writable, none()),
        (
            TESTED_VERSION,
            ProviderDefault,
            "on-request",
            writable,
            none(),
        ),
        (TESTED_VERSION, ProviderDefault, "untrusted", full, none()),
        (
            TESTED_VERSION,
            ProviderDefault,
            "untrusted",
            "readOnly",
            none(),
        ),
        (
            TESTED_VERSION,
            AskFirst,
            "untrusted",
            writable,
            json!({"reason": "Why not?"}),
        ),
        (
            TESTED_VERSION,
            AskFirst,
            "untrusted",
            writable,
            json!({"newField": true}),
        ),
    ] {
        let label = format!("{version} {policy} {sandbox} {extra}");
        let found = ask(version, posture, policy, sandbox, extra);
        assert_eq!(found, Access::Unknown, "{label}");
    }
    let grant = json!({"grantRoot": "/elsewhere"});
    let found = ask(TESTED_VERSION, AskFirst, "untrusted", writable, grant);
    assert_eq!(found, Access::Expands);
}

#[test]
fn a_sandbox_retry_without_its_marker_is_never_called_safe() {
    let retry =
        |id: Value| json!({"approvalId": id, "reason": "command failed; retry without sandbox?"});
    let mut connection = running(1, TESTED_VERSION);
    assert_eq!(
        access(&mut *connection, retry(json!("sandbox-retry:synthetic"))),
        Access::Expands
    );
    // Codex renames the prefix, drops the ID, or drops the reason as well.
    for changed in [
        retry(json!("retry:synthetic")),
        retry(Value::Null),
        json!({"approvalId": "retry:synthetic"}),
    ] {
        let label = changed.to_string();
        assert_eq!(
            access(&mut *running(1, TESTED_VERSION), changed),
            Access::Unknown,
            "{label}"
        );
    }
}

#[test]
fn a_file_change_outside_the_workspace_is_unknown() {
    for (path, expected) in [
        ("/work/src/main.rs", within()),
        ("/elsewhere/main.rs", Access::Unknown),
        ("/work/../elsewhere", Access::Unknown),
        ("/workspace/main.rs", Access::Unknown),
        ("/work/.git/config", Access::Unknown),
        ("relative.rs", Access::Unknown),
    ] {
        let mut connection = running(1, TESTED_VERSION);
        let item = json!({"method": "item/started", "params": {"threadId": "thread-1",
            "turnId": "turn-1", "item": {"id": "item-1", "type": "fileChange", "changes":
                [{"path": path, "kind": {"type": "add"}, "diff": "x"}]}}});
        let request = json!({"id": 0, "method": "item/fileChange/requestApproval", "params":
            {"threadId": "thread-1", "turnId": "turn-1", "itemId": "item-1"}});
        let (events, _) = feed(&mut *connection, &[item, request]);
        let Some(Body::RequestOpened(request)) = events.last() else {
            panic!("{events:?}")
        };
        assert_eq!(
            request.approval().expect("approval").access,
            expected,
            "{path}"
        );
    }
}

#[test]
fn a_session_that_will_not_ask_first_does_not_open() {
    // The user's own configuration can override what the adapter asked for.
    for (policy, sandbox) in [
        ("never", "workspaceWrite"),
        ("untrusted", "dangerFullAccess"),
    ] {
        let mut connection = connect(1, None, ApprovalPosture::AskFirst);
        connection.start(&mut Vec::new());
        operate(
            &mut *connection,
            "early",
            Operation::Submit {
                text: "hello".into(),
            },
        );
        let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
        let (events, written) = feed(&mut *connection, &[agent, opened(policy, sandbox)]);
        assert!(
            matches!(events[..], [Body::Notice { .. }, Body::OpRejected { .. }]),
            "{events:?}"
        );
        assert!(
            written
                .iter()
                .all(|message| message["method"] != json!("turn/start"))
        );
    }
}

#[test]
fn rig_auth_003_a_read_only_sandbox_is_named_as_the_reason_for_closing() {
    let asks = "did not agree to ask";
    let limits = "did not agree to the sandbox";
    for (host, policy, sandbox, expected) in [
        (
            "windows-x86_64",
            "untrusted",
            "readOnly",
            "choose a Windows sandbox",
        ),
        (
            TESTED_HOST,
            "untrusted",
            "readOnly",
            "offered only a read-only sandbox",
        ),
        ("windows-x86_64", "never", "readOnly", asks),
        ("windows-x86_64", "untrusted", "dangerFullAccess", limits),
        (TESTED_HOST, "untrusted", "dangerFullAccess", limits),
        (TESTED_HOST, "never", "dangerFullAccess", asks),
        ("windows-x86_64", "never", "workspaceWrite", asks),
    ] {
        let open = OpenSession {
            cwd: "/work".into(),
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let mut codex = codex();
        codex.host = host.into();
        let mut connection = work::connect(&codex, RunId(1), &open);
        connection.start(&mut Vec::new());
        let agent = json!({"id": 1, "result": {"userAgent": format!("zrig/{TESTED_VERSION}")}});
        feed(&mut *connection, &[agent]);
        let mut out = Vec::new();
        let reply = format!("{}\n", opened(policy, sandbox));
        connection.receive(Input::Stdout(reply.into_bytes()), &mut out);
        assert!(matches!(out.last(), Some(Output::CloseInput)), "stays open");
        let (events, written) = split(out);
        let [Body::Notice { message, .. }] = &events[..] else {
            panic!("{events:?}")
        };
        assert!(
            message.contains(expected),
            "{host} {policy} {sandbox}: {message}"
        );
        assert!(written.is_empty(), "{written:?}");
    }
}

#[test]
fn rig_prv_001_every_capability_is_stated_and_evidence_is_per_version() {
    let record = codex().capabilities();
    assert_eq!(record.unstated(), []);
    // Otherwise the views would call every place untested. It happens when each place
    // has something that no other one has.
    let hosts: Vec<_> = record.fully_observed().map(|on| on.host.as_str()).collect();
    assert_eq!(hosts, TESTED_HOSTS);
    assert_eq!(*running(1, TESTED_VERSION).capabilities(), record);

    let other = running(1, "0.180.0");
    assert_eq!(other.capabilities().provider_version, "0.180.0");
    assert!(
        other
            .capabilities()
            .entries
            .values()
            .all(|entry| entry.support == Support::Unknown)
    );
}

#[test]
fn account_details_never_leave_the_adapter() {
    let mut connection = running(1, TESTED_VERSION);
    let reply = json!({"id": 2, "result": {"requiresOpenaiAuth": true, "userId": "user-secret",
        "account": {"type": "chatgpt", "email": "person@example.com", "planType": "pro"}}});
    let (events, _) = feed(&mut *connection, &[reply]);
    assert_eq!(
        serde_json::to_string(&events).expect("events"),
        r#"[{"type":"sign_in","state":"signed_in"}]"#
    );
}

#[test]
fn an_unprobed_version_is_named_to_the_user() {
    let mut connection = connect(1, None, ApprovalPosture::AskFirst);
    connection.start(&mut Vec::new());
    let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.180.0 (test)"}});
    let (events, _) = feed(&mut *connection, &[agent]);
    let [Body::Notice { message, .. }] = &events[..] else {
        panic!("{events:?}")
    };
    assert!(
        message.contains("Codex 0.180.0 on linux-aarch64"),
        "{message}"
    );
    assert!(
        message.contains("Checked: 0.179.0 on linux-aarch64"),
        "{message}"
    );
    let record = connection.capabilities();
    assert_eq!(
        (record.provider_version.as_str(), record.is_fully_observed()),
        ("0.180.0", false)
    );
}

#[test]
fn each_token_is_counted_once_and_in_its_own_run() {
    let mut connection = running(1, TESTED_VERSION);
    let update = |turn: &str, total: u64| {
        json!({"method": "thread/tokenUsage/updated", "params": {"threadId": "thread-1",
            "turnId": turn, "tokenUsage": {"total": {"totalTokens": total},
                "last": {"inputTokens": 90, "cachedInputTokens": 80, "outputTokens": 10}}}})
    };
    let messages = [
        update("a turn of the last run", 500),
        update("turn-1", 600),
        update("turn-1", 600),
        update("turn-1", 700),
    ];
    let (events, _) = feed(&mut *connection, &messages);
    let one = Body::Usage {
        turn: "turn-1".into(),
        input_tokens: Some(90),
        cached_input_tokens: Some(80),
        output_tokens: Some(10),
        estimated_cost_usd_micros: None,
        partial: true,
    };
    assert_eq!(events, [one.clone(), one]);
}

#[test]
fn the_sandbox_is_active_only_where_it_was_probed() {
    for (version, sandbox, expected) in [
        (TESTED_VERSION, "workspaceWrite", Sandbox::Active),
        (TESTED_VERSION, "readOnly", Sandbox::Active),
        (TESTED_VERSION, "dangerFullAccess", Sandbox::Unknown),
        ("0.180.0", "workspaceWrite", Sandbox::Unknown),
    ] {
        let open = OpenSession {
            cwd: "/work".into(),
            resume: None,
            approvals: ApprovalPosture::ProviderDefault,
            trusted_workspace: false,
        };
        let mut connection = work::connect(&examining(), RunId(1), &open);
        connection.start(&mut Vec::new());
        let agent = json!({"id": 1, "result": {"userAgent": format!("zrig/{version}")}});
        let (events, _) = feed(&mut *connection, &[agent, opened("on-request", sandbox)]);
        let Some(Body::SessionReady {
            sandbox: reported, ..
        }) = events
            .iter()
            .find(|e| matches!(e, Body::SessionReady { .. }))
        else {
            panic!("{events:?}")
        };
        assert_eq!(*reported, expected, "{version} {sandbox}");
    }
}

fn file_item(changes: Value) -> Value {
    json!({"method": "item/started", "params": {"threadId": "thread-1", "turnId": "turn-1",
        "item": {"id": "item-1", "type": "fileChange", "changes": changes}}})
}

fn file_request() -> Value {
    json!({"id": 0, "method": "item/fileChange/requestApproval", "params":
        {"threadId": "thread-1", "turnId": "turn-1", "itemId": "item-1"}})
}

fn moving(to: &str) -> Value {
    json!([{"path": "/work/a", "kind": {"type": "update", "move_path": to}, "diff": "x"}])
}

#[test]
fn rig_auth_003_a_move_shows_and_checks_both_paths() {
    let ask = |to: &str| {
        let mut connection = running(1, TESTED_VERSION);
        let (events, _) = feed(&mut *connection, &[file_item(moving(to)), file_request()]);
        match events.last() {
            Some(Body::RequestOpened(request)) => request.approval().expect("approval").clone(),
            other => panic!("{other:?}"),
        }
    };
    let (b, c) = (ask("/work/b"), ask("/work/c"));
    assert_ne!(b.subject, c.subject);
    assert_eq!((b.access, c.access), (within(), within()));
    assert_eq!(ask("/elsewhere/b").access, Access::Unknown);
    assert_eq!(ask("/work/.git/hooks/b").access, Access::Unknown);
}

#[test]
fn rig_auth_003_an_incomplete_file_change_cannot_be_approved() {
    let whole = json!({"path": "/work/a", "kind": {"type": "add"}, "diff": "x"});
    for change in [
        json!({"kind": {"type": "add"}, "diff": "x"}),
        json!({"path": "", "kind": {"type": "add"}, "diff": "x"}),
        json!({"path": "/work/a", "kind": {"type": "add"}}),
        json!({"path": "/work/a", "diff": "x"}),
        json!({"path": "/work/a", "kind": {"type": "link"}, "diff": "x"}),
        json!({"path": "/work/a", "kind": {"type": "add", "move_path": "/work/b"}, "diff": "x"}),
        json!({"path": "/work/a", "kind": {"type": "update", "move_path": 1}, "diff": "x"}),
        json!({"path": "/work/a", "kind": {"type": "add", "mode": 511}, "diff": "x"}),
        json!({"path": "/work/a", "kind": {"type": "add"}, "diff": "x", "new": true}),
    ] {
        let label = change.to_string();
        let mut connection = running(1, TESTED_VERSION);
        let changes = json!([whole, change]);
        let (events, written) = feed(&mut *connection, &[file_item(changes), file_request()]);
        assert!(
            matches!(events.last(), Some(Body::Unrecognized { .. })),
            "{label}: {events:?}"
        );
        assert_eq!(written[0]["error"]["code"], json!(-32601), "{label}");
    }
}

#[test]
fn rig_auth_003_a_change_altered_after_it_was_shown_is_declined() {
    let mut connection = running(1, TESTED_VERSION);
    let updated = |to: &str| {
        json!({"method": "item/fileChange/patchUpdated", "params": {"threadId": "thread-1",
            "turnId": "turn-1", "itemId": "item-1", "changes": moving(to)}})
    };
    // Before the request, it only changes what will be shown.
    let first = [
        file_item(moving("/work/b")),
        updated("/work/c"),
        file_request(),
    ];
    let (events, written) = feed(&mut *connection, &first);
    let Some(Body::RequestOpened(request)) = events.last() else {
        panic!("{events:?}")
    };
    let Subject::FileChange { changes } = &request.approval().expect("approval").subject else {
        panic!("{request:?}")
    };
    assert_eq!(changes[0].moved_to.as_deref(), Some("/work/c"));
    assert!(written.is_empty());

    assert_eq!(
        feed(&mut *connection, &[updated("/work/c")]),
        (vec![], vec![])
    );
    let (events, written) = feed(&mut *connection, &[updated("/work/d")]);
    assert!(matches!(events[..], [Body::Notice { .. }]), "{events:?}");
    assert_eq!(
        written,
        [json!({"id": 0, "result": {"decision": "decline"}})]
    );
    let (events, written) = operate(&mut *connection, "late", choose("1-1", "c0"));
    assert!(matches!(events[..], [Body::OpRejected { .. }]) && written.is_empty());
}

/// RIG-CMD-003. Codex does not say how an edit ends when its turn is interrupted. It counts
/// as not run only if Codex had asked, was never told yes, and this was seen to hold.
#[test]
fn rig_cmd_003_an_edit_ends_with_its_interrupted_turn() {
    let (yes, no, stop) = (Some("c0"), Some("c2"), Some("c1"));
    let (seen, asks) = (TESTED_VERSION, "untrusted");
    for (version, policy, is_asked, answer, status, expected) in [
        (seen, asks, true, None, "interrupted", Some(ItemEnd::NotRun)),
        (seen, asks, true, no, "interrupted", Some(ItemEnd::NotRun)),
        (seen, asks, true, stop, "interrupted", Some(ItemEnd::NotRun)),
        // It may have begun, and Codex says the same in both cases.
        (seen, asks, true, yes, "interrupted", Some(ItemEnd::Ended)),
        (seen, asks, false, None, "interrupted", Some(ItemEnd::Ended)),
        (
            seen,
            "on-request",
            true,
            None,
            "interrupted",
            Some(ItemEnd::Ended),
        ),
        (
            seen,
            "never",
            false,
            None,
            "interrupted",
            Some(ItemEnd::Ended),
        ),
        // Never seen, so it stays open.
        (seen, asks, true, None, "completed", None),
        (seen, asks, true, None, "failed", None),
        ("0.0.1", asks, true, None, "interrupted", None),
    ] {
        let what = format!("{version} {policy} {is_asked} {answer:?} {status}");
        let posture = ApprovalPosture::ProviderDefault;
        let mut connection = running_as(1, version, posture, policy, "workspaceWrite");
        let mut started = file_item(json!([{"path": "/work/a.txt", "kind": {"type": "add"},
            "diff": "one"}]));
        started["method"] = json!("item/started");
        let mut completed = started.clone();
        completed["method"] = json!("item/completed");
        completed["params"]["item"]["status"] = json!("completed");
        let item = started["params"]["item"]["id"].clone();
        let mut shown = vec![started];
        if is_asked {
            shown.push(
                json!({"id": 0, "method": "item/fileChange/requestApproval", "params": {
                "threadId": "thread-1", "turnId": "turn-1", "itemId": item}}),
            );
        }
        let (events, _) = feed(&mut *connection, &shown);
        let asked = |body: &Body| matches!(body, Body::RequestOpened(_));
        assert_eq!(events.iter().any(asked), is_asked, "{what}: {events:?}");
        if let Some(choice) = answer {
            let (_, written) = operate(&mut *connection, "answer", choose("1-1", choice));
            assert_eq!(written.len(), 1, "{what}");
        }
        let over = json!({"method": "turn/completed", "params": {"threadId": "thread-1",
            "turn": {"id": "turn-1", "status": status}}});
        let (events, _) = feed(&mut *connection, &[over]);
        let at = |wanted: &dyn Fn(&Body) -> bool| events.iter().position(wanted);
        let ended = at(&|body| matches!(body, Body::ItemEnded { .. }));
        let end = ended.map(|at| match &events[at] {
            Body::ItemEnded { end, .. } => *end,
            _ => unreachable!(),
        });
        assert_eq!(end, expected, "{what}: {events:?}");
        // Nobody is told in between that it is still running.
        let turn = at(&|body| matches!(body, Body::TurnEnded { .. }));
        assert!(ended.is_none_or(|at| Some(at) < turn), "{what}: {events:?}");
        // If Codex says more after all, that is not lost silently.
        let (late, _) = feed(&mut *connection, &[completed]);
        let is_end = |body: &Body| matches!(body, Body::ItemEnded { .. });
        assert_eq!(late.iter().any(is_end), expected.is_none(), "{what}");
        assert!(!late.is_empty(), "{what}");
    }
}

/// A command goes on after its turn. For a status that the adapter does not know, it has
/// ended, and nobody knows how. The policy makes no difference.
#[test]
fn rig_cmd_003_a_command_ends_as_its_status_says() {
    let interrupted = json!({"method": "turn/completed", "params": {"threadId": "thread-1",
        "turn": {"id": "turn-1", "status": "interrupted"}}});
    let cases = [
        ("completed", ItemEnd::Completed),
        ("failed", ItemEnd::Failed),
        ("declined", ItemEnd::NotRun),
        ("paused", ItemEnd::Ended),
    ];
    for policy in ["untrusted", "on-request"] {
        for (status, expected) in cases {
            let posture = ApprovalPosture::ProviderDefault;
            let mut connection = running_as(1, TESTED_VERSION, posture, policy, "workspaceWrite");
            let ended = json!({"method": "item/completed", "params": {"threadId": "thread-1",
                "turnId": "turn-1", "item": {"id": "command-1", "type": "commandExecution",
                    "status": status}}});
            let (events, _) = feed(&mut *connection, &[interrupted.clone(), ended]);
            let ends = events.iter().filter_map(|event| match event {
                Body::ItemEnded { end, .. } => Some(*end),
                _ => None,
            });
            assert_eq!(ends.collect::<Vec<_>>(), [expected], "{policy}, {status}");
        }
    }
}

/// That a declined change did nothing was seen on these systems with this version. What
/// Codex says about a command is its own word, and passed on as it is.
#[test]
fn rig_cmd_003_a_declined_change_is_not_run_only_where_that_was_seen() {
    for (host, version, expected) in [
        ("linux-aarch64", TESTED_VERSION, ItemEnd::NotRun),
        ("macos-aarch64", TESTED_VERSION, ItemEnd::NotRun),
        ("linux-x86_64", TESTED_VERSION, ItemEnd::NotRun),
        ("windows-x86_64", TESTED_VERSION, ItemEnd::NotRun),
        ("windows-aarch64", TESTED_VERSION, ItemEnd::Ended),
        ("macos-x86_64", TESTED_VERSION, ItemEnd::Ended),
        (TESTED_HOST, "0.180.0", ItemEnd::Ended),
        ("linux-x86_64", "0.180.0", ItemEnd::Ended),
    ] {
        let mut codex = codex();
        codex.host = host.into();
        let open = OpenSession {
            cwd: "/work".into(),
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let mut connection = work::connect(&codex, RunId(1), &open);
        connection.start(&mut Vec::new());
        let change = json!({"id": "item-1", "type": "fileChange", "changes": []});
        let command = json!({"id": "item-2", "type": "commandExecution", "command": "make"});
        let item = |method: &str, item: &Value, status: &str| {
            let mut item = item.clone();
            item["status"] = json!(status);
            json!({"method": method, "params": {"threadId": "thread-1", "turnId": "turn-1",
                "item": item}})
        };
        let (events, _) = feed(
            &mut *connection,
            &[
                json!({"id": 1, "result": {"userAgent": format!("zrig/{version} (test)")}}),
                opened("untrusted", "workspaceWrite"),
                json!({"method": "turn/started",
                    "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}}),
                item("item/started", &change, "inProgress"),
                item("item/completed", &change, "declined"),
                item("item/started", &command, "inProgress"),
                item("item/completed", &command, "declined"),
            ],
        );
        let ends = events.iter().filter_map(|event| match event {
            Body::ItemEnded { end, .. } => Some(*end),
            _ => None,
        });
        let ends: Vec<_> = ends.collect();
        assert_eq!(ends, [expected, ItemEnd::NotRun], "{version} on {host}");
        // Where only this was seen, nothing else follows from it.
        if !TESTED_HOSTS.contains(&host) {
            let record = connection.capabilities();
            assert!(!record.is_fully_observed(), "{host}");
            assert!(!record.fully_observed_on().contains(host), "{host}");
            let mut support = record.support_by_capability().into_values();
            assert!(support.all(|s| s == Support::Unknown), "{host}");
        }
    }
}

/// Only a policy with which Codex asks first says that a declined change did nothing.
#[test]
fn rig_cmd_003_a_declined_change_is_not_run_only_if_codex_asks_first() {
    for (policy, status, expected) in [
        ("untrusted", "declined", ItemEnd::NotRun),
        ("on-request", "declined", ItemEnd::Ended),
        ("never", "declined", ItemEnd::Ended),
        ("on-request", "failed", ItemEnd::Failed),
        ("on-request", "completed", ItemEnd::Completed),
    ] {
        let posture = ApprovalPosture::ProviderDefault;
        let mut connection = running_as(1, TESTED_VERSION, posture, policy, "workspaceWrite");
        let mut started = file_item(json!([{"path": "/work/a.txt", "kind": {"type": "add"},
            "diff": "one"}]));
        let mut ended = started.clone();
        started["method"] = json!("item/started");
        ended["method"] = json!("item/completed");
        ended["params"]["item"]["status"] = json!(status);
        let (events, _) = feed(&mut *connection, &[started, ended]);
        let ends = events.iter().filter_map(|event| match event {
            Body::ItemEnded { end, .. } => Some(*end),
            _ => None,
        });
        assert_eq!(ends.collect::<Vec<_>>(), [expected], "{policy}, {status}");
    }
}

#[test]
fn rig_cmd_002_an_answer_after_the_item_or_turn_ended_is_not_sent() {
    let declined = json!({"method": "item/completed", "params": {"threadId": "thread-1",
        "turnId": "turn-1", "item": {"id": "command-1", "type": "commandExecution",
            "status": "declined"}}});
    let ended = json!({"method": "turn/completed", "params": {"threadId": "thread-1",
        "turn": {"id": "turn-1", "status": "interrupted"}}});
    let resolved = json!({"method": "serverRequest/resolved",
        "params": {"threadId": "thread-1", "requestId": 0}});
    let closed = Body::RequestClosed {
        request: "1-1".into(),
        close: RequestClose::WithoutAnswer,
    };

    for end in [&declined, &ended] {
        // The answer comes before the request is resolved.
        let mut connection = running(1, TESTED_VERSION);
        let shown = [approval(json!(0), json!({})), end.clone()];
        feed(&mut *connection, &shown);
        let (events, written) = operate(&mut *connection, "late", choose("1-1", "c0"));
        assert!(
            matches!(
                events[..],
                [Body::OpRejected {
                    reason: Rejection::RequestNotPending,
                    ..
                }]
            ),
            "{events:?}"
        );
        assert!(written.is_empty(), "{written:?}");
        // Cleaning up is still possible, once.
        let withdraw = || Operation::Withdraw {
            request: "1-1".into(),
        };
        assert_eq!(operate(&mut *connection, "tidy", withdraw()).1.len(), 1);
        assert_eq!(operate(&mut *connection, "again", withdraw()).1.len(), 0);
        let (events, _) = feed(&mut *connection, std::slice::from_ref(&resolved));
        assert_eq!(events, [Body::OpSent { op: "tidy".into() }, closed.clone()]);

        // The answer comes after it.
        let mut connection = running(1, TESTED_VERSION);
        feed(&mut *connection, &shown);
        assert_eq!(
            feed(&mut *connection, std::slice::from_ref(&resolved)).0,
            std::slice::from_ref(&closed)
        );
        let (events, written) = operate(&mut *connection, "late", choose("1-1", "c0"));
        assert!(matches!(events[..], [Body::OpRejected { .. }]) && written.is_empty());
    }

    // A request for a turn that has already ended cannot be answered either.
    let mut connection = running(1, TESTED_VERSION);
    feed(&mut *connection, &[ended, approval(json!(0), json!({}))]);
    assert!(
        operate(&mut *connection, "late", choose("1-1", "c0"))
            .1
            .is_empty()
    );
}

#[test]
fn rig_ses_003_resuming_another_session_closes_without_a_turn() {
    let mut connection = connect(1, Some("thread-a"), ApprovalPosture::AskFirst);
    connection.start(&mut Vec::new());
    operate(
        &mut *connection,
        "early",
        Operation::Submit {
            text: "hello".into(),
        },
    );
    let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
    feed(&mut *connection, &[agent]);
    let mut out = Vec::new();
    let other = opened("untrusted", "workspaceWrite");
    connection.receive(Input::Stdout(format!("{other}\n").into_bytes()), &mut out);
    assert!(out.contains(&Output::CloseInput));
    let (events, written) = split(out);
    assert!(
        matches!(events[..], [Body::Notice { .. }, Body::OpRejected { .. }]),
        "{events:?}"
    );
    assert!(written.is_empty(), "{written:?}");
}

/// Where a later run can go on.
fn resumable(events: &[Body]) -> Vec<&str> {
    let said = events.iter().filter_map(|body| match body {
        Body::Resumable { session } => Some(session.0.as_str()),
        _ => None,
    });
    said.collect()
}

#[test]
fn rig_ses_003_a_new_session_can_be_resumed_once_its_first_message_is_saved() {
    let mut connection = connect(1, None, ApprovalPosture::AskFirst);
    connection.start(&mut Vec::new());
    let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
    let (events, _) = feed(
        &mut *connection,
        &[agent, opened("untrusted", "workspaceWrite")],
    );
    let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
    assert!(events.iter().any(ready), "{events:?}");
    assert!(resumable(&events).is_empty(), "{events:?}");

    let turn = |method: &str, id: &str| {
        json!({"method": method, "params": {"threadId": "thread-1",
            "turn": {"id": id, "status": "completed"}}})
    };
    let message = |method: &str, id: &str, turn: &str| {
        json!({"method": method, "params": {"threadId": "thread-1", "turnId": turn,
            "item": {"id": id, "type": "userMessage", "content": []}}})
    };
    // Until the message is complete, Codex would open the session without it.
    let early = [
        turn("turn/started", "turn-1"),
        message("item/started", "message-1", "turn-1"),
    ];
    let (events, _) = feed(&mut *connection, &early);
    assert!(resumable(&events).is_empty(), "too soon: {events:?}");
    let complete = [message("item/completed", "message-1", "turn-1")];
    let (events, _) = feed(&mut *connection, &complete);
    assert_eq!(resumable(&events), ["thread-1"]);
    let later = [
        turn("turn/completed", "turn-1"),
        turn("turn/started", "turn-2"),
        message("item/started", "message-2", "turn-2"),
        message("item/completed", "message-2", "turn-2"),
    ];
    let (events, _) = feed(&mut *connection, &later);
    assert!(resumable(&events).is_empty(), "said again: {events:?}");
}

#[test]
fn rig_ses_003_a_resumed_session_can_be_resumed_again_at_once() {
    let mut connection = connect(1, Some("thread-1"), ApprovalPosture::AskFirst);
    connection.start(&mut Vec::new());
    let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
    let turn = json!({"method": "turn/started",
        "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}});
    let messages = [agent, opened("untrusted", "workspaceWrite"), turn];
    let (events, _) = feed(&mut *connection, &messages);
    assert!(
        matches!(
            events[..],
            [
                ..,
                Body::SessionReady { resumed: true, .. },
                Body::Resumable { .. },
                _,
                Body::TurnStarted { .. }
            ]
        ),
        "{events:?}"
    );
    assert_eq!(resumable(&events), ["thread-1"]);
}

/// The host keeps the ID it asked for, so a run that could not go on must name no other.
#[test]
fn rig_ses_003_a_run_that_could_not_resume_names_no_session() {
    let error = |message: &str| json!({"id": 3, "error": {"code": -32600, "message": message}});
    for (reply, notices) in [
        (opened("untrusted", "workspaceWrite"), 1),
        (error("no rollout found for thread id thread-a"), 1),
        (error("thread thread-a already has an active writer"), 2),
    ] {
        let mut connection = connect(1, Some("thread-a"), ApprovalPosture::AskFirst);
        connection.start(&mut Vec::new());
        let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
        feed(&mut *connection, &[agent]);
        // Closing the input is the point here, which `feed` does not expect.
        let mut out = Vec::new();
        connection.receive(Input::Stdout(format!("{reply}\n").into_bytes()), &mut out);
        assert!(out.contains(&Output::CloseInput), "{reply}");
        let late = json!({"method": "turn/started",
            "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}});
        connection.receive(Input::Stdout(format!("{late}\n").into_bytes()), &mut out);
        connection.receive(Input::Exited(Exit { code: Some(0) }), &mut out);
        let (events, _) = split(out);
        let said = |body: &&Body| matches!(body, Body::Notice { .. });
        assert_eq!(events.iter().filter(said).count(), notices, "{events:?}");
        assert!(resumable(&events).is_empty(), "{events:?}");
        let end = events.last();
        assert!(
            matches!(
                end,
                Some(Body::RunEnded {
                    resumable: None,
                    ..
                })
            ),
            "{events:?}"
        );
    }
}

#[test]
fn rig_rec_003_an_unusable_reply_leaves_the_outcome_unknown() {
    let error = json!({"code": 1, "message": "no"});
    let ok = json!({"turn": {"id": "turn-2"}});
    for (part, submit) in [
        (json!({}), true),
        (json!({"result": {}}), true),
        (json!({"result": {"turn": {}}}), true),
        (json!({"result": {"turn": {"id": ""}}}), true),
        (json!({"result": null}), true),
        (json!({"error": {}}), true),
        (json!({"error": "no"}), true),
        (json!({"error": {"message": "no"}}), true),
        (json!({"result": ok, "error": error}), true),
        (json!({}), false),
        (json!({"result": []}), false),
    ] {
        let mut connection = running(1, TESTED_VERSION);
        let operation = if submit {
            Operation::Submit {
                text: "hello".into(),
            }
        } else {
            Operation::Interrupt {
                turn: "turn-1".into(),
            }
        };
        let (_, written) = operate(&mut *connection, "op", operation);
        let mut reply = part.clone();
        reply["id"] = written[0]["id"].clone();
        let (events, _) = feed(&mut *connection, &[reply]);
        let unresolved = Body::OpUnresolved { op: "op".into() };
        assert!(
            matches!(&events[..], [Body::Malformed { .. }, last] if *last == unresolved),
            "{part}: {events:?}"
        );
    }

    // An unusable reply while opening closes the session instead of hanging.
    for (id, first) in [
        (1, None),
        (
            3,
            Some(json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}})),
        ),
    ] {
        let mut connection = connect(1, None, ApprovalPosture::AskFirst);
        connection.start(&mut Vec::new());
        operate(
            &mut *connection,
            "early",
            Operation::Submit {
                text: "hello".into(),
            },
        );
        feed(&mut *connection, first.as_slice());
        let (events, written) = feed(&mut *connection, &[json!({"id": id, "result": {}})]);
        assert!(
            matches!(
                events[..],
                [Body::Malformed { .. }, Body::OpRejected { .. }]
            ),
            "{events:?}"
        );
        assert!(written.is_empty(), "{written:?}");
    }
}

#[test]
fn a_shutdown_at_any_point_starts_nothing_and_settles_everything() {
    let mut points = 0;
    for (name, trace) in traces() {
        let lines: Vec<Value> = trace
            .lines()
            .map(|line| serde_json::from_str(line).expect("line"))
            .collect();
        // The first run of each trace, up to its exit.
        let end = lines.iter().position(|line| line.get("exit").is_some());
        let lines = &lines[1..end.unwrap_or(lines.len())];
        for cut in 0..=lines.len() {
            points += 1;
            let approvals = ApprovalPosture::AskFirst;
            let mut connection = connect(1, None, approvals);
            let mut checker = Checker::default();
            let mut closed = 0;
            let mut ready = false;
            // Says whether the session is still to open.
            let mut step = |out: Vec<Output>, checker: &mut Checker| {
                for output in out {
                    match output {
                        Output::Write(bytes) => {
                            let text = String::from_utf8_lossy(&bytes);
                            assert_eq!(closed, 0, "{name} cut at {cut} wrote {text}");
                        }
                        Output::CloseInput => closed += 1,
                        Output::Event(event) => {
                            ready |= matches!(event.body, Body::SessionReady { .. });
                            assert!(
                                closed == 0 || !matches!(event.body, Body::SessionReady { .. }),
                                "{name} cut at {cut}"
                            );
                            checker.observe(&event).unwrap_or_else(|violation| {
                                panic!("{name} cut at {cut}: {violation:?}")
                            });
                        }
                        Output::CallbackReply { .. } => panic!("no callback was made"),
                    }
                }
                closed == 0 && !ready
            };
            let mut out = Vec::new();
            connection.start(&mut out);
            assert!(step(out, &mut checker) && connection.opening(), "{name}");
            for at in 0..=lines.len() {
                let mut out = Vec::new();
                if at == cut {
                    checker.operated(&"cut".into()).expect("new operation");
                    connection.operate("cut".into(), Operation::Shutdown, &mut out);
                }
                match lines.get(at) {
                    Some(line) if line.get("provider").is_some() => {
                        let bytes = format!("{}\n", line["provider"]).into_bytes();
                        connection.receive(Input::Stdout(bytes), &mut out);
                    }
                    Some(line) if at < cut && line.get("operation").is_some() => {
                        let op = OpId(line["op"].as_str().expect("op").into());
                        let operation = serde_json::from_value(line["operation"].clone());
                        checker.operated(&op).expect("new operation");
                        connection.operate(op, operation.expect("operation"), &mut out);
                    }
                    _ => {}
                }
                let opening = step(out, &mut checker);
                assert_eq!(connection.opening(), opening, "{name} cut at {cut}, {at}");
            }
            let mut out = Vec::new();
            connection.receive(Input::Exited(Exit { code: Some(0) }), &mut out);
            step(out, &mut checker);
            assert!(!connection.opening(), "{name} cut at {cut}");
            assert_eq!(closed, 1, "{name} cut at {cut}");
        }
    }
    assert!(points > 500, "{points}");
}

#[test]
fn a_resumed_run_uses_none_of_the_ids_of_the_run_before() {
    // The checker sees one run at a time, so it cannot notice this.
    let mut resumed = 0;
    for (name, trace) in traces() {
        let mut seen: BTreeMap<String, RunId> = BTreeMap::new();
        for event in replay(&trace, usize::MAX) {
            let id = match &event.body {
                Body::TurnStarted { turn, .. } => format!("turn {}", turn.0),
                Body::ItemStarted { item, .. } => format!("item {}", item.0),
                Body::RequestOpened(request) => format!("request {}", request.id.0),
                Body::SessionReady { resumed: true, .. } => {
                    resumed += 1;
                    continue;
                }
                _ => continue,
            };
            let first = *seen.entry(id.clone()).or_insert(event.run);
            assert_eq!(first, event.run, "{name} uses {id} again");
        }
    }
    assert!(resumed > 0, "no trace resumes a session");
}

#[test]
fn rig_auth_003_changed_settings_end_the_run_whatever_the_posture() {
    let same = json!({"approvalPolicy": "untrusted", "approvalsReviewer": "user", "cwd": "/work",
        "sandboxPolicy": {"type": "workspaceWrite", "networkAccess": false}});
    let updated = |part: &str, value: Value| {
        let mut settings = same.clone();
        settings[part] = value;
        json!({"method": "thread/settings/updated",
            "params": {"threadId": "thread-1", "threadSettings": settings}})
    };
    let changes = [
        updated("sandboxPolicy", json!({"type": "dangerFullAccess"})),
        updated(
            "sandboxPolicy",
            json!({"type": "readOnly", "networkAccess": false}),
        ),
        updated(
            "sandboxPolicy",
            json!({"type": "workspaceWrite", "networkAccess": true}),
        ),
        updated("approvalPolicy", json!("on-request")),
        updated("approvalPolicy", json!({"granular": {}})),
        updated("approvalsReviewer", json!("auto_review")),
        updated("cwd", json!("/")),
        json!({"method": "thread/settings/updated", "params": {"threadId": "thread-1"}}),
    ];
    for posture in [ApprovalPosture::AskFirst, ApprovalPosture::ProviderDefault] {
        for change in &changes {
            let mut checker = Checker::default();
            let mut check = |out: Vec<Output>| {
                for output in &out {
                    if let Output::Event(event) = output {
                        checker.observe(event).expect("event rules");
                    }
                }
                out
            };
            let mut connection = connect(1, None, posture);
            connection.start(&mut Vec::new());
            let mut receive = |message: &Value| {
                let mut out = Vec::new();
                connection.receive(Input::Stdout(format!("{message}\n").into_bytes()), &mut out);
                check(out)
            };
            receive(&json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}}));
            for answer in all_off() {
                receive(&answer);
            }
            let mut open = opened("untrusted", "workspaceWrite");
            open["result"]["sandbox"] = same["sandboxPolicy"].clone();
            receive(&open);
            receive(&json!({"method": "turn/started",
                "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}}));
            receive(
                &json!({"method": "item/started", "params": {"threadId": "thread-1",
                "turnId": "turn-1", "item": {"id": "command-1", "type": "commandExecution",
                    "command": "make"}}}),
            );
            let (events, _) = split(receive(&approval(json!(0), json!({}))));
            let Some(Body::RequestOpened(request)) = events.last() else {
                panic!("{events:?}")
            };
            assert!(request.approval().is_some());
            // The same settings again change nothing.
            assert_eq!(receive(&updated("cwd", json!("/work"))), []);

            let out = receive(change);
            assert_eq!(out.last(), Some(&Output::CloseInput), "{change}");
            let (events, written) = split(out);
            let [Body::Notice { message, .. }] = &events[..] else {
                panic!("{events:?}")
            };
            // The last but one changes only the folder.
            let folder = *change == changes[changes.len() - 2];
            assert_eq!(message.contains("changed the folder"), folder, "{change}");
            assert_eq!(message.contains("approval or sandbox"), !folder, "{change}");
            assert_eq!(
                written,
                [json!({"id": 0, "result": {"decision": "cancel"}})]
            );
            // Changing them back does not make anything answerable again.
            assert_eq!(receive(&updated("cwd", json!("/work"))), []);
            assert!(split(receive(&approval(json!(1), json!({})))).1.is_empty());
            let (events, written) = operate(&mut *connection, "late", choose("1-1", "c0"));
            assert!(matches!(events[..], [Body::OpRejected { .. }]) && written.is_empty());
        }
    }
}

/// Codex may report settings before it has answered which conversation this is.
#[test]
fn rig_auth_003_settings_reported_before_the_session_opens_count_too() {
    let (ours, other) = (json!("thread-1"), json!("thread-2"));
    for approvals in every_mode() {
        let (policy, sandbox) = agreed(approvals);
        let profile = opened(policy, sandbox)["result"]["activePermissionProfile"].clone();
        let update = |thread: Value, reviewer: &str| {
            json!({"method": "thread/settings/updated", "params": {"threadId": thread,
                "threadSettings": {"approvalPolicy": policy, "approvalsReviewer": reviewer,
                    "cwd": "/work", "activePermissionProfile": profile,
                    "sandboxPolicy": {"type": sandbox, "networkAccess": false}}}})
        };
        for (early, opens) in [
            (update(ours.clone(), "user"), true),
            (update(ours.clone(), "auto_review"), false),
            (update(Value::Null, "auto_review"), false),
            (update(other.clone(), "auto_review"), true),
        ] {
            let mut connection = connect(1, None, approvals);
            connection.start(&mut Vec::new());
            let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
            let (events, _) = feed(&mut *connection, &[agent, early.clone()]);
            assert!(events.is_empty(), "{early}: {events:?}");

            let mut out = Vec::new();
            let reply = format!("{}\n", opened(policy, sandbox));
            connection.receive(Input::Stdout(reply.into_bytes()), &mut out);
            assert_eq!(!out.contains(&Output::CloseInput), opens, "{early}");
            let (events, written) = split(out);
            if !opens {
                assert!(matches!(events[..], [Body::Notice { .. }]), "{events:?}");
                assert!(written.is_empty(), "{written:?}");
            }
            // The question about the MCP servers comes first, where there is one.
            let answers = match approvals {
                ApprovalPosture::AskFirst => vec![],
                _ => vec![servers_off(&[])],
            };
            let checked = sandbox_check(json!({"exitCode": 0}));
            let answers = if opens { answers } else { vec![] };
            let answers = [answers, vec![checked]].concat();
            let mut events = Vec::new();
            for answer in answers {
                events.extend(feed_only(&mut *connection, &answer).0);
            }
            let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
            assert_eq!(events.iter().any(ready), opens, "{early}: {events:?}");
        }
    }
}

#[test]
fn rig_auth_003_access_is_not_called_safe_after_the_sandbox_was_reported_unknown() {
    let mut connection = running_as(
        1,
        TESTED_VERSION,
        ApprovalPosture::ProviderDefault,
        "untrusted",
        "dangerFullAccess",
    );
    let change = json!({"method": "thread/settings/updated", "params": {"threadId": "thread-1",
        "threadSettings": {"approvalPolicy": "untrusted", "approvalsReviewer": "user",
            "cwd": "/work", "sandboxPolicy": {"type": "workspaceWrite"}}}});
    let (events, _) = feed(&mut *connection, &[change, approval(json!(0), json!({}))]);
    assert!(
        matches!(events[..], [Body::Notice { .. }, Body::Unrecognized { .. }]),
        "{events:?}"
    );
}

/// Since 0.180.0 Codex has a subagent decide in some sessions if nobody is named.
#[test]
fn rig_auth_003_every_session_names_the_user_and_opens_only_with_them() {
    let others = [
        json!("auto_review"),
        json!("guardian_subagent"),
        json!("someone"),
        Value::Null,
    ];
    for approvals in every_mode() {
        let (policy, sandbox) = agreed(approvals);
        for resume in [None, Some("thread-1")] {
            for reviewer in others.iter().chain([&json!("user")]) {
                let mut connection = connect(1, resume, approvals);
                connection.start(&mut Vec::new());
                let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
                let (_, written) = feed(&mut *connection, &[agent]);
                let open = written.last().expect("a thread is opened");
                assert_eq!(open["params"]["approvalsReviewer"], "user", "{open}");
                let mut reply = opened(policy, sandbox);
                reply["result"]["approvalsReviewer"] = reviewer.clone();
                let (events, _) = feed(&mut *connection, &[reply]);
                let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
                let label = format!("{approvals:?} {resume:?} {reviewer}: {events:?}");
                if reviewer == "user" {
                    assert!(events.iter().any(ready), "{label}");
                } else {
                    let [Body::Notice { message, .. }] = &events[..] else {
                        panic!("{label}")
                    };
                    assert!(message.contains("that you decide"), "{label}");
                }
            }
        }
    }
}

/// An app or an organisation can have somebody else decide although the session names the
/// user. Codex's events then are the only sign.
#[test]
fn rig_auth_003_a_review_by_somebody_else_ends_the_session_at_any_time() {
    for approvals in every_mode() {
        let (policy, sandbox) = agreed(approvals);
        // Written out, so that taking one off the adapter's list fails here.
        for method in [
            "item/autoApprovalReview/started",
            "item/autoApprovalReview/completed",
            "autoApprovalReview/strictReviewRequired",
            "guardianWarning",
        ] {
            for thread in [Some("thread-1"), Some("thread-2"), None] {
                // Before the session is open, while its sandbox is checked, and in a turn
                // with an open request.
                for before in [1, 2, 5] {
                    let label = format!("{approvals:?} {method} {thread:?} {before}");
                    let mut connection = connect(1, None, approvals);
                    connection.start(&mut Vec::new());
                    let messages = [
                        json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}}),
                        opened(policy, sandbox),
                        json!({"method": "turn/started", "params": {"threadId": "thread-1",
                            "turn": {"id": "turn-1"}}}),
                        json!({"method": "item/started", "params": {"threadId": "thread-1",
                            "turnId": "turn-1", "item": {"id": "command-1",
                                "type": "commandExecution", "command": "make"}}}),
                        approval(json!(0), json!({})),
                    ];
                    let (events, _) = feed(&mut *connection, &messages[..before]);
                    let asked = |body: &Body| matches!(body, Body::RequestOpened(_));
                    assert_eq!(events.iter().any(asked), before == 5, "{label}: {events:?}");

                    let review = json!({"method": method, "params": {"threadId": thread}});
                    let mut out = Vec::new();
                    let line = format!("{review}\n{review}\n");
                    connection.receive(Input::Stdout(line.into_bytes()), &mut out);
                    let closes = out.iter().filter(|output| **output == Output::CloseInput);
                    assert_eq!(closes.count(), 1, "{label}");
                    let (events, written) = split(out);
                    // Said once, and never as something unknown.
                    let [Body::Notice { level, message }] = &events[..] else {
                        panic!("{label}: {events:?}");
                    };
                    assert_eq!(*level, Level::Warning);
                    assert!(message.contains("decide instead of you"), "{message}");
                    assert!(message.contains("may already have allowed"), "{message}");
                    let cancelled = json!({"id": 0, "result": {"decision": "cancel"}});
                    let expected = if before == 5 { vec![cancelled] } else { vec![] };
                    assert_eq!(written, expected, "{label}");

                    // It does not open afterwards, and nothing can be answered.
                    let (events, _) = feed(&mut *connection, &messages[1..2]);
                    let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
                    assert!(!events.iter().any(ready), "{label}: {events:?}");
                    let (events, written) = operate(&mut *connection, "late", choose("1-1", "c0"));
                    assert!(matches!(events[..], [Body::OpRejected { .. }]), "{label}");
                    assert!(written.is_empty(), "{label}");
                }
            }
        }
    }
}

/// The reviewer's own words are shown too.
#[test]
fn rig_auth_003_a_reviewers_warning_is_shown_before_the_session_ends() {
    let mut connection = running(1, TESTED_VERSION);
    let warning = json!({"method": "guardianWarning",
        "params": {"threadId": "thread-1", "message": "refused by the reviewer"}});
    let (events, _) = feed(&mut *connection, &[warning]);
    let said: Vec<_> = events
        .iter()
        .map(|body| match body {
            Body::Notice { message, .. } => message.as_str(),
            _ => panic!("{events:?}"),
        })
        .collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(said[0], "refused by the reviewer");
    assert!(said[1].contains("the session was closed"), "{said:?}");
}

#[test]
fn the_user_is_named_as_approver_only_on_a_probed_version() {
    for (version, expected) in [
        (TESTED_VERSION, Approver::User),
        ("0.180.0", Approver::Unknown),
    ] {
        let open = OpenSession {
            cwd: "/work".into(),
            resume: None,
            approvals: ApprovalPosture::ProviderDefault,
            trusted_workspace: false,
        };
        let mut connection = work::connect(&examining(), RunId(1), &open);
        connection.start(&mut Vec::new());
        let agent = json!({"id": 1, "result": {"userAgent": format!("zrig/{version}")}});
        let open = opened("on-request", "workspaceWrite");
        let (events, _) = feed(&mut *connection, &[agent, open]);
        let approver = events.iter().find_map(|event| match event {
            Body::SessionReady { approver, .. } => Some(*approver),
            _ => None,
        });
        assert_eq!(approver, Some(expected), "{version}: {events:?}");
    }
}

/// A session whose sandbox check is sent and not answered, with input waiting.
fn checking(host: &str, sandbox: &str) -> (Box<dyn Connection>, Vec<Body>, Vec<Value>) {
    let open = OpenSession {
        cwd: "/work".into(),
        resume: None,
        // It opens with no other sandbox.
        approvals: if sandbox == "workspaceWrite" {
            ApprovalPosture::AskFirst
        } else {
            ApprovalPosture::ProviderDefault
        },
        trusted_workspace: false,
    };
    let mut codex = codex();
    codex.host = host.into();
    let mut connection = work::connect(&codex, RunId(1), &open);
    connection.start(&mut Vec::new());
    let agent = json!({"id": 1, "result": {"userAgent": format!("zrig/{TESTED_VERSION}")}});
    feed(&mut *connection, &[agent]);
    let submit = Operation::Submit { text: "hi".into() };
    operate(&mut *connection, "early", submit);
    let (events, written) = feed_exactly(&mut *connection, &opened("untrusted", sandbox));
    (connection, events, written)
}

/// Codex can run these without asking, so zrig switches them off, and no session opens
/// unless Codex says that each of them is.
#[test]
fn rig_auth_003_no_session_opens_with_a_tool_that_asks_nobody() {
    use ApprovalPosture::{AskFirst, AskToEdit, ProviderDefault};
    let modes = [AskFirst, AskToEdit, ProviderDefault];
    for (mode, resume) in modes
        .into_iter()
        .flat_map(|m| [(m, None), (m, Some("thread-1"))])
    {
        let answered = |answers: &[Value]| {
            let mut connection = connect(1, resume, mode);
            connection.start(&mut Vec::new());
            let text = "hello".into();
            operate(&mut *connection, "early", Operation::Submit { text });
            let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
            let (_, written) = feed_exactly(&mut *connection, &agent);
            let asks = written.iter().filter(|sent| is_settings_check(sent));
            assert!(asks.count() == 2 && connection.opening(), "{written:?}");
            let mut out = Vec::new();
            for answer in answers {
                let answer = format!("{answer}\n").into_bytes();
                connection.receive(Input::Stdout(answer), &mut out);
            }
            (out, connection.opening())
        };
        let [search, features] = all_off();
        for both in [
            [search.clone(), features.clone()],
            [features.clone(), search.clone()],
        ] {
            let (out, opening) = answered(&both[..1]);
            assert!(opening && out.is_empty(), "one answer is enough: {out:?}");
            let (out, opening) = answered(&both);
            let (events, written) = split(out);
            let opens = |message: &Value| {
                let method = message["method"].as_str().unwrap_or_default();
                method.starts_with("thread/")
            };
            assert!(opening && events.is_empty(), "{events:?}");
            assert!(written.len() == 1 && opens(&written[0]), "{written:?}");
        }

        // An answer to one question says nothing about the other.
        let mut swapped = [features.clone(), search.clone()];
        swapped[0]["id"] = json!("settings-check");
        swapped[1]["id"] = json!("features-check");
        let mut answers = swapped.to_vec();
        for id in ["settings-check", "features-check"] {
            answers.extend([
                json!({"id": id, "error": {"code": -32601, "message": "SECRET"}}),
                json!({"id": id, "result": {"config": "SECRET", "data": "SECRET"}}),
                json!({"id": id}),
            ]);
        }
        for other in [json!("live"), json!("cached"), json!(false), Value::Null] {
            let mut answer = search.clone();
            answer["result"]["config"] = json!({"web_search": other,
                "mcp_servers": {"own": {"env": {"TOKEN": "SECRET"}}}});
            answers.push(answer);
        }
        for at in 0..recording::FEATURES.len() {
            for other in [json!(true), json!("false"), Value::Null] {
                let mut answer = features.clone();
                answer["result"]["data"][at]["enabled"] = other;
                answers.push(answer);
            }
            let mut answer = features.clone();
            answer["result"]["data"][at]["name"] = json!("SECRET");
            answers.push(answer);
        }
        for answer in answers {
            let good = if answer["id"] == "settings-check" {
                &features
            } else {
                &search
            };
            for both in [
                [answer.clone(), good.clone()],
                [good.clone(), answer.clone()],
            ] {
                let (out, opening) = answered(&both);
                assert!(!opening && out.contains(&Output::CloseInput), "{answer}");
                assert!(!format!("{out:?}").contains("SECRET"), "{out:?}");
                let (events, written) = split(out);
                assert!(written.is_empty(), "{answer}: {written:?}");
                let says = |body: &&Body| {
                    matches!(body, Body::Notice { level: Level::Warning, message }
                        if message.contains("could not make sure"))
                };
                let refused = |body: &Body| matches!(body, Body::OpRejected { .. });
                assert_eq!(events.iter().filter(says).count(), 1, "{events:?}");
                assert!(events.iter().any(refused), "{answer}: {events:?}");
            }
        }
    }
}

/// zrig sets one of them by its older name too, and Codex warns about that. Nobody can do
/// anything about it, so only other names are passed on.
#[test]
fn a_warning_about_a_setting_of_zrigs_own_is_not_shown() {
    let (mut connection, ..) = checking("windows-x86_64", "readOnly");
    let warning = |name: &str, other: &str| {
        let summary =
            format!("`[features].{name}` is deprecated. Use `[features].{other}` instead.");
        json!({"method": "deprecationNotice", "params": {"summary": summary, "details": null}})
    };
    let (events, _) = feed(&mut *connection, &[warning("connectors", "apps")]);
    assert!(events.is_empty(), "{events:?}");
    let (events, _) = feed(&mut *connection, &[warning("collab", "multi_agent")]);
    assert!(
        matches!(&events[..], [Body::Notice { message, .. }] if message.contains("collab")),
        "{events:?}"
    );
}

/// Codex gets these on its command line, where they come before the person's own settings.
#[test]
fn rig_auth_003_every_session_starts_with_these_tools_off() {
    for approvals in [ApprovalPosture::AskFirst, ApprovalPosture::ProviderDefault] {
        for resume in [None, Some("thread-1".into())] {
            let open = OpenSession {
                cwd: "/work".into(),
                resume: resume.map(ProviderSessionId),
                approvals,
                trusted_workspace: false,
            };
            let launch = codex().launch(&open, None).expect("a program");
            let off = [
                "web_search=\"disabled\"",
                "features.apps=false",
                "features.plugins=false",
                "features.image_generation=false",
                "features.connectors=false",
                "features.multi_agent_v2=false",
                "features.multi_env_copy_file=false",
            ];
            let mut expected = vec!["app-server", "--listen", "stdio://"];
            expected.extend(off.into_iter().flat_map(|off| ["-c", off]));
            assert_eq!(launch.args, expected);
        }
    }
}

/// RIG-AUTH-003. Where Codex runs commands without asking, no turn starts unless its sandbox
/// is known to hold them. That depends on what Codex reports, whatever the host asked for.
#[test]
fn rig_auth_003_a_session_that_does_not_ask_needs_a_sandbox_that_holds() {
    let (work, full) = ("workspaceWrite", "dangerFullAccess");
    let (yes, no) = (json!(true), json!(false));
    let (starts, fails) = (json!({"exitCode": 0}), json!({"exitCode": 1}));
    let (seen, here) = (TESTED_VERSION, TESTED_HOST);
    // The version, the host, what Codex reports, the answer to the sandbox check, and why
    // the session closes, if it does.
    let cases = [
        (seen, here, "on-request", work, &no, &starts, None),
        (seen, here, "on-request", "readOnly", &no, &starts, None),
        (seen, here, "never", work, &no, &starts, None),
        (
            seen,
            here,
            "on-request",
            work,
            &yes,
            &starts,
            Some("use the network"),
        ),
        (
            seen,
            here,
            "on-request",
            work,
            &Value::Null,
            &starts,
            Some("did not say"),
        ),
        (
            seen,
            here,
            "on-request",
            work,
            &no,
            &fails,
            Some("could not see its sandbox start"),
        ),
        (
            seen,
            here,
            "on-request",
            full,
            &no,
            &starts,
            Some("without a sandbox"),
        ),
        (
            seen,
            here,
            "never",
            full,
            &no,
            &starts,
            Some("without a sandbox"),
        ),
        (
            "0.0.1",
            here,
            "on-request",
            work,
            &no,
            &starts,
            Some("Codex 0.0.1 on"),
        ),
        (
            seen,
            "linux-x86_64",
            "on-request",
            work,
            &no,
            &starts,
            Some("on linux-x86_64"),
        ),
        (
            seen,
            "windows-x86_64",
            "on-request",
            work,
            &no,
            &starts,
            Some("on windows-x86_64"),
        ),
        // It asks before every command, so an unknown sandbox only means that nothing can
        // be allowed.
        (seen, here, "untrusted", work, &yes, &starts, None),
        (seen, here, "untrusted", work, &no, &fails, None),
        (seen, "linux-x86_64", "untrusted", work, &no, &starts, None),
        ("0.0.1", here, "untrusted", work, &no, &starts, None),
    ];
    for (version, host, policy, sandbox, network, check, why) in cases {
        for resume in [None, Some("thread-1".into())] {
            let what = format!("{version} {host} {policy} {sandbox} {network} {check} {resume:?}");
            let codex = Codex {
                host: host.into(),
                ..codex()
            };
            let open = OpenSession {
                cwd: "/work".into(),
                resume,
                approvals: ApprovalPosture::ProviderDefault,
                trusted_workspace: false,
            };
            let mut connection = work::connect(&codex, RunId(1), &open);
            connection.start(&mut Vec::new());
            let agent = json!({"id": 1, "result": {"userAgent": format!("zrig/{version}")}});
            feed(&mut *connection, &[agent]);
            // The person was quicker than Codex.
            let submit = |text: &str| Operation::Submit { text: text.into() };
            operate(&mut *connection, "early", submit("hi"));
            let mut reply = opened(policy, sandbox);
            reply["result"]["sandbox"]["networkAccess"] = network.clone();
            let (mut events, mut written) = feed_exactly(&mut *connection, &reply);
            if written.iter().any(is_sandbox_check) {
                let (more, then) = feed_exactly(&mut *connection, &sandbox_check(check.clone()));
                events.extend(more);
                written.extend(then);
            }
            let is_ready = |body: &Body| matches!(body, Body::SessionReady { .. });
            let early =
                |body: &Body| matches!(body, Body::OpRejected { op, .. } if op.0 == "early");
            let said = events.iter().any(|body| {
                matches!(body, Body::Notice { level: Level::Warning, message }
                    if message.contains("So the session was closed")
                        && why.is_some_and(|why| message.contains(why)))
            });
            assert_eq!(said, why.is_some(), "{what}: {events:?}");
            assert_eq!(
                events.iter().any(is_ready),
                why.is_none(),
                "{what}: {events:?}"
            );
            assert_eq!(
                events.iter().any(early),
                why.is_some(),
                "{what}: {events:?}"
            );
            // Nothing that starts a turn goes out, not now and not later.
            let (_, later) = operate(&mut *connection, "late", submit("again"));
            written.extend(later);
            let turns = written.iter().filter(|message| is_turn_start(message));
            assert_eq!(
                turns.count(),
                if why.is_some() { 0 } else { 2 },
                "{what}: {written:?}"
            );
            // Nobody reads "you can still talk to Codex" about a session that is over.
            let talk = |body: &Body| matches!(body, Body::Notice { message, .. } if message.contains("still talk"));
            assert!(
                why.is_none() || !events.iter().any(talk),
                "{what}: {events:?}"
            );
        }
    }
}

fn is_turn_start(message: &Value) -> bool {
    message["method"] == json!("turn/start")
}

#[test]
fn rig_auth_003_a_sandbox_that_cannot_start_is_not_reported_as_active() {
    let failed = json!({"exitCode": 1, "stdout": "",
        "stderr": "bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted\n"});
    let refused = json!({"id": "sandbox-check", "error": {"code": -32601, "message": "no"}});
    let cases = [
        (
            sandbox_check(failed),
            "cannot run commands on this computer",
        ),
        (refused, "could not check"),
        // Codex's exit code when the time runs out.
        (sandbox_check(json!({"exitCode": 124})), "could not check"),
        (sandbox_check(json!({})), "could not check"),
    ];
    for (reply, expected) in cases {
        let (mut connection, events, written) = checking(TESTED_HOST, "workspaceWrite");
        assert!(events.is_empty(), "ready before the check: {events:?}");
        assert!(connection.opening(), "open before the check");
        assert!(
            written.len() == 1 && is_sandbox_check(&written[0]),
            "{written:?}"
        );
        assert_eq!(
            written[0]["params"]["sandboxPolicy"]["type"],
            "workspaceWrite"
        );

        let (events, written) = feed_exactly(&mut *connection, &reply);
        assert!(!connection.opening(), "with a result or without one");
        let [
            Body::SessionReady { sandbox, .. },
            Body::Notice {
                level: Level::Warning,
                message,
            },
        ] = &events[..]
        else {
            panic!("{events:?}")
        };
        assert_eq!(*sandbox, Sandbox::Unknown);
        assert!(message.contains(expected), "{message}");
        assert!(message.contains("still talk to Codex"), "{message}");
        assert!(
            !message.contains("without"),
            "suggests leaving the sandbox: {message}"
        );
        // Talking to Codex still works.
        assert!(
            written.len() == 1 && is_turn_start(&written[0]),
            "{written:?}"
        );
    }
}

/// A sandbox that starts counts only where it was seen what it stops. On a Mac there is
/// no set-up to point to if it doesn't start.
#[test]
fn rig_auth_003_a_sandbox_that_starts_counts_only_on_a_tested_host() {
    let fails = Some("because its sandbox does not start");
    for (host, exit, state, expected) in [
        ("macos-aarch64", 0, Sandbox::Active, None),
        ("macos-aarch64", 71, Sandbox::Unknown, fails),
        ("macos-x86_64", 0, Sandbox::Unknown, None),
        ("linux-x86_64", 0, Sandbox::Unknown, None),
    ] {
        let (mut connection, events, written) = checking(host, "workspaceWrite");
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Body::SessionReady { .. }))
        );
        assert!(written.len() == 1 && is_sandbox_check(&written[0]));
        let reply = sandbox_check(json!({"exitCode": exit}));
        let (events, _) = feed_exactly(&mut *connection, &reply);
        let Some(Body::SessionReady { sandbox, .. }) = events.first() else {
            panic!("{events:?}")
        };
        assert_eq!(*sandbox, state, "{host} {exit}");
        let told = events.iter().find_map(|event| match event {
            Body::Notice {
                level: Level::Warning,
                message,
            } => Some(message.as_str()),
            _ => None,
        });
        assert_eq!(told.is_some(), expected.is_some(), "{told:?}");
        assert!(told.is_none_or(|told| told.contains(expected.unwrap_or_default())));
        assert!(told.is_none_or(|told| !told.contains("OpenAI's steps")));
    }
}

#[test]
fn rig_auth_003_a_file_change_is_not_called_safe_when_the_sandbox_cannot_start() {
    let change = [
        json!({"method": "turn/started",
            "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}}),
        json!({"method": "item/started", "params": {"threadId": "thread-1", "turnId": "turn-1",
            "item": {"id": "file-1", "type": "fileChange", "changes": [
                {"path": "/work/a.txt", "kind": {"type": "add"}, "diff": "x"}]}}}),
        json!({"id": 0, "method": "item/fileChange/requestApproval",
            "params": {"threadId": "thread-1", "turnId": "turn-1", "itemId": "file-1"}}),
    ];
    for (host, exit, within) in [
        (TESTED_HOST, 0, true),
        (TESTED_HOST, 1, false),
        ("macos-aarch64", 0, true),
        ("macos-aarch64", 71, false),
        ("macos-x86_64", 0, false),
        ("linux-x86_64", 0, false),
    ] {
        let (mut connection, ..) = checking(host, "workspaceWrite");
        feed_exactly(&mut *connection, &sandbox_check(json!({"exitCode": exit})));
        let (events, _) = feed(&mut *connection, &change);
        let Some(Body::RequestOpened(request)) = events.last() else {
            panic!("{events:?}")
        };
        // The evidence named is the one from this very host.
        let expected = if within {
            Access::Within(Basis::ProbedCase(Probed {
                provider_version: TESTED_VERSION.into(),
                host: host.into(),
            }))
        } else {
            Access::Unknown
        };
        let access = &request.approval().expect("approval").access;
        assert_eq!(*access, expected, "{host} {exit}");
    }
}

#[test]
fn rig_auth_003_changed_settings_during_the_sandbox_check_end_the_run() {
    let (mut connection, ..) = checking(TESTED_HOST, "workspaceWrite");
    let changed = json!({"method": "thread/settings/updated", "params": {"threadId": "thread-1",
        "threadSettings": {"approvalPolicy": "never", "approvalsReviewer": "user",
            "cwd": "/work", "sandboxPolicy": {"type": "dangerFullAccess"}}}});
    let messages = [changed, sandbox_check(json!({"exitCode": 0}))];
    let (events, written) = feed(&mut *connection, &messages);
    assert!(
        matches!(events[..], [Body::Notice { .. }, Body::OpRejected { .. }]),
        "{events:?}"
    );
    assert!(written.is_empty(), "{written:?}");
}

#[test]
fn an_exit_during_the_sandbox_check_rejects_the_waiting_input() {
    let (mut connection, ..) = checking(TESTED_HOST, "workspaceWrite");
    let mut out = Vec::new();
    connection.receive(Input::Exited(Exit { code: Some(1) }), &mut out);
    let (events, _) = split(out);
    assert!(
        matches!(
            events[..],
            [
                Body::OpRejected { .. },
                Body::RunEnded {
                    resumable: None,
                    ..
                }
            ]
        ),
        "{events:?}"
    );
}

#[test]
fn a_run_that_ends_while_it_opens_is_not_opening() {
    let mut connection = connect(1, None, ApprovalPosture::AskFirst);
    let mut out = Vec::new();
    connection.start(&mut out);
    assert!(connection.opening());
    connection.receive(Input::Exited(Exit { code: Some(1) }), &mut out);
    assert!(!connection.opening());
}

/// With the network a command can reach more than the sandbox shows, so nothing counts as
/// inside it.
#[test]
fn rig_auth_003_a_sandbox_with_the_network_is_unknown() {
    // A session that reads by itself doesn't open with such a sandbox: see `reads`.
    for approvals in [ApprovalPosture::AskFirst, ApprovalPosture::ProviderDefault] {
        for kind in ["workspaceWrite", "readOnly"] {
            for (network, warning) in [
                (json!(false), None),
                (json!(true), Some("lets commands use the network")),
                (Value::Null, Some("did not say whether commands")),
                (json!("restricted"), Some("did not say whether commands")),
            ] {
                if kind == "readOnly" && approvals == ApprovalPosture::AskFirst {
                    continue; // Closed for another reason.
                }
                let label = format!("{approvals:?} {kind} {network}");
                let mut connection = connect(1, None, approvals);
                connection.start(&mut Vec::new());
                let mut open = opened("untrusted", kind);
                open["result"]["sandbox"]["networkAccess"] = network.clone();
                let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
                let (events, _) = feed(&mut *connection, &[agent, open.clone()]);
                let state = events.iter().find_map(|body| match body {
                    Body::SessionReady { sandbox, .. } => Some(*sandbox),
                    _ => None,
                });
                let expected = match warning {
                    None => Sandbox::Active,
                    Some(_) => Sandbox::Unknown,
                };
                assert_eq!(state, Some(expected), "{label}: {events:?}");
                let warnings: Vec<_> = events
                    .iter()
                    .filter_map(|body| match body {
                        Body::Notice {
                            level: Level::Warning,
                            message,
                        } => Some(message),
                        _ => None,
                    })
                    .collect();
                assert_eq!(warnings.len(), usize::from(warning.is_some()), "{label}");
                for message in warnings {
                    assert!(message.contains(warning.unwrap_or_default()), "{message}");
                    assert!(message.contains("cannot approve anything"), "{message}");
                }

                let turn = json!({"method": "turn/started",
                    "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}});
                let added = json!([{"path": "/work/a.txt", "kind": {"type": "add"},
                    "diff": "one"}]);
                let messages = [turn, file_item(added), file_request()];
                let (events, _) = feed(&mut *connection, &messages);
                let Some(Body::RequestOpened(request)) = events.last() else {
                    panic!("{label}: {events:?}")
                };
                let expected = if warning.is_none() && approvals == ApprovalPosture::AskFirst {
                    within()
                } else {
                    Access::Unknown
                };
                let access = &request.approval().expect("an approval").access;
                assert_eq!(*access, expected, "{label}");

                // Whatever it was, a change ends the session.
                let mut settings = json!({"approvalPolicy": "untrusted",
                    "approvalsReviewer": "user", "cwd": "/work",
                    "sandboxPolicy": open["result"]["sandbox"]});
                settings["sandboxPolicy"]["networkAccess"] = json!(network != json!(true));
                let changed = json!({"method": "thread/settings/updated",
                    "params": {"threadId": "thread-1", "threadSettings": settings}});
                let mut out = Vec::new();
                connection.receive(Input::Stdout(format!("{changed}\n").into_bytes()), &mut out);
                assert_eq!(out.last(), Some(&Output::CloseInput), "{label}");
            }
        }
    }
}

#[test]
fn the_sandbox_is_checked_only_where_a_command_can_show_it() {
    for (host, sandbox) in [
        ("windows-x86_64", "readOnly"),
        ("macos-aarch64", "dangerFullAccess"),
        (TESTED_HOST, "dangerFullAccess"),
    ] {
        let (_, events, written) = checking(host, sandbox);
        assert!(!written.iter().any(is_sandbox_check), "{host} {sandbox}");
        let ready = |event: &Body| {
            matches!(
                event,
                Body::SessionReady {
                    sandbox: Sandbox::Unknown,
                    ..
                }
            )
        };
        assert!(events.iter().any(ready), "{events:?}");
    }
}

/// A hook of the user's own can let Codex edit without a request. Nobody then has to
/// believe that they approved it.
#[test]
fn rig_auth_003_an_edit_that_codex_did_not_ask_about_is_named() {
    let asks = "untrusted";
    // Which request names the edit, if any: one that can be answered, one before the edit
    // is known, or one that the adapter refuses at once.
    let (never, open, early, refused) = (0, 1, 2, 3);
    for (policy, request, status, said) in [
        (asks, never, "completed", Some("Codex made this edit")),
        (asks, never, "failed", Some("Codex tried this edit")),
        // A hook refused it, so nothing was changed.
        (asks, never, "declined", None),
        (asks, open, "completed", None),
        (asks, open, "failed", None),
        (asks, early, "completed", None),
        (asks, refused, "completed", None),
        // Here Codex edits without asking anyway.
        ("on-request", never, "completed", None),
        ("never", never, "completed", None),
    ] {
        let what = format!("{policy} {request} {status}");
        let posture = ApprovalPosture::ProviderDefault;
        let mut connection = running_as(1, TESTED_VERSION, posture, policy, "workspaceWrite");
        let started = file_item(json!([{"path": "/work/a.txt", "kind": {"type": "add"},
            "diff": "one"}]));
        let mut completed = started.clone();
        completed["method"] = json!("item/completed");
        completed["params"]["item"]["status"] = json!(status);
        let mut unknown = file_request();
        unknown["method"] = json!("item/new/requestApproval");
        let messages = match request {
            0 => vec![started, completed],
            1 => vec![started, file_request(), completed],
            2 => vec![file_request(), started, completed],
            _ => vec![started, unknown, completed],
        };
        let (events, _) = feed(&mut *connection, &messages);
        let notices = notices(&events);
        assert_eq!(
            notices.len(),
            usize::from(said.is_some()),
            "{what}: {events:?}"
        );
        let Some(said) = said else { continue };
        assert!(notices[0].starts_with(said), "{what}: {notices:?}");
        // Right at the edit, after its end.
        let [.., Body::ItemEnded { .. }, Body::Notice { level, .. }] = &events[..] else {
            panic!("{what}: {events:?}")
        };
        assert_eq!(*level, Level::Warning, "{what}");
    }
}

fn notices(events: &[Body]) -> Vec<&str> {
    let mut said = Vec::new();
    for body in events {
        if let Body::Notice { message, .. } = body {
            said.push(message.as_str());
        }
    }
    said
}

/// Where such an edit went is said too, if that is not an ordinary place in the project.
#[test]
fn rig_auth_003_an_edit_without_a_request_names_an_unusual_place() {
    const MADE: &str = "Codex made this edit without asking you";
    const HOOK: &str = "A hook of your own may have allowed it.";
    let changes = |paths: &[&str]| {
        let change = |path: &&str| json!({"path": path, "kind": {"type": "add"}, "diff": "x"});
        Value::from(paths.iter().map(change).collect::<Vec<_>>())
    };
    let into = "/work/.git/hooks/b";
    for (changes, expected) in [
        (changes(&["/work/a"]), format!("{MADE}: /work/a. {HOOK}")),
        (
            changes(&["/x/a"]),
            format!("{MADE}: /x/a. {HOOK} Outside the project: /x/a."),
        ),
        (
            changes(&["/work/../a"]),
            format!("{MADE}: /work/../a. {HOOK} Outside the project: /work/../a."),
        ),
        // Both paths of a move count.
        (
            moving(into),
            format!("{MADE}: /work/a, {into}. {HOOK} In .git: {into}."),
        ),
        (
            changes(&["/work/sub/.GIT/b"]),
            format!("{MADE}: /work/sub/.GIT/b. {HOOK} In .git: /work/sub/.GIT/b."),
        ),
        // The unusual ones are named even if they come last.
        (
            changes(&["/work/a", "/work/b", "/work/c", "/work/d", into, "/x/a"]),
            format!(
                "{MADE}: /work/a, /work/b, /work/c and 3 more. {HOOK} Outside the project: \
                 /x/a. In .git: {into}."
            ),
        ),
        // Files that cannot be shown.
        (json!("new"), format!("{MADE}. {HOOK}")),
    ] {
        let mut connection = running(1, TESTED_VERSION);
        let started = file_item(changes);
        let mut completed = started.clone();
        completed["method"] = json!("item/completed");
        completed["params"]["item"]["status"] = json!("completed");
        let (events, _) = feed(&mut *connection, &[started, completed]);
        // The recordings' folder is another one here, also inside a sentence.
        let real = resolved_tmp().join("replay-work").display().to_string();
        assert_eq!(
            notices(&events).join("\n").replace(&real, "/work"),
            expected
        );
    }
}
