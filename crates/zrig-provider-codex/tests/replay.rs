//! Replays reduced traces without Codex, an account or a network.
//!
//! `<name>.jsonl` holds what the host and provider sent, reduced from a live
//! probe. `<name>.events.jsonl` holds the events the adapter must produce. To
//! rewrite the expected events after an intended change, run with
//! `ZRIG_BLESS=1` and review the diff.

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use zrig_provider::{
    Answer, ApprovalPosture, Body, Checker, ChoiceId, Connection, Event, Exit, Input, OpId,
    OpenSession, Operation, Output, Provider, ProviderSessionId, Rejection, RequestClose, RunId,
    Sandbox, Support,
};
use zrig_provider_codex::{Codex, TESTED_HOST, TESTED_VERSION};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// On the tested host, so results do not depend on where the tests run.
fn codex() -> Codex {
    Codex {
        host: TESTED_HOST.into(),
        ..Codex::default()
    }
}

fn connect(run: u64, resume: Option<&str>, approvals: ApprovalPosture) -> Box<dyn Connection> {
    let open = OpenSession {
        cwd: "/work".into(),
        resume: resume.map(ProviderSessionId::from),
        approvals,
        trusted_workspace: false,
    };
    codex().connect(RunId(run), &open)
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
    for line in trace.lines() {
        let line: Value = serde_json::from_str(line).expect("trace line");
        if let Some(message) = line.get("provider") {
            unread.extend(format!("{message}\n").bytes());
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
        }
        for output in out {
            match output {
                Output::Write(bytes) => {
                    let mut message: Value = serde_json::from_slice(&bytes).expect("host JSON");
                    if let Some(text) = message.pointer_mut("/params/input/0/text") {
                        *text = json!("synthetic text");
                    }
                    written.push(message);
                }
                Output::CloseInput => {}
                Output::CallbackReply { .. } => panic!("no callback was made"),
                Output::Event(event) => {
                    checker.observe(&event).expect("event rules");
                    if let Body::SessionReady { session: id, .. } = &event.body {
                        session = id.as_ref().map(|id| id.0.clone());
                    }
                    events.push(event);
                }
            }
        }
        if let Some(message) = line.get("host") {
            assert!(
                !written.is_empty(),
                "the trace has a host message we did not send: {message}"
            );
            assert_eq!(written.remove(0), *message);
        }
    }
    assert_eq!(
        written,
        [] as [Value; 0],
        "host messages the trace does not have"
    );
    events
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
            (!name.ends_with(".events")).then(|| (name, fs::read_to_string(path).expect("trace")))
        })
        .collect();
    traces.sort();
    assert_eq!(traces.len(), 17, "one trace per probe");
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

#[test]
fn rig_prv_001_read_boundaries_do_not_change_events() {
    for (name, trace) in traces() {
        let whole = replay(&trace, usize::MAX);
        for chunk in [1, 2, 3, 7, 64, 4096] {
            assert_eq!(replay(&trace, chunk), whole, "{name} in {chunk}-byte reads");
        }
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
        for reason in trace.split("\"reason\":\"").skip(1) {
            let fixed = [
                "synthetic reason\"",
                "command failed; retry without sandbox?\"",
            ];
            assert!(
                fixed.iter().any(|known| reason.starts_with(known)),
                "{name}"
            );
        }
        // Codex IDs are UUIDs. The reducer replaces them with short names.
        let long_id = trace
            .split(|c: char| !c.is_ascii_hexdigit() && c != '-')
            .find(|word| word.len() >= 32);
        assert_eq!(long_id, None, "{name}");
    }
}

/// Feeds messages and returns the events and the messages written.
fn feed(connection: &mut dyn Connection, messages: &[Value]) -> (Vec<Body>, Vec<Value>) {
    let mut out = Vec::new();
    for message in messages {
        connection.receive(Input::Stdout(format!("{message}\n").into_bytes()), &mut out);
    }
    split(out)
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
    let messages = [
        json!({"id": 1, "result": {"userAgent": format!("zrig/{version} (test)")}}),
        opened(policy, sandbox),
        turn,
    ];
    feed(&mut *connection, &messages);
    connection
}

fn opened(policy: &str, sandbox: &str) -> Value {
    json!({"id": 3, "result": {"thread": {"id": "thread-1"}, "approvalPolicy": policy,
        "sandbox": {"type": sandbox}}})
}

/// What the adapter says about one command request.
fn access(connection: &mut dyn Connection, extra: Value) -> Option<bool> {
    let (events, _) = feed(connection, &[approval(json!(0), extra)]);
    match events.last() {
        Some(Body::RequestOpened(request)) => request.expands_access,
        other => panic!("{other:?}"),
    }
}

fn approval(rpc_id: Value, extra: Value) -> Value {
    let mut params = json!({"threadId": "thread-1", "turnId": "turn-1", "itemId": "item-1",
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
    let item = json!({"method": "item/started", "params": {"threadId": "thread-1",
        "turnId": "turn-1", "item": {"id": "item-1", "type": "commandExecution", "command": "make"}}});
    feed(&mut *connection, &[item, approval(json!(0), json!({}))]);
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
    assert_eq!(events.len(), 3);
    assert!(
        events
            .iter()
            .all(|event| matches!(event, Body::Unrecognized { .. })),
        "{events:?}"
    );
    assert!(
        written
            .iter()
            .all(|message| message["error"]["code"] == json!(-32601))
    );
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
    assert_eq!(request.choices.len(), 2);
    assert!(request.refusal().is_some_and(|refusal| !refusal.ends_turn));
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, Body::Unrecognized { .. }))
            .count(),
        2
    );
}

#[test]
fn only_a_plain_request_in_a_probed_setup_stays_in_the_sandbox() {
    use ApprovalPosture::{AskFirst, ProviderDefault};
    let plain = || json!({"kind": "command", "commandActions": [], "startedAtMs": 1});
    let ask = |version, posture, policy, sandbox, extra| {
        access(
            &mut *running_as(1, version, posture, policy, sandbox),
            extra,
        )
    };
    let writable = "workspaceWrite";
    assert_eq!(
        ask(TESTED_VERSION, AskFirst, "untrusted", writable, plain()),
        Some(false)
    );

    // Each of these differs from the known case in one way.
    assert_eq!(
        ask("0.180.0", AskFirst, "untrusted", writable, plain()),
        None
    );
    assert_eq!(
        ask(
            TESTED_VERSION,
            ProviderDefault,
            "on-request",
            writable,
            plain()
        ),
        None
    );
    let full = "dangerFullAccess";
    assert_eq!(
        ask(TESTED_VERSION, ProviderDefault, "untrusted", full, plain()),
        None
    );
    for extra in [
        json!({"reason": "May I run this outside the sandbox?"}),
        json!({"kind": "humanCommand"}),
        json!({"newField": true}),
    ] {
        let label = extra.to_string();
        assert_eq!(
            ask(TESTED_VERSION, AskFirst, "untrusted", writable, extra),
            None,
            "{label}"
        );
    }
    let network = json!({"networkApprovalContext": {"host": "example.com"}});
    assert_eq!(
        ask(TESTED_VERSION, AskFirst, "untrusted", writable, network),
        Some(true)
    );
}

#[test]
fn a_sandbox_retry_without_its_marker_is_never_called_safe() {
    let retry =
        |id: Value| json!({"approvalId": id, "reason": "command failed; retry without sandbox?"});
    let mut connection = running(1, TESTED_VERSION);
    assert_eq!(
        access(&mut *connection, retry(json!("sandbox-retry:synthetic"))),
        Some(true)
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
            None,
            "{label}"
        );
    }
}

#[test]
fn a_file_change_outside_the_workspace_is_unknown() {
    for (path, expected) in [
        ("/work/src/main.rs", Some(false)),
        ("/elsewhere/main.rs", None),
        ("/work/../elsewhere", None),
        ("/workspace/main.rs", None),
        ("/work/.git/config", None),
        ("relative.rs", None),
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
        assert_eq!(request.expands_access, expected, "{path}");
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
fn rig_prv_001_every_capability_is_stated_and_evidence_is_per_version() {
    let record = codex().capabilities();
    assert_eq!(record.unstated(), []);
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
        (record.provider_version.as_str(), record.is_probed()),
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
        let mut connection = connect(1, None, ApprovalPosture::ProviderDefault);
        connection.start(&mut Vec::new());
        let agent = json!({"id": 1, "result": {"userAgent": format!("zrig/{version}")}});
        let (events, _) = feed(&mut *connection, &[agent, opened("on-request", sandbox)]);
        let Some(Body::SessionReady {
            sandbox: reported, ..
        }) = events.last()
        else {
            panic!("{events:?}")
        };
        assert_eq!(*reported, expected, "{version} {sandbox}");
    }
}
