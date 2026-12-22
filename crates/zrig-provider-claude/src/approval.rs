//! Pending permission requests, answered through the MCP tool named by
//! `--permission-prompt-tool`.
//!
//! A request is answered at most once. Whatever ends it first wins, and every
//! later answer gets [`NotPending`].

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};

pub const SERVER_NAME: &str = "zrig";
pub const TOOL_NAME: &str = "approve";
/// Value for `--permission-prompt-tool`.
pub const PROMPT_TOOL: &str = "mcp__zrig__approve";

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    /// The provider's ID for the tool call. Answer with this.
    pub tool_use_id: String,
    pub tool_name: String,
    pub input: Value,
    /// Non-empty when the call is the model asking the user to choose.
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub question: String,
    pub header: String,
    pub multi_select: bool,
    /// `(label, description)` pairs.
    pub options: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Run the tool once, with `updated_input` replacing its input if given.
    /// No permission rule is added, so the approval does not widen access.
    Allow {
        updated_input: Option<Value>,
    },
    Deny {
        message: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    Answered,
    /// The provider sent `notifications/cancelled`.
    ProviderCancelled,
    /// The host asked to interrupt the turn.
    Interrupted,
    Expired,
    /// The session is closing or the process has gone.
    SessionEnded,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ApprovalEvent {
    Requested(Request),
    Closed {
        tool_use_id: String,
        reason: CloseReason,
    },
}

/// The request is unknown, already answered or no longer live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotPending;

impl std::fmt::Display for NotPending {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the permission request is not pending")
    }
}

impl std::error::Error for NotPending {}

type Listener = Box<dyn Fn(ApprovalEvent) + Send>;

struct Pending {
    /// JSON-RPC ID, which cancellation notices refer to.
    rpc_id: Value,
    questions: Vec<Question>,
    input: Value,
    reply: SyncSender<Decision>,
}

struct State {
    pending: HashMap<String, Pending>,
    ended: bool,
    listener: Listener,
}

#[derive(Clone)]
pub struct Broker {
    state: Arc<Mutex<State>>,
    expiry: Duration,
}

impl Broker {
    /// `listener` is called with the broker locked, so that events keep their
    /// order. It must not block or call back into the broker.
    pub fn new(expiry: Duration, listener: impl Fn(ApprovalEvent) + Send + 'static) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                pending: HashMap::new(),
                ended: false,
                listener: Box::new(listener),
            })),
            expiry,
        }
    }

    pub fn respond(&self, tool_use_id: &str, decision: Decision) -> Result<(), NotPending> {
        let mut state = self.lock();
        finish(&mut state, tool_use_id, CloseReason::Answered, decision)
    }

    /// Answers a question request. `answers` pairs each question's text with
    /// the chosen labels or free text.
    pub fn answer_questions(
        &self,
        tool_use_id: &str,
        answers: &[(&str, &[&str])],
    ) -> Result<(), NotPending> {
        let mut state = self.lock();
        let pending = state.pending.get(tool_use_id).ok_or(NotPending)?;
        if pending.questions.is_empty() {
            return Err(NotPending);
        }
        let mut input = pending.input.clone();
        input["answers"] = answers
            .iter()
            .map(|(question, labels)| (question.to_string(), json!(labels.join(", "))))
            .collect::<serde_json::Map<_, _>>()
            .into();
        let decision = Decision::Allow {
            updated_input: Some(input),
        };
        finish(&mut state, tool_use_id, CloseReason::Answered, decision)
    }

    /// Denies everything pending. A late `Allow` can then never reach the CLI.
    pub fn cancel_all(&self, reason: CloseReason) {
        let mut state = self.lock();
        let ids: Vec<String> = state.pending.keys().cloned().collect();
        for id in ids {
            let _ = finish(&mut state, &id, reason, refusal(reason));
        }
    }

    /// Cancels everything pending and refuses all later requests.
    pub fn end(&self) {
        self.lock().ended = true;
        self.cancel_all(CloseReason::SessionEnded);
    }

    /// Handles one MCP JSON-RPC message. `tools/call` blocks until the request
    /// is closed.
    pub fn handle(&self, message: Value) -> Option<Value> {
        let method = message.get("method")?.as_str()?.to_owned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = message.get("id").cloned() else {
            if method == "notifications/cancelled" {
                self.cancel_rpc(params.get("requestId")?);
            }
            return None;
        };
        let result = match method.as_str() {
            "initialize" => json!({
                "protocolVersion": params.get("protocolVersion").cloned().unwrap_or_default(),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION")},
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": [{
                "name": TOOL_NAME,
                "description": "Asks the session host to approve a tool call.",
                "inputSchema": {"type": "object"},
            }]}),
            "tools/call" if params.get("name").and_then(Value::as_str) == Some(TOOL_NAME) => {
                let decision = self.ask(id.clone(), params.get("arguments"));
                // One text block and no `structuredContent`, as the CLI requires.
                json!({"content": [{"type": "text", "text": encode(&decision).to_string()}]})
            }
            _ => {
                return Some(json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": {"code": -32601, "message": "method not found"},
                }));
            }
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
    }

    fn ask(&self, rpc_id: Value, arguments: Option<&Value>) -> Decision {
        let Some(request) = arguments.and_then(parse_request) else {
            return Decision::Deny {
                message: "The permission request was not understood.".into(),
            };
        };
        let id = request.tool_use_id.clone();
        let (reply, answer) = mpsc::sync_channel(1);
        {
            let mut state = self.lock();
            if state.ended {
                return refusal(CloseReason::SessionEnded);
            }
            if state.pending.contains_key(&id) {
                return Decision::Deny {
                    message: "A request for this tool call is already pending.".into(),
                };
            }
            state.pending.insert(
                id.clone(),
                Pending {
                    rpc_id,
                    questions: request.questions.clone(),
                    input: request.input.clone(),
                    reply,
                },
            );
            (state.listener)(ApprovalEvent::Requested(request));
        }
        match answer.recv_timeout(self.expiry) {
            Ok(decision) => decision,
            Err(RecvTimeoutError::Disconnected) => refusal(CloseReason::SessionEnded),
            Err(RecvTimeoutError::Timeout) => {
                let mut state = self.lock();
                let expired = finish(
                    &mut state,
                    &id,
                    CloseReason::Expired,
                    refusal(CloseReason::Expired),
                );
                drop(state);
                // An answer may have won the race for the lock.
                match expired {
                    Ok(()) => refusal(CloseReason::Expired),
                    Err(NotPending) => answer
                        .try_recv()
                        .unwrap_or_else(|_| refusal(CloseReason::Expired)),
                }
            }
        }
    }

    fn cancel_rpc(&self, rpc_id: &Value) {
        let mut state = self.lock();
        let found = state
            .pending
            .iter()
            .find(|(_, p)| &p.rpc_id == rpc_id)
            .map(|(id, _)| id.clone());
        if let Some(id) = found {
            let reason = CloseReason::ProviderCancelled;
            let _ = finish(&mut state, &id, reason, refusal(reason));
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // The state stays consistent if a listener panics.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn finish(
    state: &mut State,
    tool_use_id: &str,
    reason: CloseReason,
    decision: Decision,
) -> Result<(), NotPending> {
    let pending = state.pending.remove(tool_use_id).ok_or(NotPending)?;
    let _ = pending.reply.send(decision);
    (state.listener)(ApprovalEvent::Closed {
        tool_use_id: tool_use_id.to_owned(),
        reason,
    });
    Ok(())
}

fn refusal(reason: CloseReason) -> Decision {
    let message = match reason {
        CloseReason::Expired => "The permission request expired before anyone answered.",
        CloseReason::Interrupted | CloseReason::ProviderCancelled => "The turn was interrupted.",
        CloseReason::Answered | CloseReason::SessionEnded => "The host session ended.",
    };
    Decision::Deny {
        message: message.into(),
    }
}

fn encode(decision: &Decision) -> Value {
    match decision {
        Decision::Allow {
            updated_input: None,
        } => json!({"behavior": "allow"}),
        Decision::Allow {
            updated_input: Some(input),
        } => json!({"behavior": "allow", "updatedInput": input}),
        Decision::Deny { message } => json!({"behavior": "deny", "message": message}),
    }
}

/// The argument shape is observed, not documented.
fn parse_request(arguments: &Value) -> Option<Request> {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
    let tool_name = text(arguments, "tool_name")?;
    let input = arguments.get("input")?.clone();
    let mut questions = Vec::new();
    if tool_name == "AskUserQuestion" {
        for q in input.get("questions")?.as_array()? {
            questions.push(Question {
                question: text(q, "question")?,
                header: text(q, "header").unwrap_or_default(),
                multi_select: q.get("multiSelect").and_then(Value::as_bool) == Some(true),
                options: q
                    .get("options")?
                    .as_array()?
                    .iter()
                    .map(|o| {
                        Some((
                            text(o, "label")?,
                            text(o, "description").unwrap_or_default(),
                        ))
                    })
                    .collect::<Option<_>>()?,
            });
        }
    }
    Some(Request {
        tool_use_id: text(arguments, "tool_use_id")?,
        tool_name,
        input,
        questions,
    })
}
