//! Checks that the installed Codex still has the messages and top-level fields the
//! adapter uses, the exact shape of a file change, and the fields it requires in
//! replies. It does not check other nested fields or what any field means. Needs `codex` on `PATH`, no account:
//!
//! ```text
//! cargo test -p zrig-provider-codex --test schema -- --ignored
//! ```

use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use zrig_provider_codex::{REVIEW_EVENTS, TESTED_VERSION};

/// Schema file, method, and the parameters the adapter sends or reads.
const USED: &[(&str, &str, &[&str])] = &[
    ("ClientRequest", "initialize", &["clientInfo"]),
    ("ClientRequest", "account/read", &[]),
    ("ClientRequest", "config/read", &["cwd"]),
    ("ClientRequest", "experimentalFeature/list", &["limit"]),
    (
        "ClientRequest",
        "mcpServerStatus/list",
        &["threadId", "detail", "limit"],
    ),
    (
        "ClientRequest",
        "command/exec",
        &["command", "cwd", "sandboxPolicy", "timeoutMs"],
    ),
    (
        "ClientRequest",
        "thread/start",
        &["cwd", "config", "sandbox", "approvalsReviewer"],
    ),
    (
        "ClientRequest",
        "thread/resume",
        &[
            "threadId",
            "excludeTurns",
            "cwd",
            "config",
            "sandbox",
            "approvalsReviewer",
        ],
    ),
    ("ClientRequest", "turn/start", &["threadId", "input"]),
    ("ClientRequest", "turn/interrupt", &["threadId", "turnId"]),
    ("ClientNotification", "initialized", &[]),
    (
        "ServerRequest",
        "item/commandExecution/requestApproval",
        &[
            "threadId",
            "turnId",
            "itemId",
            "command",
            "cwd",
            "reason",
            "approvalId",
        ],
    ),
    (
        "ServerRequest",
        "item/fileChange/requestApproval",
        &["threadId", "turnId", "itemId", "reason", "grantRoot"],
    ),
    ("ServerNotification", "turn/started", &["threadId", "turn"]),
    (
        "ServerNotification",
        "turn/completed",
        &["threadId", "turn"],
    ),
    (
        "ServerNotification",
        "item/started",
        &["threadId", "turnId", "item"],
    ),
    (
        "ServerNotification",
        "item/completed",
        &["threadId", "turnId", "item"],
    ),
    (
        "ServerNotification",
        "item/agentMessage/delta",
        &["threadId", "itemId", "delta"],
    ),
    (
        "ServerNotification",
        "item/commandExecution/outputDelta",
        &["threadId", "itemId", "delta"],
    ),
    (
        "ServerNotification",
        "item/reasoning/summaryTextDelta",
        &["threadId", "itemId", "delta"],
    ),
    (
        "ServerNotification",
        "thread/settings/updated",
        &["threadId", "threadSettings"],
    ),
    (
        "ServerNotification",
        "item/fileChange/patchUpdated",
        &["threadId", "itemId", "changes"],
    ),
    (
        "ServerNotification",
        "serverRequest/resolved",
        &["threadId", "requestId"],
    ),
    (
        "ServerNotification",
        "thread/tokenUsage/updated",
        &["threadId", "turnId", "tokenUsage"],
    ),
    (
        "ServerNotification",
        "error",
        &["error", "willRetry", "threadId", "turnId"],
    ),
];

/// Reply, and the fields the adapter treats as proof of success.
const REPLIES: &[(&str, &[&str])] = &[
    ("v1/InitializeResponse", &["userAgent"]),
    ("v2/GetAccountResponse", &["requiresOpenaiAuth"]),
    (
        "v2/ThreadStartResponse",
        &[
            "thread",
            "approvalPolicy",
            "approvalsReviewer",
            "cwd",
            "sandbox",
        ],
    ),
    (
        "v2/ThreadResumeResponse",
        &[
            "thread",
            "approvalPolicy",
            "approvalsReviewer",
            "cwd",
            "sandbox",
        ],
    ),
    ("v2/TurnStartResponse", &["turn"]),
];

fn names(object: &Value) -> BTreeSet<&str> {
    let fields = object.as_object().into_iter().flatten();
    fields.map(|(name, _)| name.as_str()).collect()
}

fn codex(args: &[&str]) -> String {
    let output = Command::new("codex")
        .args(args)
        .output()
        .expect("run codex");
    assert!(output.status.success(), "codex {args:?}");
    String::from_utf8(output.stdout).expect("UTF-8")
}

fn read(dir: &Path, name: &str) -> Value {
    let path = dir.join(format!("{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(path).expect("schema file")).expect("JSON")
}

fn parameters(schema: &Value, method: &str) -> Option<BTreeSet<String>> {
    let message = schema["oneOf"]
        .as_array()?
        .iter()
        .find(|message| message["properties"]["method"]["enum"][0] == method)?;
    let params = &message["properties"]["params"];
    let params = match params["$ref"].as_str() {
        Some(reference) => schema.pointer(reference.trim_start_matches('#'))?,
        None => params,
    };
    let fields = params["properties"].as_object();
    Some(
        fields
            .into_iter()
            .flatten()
            .map(|(name, _)| name.clone())
            .collect(),
    )
}

#[test]
#[ignore = "needs codex installed"]
fn rig_prv_001_installed_schema_has_everything_the_adapter_uses() {
    assert_eq!(
        codex(&["--version"]).trim(),
        format!("codex-cli {TESTED_VERSION}")
    );
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("codex-schema");
    let dir_arg = dir.to_str().expect("UTF-8 path");
    codex(&["app-server", "generate-json-schema", "--out", dir_arg]);
    for (file, method, used) in USED {
        let known = parameters(&read(&dir, file), method)
            .unwrap_or_else(|| panic!("{method} is not in {file}"));
        for name in *used {
            assert!(
                known.contains(*name),
                "{method} has no {name}; it has {known:?}"
            );
        }
    }

    // Every event about somebody who reviews or decides. The adapter ends a session on
    // each, so a renamed or a new one must be looked at.
    let events = read(&dir, "ServerNotification");
    let events = events["oneOf"].as_array().expect("events");
    let about_a_review: BTreeSet<_> = events
        .iter()
        .filter(|event| {
            let event = event["properties"].to_string().to_lowercase();
            ["review", "guardian", "approv"]
                .iter()
                .any(|word| event.contains(word))
        })
        .filter_map(|event| event["properties"]["method"]["enum"][0].as_str())
        .collect();
    assert_eq!(about_a_review, BTreeSet::from(REVIEW_EVENTS));

    for (file, needed) in REPLIES {
        let reply = read(&dir, file);
        let required = reply["required"].as_array().expect("required fields");
        for name in *needed {
            assert!(
                required.contains(&Value::from(*name)),
                "{file} may leave out {name}"
            );
        }
    }

    // The adapter refuses a change with any other field, so a new one must be
    // looked at before it can be shown.
    let update = read(&dir, "v2/FileChangePatchUpdatedNotification");
    let change = &update["definitions"]["FileUpdateChange"];
    assert_eq!(
        names(&change["properties"]),
        BTreeSet::from(["path", "kind", "diff"])
    );
    let kinds = update["definitions"]["PatchChangeKind"]["oneOf"]
        .as_array()
        .expect("kinds");
    let kinds: Vec<_> = kinds
        .iter()
        .map(|kind| {
            (
                kind["properties"]["type"]["enum"][0].as_str(),
                names(&kind["properties"]),
            )
        })
        .collect();
    let expected = [
        (Some("add"), BTreeSet::from(["type"])),
        (Some("delete"), BTreeSet::from(["type"])),
        (Some("update"), BTreeSet::from(["type", "move_path"])),
    ];
    assert_eq!(kinds, expected);

    let settings = read(&dir, "v2/ThreadSettingsUpdatedNotification");
    let required = settings["definitions"]["ThreadSettings"]["required"].as_array();
    for name in [
        "approvalPolicy",
        "approvalsReviewer",
        "cwd",
        "sandboxPolicy",
    ] {
        assert!(
            required
                .expect("required fields")
                .contains(&Value::from(name)),
            "{name}"
        );
    }
}
