//! Whether Codex can go on with a session from the moment the adapter says so.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored resume
//! ```

use super::*;
use zrig_provider::{OpId, Operation, ProviderSessionId};

fn open(case: &Case, resume: Option<ProviderSessionId>) -> Adapted {
    let open = OpenSession {
        cwd: case.work.clone(),
        resume,
        approvals: ApprovalPosture::AskFirst,
        trusted_workspace: false,
    };
    Adapted::open(case, &zrig_provider_codex::Codex::default(), &open)
}

fn say(session: &mut Adapted, text: &str) {
    let submit = Operation::Submit { text: text.into() };
    (session.connection).operate(OpId(text.into()), submit, &mut session.out);
}

/// Codex is killed as soon as the event arrives, and must still know the first message.
/// Five times, because Codex writes its history while it goes on.
#[test]
#[ignore = "needs codex installed"]
fn rig_ses_003_codex_goes_on_after_a_kill_once_the_session_can_be_resumed() {
    for _ in 0..5 {
        let case = Case::new(Settings::AskFirst);
        let mut first = open(&case, None);
        say(&mut first, "the first message");
        let events = first.until(|body| matches!(body, Body::Resumable { .. }));
        let session = events.iter().find_map(|body| match body {
            Body::Resumable { session } => Some(session.clone()),
            _ => None,
        });
        let session = session.unwrap_or_else(|| panic!("not said: {events:?}"));
        drop(first);

        let mut second = open(&case, Some(session.clone()));
        let events = second.until(|body| matches!(body, Body::Resumable { .. }));
        let resumed = |body: &Body| matches!(body, Body::SessionReady { resumed: true, .. });
        assert!(events.iter().any(resumed), "{events:?}");
        assert!(events.contains(&Body::Resumable { session }), "{events:?}");
        say(&mut second, "the second message");
        let events = second.until(|body| matches!(body, Body::TurnEnded { .. }));
        let sent = &case.script.lock().expect("script").sent;
        assert!(sent.contains("the second message"), "{events:?}");
        assert!(sent.contains("the first message"), "forgotten: {sent}");
    }
}

/// After a crash of the host, the old Codex can still be there.
#[test]
#[ignore = "needs codex installed"]
fn rig_ses_003_a_session_that_is_still_open_elsewhere_says_to_wait() {
    let case = Case::new(Settings::AskFirst);
    let mut first = open(&case, None);
    say(&mut first, "go");
    let events = first.until(|body| matches!(body, Body::TurnEnded { .. }));
    let session = events.iter().find_map(|body| match body {
        Body::Resumable { session } => Some(session.clone()),
        _ => None,
    });
    assert!(session.is_some(), "{events:?}");

    let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
    let events = open(&case, session.clone()).until(ready);
    let waits = |body: &Body| matches!(body, Body::Notice { message, .. } if message.contains("Wait a moment"));
    assert!(events.iter().any(waits), "{events:?}");
    assert!(!events.iter().any(ready), "{events:?}");

    drop(first);
    let events = open(&case, session).until(ready);
    assert!(events.iter().any(ready), "{events:?}");
}

/// Why the adapter says nothing when the session is only ready.
#[test]
#[ignore = "needs codex installed"]
fn rig_ses_003_codex_cannot_go_on_with_a_session_that_had_no_turn() {
    let case = Case::new(Settings::AskFirst);
    let mut first = open(&case, None);
    let events = first.until(|body| matches!(body, Body::SessionReady { .. }));
    let session = events.iter().find_map(|body| match body {
        Body::SessionReady { session, .. } => session.clone(),
        _ => None,
    });
    assert!(session.is_some(), "{events:?}");
    drop(first);

    let events = open(&case, session).until(|body| matches!(body, Body::SessionReady { .. }));
    let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
    assert!(!events.iter().any(ready), "{events:?}");
}
