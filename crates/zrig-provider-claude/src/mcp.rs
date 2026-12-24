//! The part of MCP that Claude Code uses to ask for permission, and the hooks
//! that call the same tool before a call is let through.

use serde_json::{Value, json};
use std::ffi::OsString;
use zrig_provider::SideChannel;

const SERVER: &str = "zrig";
const TOOL: &str = "approve";
/// Value for `--permission-prompt-tool`.
pub(crate) const PROMPT_TOOL: &str = "mcp__zrig__approve";
/// The tools whose calls change files or run commands.
const CHECKED: &str = "Edit|Write|MultiEdit|NotebookEdit|Bash|PowerShell|Monitor";
const HOOK_TIMEOUT_SECONDS: u64 = 60;
/// The modes in which a hook says nothing: in `default` and `plan` Claude Code's
/// own rules ask the user, and in `dontAsk` it refuses what it would have asked
/// about. A hook's question must not take the place of a refusal.
const LEFT_ALONE: [&str; 3] = ["default", "plan", "dontAsk"];

/// Whether the hook before a call looks at this tool.
pub(crate) fn is_checked(tool: &str) -> bool {
    CHECKED.split('|').any(|checked| checked == tool)
}

/// Whether `result` is Claude Code saying that a hook of ours got no usable
/// answer, so that it did not run the call. Its wording is observed.
pub(crate) fn hook_refused(result: &str) -> bool {
    result.starts_with("PreToolUse:") && result.contains(&format!("[{SERVER}/"))
}

/// Adds to the inline `--settings` of this run. An agent's definition can carry its
/// own permission mode, such as `acceptEdits`, under which nobody is asked.
///
/// Both hooks call [`TOOL`], which the model is not offered, so no address and
/// no program is needed. Before a checked call the adapter learns the mode and
/// can insist on a question. At each prompt it only learns that hooks run.
pub(crate) fn add_hooks(settings: &mut Value) {
    let hook = |on_failure: &str, input: Value| {
        // The adapter answers at once. A host that is stuck should not hold a
        // call for Claude Code's own ten minutes.
        json!({"type": "mcp_tool", "server": SERVER, "tool": TOOL, "onFailure": on_failure,
            "timeout": HOOK_TIMEOUT_SECONDS, "input": input})
    };
    // Named here, so that nothing rests on the name being filled in.
    let checked = json!({"zrig_event": "PreToolUse", "zrig_mode": "${permission_mode}",
        "zrig_call": "${tool_use_id}"});
    let prompted = json!({"zrig_event": "UserPromptSubmit"});
    // In plan mode Claude Code would otherwise let its safety check approve
    // commands that nobody is asked about.
    settings["useAutoModeDuringPlan"] = json!(false);
    settings["hooks"] = json!({
        "PreToolUse": [{"matcher": CHECKED, "hooks": [hook("block", checked)]}],
        "UserPromptSubmit": [{"hooks": [hook("continue", prompted)]}],
    });
}

/// Inline `--mcp-config`. Claude Code starts the program and speaks MCP with it
/// over its standard streams. A variable is named and not included, because
/// arguments are visible to other users. Claude Code expands it.
pub(crate) fn config(side: &SideChannel, timeout_ms: u64) -> String {
    // A path that is not text starts nothing, and a checked call is then refused.
    let text = |value: &OsString| value.to_string_lossy().into_owned();
    let mut server = json!({
        "type": "stdio",
        "command": text(&side.program),
        "args": side.args.iter().map(text).collect::<Vec<_>>(),
        "timeout": timeout_ms,
    });
    if !side.set_env.is_empty() {
        let named = side.set_env.iter();
        server["env"] = named
            .map(|(name, _)| (name.clone(), json!(format!("${{{name}}}"))))
            .collect::<serde_json::Map<_, _>>()
            .into();
    }
    json!({"mcpServers": {SERVER: server}}).to_string()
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
    /// One of [`hooks`] reporting. `reply` answers it.
    Hook {
        reply: Value,
        /// The tool call it was run for, if any.
        call: Option<String>,
    },
    /// The provider gave up on the call with this JSON-RPC ID.
    Cancelled(Value),
    Notification,
}

pub(crate) fn read(message: &Value) -> Option<Message> {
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
        "tools/call" if params["name"] == TOOL && params["arguments"]["zrig_event"].is_string() => {
            return Some(Message::Hook {
                reply: checked(&id, &params["arguments"]),
                call: params["arguments"]["zrig_call"].as_str().map(str::to_owned),
            });
        }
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

/// What a hook is told. It never allows: before a checked call in any mode it
/// does not leave alone, or in none named, it has Claude Code ask.
fn checked(rpc_id: &Value, arguments: &Value) -> Value {
    let left_alone = arguments["zrig_mode"]
        .as_str()
        .is_some_and(|mode| LEFT_ALONE.contains(&mode));
    let asks = arguments["zrig_event"] == "PreToolUse" && !left_alone;
    let said = if asks {
        json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "ask",
            "permissionDecisionReason": "zrig asks, whatever an agent's own mode says."}})
    } else {
        json!({})
    };
    json!({"jsonrpc": "2.0", "id": rpc_id,
        "result": {"content": [{"type": "text", "text": said.to_string()}]}})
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
