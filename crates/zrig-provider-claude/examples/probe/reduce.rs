//! Reduces a recorded trace to the fields the adapter reads, with synthetic
//! identifiers and paths, so it can be committed.

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

pub struct Reducer {
    /// Local paths to replace, longest first.
    paths: Vec<(String, &'static str)>,
    ids: BTreeMap<String, String>,
}

impl Reducer {
    pub fn new(dir: &str) -> Self {
        let mut paths = vec![(dir.to_owned(), "/work")];
        paths.push((std::env::temp_dir().display().to_string(), "/tmp"));
        paths.extend(std::env::var("HOME").map(|home| (home, "/home/user")));
        Self {
            paths,
            ids: BTreeMap::new(),
        }
    }

    pub fn line(&mut self, line: &Value) -> Value {
        let mut line = line.clone();
        if let Some(message) = line.get("provider") {
            line = json!({"provider": provider(message)});
        }
        self.strings(&mut line);
        line
    }

    fn strings(&mut self, value: &mut Value) {
        match value {
            Value::String(text) => *text = self.text(text),
            Value::Array(list) => list.iter_mut().for_each(|v| self.strings(v)),
            Value::Object(map) => map.values_mut().for_each(|v| self.strings(v)),
            _ => {}
        }
    }

    fn text(&mut self, text: &str) -> String {
        let mut text = text.to_owned();
        for (path, replacement) in &self.paths {
            text = text.replace(path.as_str(), replacement);
        }
        let mut out = String::new();
        let mut rest = text.as_str();
        while !rest.is_empty() {
            if let Some((length, kind)) = identifier(rest) {
                let next = self.ids.len() + 1;
                let id = self
                    .ids
                    .entry(rest[..length].to_owned())
                    .or_insert_with(|| match kind {
                        "uuid" => format!("00000000-0000-4000-8000-{next:012}"),
                        prefix => format!("{prefix}synthetic_{next:02}"),
                    });
                out.push_str(id);
                rest = &rest[length..];
            } else {
                let step = rest.chars().next().map_or(1, char::len_utf8);
                out.push_str(&rest[..step]);
                rest = &rest[step..];
            }
        }
        out
    }
}

/// The length and kind of an identifier at the start of `text`.
fn identifier(text: &str) -> Option<(usize, &'static str)> {
    for prefix in ["msg_", "toolu_"] {
        if let Some(rest) = text.strip_prefix(prefix) {
            let length = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
            return (length > 0).then_some((prefix.len() + length, prefix));
        }
    }
    let uuid = text.as_bytes().get(..36)?;
    uuid.iter()
        .enumerate()
        .all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
        .then_some((36, "uuid"))
}

/// Reasoning is not copied, only whether there was any.
fn placeholder(from: &Value, to: &mut Value) {
    if let Some(thinking) = from["thinking"].as_str() {
        to["thinking"] = json!(if thinking.is_empty() {
            ""
        } else {
            "(reasoning)"
        });
    }
}

fn pick(value: &Value, keys: &[&str]) -> Value {
    let kept: Map<String, Value> = keys
        .iter()
        .filter_map(|key| Some(((*key).to_owned(), value.get(key)?.clone())))
        .collect();
    Value::Object(kept)
}

fn provider(message: &Value) -> Value {
    let top: &[&str] = match message["type"].as_str() {
        Some("system") => &[
            "type",
            "subtype",
            "session_id",
            "claude_code_version",
            "permissionMode",
        ],
        Some("stream_event") => &["type", "parent_tool_use_id", "event"],
        Some("assistant") => &["type", "parent_tool_use_id", "aborted", "message"],
        Some("user") => &["type", "parent_tool_use_id", "isReplay", "message"],
        Some("result") => &[
            "type",
            "subtype",
            "session_id",
            "is_error",
            "stop_reason",
            "terminal_reason",
            "result",
            "usage",
        ],
        Some("control_response") => &["type", "response"],
        _ => &["type", "subtype"],
    };
    let mut kept = pick(message, top);
    if message["subtype"] != "init" && message["type"] == "system" {
        kept = pick(message, &["type", "subtype"]);
    }
    if kept.get("usage").is_some() {
        // Real counts say something about the account. Keep only the shape.
        kept["usage"] = json!({
            "input_tokens": 10,
            "cache_read_input_tokens": 200,
            "cache_creation_input_tokens": 3000,
            "output_tokens": 40,
        });
    }
    if kept.get("response").is_some() {
        let response = &message["response"];
        kept["response"] = pick(response, &["subtype", "request_id"]);
        // A settings reply holds the user's own configuration. Keep one flag.
        if let Some(effective) = response["response"].get("effective") {
            let sandbox = effective
                .get("sandbox")
                .map_or_else(|| json!({}), |s| json!({"sandbox": pick(s, &["enabled"])}));
            kept["response"]["response"] = json!({"effective": sandbox});
        }
    }
    if kept.get("event").is_some() {
        let event = &message["event"];
        let mut short = pick(event, &["type", "index"]);
        if let Some(inner) = event.get("message") {
            short["message"] = pick(inner, &["id"]);
        }
        if let Some(block) = event.get("content_block") {
            short["content_block"] = pick(block, &["type"]);
        }
        if let Some(delta) = event
            .get("delta")
            .filter(|_| event["type"] == "content_block_delta")
        {
            short["delta"] = pick(delta, &["type", "text"]);
            placeholder(delta, &mut short["delta"]);
        }
        kept["event"] = short;
    }
    if kept.get("message").is_some() {
        let inner = &message["message"];
        let mut short = pick(inner, &["id", "role"]);
        short["content"] = match inner["content"].as_array() {
            Some(blocks) => blocks
                .iter()
                .map(|block| {
                    let mut short = pick(
                        block,
                        &[
                            "type",
                            "text",
                            "id",
                            "name",
                            "input",
                            "tool_use_id",
                            "is_error",
                            "content",
                        ],
                    );
                    placeholder(block, &mut short);
                    // A subagent's report carries an agent ID and real counts.
                    if short["content"].to_string().contains("agentId:") {
                        short["content"] = json!([{"type": "text", "text": "(subagent report)"}]);
                    }
                    short
                })
                .collect(),
            None => inner["content"].clone(),
        };
        kept["message"] = short;
    }
    kept
}
