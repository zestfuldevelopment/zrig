//! What zrig says when the person's own settings let commands use the network. No model
//! is called.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored network
//! ```

use super::*;
use zrig_provider::{Level, ProviderSessionId};

/// Codex passes the setting on to the session, so zrig calls nothing in it safe.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_session_with_the_network_has_an_unknown_sandbox() {
    for network in [false, true] {
        let case = Case::new(Settings::AskFirst);
        case.main([vec![text("done")]]);
        let (mut codex, thread) = case.open();
        case.turn(&mut codex, &thread, refuse);
        drop(codex);

        let config = case.home.join("config.toml");
        let before = fs::read_to_string(&config).expect("configuration");
        let own = format!("{before}\n[sandbox_workspace_write]\nnetwork_access = {network}\n");
        fs::write(&config, &own).expect("configuration");
        for resume in [None, Some(ProviderSessionId(thread))] {
            let open = OpenSession {
                cwd: case.work.clone(),
                resume,
                approvals: ApprovalPosture::AskFirst,
                trusted_workspace: false,
            };
            let codex = zrig_provider_codex::Codex::default();
            let mut session = Adapted::open(&case, &codex, &open);
            // The warning follows the opening in the same output.
            let events = session.until(|body| matches!(body, Body::SessionReady { .. }));
            let state = events.iter().find_map(|body| match body {
                Body::SessionReady { sandbox, .. } => Some(*sandbox),
                _ => None,
            });
            let warned = events.iter().any(|body| {
                matches!(body, Body::Notice { level: Level::Warning, message }
                    if message.contains("lets commands use the network"))
            });
            let probed = TESTED_HOSTS.contains(&codex.host.as_str());
            let expected = if probed && !network {
                Sandbox::Active
            } else {
                Sandbox::Unknown
            };
            println!(
                "network {network}, resumed {}: {state:?}",
                open.resume.is_some()
            );
            assert_eq!(state, Some(expected), "{events:?}");
            assert_eq!(warned, network, "{events:?}");
        }
        assert_eq!(fs::read_to_string(&config).expect("configuration"), own);
    }
}
