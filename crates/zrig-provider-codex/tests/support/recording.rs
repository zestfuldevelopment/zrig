//! Reads the recordings, for the tests and for the probe that makes them.

use serde_json::Value;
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
