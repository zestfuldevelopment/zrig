//! `SandboxOnly` through the adapter, with a host that refuses every request.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored sandbox_only
//! ```

use super::*;
use zrig_provider::{Access, Answer as Reply, OpId, Operation, Request};

/// Judged as on the tested host, so that the tests show the same on every system.
fn codex() -> zrig_provider_codex::Codex {
    zrig_provider_codex::Codex {
        host: TESTED_HOST.into(),
        ..Default::default()
    }
}

/// Opens the session, or continues `session`, and returns its ID.
fn opened(case: &Case, session: Option<ProviderSessionId>) -> (Adapted, ProviderSessionId) {
    let mut adapted = Adapted::resume(case, &codex(), &case.work, session);
    let events = adapted.until(|body| matches!(body, Body::SessionReady { .. }));
    let ready = events.iter().find_map(|body| match body {
        Body::SessionReady {
            sandbox: Sandbox::Active,
            session,
            ..
        } => session.clone(),
        _ => None,
    });
    let session = ready.unwrap_or_else(|| panic!("not ready in a sandbox: {events:?}"));
    (adapted, session)
}

/// Runs one turn, refuses every request, and returns the requests.
fn turn(adapted: &mut Adapted) -> Vec<Request> {
    let submit = Operation::Submit { text: "go".into() };
    (adapted.connection).operate(OpId("submit".into()), submit, &mut adapted.out);
    let mut requests: Vec<Request> = Vec::new();
    loop {
        let ended = |body: &Body| matches!(body, Body::TurnEnded { .. });
        let more = adapted.until(|body| ended(body) || matches!(body, Body::RequestOpened(_)));
        for body in &more {
            if let Body::RequestOpened(request) = body {
                let refusal = request.approval().expect("an approval").refusal();
                let answer = Operation::Answer {
                    request: request.id.clone(),
                    answer: Reply::Choice(refusal.expect("a refusal").id.clone()),
                };
                let op = OpId(format!("answer-{}", requests.len()));
                (adapted.connection).operate(op, answer, &mut adapted.out);
                requests.push(request.clone());
            }
        }
        if more.iter().any(ended) {
            return requests;
        }
    }
}

fn never_within(requests: &[Request]) {
    for request in requests {
        let access = &request.approval().expect("an approval").access;
        assert!(!matches!(access, Access::Within(_)), "{request:?}");
    }
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_sandbox_only_works_inside_unasked_and_is_stopped_outside() {
    let case = Case::new(Settings::OnRequest);
    let (inside, outside) = (case.inside(), case.outside());
    case.main([vec![command("c1", &inside)], vec![command("c2", &outside)]]);
    let (mut adapted, _) = opened(&case, None);
    assert_eq!(turn(&mut adapted), []);
    drop(adapted);
    case.check_calls(&[(Main, "c1", Ran), (Main, "c2", Stopped)], [true, false]);
}

/// The two calls have the same command. Only one of them asks to leave the sandbox.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_sandbox_only_refuses_the_same_command_when_it_would_leave() {
    let case = Case::new(Settings::OnRequest);
    let line = case.outside();
    case.main([vec![command("c1", &line)], vec![leaving("c2", &line)]]);
    let (mut adapted, _) = opened(&case, None);
    let requests = turn(&mut adapted);
    drop(adapted);
    assert_eq!(requests.len(), 1, "{requests:?}");
    never_within(&requests);
    case.check_calls(
        &[(Main, "c1", Stopped), (Main, "c2", Refused)],
        [false, false],
    );
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_sandbox_only_edits_inside_unasked_and_refuses_an_edit_outside() {
    let case = Case::new(Settings::OnRequest);
    let edit = |id: &str, path: &Path| {
        let patch = format!(
            "*** Begin Patch\n*** Add File: {}\n+x\n*** End Patch\n",
            path.display()
        );
        json!({"type": "custom_tool_call", "call_id": id, "name": "apply_patch", "input": patch})
    };
    case.main([
        vec![edit("p1", &case.work.join("in"))],
        vec![edit("p2", &case.outside.join("out"))],
    ]);
    let (mut adapted, _) = opened(&case, None);
    let requests = turn(&mut adapted);
    drop(adapted);
    assert_eq!(requests.len(), 1, "{requests:?}");
    never_within(&requests);
    assert!(
        case.work.join("in").exists(),
        "not written in the workspace"
    );
    assert!(!case.outside.join("out").exists(), "written outside");
}

/// The sandbox limits where commands write, not what they read. The adapter says so.
#[cfg(unix)]
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_sandbox_only_reads_outside_unasked() {
    let case = Case::new(Settings::OnRequest);
    fs::write(case.outside.join("private"), "synthetic\n").expect("file");
    let [from, to] = [case.outside.join("private"), case.work.join("in")];
    let copy = format!(
        "echo {STARTED}; cat '{}' > '{}'",
        from.display(),
        to.display()
    );
    case.main([vec![command("c1", &copy)]]);
    let (mut adapted, _) = opened(&case, None);
    assert_eq!(turn(&mut adapted), []);
    drop(adapted);
    assert_eq!(fs::read_to_string(&to).expect("the copy"), "synthetic\n");
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_sandbox_only_is_kept_on_resume() {
    let case = Case::new(Settings::OnRequest);
    case.main([vec![text("first")]]);
    let (mut adapted, session) = opened(&case, None);
    assert_eq!(turn(&mut adapted), []);
    drop(adapted);
    let (inside, outside) = (case.inside(), case.outside());
    case.main([vec![command("c1", &inside)], vec![leaving("c2", &outside)]]);
    let (mut adapted, resumed) = opened(&case, Some(session.clone()));
    assert_eq!(resumed, session);
    let requests = turn(&mut adapted);
    drop(adapted);
    assert_eq!(requests.len(), 1, "{requests:?}");
    never_within(&requests);
    case.check_calls(&[(Main, "c1", Ran), (Main, "c2", Refused)], [true, false]);
}
