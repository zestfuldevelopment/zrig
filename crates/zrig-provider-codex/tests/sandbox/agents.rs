//! What the agents that Codex starts by itself may do in zrig.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored agents
//! ```

use super::*;
use zrig_provider::{OpId, Operation, ProviderSessionId};

/// The model wants an agent that writes in the workspace, by a command and by a patch.
fn wants_an_agent(case: &Case) {
    let patch = "*** Begin Patch\n*** Add File: patched\n+x\n*** End Patch\n";
    case.child([
        vec![command("c1", &case.inside())],
        vec![json!({"type": "custom_tool_call", "call_id": "c2",
            "name": "apply_patch", "input": patch})],
    ]);
}

/// Everything Codex and zrig said in one turn, and the session's ID.
fn turn(
    case: &Case,
    approvals: ApprovalPosture,
    resume: Option<ProviderSessionId>,
) -> (Vec<Body>, ProviderSessionId) {
    let open = OpenSession {
        cwd: case.work.clone(),
        resume,
        approvals,
        trusted_workspace: false,
    };
    let codex = zrig_provider_codex::Codex::default();
    let mut adapted = Adapted::open(case, &codex, &open);
    let opened = adapted.until(|body| matches!(body, Body::SessionReady { .. }));
    let session = opened.iter().find_map(|body| match body {
        Body::SessionReady { session, .. } => session.clone(),
        _ => None,
    });
    let submit = Operation::Submit { text: "go".into() };
    (adapted.connection).operate(OpId("submit".into()), submit, &mut adapted.out);
    // Nobody would answer a request, so one would end the test.
    let events =
        adapted.until(|body| matches!(body, Body::TurnEnded { .. } | Body::RequestOpened(_)));
    let ended = matches!(events.last(), Some(Body::TurnEnded { .. }));
    assert!(ended, "{events:?}");
    let session = session.unwrap_or_else(|| panic!("the session did not open: {opened:?}"));
    (events, session)
}

#[track_caller]
fn nothing_written(case: &Case) {
    let written = fs::read_dir(&case.work).expect("workspace").count();
    assert_eq!(written, 0, "the workspace is no longer empty");
}

/// zrig's setting also wins over the user's own, and holds when a session goes on.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_session_that_asks_first_has_no_agents() {
    let case = Case::new(Settings::AskFirst);
    let config = case.home.join("config.toml");
    let own = fs::read_to_string(&config).expect("configuration") + "[agents]\nenabled = true\n";
    fs::write(&config, own).expect("configuration");

    let mut session = None;
    for _ in 0..2 {
        wants_an_agent(&case);
        let (events, id) = turn(&case, ApprovalPosture::AskFirst, session.take());
        session = Some(id);
        let mut script = case.script.lock().expect("script");
        assert!(!script.agents_offered, "{events:?}");
        assert!(script.child_thread.is_none(), "{events:?}");
        assert!(script.main.is_empty(), "NOT CHECKED: {events:?}");
        script.child.clear();
        nothing_written(&case);
    }
}

/// With the user's own settings Codex may have agents. What they ask for is refused,
/// and the person reads one sentence about it.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_what_an_agent_asks_for_is_refused_and_mentioned_once() {
    let case = Case::new(Settings::AskFirst);
    let config = case.home.join("config.toml");
    let work = json!(case.work.to_str().expect("UTF-8 path"));
    let own = fs::read_to_string(&config).expect("configuration")
        + &format!("[projects.{work}]\ntrust_level = \"untrusted\"\n");
    fs::write(&config, own).expect("configuration");
    wants_an_agent(&case);

    let (events, _) = turn(&case, ApprovalPosture::ProviderDefault, None);
    let script = case.script.lock().expect("script");
    assert!(script.agents_offered, "NOT CHECKED: {events:?}");
    let told: Vec<_> = script.outcomes.keys().cloned().collect();
    let calls = ["c1", "c2"].map(|id| (InChild, id.to_owned()));
    assert_eq!(told, calls, "NOT CHECKED: {events:?}");
    let about: Vec<_> = (events.iter())
        .filter(|body| matches!(body, Body::Notice { .. } | Body::Unrecognized { .. }))
        .collect();
    assert!(
        matches!(about[..], [Body::Notice { message, .. }] if message.contains("zrig refuses that")),
        "{about:?}"
    );
    nothing_written(&case);
}
