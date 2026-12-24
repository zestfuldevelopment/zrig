//! Who decides about requests: a person, or a subagent that Codex starts for it
//! (`auto_review`). No model is called.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored reviewer
//! ```

use super::*;
use zrig_provider::ProviderSessionId;

/// Who decides if nobody is named, with `on-request` and with `untrusted`. If a new
/// version fails here, OpenAI has changed the default, and the notes need it.
const UNNAMED: [&str; 2] = ["user", "user"];

fn unnamed(case: &Case) -> Value {
    let mut params = case.params();
    let fields = params.as_object_mut().expect("an object");
    fields.remove("approvalsReviewer");
    params
}

/// Codex chooses a subagent by itself only if it talks to OpenAI, so no test with the
/// stand-in shows it. Here it is signed out and gets no message.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_codex_keeps_to_the_reviewer_it_is_given() {
    let all = [
        (Settings::OnRequest, "on-request", UNNAMED[0]),
        (Settings::AskFirst, "untrusted", UNNAMED[1]),
    ];
    for (settings, policy, default) in all {
        let case = Case::new(settings);
        for (mut params, expected) in [(case.params(), "user"), (unnamed(&case), default)] {
            params["modelProvider"] = json!("openai");
            let reply = Codex::start(&case.home).request("thread/start", &params);
            let named = &params["approvalsReviewer"];
            println!("{policy}, named {named}: {}", reply["approvalsReviewer"]);
            assert_eq!(reply["modelProvider"], "openai");
            assert_eq!(reply["approvalPolicy"], policy);
            // Codex chooses a subagent only with this sandbox.
            assert_eq!(reply["sandbox"]["type"], "workspaceWrite");
            assert_eq!(reply["approvalsReviewer"], expected, "{policy}, {named}");
        }
    }
}

/// Also if the person's own settings name a subagent, and when a session goes on.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_the_adapter_names_the_user_in_every_mode() {
    // A policy of their own closes a session that asks first, so that one gets none.
    let on_request = "approval_policy = \"on-request\"\nsandbox_mode = \"workspace-write\"\n";
    for (approvals, settings, own) in [
        (ApprovalPosture::AskFirst, Settings::AskFirst, ""),
        (ApprovalPosture::AskToEdit, Settings::AskFirst, ""),
        (
            ApprovalPosture::ProviderDefault,
            Settings::OnRequest,
            on_request,
        ),
    ] {
        let case = Case::new(settings);
        case.main([vec![text("done")]]);
        let (mut codex, thread) = case.open();
        case.turn(&mut codex, &thread, refuse);
        drop(codex);

        let config = case.home.join("config.toml");
        let before = fs::read_to_string(&config).expect("configuration");
        let named = format!("approvals_reviewer = \"auto_review\"\n{own}{before}");
        fs::write(&config, named).expect("configuration");
        let reply = Codex::start(&case.home).request("thread/start", &unnamed(&case));
        assert_eq!(reply["approvalsReviewer"], "auto_review", "the setting");

        for resume in [None, Some(ProviderSessionId(thread))] {
            let open = OpenSession {
                cwd: case.work.clone(),
                resume,
                approvals,
                trusted_workspace: false,
            };
            let codex = examining();
            let mut session = Adapted::open(&case, &codex, &open);
            let events = session.until(|body| matches!(body, Body::SessionReady { .. }));
            let ready = events.iter().find_map(|body| match body {
                Body::SessionReady {
                    approver, resumed, ..
                } => Some((*approver, *resumed)),
                _ => None,
            });
            println!("{approvals:?}: {ready:?}");
            let probed = TESTED_HOSTS.contains(&codex.host.as_str());
            let user = if probed {
                Approver::User
            } else {
                Approver::Unknown
            };
            let expected = Some((user, open.resume.is_some()));
            assert_eq!(ready, expected, "{approvals:?}: {events:?}");
        }
    }
}
