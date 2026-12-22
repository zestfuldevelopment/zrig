//! Decodes one line of `--output-format stream-json` into events.
//!
//! Anything not recognised becomes [`Event::Unknown`] with its payload, so a
//! newer CLI cannot make history disappear (RIG-EVT-003).

use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// `system/init`. The CLI repeats it at the start of every turn, so it
    /// does not mean a new session.
    Init(Init),
    /// A user message the CLI echoed back (`--replay-user-messages`).
    UserEcho {
        text: String,
    },
    /// A model message began. Several [`Event::Content`] share its ID.
    MessageStart {
        message_id: String,
    },
    TextDelta {
        text: String,
    },
    ToolInputDelta {
        partial_json: String,
    },
    MessageStop,
    /// One finished content block of a model message.
    Content {
        message_id: String,
        /// Set for output from a subagent.
        parent_tool_use_id: Option<String>,
        block: Block,
        /// The turn was interrupted before the block finished.
        aborted: bool,
    },
    ToolResult {
        tool_use_id: String,
        is_error: bool,
        content: Value,
        parent_tool_use_id: Option<String>,
    },
    TurnEnd(TurnEnd),
    /// Answer to a `control_request` the host sent. Undocumented wire format.
    ControlResponse {
        request_id: String,
        success: bool,
    },
    Unknown {
        kind: String,
        raw: Value,
    },
    /// A line that is not a JSON object, or a known event missing a field it
    /// needs. The text is withheld: it may hold private content.
    Malformed {
        reason: &'static str,
        bytes: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Init {
    pub session_id: String,
    pub cli_version: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    /// Protocol behaviours the CLI says it implements.
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Text(String),
    Thinking,
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    Other(Value),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Completed,
    Interrupted,
    /// A `PreToolUse` hook deferred a tool call.
    Deferred,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TurnEnd {
    pub outcome: Outcome,
    pub session_id: String,
    pub subtype: String,
    pub stop_reason: Option<String>,
    pub terminal_reason: Option<String>,
    pub text: Option<String>,
    /// Tool calls that did not run for permission reasons. This includes calls
    /// cancelled by an interrupt, so it does not prove that a user said no.
    pub denied_tool_use_ids: Vec<String>,
    /// Absent means not reported, which differs from zero (RIG-COST-001).
    pub usage: Option<Value>,
    /// The CLI's client-side estimate, not a bill.
    pub estimated_cost_usd: Option<f64>,
}

pub fn decode(line: &[u8]) -> Vec<Event> {
    let bytes = line.len();
    let malformed = |reason| vec![Event::Malformed { reason, bytes }];
    let Ok(value) = serde_json::from_slice::<Value>(line) else {
        return malformed("not JSON");
    };
    let Some(kind) = value.get("type").and_then(Value::as_str) else {
        return malformed("no event type");
    };
    let decoded = match kind {
        "system" if str_at(&value, "/subtype") == Some("init") => init(&value),
        "stream_event" => stream_event(&value),
        "assistant" => assistant(&value),
        "user" => user(&value),
        "result" => turn_end(&value),
        "control_response" => control_response(&value),
        _ => Some(vec![unknown(&value)]),
    };
    decoded.unwrap_or_else(|| malformed("missing field"))
}

fn str_at<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer).and_then(Value::as_str)
}

fn owned(value: &Value, pointer: &str) -> Option<String> {
    str_at(value, pointer).map(str::to_owned)
}

fn flag(value: &Value, pointer: &str) -> bool {
    value.pointer(pointer).and_then(Value::as_bool) == Some(true)
}

fn unknown(value: &Value) -> Event {
    let mut kind = str_at(value, "/type").unwrap_or_default().to_owned();
    if let Some(sub) = str_at(value, "/subtype").or_else(|| str_at(value, "/event/type")) {
        kind = format!("{kind}/{sub}");
    }
    Event::Unknown {
        kind,
        raw: value.clone(),
    }
}

fn init(v: &Value) -> Option<Vec<Event>> {
    let capabilities = v
        .get("capabilities")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Some(vec![Event::Init(Init {
        session_id: owned(v, "/session_id")?,
        cli_version: owned(v, "/claude_code_version"),
        model: owned(v, "/model"),
        permission_mode: owned(v, "/permissionMode"),
        capabilities,
    })])
}

fn stream_event(v: &Value) -> Option<Vec<Event>> {
    // Subagent partials would interleave with the main message.
    if str_at(v, "/parent_tool_use_id").is_some() {
        return Some(vec![unknown(v)]);
    }
    let event = match str_at(v, "/event/type")? {
        "message_start" => Event::MessageStart {
            message_id: owned(v, "/event/message/id")?,
        },
        "content_block_delta" => match str_at(v, "/event/delta/type")? {
            "text_delta" => Event::TextDelta {
                text: owned(v, "/event/delta/text")?,
            },
            "input_json_delta" => Event::ToolInputDelta {
                partial_json: owned(v, "/event/delta/partial_json")?,
            },
            "thinking_delta" | "signature_delta" => return Some(Vec::new()),
            _ => unknown(v),
        },
        "message_stop" => Event::MessageStop,
        // Block boundaries arrive as `assistant` events.
        "content_block_start" | "content_block_stop" | "message_delta" => return Some(Vec::new()),
        _ => unknown(v),
    };
    Some(vec![event])
}

fn assistant(v: &Value) -> Option<Vec<Event>> {
    let message_id = owned(v, "/message/id")?;
    let parent = owned(v, "/parent_tool_use_id");
    let aborted = flag(v, "/aborted");
    v.pointer("/message/content")?
        .as_array()?
        .iter()
        .map(|block| {
            let block = match str_at(block, "/type")? {
                "text" => Block::Text(owned(block, "/text")?),
                "thinking" | "redacted_thinking" => Block::Thinking,
                "tool_use" => Block::ToolUse {
                    id: owned(block, "/id")?,
                    name: owned(block, "/name")?,
                    input: block.get("input")?.clone(),
                },
                _ => Block::Other(block.clone()),
            };
            Some(Event::Content {
                message_id: message_id.clone(),
                parent_tool_use_id: parent.clone(),
                block,
                aborted,
            })
        })
        .collect()
}

fn user(v: &Value) -> Option<Vec<Event>> {
    let content = v.pointer("/message/content")?;
    if let Some(text) = content.as_str() {
        return Some(vec![if flag(v, "/isReplay") {
            Event::UserEcho {
                text: text.to_owned(),
            }
        } else {
            unknown(v)
        }]);
    }
    content
        .as_array()?
        .iter()
        .map(|block| match str_at(block, "/type")? {
            "tool_result" => Some(Event::ToolResult {
                tool_use_id: owned(block, "/tool_use_id")?,
                is_error: flag(block, "/is_error"),
                content: block.get("content").cloned().unwrap_or(Value::Null),
                parent_tool_use_id: owned(v, "/parent_tool_use_id"),
            }),
            // Markers such as "[Request interrupted by user]".
            _ => Some(unknown(v)),
        })
        .collect()
}

fn turn_end(v: &Value) -> Option<Vec<Event>> {
    let subtype = owned(v, "/subtype")?;
    let stop_reason = owned(v, "/stop_reason");
    let terminal_reason = owned(v, "/terminal_reason");
    let outcome = if terminal_reason
        .as_deref()
        .is_some_and(|r| r.starts_with("aborted"))
    {
        Outcome::Interrupted
    } else if stop_reason.as_deref() == Some("tool_deferred") {
        Outcome::Deferred
    } else if flag(v, "/is_error") || subtype != "success" {
        Outcome::Failed
    } else {
        Outcome::Completed
    };
    let denied_tool_use_ids = v
        .get("permission_denials")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|d| owned(d, "/tool_use_id"))
                .collect()
        })
        .unwrap_or_default();
    Some(vec![Event::TurnEnd(TurnEnd {
        outcome,
        session_id: owned(v, "/session_id")?,
        subtype,
        stop_reason,
        terminal_reason,
        text: owned(v, "/result"),
        denied_tool_use_ids,
        usage: v.get("usage").cloned(),
        estimated_cost_usd: v.get("total_cost_usd").and_then(Value::as_f64),
    })])
}

fn control_response(v: &Value) -> Option<Vec<Event>> {
    Some(vec![Event::ControlResponse {
        request_id: owned(v, "/response/request_id")?,
        success: str_at(v, "/response/subtype") == Some("success"),
    }])
}
