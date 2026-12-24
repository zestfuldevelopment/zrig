//! Reads the recordings, for the tests and for the probe that makes them.

use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

pub fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// Adds the sandbox check to a recording from before the adapter sent it. The question
/// and the reply come from `sandbox-starts`, which is another run. The files keep what
/// was recorded.
pub fn with_sandbox_check(trace: &str) -> String {
    if trace.contains("command/exec") {
        return trace.to_owned();
    }
    let other = fs::read_to_string(fixtures().join("sandbox-starts.jsonl")).expect("trace");
    let mut check = other
        .lines()
        .filter(|line| line.contains("sandbox-check"))
        .map(|line| serde_json::from_str::<Value>(line).expect("trace line"));
    let (mut question, reply) = (check.next().expect("check"), check.next().expect("reply"));
    let mut lines = Vec::new();
    for line in trace.lines() {
        lines.push(line.to_owned());
        let line: Value = serde_json::from_str(line).expect("trace line");
        let sandbox = &line["provider"]["result"]["sandbox"];
        if sandbox.is_object() {
            question["host"]["params"]["sandboxPolicy"] = sandbox.clone();
            lines.extend([question.to_string(), reply.to_string()]);
        }
    }
    lines.join("\n")
}

/// The features that zrig switches off.
pub const FEATURES: [&str; 5] = [
    "apps",
    "plugins",
    "image_generation",
    "multi_agent_v2",
    "multi_env_copy_file",
];

/// Codex's answers when everything that zrig switches off is off.
pub fn all_off() -> [Value; 2] {
    let features = FEATURES.map(|name| json!({"name": name, "enabled": false}));
    [
        json!({"id": "settings-check", "result": {"config": {"web_search": "disabled"}}}),
        json!({"id": "features-check", "result": {"data": features}}),
    ]
}

/// Codex's answer about the MCP servers in a thread, when each of them is off.
pub fn servers_off(names: &[&str]) -> Value {
    let one = |name| json!({"name": name, "runtimeStatus": "disabled", "tools": {}});
    let all: Vec<_> = names.iter().map(one).collect();
    json!({"id": "servers-check", "result": {"data": all, "nextCursor": null}})
}

/// Adds the questions about these to a recording from before the adapter sent them, and
/// the answers that let a session open. All are made up. The files keep what was recorded.
pub fn with_settings_check(trace: &str) -> String {
    if trace.contains("config/read") {
        return trace.to_owned();
    }
    let questions = [
        json!({"host": {"id": "settings-check", "method": "config/read",
            "params": {"cwd": "/work"}}}),
        json!({"host": {"id": "features-check", "method": "experimentalFeature/list",
            "params": {"limit": 1000}}}),
    ];
    let answers = all_off().map(|answer| json!({"provider": answer}));
    let mut lines = Vec::new();
    let mut asks_first = false;
    for line in trace.lines() {
        lines.push(line.to_owned());
        let line: Value = serde_json::from_str(line).expect("trace line");
        if line["open"].is_object() {
            asks_first = line["open"]["ask_first"] == true;
        }
        if line["host"]["method"] == "account/read" {
            lines.extend(questions.iter().chain(&answers).map(Value::to_string));
        }
        let opened = &line["provider"]["result"];
        if !asks_first && opened["thread"].is_object() && opened["sandbox"].is_object() {
            let question = json!({"host": {"id": "servers-check",
                "method": "mcpServerStatus/list", "params": {"threadId": opened["thread"]["id"],
                    "detail": "toolsAndAuthOnly", "limit": 1000}}});
            let answer = json!({"provider": servers_off(&[])});
            lines.extend([question.to_string(), answer.to_string()]);
        }
    }
    lines.join("\n")
}

/// Every text that is the folder `from`, or a path in it, names `to` instead.
pub fn renamed(value: Value, from: &str, to: &str) -> Value {
    let text = |text: String| match text.strip_prefix(from) {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => format!("{to}{rest}"),
        _ => text,
    };
    match value {
        Value::String(value) => Value::String(text(value)),
        Value::Array(items) => {
            let items = items.into_iter();
            items.map(|item| renamed(item, from, to)).collect()
        }
        Value::Object(fields) => {
            let fields = fields.into_iter();
            fields
                .map(|(name, field)| (text(name), renamed(field, from, to)))
                .collect()
        }
        other => other,
    }
}

/// The recordings in which Codex's word on the network was kept. Before 2026-12-23 the
/// probe dropped that field, so the others are played as if Codex had said no. That is
/// assumed, not recorded.
const WITH_NETWORK: [&str; 3] = [
    "sandbox-cannot-start",
    "sandbox-starts",
    "stand-in-refuse-begun",
];

pub fn with_network(name: &str, trace: &str) -> String {
    let kept = trace.contains("\"networkAccess\"");
    assert_eq!(kept, WITH_NETWORK.contains(&name), "{name}");
    let complete = |line: &str| {
        let mut line: Value = serde_json::from_str(line).expect("trace line");
        for place in [
            "/provider/result/sandbox",
            "/provider/params/threadSettings/sandboxPolicy",
        ] {
            let sandbox = line.pointer_mut(place).and_then(Value::as_object_mut);
            if let Some(sandbox) = sandbox.filter(|sandbox| sandbox["type"] != "dangerFullAccess") {
                sandbox.entry("networkAccess").or_insert(json!(false));
            }
        }
        line.to_string()
    };
    let lines: Vec<String> = trace.lines().map(complete).collect();
    lines.join("\n")
}
