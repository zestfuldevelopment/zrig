//! When a session that works in the sandbox opens, and when it is closed instead.
//! Synthetic messages.

use super::*;

fn answered(version: &str) -> Value {
    json!({"id": 1, "result": {"userAgent": format!("zrig/{version} (test)")}})
}

/// A session up to these messages. The sandbox check is not answered.
fn after(messages: &[Value]) -> (Box<dyn Connection>, Vec<Body>, Vec<Value>, bool) {
    let mut connection = connect(1, None, ApprovalPosture::SandboxOnly);
    let mut out = Vec::new();
    connection.start(&mut out);
    for message in messages {
        let line = format!("{message}\n").into_bytes();
        connection.receive(Input::Stdout(line), &mut out);
    }
    let closed = out
        .iter()
        .any(|output| matches!(output, Output::CloseInput));
    let (events, written) = split(out);
    (connection, events, written, closed)
}

fn is_ready(events: &[Body]) -> bool {
    let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
    events.iter().any(ready)
}

fn is_told(events: &[Body], part: &str) -> bool {
    let told = |body: &Body| matches!(body, Body::Notice { message, .. } if message.contains(part));
    events.iter().any(told)
}

#[test]
fn rig_auth_003_sandbox_only_names_its_policy_and_opens_after_the_check() {
    let works = sandbox_check(json!({"exitCode": 0}));
    let (_, events, written, closed) = after(&[
        answered(TESTED_VERSION),
        opened("on-request", "workspaceWrite"),
        works,
    ]);
    let start = written.iter().find(|it| it["method"] == "thread/start");
    let params = &start.expect("thread/start")["params"];
    assert_eq!(params["approvalPolicy"], "on-request");
    assert_eq!(params["sandbox"], "workspace-write");
    assert_eq!(params["approvalsReviewer"], "user");
    let projects = params["config"]["projects"].as_object().expect("projects");
    assert!(projects.values().all(|it| it["trust_level"] == "untrusted"));
    assert!(is_ready(&events) && !closed, "{events:?}");
    assert!(is_told(&events, "in its sandbox without asking"));
    assert!(is_told(&events, "read files outside the workspace"));
    assert!(is_told(&events, "Your own Codex rules and hooks"));
}

/// Nothing falls back to asking first or to the user's own settings.
#[test]
fn rig_auth_003_sandbox_only_closes_when_codex_agrees_to_something_else() {
    for (policy, sandbox) in [
        ("untrusted", "workspaceWrite"),
        ("never", "workspaceWrite"),
        ("on-request", "dangerFullAccess"),
        ("on-request", "readOnly"),
    ] {
        let messages = [answered(TESTED_VERSION), opened(policy, sandbox)];
        let (_, events, _, closed) = after(&messages);
        assert!(closed && !is_ready(&events), "{policy} {sandbox}");
        assert!(is_told(&events, "so the session was closed"), "{events:?}");
    }
    let mut reviewed = opened("on-request", "workspaceWrite");
    reviewed["result"]["approvalsReviewer"] = json!("auto_review");
    let (_, events, _, closed) = after(&[answered(TESTED_VERSION), reviewed]);
    assert!(closed && !is_ready(&events), "{events:?}");
}

#[test]
fn rig_auth_003_sandbox_only_opens_no_session_with_a_version_that_was_not_tested() {
    let (_, events, written, closed) = after(&[answered("0.180.0")]);
    assert!(closed && !is_ready(&events), "{events:?}");
    assert!(is_told(&events, "0.180.0"), "{events:?}");
    let asked = |it: &Value| it["method"] == "thread/start";
    assert!(!written.iter().any(asked), "{written:?}");
}

#[test]
fn rig_auth_003_sandbox_only_closes_when_the_sandbox_does_not_start() {
    let error = json!({"id": "sandbox-check", "error": {"code": -32601, "message": "no"}});
    for reply in [
        sandbox_check(json!({"exitCode": 1})),
        sandbox_check(json!({"exitCode": 124})),
        error,
    ] {
        let (connection, events, _, closed) = after(&[
            answered(TESTED_VERSION),
            opened("on-request", "workspaceWrite"),
            reply,
        ]);
        assert!(closed && !is_ready(&events), "{events:?}");
        assert!(!connection.opening());
        assert!(
            !is_told(&events, "You can still talk to Codex"),
            "{events:?}"
        );
    }
}

/// So the host refuses it. When asking first, this file change would count as inside.
#[test]
fn rig_auth_003_no_request_of_a_sandbox_only_session_counts_as_inside() {
    for (posture, policy, counts) in [
        (ApprovalPosture::AskFirst, "untrusted", true),
        (ApprovalPosture::SandboxOnly, "on-request", false),
    ] {
        let mut connection = running_as(1, TESTED_VERSION, posture, policy, "workspaceWrite");
        let item = json!({"method": "item/started", "params": {"threadId": "thread-1",
            "turnId": "turn-1", "item": {"id": "change-1", "type": "fileChange", "status":
            "inProgress", "changes": [{"path": "/work/new.txt", "kind": {"type": "add"}, "diff": "x"}]}}});
        let request = json!({"id": 0, "method": "item/fileChange/requestApproval", "params":
            {"threadId": "thread-1", "turnId": "turn-1", "itemId": "change-1"}});
        let (events, _) = feed(&mut *connection, &[item, request]);
        let Some(Body::RequestOpened(request)) = events.last() else {
            panic!("{events:?}")
        };
        let access = &request.approval().expect("approval").access;
        assert_eq!(*access == within(), counts, "{posture:?}: {access:?}");
        assert_eq!(*access == Access::Unknown, !counts, "{posture:?}");
        // Neither does a command.
        assert_eq!(access_of_command(&mut *connection), Access::Unknown);
    }
}

fn access_of_command(connection: &mut dyn Connection) -> Access {
    let (events, _) = feed(connection, &[approval(json!(1), json!({}))]);
    match events.last() {
        Some(Body::RequestOpened(request)) => request.approval().expect("approval").access.clone(),
        other => panic!("{other:?}"),
    }
}
