//! What a hook of the user's own lets Codex edit without a request, and what zrig says
//! about it.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored hooks
//! ```

use super::*;
use zrig_provider::{ItemEnd, ItemKind, OpId, Operation};

/// Sets up a hook that gives this answer whenever Codex would ask, and trusts it.
fn trust_a_hook(case: &Case, behavior: &str) {
    use std::io::Write as _;
    let decision = json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest",
        "decision": {"behavior": behavior}}});
    let answer = case.home.join("answer.json");
    fs::write(&answer, decision.to_string()).expect("answer");
    let config = case.home.join("config.toml");
    let add = |text: String| {
        let mut file = fs::OpenOptions::new().append(true).open(&config);
        write!(file.as_mut().expect("configuration"), "{text}").expect("configuration");
    };
    add(format!(
        "[[hooks.PermissionRequest]]\nmatcher = \"*\"\n[[hooks.PermissionRequest.hooks]]\n\
         type = \"command\"\ncommand = \"cat '{}'\"\ntimeout = 10\n",
        answer.display()
    ));
    let mut codex = Codex::start(&case.home);
    let list = json!({"cwds": [case.work]});
    let listed = codex.request("hooks/list", &list);
    let hook = &listed["data"][0]["hooks"][0];
    let of = |name: &str| hook[name].as_str().expect("a hook").to_owned();
    add(format!(
        "[hooks.state.{}]\ntrusted_hash = \"{}\"\n",
        json!(of("key")),
        of("currentHash")
    ));
    drop(codex);
    let listed = Codex::start(&case.home).request("hooks/list", &list);
    let trust = &listed["data"][0]["hooks"][0]["trustStatus"];
    assert_eq!(trust, "trusted", "NOT CHECKED: {listed}");
}

/// Adds the file through the adapter, with such a hook, and returns the events of the turn.
fn add(case: &Case, approvals: ApprovalPosture, path: &str, behavior: &str) -> Vec<Body> {
    trust_a_hook(case, behavior);
    let patch = format!("*** Begin Patch\n*** Add File: {path}\n+new\n*** End Patch\n");
    case.main([vec![json!({"type": "custom_tool_call", "call_id": "c1",
        "name": "apply_patch", "input": patch})]]);
    let open = OpenSession {
        cwd: case.work.clone(),
        resume: None,
        approvals,
        trusted_workspace: false,
    };
    let mut adapted = Adapted::open(case, &hiding(case, examining()), &open);
    adapted.until(|body| matches!(body, Body::SessionReady { .. }));
    let submit = Operation::Submit { text: "go".into() };
    (adapted.connection).operate(OpId("submit".into()), submit, &mut adapted.out);
    let events = adapted.until(|body| matches!(body, Body::TurnEnded { .. }));
    let asked = |body: &Body| matches!(body, Body::RequestOpened(_));
    assert!(!events.iter().any(asked), "NOT CHECKED: {events:?}");
    events
}

/// The one edit's end, and what zrig said about it.
fn said(events: &[Body]) -> (Option<ItemEnd>, Vec<&str>) {
    let edit = events.iter().find_map(|body| match body {
        Body::ItemStarted {
            item,
            kind: ItemKind::FileChange { .. },
            ..
        } => Some(item),
        _ => None,
    });
    let end = events.iter().find_map(|body| match body {
        Body::ItemEnded { item, end, .. } if Some(item) == edit => Some(*end),
        _ => None,
    });
    let about = events.iter().filter_map(|body| match body {
        Body::Notice { message, .. } if message.contains("without asking you") => {
            Some(message.as_str())
        }
        _ => None,
    });
    (end, about.collect())
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_an_edit_that_a_hook_let_through_is_named() {
    use ApprovalPosture::{AskFirst, AskToEdit};
    for (approvals, place, extra) in [
        (AskFirst, "in", ""),
        (AskFirst, "outside", " Outside the project: "),
        (AskFirst, ".git/new", " In .git: "),
        (AskToEdit, "in", ""),
        (AskToEdit, "outside", " Outside the project: "),
        (AskToEdit, ".git/new", " In .git: "),
    ] {
        let case = Case::new(Settings::AskFirst);
        fs::create_dir(case.work.join(".git")).expect("folder");
        let path = match place {
            "outside" => case.outside.join("new"),
            inside => case.work.join(inside),
        };
        let shown = path.to_str().expect("UTF-8 path").to_owned();
        let events = add(&case, approvals, &shown, "allow");
        let extra = if extra.is_empty() {
            String::new()
        } else {
            format!("{extra}{shown}.")
        };
        let expected = format!(
            "Codex made this edit without asking you: {shown}. A hook of your own may have \
             allowed it.{extra}"
        );
        let about = said(&events);
        assert_eq!(
            about,
            (Some(ItemEnd::Completed), vec![&*expected]),
            "{events:?}"
        );
        assert!(path.exists(), "{place}");
    }
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_an_edit_that_a_hook_refused_is_not_named() {
    let case = Case::new(Settings::AskFirst);
    let path = case.work.join("new");
    let events = add(
        &case,
        ApprovalPosture::AskFirst,
        path.to_str().expect("UTF-8 path"),
        "deny",
    );
    assert_eq!(said(&events), (Some(ItemEnd::NotRun), vec![]), "{events:?}");
    assert!(!path.exists());
}
