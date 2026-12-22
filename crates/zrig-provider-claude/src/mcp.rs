//! The part of MCP that Claude Code uses to ask for permission.

use serde_json::{Value, json};

const SERVER: &str = "zrig";
const TOOL: &str = "approve";
/// Value for `--permission-prompt-tool`.
pub(crate) const PROMPT_TOOL: &str = "mcp__zrig__approve";

/// Inline `--mcp-config`. The token is named, not included, because arguments
/// are visible to other users. Claude Code expands the variable.
pub(crate) fn config(url: &str, token_variable: &str, timeout_ms: u64) -> String {
    let authorization = format!("Bearer ${{{token_variable}}}");
    json!({"mcpServers": {SERVER: {
        "type": "http",
        "url": url,
        "headers": {"Authorization": authorization},
        "timeout": timeout_ms,
    }}})
    .to_string()
}

/// The arguments of a permission call. The shape is observed, not documented.
pub(crate) struct Ask {
    pub tool: String,
    pub input: Value,
    pub tool_use_id: String,
}

pub(crate) enum Message {
    /// Answered without the user.
    Reply(Value),
    Ask {
        rpc_id: Value,
        ask: Option<Ask>,
    },
    /// The provider gave up on the call with this JSON-RPC ID.
    Cancelled(Value),
    Notification,
}

pub(crate) fn read(body: &[u8]) -> Option<Message> {
    let message: Value = serde_json::from_slice(body).ok()?;
    let method = message.get("method")?.as_str()?;
    let params = &message["params"];
    let Some(id) = message.get("id").cloned() else {
        return Some(match params.get("requestId") {
            Some(cancelled) if method == "notifications/cancelled" => {
                Message::Cancelled(cancelled.clone())
            }
            _ => Message::Notification,
        });
    };
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")},
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": [{
            "name": TOOL,
            "description": "Asks the session host to approve a tool call.",
            "inputSchema": {"type": "object"},
        }]}),
        "tools/call" if params["name"] == TOOL => {
            return Some(Message::Ask {
                rpc_id: id,
                ask: ask(&params["arguments"]),
            });
        }
        // Claude Code 2.1.356 first tries `server/discover`.
        _ => {
            return Some(Message::Reply(json!({
                "jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": "method not found"},
            })));
        }
    };
    Some(Message::Reply(
        json!({"jsonrpc": "2.0", "id": id, "result": result}),
    ))
}

fn ask(arguments: &Value) -> Option<Ask> {
    Some(Ask {
        tool: arguments["tool_name"].as_str()?.to_owned(),
        input: arguments.get("input").filter(|v| v.is_object())?.clone(),
        tool_use_id: arguments["tool_use_id"].as_str()?.to_owned(),
    })
}

/// Runs the tool once with exactly this input. No rule is saved.
pub(crate) fn allow(rpc_id: &Value, input: &Value) -> Vec<u8> {
    reply(rpc_id, &json!({"behavior": "allow", "updatedInput": input}))
}

pub(crate) fn deny(rpc_id: &Value, message: &str) -> Vec<u8> {
    reply(rpc_id, &json!({"behavior": "deny", "message": message}))
}

fn reply(rpc_id: &Value, decision: &Value) -> Vec<u8> {
    // One text block and no `structuredContent`, as the CLI requires.
    let content = json!([{"type": "text", "text": decision.to_string()}]);
    json!({"jsonrpc": "2.0", "id": rpc_id, "result": {"content": content}})
        .to_string()
        .into_bytes()
}
