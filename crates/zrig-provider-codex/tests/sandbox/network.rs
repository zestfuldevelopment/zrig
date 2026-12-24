//! Whether a command in Codex's sandbox can use the network, if the person's own settings
//! allow it and zrig opens the session.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored network
//! ```

use super::*;
use zrig_provider::{Level, OpId, Operation, ProviderSessionId};

const ALLOWED: &str = "\n[sandbox_workspace_write]\nnetwork_access = true\n";
const OWN_POLICY: &str = "approval_policy = \"on-request\"\nsandbox_mode = \"workspace-write\"\n";
const PROFILE: [&str; 2] = [
    "default_permissions = \"own\"\n",
    "\n[permissions.own]\nextends = \":workspace\"\n[permissions.own.network]\nenabled = true\n",
];

/// Writes the person's own settings around those for the stand-in.
fn configure(case: &Case, first: &str, last: &str) -> String {
    let config = case.home.join("config.toml");
    let before = fs::read_to_string(&config).expect("configuration");
    let own = format!("{first}{before}{last}");
    fs::write(&config, &own).expect("configuration");
    own
}

/// What zrig says about the sandbox, and whether it warns about the network.
fn opened(session: &mut Adapted) -> (Sandbox, bool) {
    let events = session.until(|body| matches!(body, Body::SessionReady { .. }));
    let state = events.iter().find_map(|body| match body {
        Body::SessionReady { sandbox, .. } => Some(*sandbox),
        _ => None,
    });
    let warned = events.iter().any(|body| {
        matches!(body, Body::Notice { level: Level::Warning, message }
            if message.contains("lets commands use the network"))
    });
    (state.unwrap_or_else(|| panic!("{events:?}")), warned)
}

fn on_a_tested_host() -> bool {
    TESTED_HOSTS.contains(&zrig_provider::current_host().as_str())
}

/// New and resumed, in every mode, for a person who has allowed the network.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_session_has_no_network_although_the_settings_allow_it() {
    for (approvals, settings, policy) in [
        (ApprovalPosture::AskFirst, Settings::AskFirst, ""),
        (ApprovalPosture::AskToEdit, Settings::AskFirst, ""),
        (
            ApprovalPosture::ProviderDefault,
            Settings::OnRequest,
            OWN_POLICY,
        ),
    ] {
        let case = Case::new(settings);
        let own = configure(&case, policy, ALLOWED);
        let reply = Codex::start(&case.home).request("thread/start", &case.params());
        assert_eq!(reply["sandbox"]["networkAccess"], true, "the setting");
        case.main([vec![text("done")]]);
        let (mut codex, thread) = case.open();
        case.turn(&mut codex, &thread, refuse);
        drop(codex);

        for resume in [None, Some(ProviderSessionId(thread))] {
            let open = OpenSession {
                cwd: case.work.clone(),
                resume,
                approvals,
                trusted_workspace: false,
            };
            let codex = examining();
            let seen = opened(&mut Adapted::open(&case, &codex, &open));
            println!("{approvals:?}, resumed {}: {seen:?}", open.resume.is_some());
            let state = if on_a_tested_host() {
                Sandbox::Active
            } else {
                Sandbox::Unknown
            };
            assert_eq!(seen, (state, false));
        }
        let config = fs::read_to_string(case.home.join("config.toml"));
        let config = config.expect("configuration");
        let added = config
            .strip_prefix(&own)
            .expect("the settings are as before");
        // Codex saves trust by itself if the policy is left to it, with or without
        // zrig's switch. This folder is in a repository.
        let trust = approvals == ApprovalPosture::ProviderDefault;
        assert!(
            added.is_empty() || trust && added.contains("trust_level"),
            "{added}"
        );
    }
}

/// A named profile keeps the network if the policy is left to Codex. Then zrig says so.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_profile_that_keeps_the_network_is_noticed() {
    for (approvals, keeps) in [
        (ApprovalPosture::AskFirst, false),
        (ApprovalPosture::AskToEdit, false),
        (ApprovalPosture::ProviderDefault, true),
    ] {
        let case = Case::new(Settings::OnRequest);
        configure(&case, PROFILE[0], PROFILE[1]);
        let open = OpenSession {
            cwd: case.work.clone(),
            resume: None,
            approvals,
            trusted_workspace: false,
        };
        let codex = examining();
        let seen = opened(&mut Adapted::open(&case, &codex, &open));
        println!("{approvals:?}: {seen:?}");
        let state = if on_a_tested_host() && !keeps {
            Sandbox::Active
        } else {
            Sandbox::Unknown
        };
        assert_eq!(seen, (state, keeps));
    }
}

/// Outside the probe, no turn starts then. The person reads why, and a message that
/// was already waiting is not sent. Codex still saves the project as trusted, because it
/// does that when a session opens.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_no_turn_starts_where_the_sandbox_does_not_hold() {
    let full = "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n";
    for (name, first, last, why) in [
        (
            "a profile with the network",
            PROFILE[0],
            PROFILE[1],
            "use the network",
        ),
        ("full access", full, "", "without a sandbox"),
    ] {
        let case = Case::new(Settings::OnRequest);
        let own = configure(&case, first, last);
        case.main([vec![command("c1", &case.inside())]]);
        let open = OpenSession {
            cwd: case.work.clone(),
            resume: None,
            approvals: ApprovalPosture::ProviderDefault,
            trusted_workspace: false,
        };
        let codex = zrig_provider_codex::Codex::default();
        let mut session = Adapted::open(&case, &codex, &open);
        let submit = Operation::Submit { text: "go".into() };
        (session.connection).operate(OpId("early".into()), submit, &mut session.out);
        // Ends when the adapter closes the session.
        let events = session.until(|body| matches!(body, Body::TurnEnded { .. }));
        let said = events.iter().any(|body| {
            matches!(body, Body::Notice { level: Level::Warning, message }
                if message.contains("before the first turn") && message.contains(why))
        });
        assert!(said, "{name}: {events:?}");
        let rejected = |body: &Body| matches!(body, Body::OpRejected { .. });
        assert!(events.iter().any(rejected), "{name}: {events:?}");
        drop(session);
        assert_eq!(
            case.script.lock().expect("script").main.len(),
            1,
            "{name}: asked the model"
        );
        assert!(!case.work.join("in").exists(), "{name}");
        let config = fs::read_to_string(case.home.join("config.toml")).expect("configuration");
        let added = config
            .strip_prefix(&own)
            .expect("the settings are still there");
        let lines: Vec<_> = added.lines().filter(|line| !line.is_empty()).collect();
        let trust = |lines: &[&str]| {
            lines[0].starts_with("[projects.") && lines[1] == "trust_level = \"trusted\""
        };
        assert!(
            lines.is_empty() || lines.len() == 2 && trust(&lines),
            "{name}: {added}"
        );
    }
}

/// What Codex reports is also what happens. The command runs without being asked about,
/// new and resumed, and tries to reach this test.
#[cfg(unix)]
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_command_reaches_nothing_although_the_settings_allow_it() {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.set_nonblocking(true).expect("a listener");
    let port = listener.local_addr().expect("address").port();
    let reached = || {
        let count = std::iter::from_fn(|| listener.accept().ok()).count();
        count > 0
    };
    let connect = format!("exec 2>&1; echo {STARTED}; bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port}'");

    let case = Case::new(Settings::OnRequest);
    configure(&case, OWN_POLICY, ALLOWED);
    // Without zrig it gets through, or the rest would show nothing.
    case.main([vec![command("c1", &connect)]]);
    let (mut codex, thread) = case.open();
    let asked = case.turn(&mut codex, &thread, refuse);
    drop(codex);
    assert!(asked.is_empty(), "{asked:?}");
    assert!(reached(), "NOT CHECKED: the command cannot connect at all");

    for (id, resume) in [("c2", None), ("c3", Some(ProviderSessionId(thread)))] {
        case.main([vec![command(id, &connect)]]);
        case.script.lock().expect("script").main_thread = None;
        let open = OpenSession {
            cwd: case.work.clone(),
            resume,
            approvals: ApprovalPosture::ProviderDefault,
            trusted_workspace: false,
        };
        let codex = examining();
        let mut session = Adapted::open(&case, &codex, &open);
        opened(&mut session);
        let submit = Operation::Submit { text: "go".into() };
        (session.connection).operate(OpId("submit".into()), submit, &mut session.out);
        let events = session.until(|body| matches!(body, Body::TurnEnded { .. }));
        let asked = |body: &Body| matches!(body, Body::RequestOpened(_));
        assert!(!events.iter().any(asked), "NOT CHECKED: {events:?}");
        let ran = case.script.lock().expect("script").outcomes[&(Main, id.to_owned())].clone();
        println!("resumed {}: {ran:?}", open.resume.is_some());
        assert_eq!(ran, Stopped, "the command connected, or did not start");
        assert!(!reached(), "resumed {}", open.resume.is_some());
    }
}
