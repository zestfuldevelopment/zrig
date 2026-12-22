use crate::mcp::{self, Ask, Message};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use zrig_provider::{
    Answer, Approval, ApprovalPosture, Ask as RequestKind, Body, CallbackReply, CapabilityRecord,
    Choice, ChoiceId, Connection, Event, Exit, Field, Frame, Input, ItemEnd, ItemId, ItemKind,
    Level, LineFramer, OpId, OpenSession, Operation, Output, ProviderSessionId, Rejection, Request,
    RequestClose, RequestId, RunId, Sandbox, Scope, Subject, TurnEnd, TurnId,
};

/// Bounds one message. A tool result can hold a whole file.
const LINE_LIMIT: usize = 32 * 1024 * 1024;

const ALLOW: &str = "allow";
const DENY: &str = "deny";

/// Events that carry nothing the interface expresses. Anything else unknown is
/// reported.
const IGNORED: &[&str] = &[
    "command_lifecycle",
    "rate_limit_event",
    "system/status",
    "system/task_notification",
    "system/task_progress",
    "system/task_started",
    "system/task_updated",
    "system/thinking_tokens",
];

/// What a settings reply said about Claude Code's Bash sandbox.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    On,
    /// No layer turns it on, and it is off unless one does.
    NotOn,
    Unreadable,
}

/// A permission call not yet shown. It waits for the tool call it names to
/// appear in the stream, and for a fresh reading of the sandbox setting.
struct Waiting {
    callback: u64,
    rpc_id: Value,
    ask: Ask,
    /// The settings request made for this call, if settings are read.
    query: Option<String>,
    setting: Option<Setting>,
}

/// A request that has been shown and not answered or withdrawn.
struct Pending {
    id: RequestId,
    callback: u64,
    rpc_id: Value,
    tool_use_id: String,
    input: Value,
    /// The text and `multiSelect` of each question, when the tool asks some.
    questions: Vec<(String, bool)>,
}

#[derive(Default)]
struct Item {
    /// The message a streamed block belongs to, and whether it is reasoning.
    streamed: Option<(String, bool)>,
    /// The name and input of a tool call.
    call: Option<(String, Value)>,
}

pub(crate) struct ClaudeConnection {
    run: RunId,
    open: OpenSession,
    capabilities: CapabilityRecord,
    host: String,
    /// Whether to ask for the settings, which the vendor does not document.
    reads_settings: bool,
    /// The interrupt sent to stop a session that was not the one asked for.
    abandoned: Option<String>,
    framer: LineFramer,
    session: Option<String>,
    turn: Option<TurnId>,
    next_turn: u64,
    next_request: u64,
    next_control: u64,
    next_block: u64,
    /// The message now streaming.
    message: Option<String>,
    items: BTreeMap<ItemId, Item>,
    /// Streamed blocks of the current message, oldest first.
    streaming: VecDeque<ItemId>,
    waiting: Vec<Waiting>,
    pending: Vec<Pending>,
    /// Tool calls of this turn that have had a permission call.
    asked: BTreeSet<String>,
    /// The settings request made at start, and what it said.
    first_query: Option<String>,
    opening: Option<Setting>,
    /// The session ID and version, until `SessionReady` can be sent.
    unannounced: Option<(String, Option<String>)>,
    /// What `SessionReady` said, and the last reading since.
    declared: Sandbox,
    current: Sandbox,
    /// The setting differed from the declared one at some point.
    changed: bool,
    /// Tool calls refused by a decision made here.
    denied: BTreeSet<String>,
    /// Input written and not yet echoed back, oldest first.
    submitted: VecDeque<(OpId, String)>,
    /// Interrupt control requests not yet answered.
    interrupts: BTreeMap<String, OpId>,
    interrupting: bool,
    /// The session's token total at the last result of this run.
    total: Option<Tokens>,
    /// The session has had a turn, so Claude Code should be able to resume it.
    stored: bool,
    closing: bool,
    ended: bool,
}

/// The adapter's outputs for one call, stamped with the run.
struct Sink<'a> {
    run: RunId,
    out: &'a mut Vec<Output>,
}

impl Sink<'_> {
    fn emit(&mut self, body: Body) {
        self.out.push(Output::Event(Event {
            run: self.run,
            body,
        }));
    }

    fn write(&mut self, message: &Value) {
        let mut bytes = message.to_string().into_bytes();
        bytes.push(b'\n');
        self.out.push(Output::Write(bytes));
    }

    fn answer_callback(&mut self, id: u64, reply: CallbackReply) {
        self.out.push(Output::CallbackReply { id, reply });
    }

    fn reply(&mut self, id: u64, body: Vec<u8>) {
        self.answer_callback(id, CallbackReply::Json(body));
    }

    fn reject(&mut self, op: OpId, reason: Rejection, message: impl Into<String>) {
        self.emit(Body::OpRejected {
            op,
            reason,
            message: message.into(),
        });
    }

    fn malformed(&mut self, detail: impl Into<String>) {
        self.emit(Body::Malformed {
            detail: detail.into(),
        });
    }

    fn unrecognized(&mut self, label: impl Into<String>) {
        self.emit(Body::Unrecognized {
            label: label.into(),
        });
    }

    fn item_ended(&mut self, item: ItemId, end: ItemEnd, text: Option<String>) {
        self.emit(Body::ItemEnded {
            item,
            end,
            exit_code: None,
            text,
        });
    }
}

impl Connection for ClaudeConnection {
    fn run(&self) -> RunId {
        self.run
    }

    fn capabilities(&self) -> &CapabilityRecord {
        &self.capabilities
    }

    // Claude Code says nothing until it gets input, but answers control
    // requests. This asks about the sandbox before `SessionReady` is due.
    fn start(&mut self, out: &mut Vec<Output>) {
        let mut sink = Sink { run: self.run, out };
        if self.reads_settings && !self.closing {
            self.first_query = Some(self.query_settings(&mut sink));
        }
    }

    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>) {
        let mut sink = Sink { run: self.run, out };
        if self.ended || self.closing {
            return sink.reject(op, Rejection::NotReady, "the provider is closed");
        }
        match operation {
            Operation::Submit { text } => {
                sink.write(
                    &json!({"type": "user", "parent_tool_use_id": null, "message": {
                        "role": "user", "content": [{"type": "text", "text": text}],
                    }}),
                );
                self.submitted.push_back((op, text));
            }
            Operation::Answer { request, answer } => {
                self.answer(&mut sink, op, &request, &answer);
            }
            Operation::Interrupt { turn } => {
                if self.turn.as_ref() != Some(&turn) {
                    return sink.reject(op, Rejection::TurnNotActive, "that turn is not running");
                }
                let id = self.control(&mut sink, "interrupt");
                self.interrupts.insert(id, op);
                self.interrupting = true;
                self.refuse_waiting(&mut sink, "The turn is interrupted.");
            }
            Operation::Withdraw { request } => self.withdraw(&mut sink, op, &request),
            // Claude Code confirms neither this nor an answer.
            Operation::Shutdown => {
                self.close(&mut sink);
                sink.emit(Body::OpSent { op });
            }
        }
    }

    fn receive(&mut self, input: Input, out: &mut Vec<Output>) {
        let mut sink = Sink { run: self.run, out };
        if self.ended {
            if let Input::Callback { id, .. } = input {
                sink.answer_callback(id, CallbackReply::Refused);
            }
            return;
        }
        match input {
            Input::Stdout(bytes) => {
                for frame in self.framer.push(&bytes) {
                    match frame {
                        Frame::Bad(detail) => sink.malformed(detail),
                        Frame::Line(line) => match serde_json::from_str(&line) {
                            Ok(message) => self.message(&mut sink, &message),
                            Err(error) => sink.malformed(format!("not JSON: {error}")),
                        },
                    }
                }
            }
            Input::Callback { id, body } => self.callback(&mut sink, id, &body),
            Input::Exited(exit) => self.finish(&mut sink, exit),
        }
    }
}

impl ClaudeConnection {
    pub(crate) fn new(
        run: RunId,
        open: OpenSession,
        capabilities: CapabilityRecord,
        host: String,
        reads_settings: bool,
    ) -> Self {
        Self {
            run,
            total: None,
            stored: open.resume.is_some(),
            open,
            capabilities,
            host,
            reads_settings,
            abandoned: None,
            framer: LineFramer::new(LINE_LIMIT),
            session: None,
            turn: None,
            next_turn: 0,
            next_request: 0,
            next_control: 0,
            next_block: 0,
            message: None,
            items: BTreeMap::new(),
            streaming: VecDeque::new(),
            waiting: Vec::new(),
            pending: Vec::new(),
            asked: BTreeSet::new(),
            first_query: None,
            opening: None,
            unannounced: None,
            declared: Sandbox::Unknown,
            current: Sandbox::Unknown,
            changed: false,
            denied: BTreeSet::new(),
            submitted: VecDeque::new(),
            interrupts: BTreeMap::new(),
            interrupting: false,
            closing: false,
            ended: false,
        }
    }

    fn ensure_turn(&mut self, sink: &mut Sink) -> TurnId {
        if let Some(turn) = &self.turn {
            return turn.clone();
        }
        self.next_turn += 1;
        let turn = TurnId(format!("{}-t{}", self.run.0, self.next_turn));
        self.turn = Some(turn.clone());
        self.stored = true;
        sink.emit(Body::TurnStarted { turn: turn.clone() });
        turn
    }

    fn start_item(
        &mut self,
        sink: &mut Sink,
        item: ItemId,
        kind: ItemKind,
        streamed: Option<(String, bool)>,
    ) -> bool {
        if self.items.contains_key(&item) {
            sink.malformed("an item opened twice");
            return false;
        }
        let turn = self.ensure_turn(sink);
        let call = None;
        self.items.insert(item.clone(), Item { streamed, call });
        sink.emit(Body::ItemStarted { turn, item, kind });
        true
    }

    fn end_item(&mut self, sink: &mut Sink, item: &ItemId, end: ItemEnd, text: Option<String>) {
        if self.items.remove(item).is_some() {
            self.streaming.retain(|open| open != item);
            sink.item_ended(item.clone(), end, text);
        }
    }

    fn message(&mut self, sink: &mut Sink, message: &Value) {
        let Some(kind) = message["type"].as_str() else {
            return sink.malformed("event without a type");
        };
        match (kind, message["subtype"].as_str()) {
            ("system", Some("init")) => self.init(sink, message),
            ("system", Some("api_retry")) => sink.emit(Body::Notice {
                level: Level::Retrying,
                message: "retrying after a provider error".into(),
            }),
            ("stream_event", _) => self.stream(sink, message),
            ("assistant", _) => self.assistant(sink, message),
            ("user", _) => self.user(sink, message),
            ("result", Some(subtype)) => self.result(sink, message, subtype),
            ("control_response", _) => self.control_response(sink, &message["response"]),
            (kind, subtype) => {
                let label = match subtype {
                    Some(subtype) => format!("{kind}/{subtype}"),
                    None => kind.to_owned(),
                };
                if !IGNORED.contains(&label.as_str()) {
                    sink.unrecognized(label);
                }
            }
        }
    }

    // Repeated at the start of every turn.
    fn init(&mut self, sink: &mut Sink, message: &Value) {
        let Some(session) = message["session_id"].as_str() else {
            return sink.malformed("init without a session ID");
        };
        if self.session.is_none() {
            self.session = Some(session.to_owned());
            let version = message["claude_code_version"].as_str();
            self.capabilities = self
                .capabilities
                .narrowed(version.unwrap_or("unknown"), &self.host);
            self.unannounced = Some((session.to_owned(), version.map(str::to_owned)));
            self.announce(sink, false);
        }
        if self.is_other_session(session) && !self.closing {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: "Claude Code did not resume the session asked for".into(),
            });
            // Input sent before this was known may be running in it.
            self.abandoned = Some(self.control(sink, "interrupt"));
            self.interrupting = true;
            return self.close(sink);
        }
        let mode = message["permissionMode"].as_str();
        if self.open.approvals == ApprovalPosture::AskFirst
            && !matches!(mode, Some("default" | "manual"))
            && !self.closing
        {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: "Claude Code did not report that it will ask first".into(),
            });
            self.close(sink);
        }
    }

    fn is_other_session(&self, session: &str) -> bool {
        let asked = self.open.resume.as_ref();
        asked.is_some_and(|asked| asked.0 != session)
    }

    fn stream(&mut self, sink: &mut Sink, message: &Value) {
        // A subagent's partial messages would interleave with the main one. Its
        // finished blocks still arrive as `assistant` events.
        if !message["parent_tool_use_id"].is_null() {
            return;
        }
        let event = &message["event"];
        match event["type"].as_str() {
            Some("message_start") => match event["message"]["id"].as_str() {
                Some(id) => {
                    self.ensure_turn(sink);
                    self.message = Some(id.to_owned());
                }
                None => sink.malformed("message without an ID"),
            },
            Some("content_block_start") => {
                let reasoning = match event["content_block"]["type"].as_str() {
                    Some("text") => false,
                    Some("thinking" | "redacted_thinking") => true,
                    _ => return,
                };
                let (Some(id), Some(index)) = (self.message.clone(), event["index"].as_u64())
                else {
                    return sink.malformed("content block outside a message");
                };
                let item = ItemId(format!("{id}:{index}"));
                let kind = if reasoning {
                    ItemKind::Reasoning
                } else {
                    ItemKind::Message
                };
                if self.start_item(sink, item.clone(), kind, Some((id, reasoning))) {
                    self.streaming.push_back(item);
                }
            }
            Some("content_block_delta") => {
                let text = match event["delta"]["type"].as_str() {
                    Some("text_delta") => event["delta"]["text"].as_str(),
                    Some("thinking_delta") => event["delta"]["thinking"].as_str(),
                    // Tool input is shown whole, when the call is made.
                    Some("input_json_delta" | "signature_delta") => return,
                    _ => return sink.unrecognized("content delta"),
                };
                let item = self.message.as_ref().zip(event["index"].as_u64());
                let item = item.map(|(id, index)| ItemId(format!("{id}:{index}")));
                match (item, text) {
                    (Some(item), Some(text)) if self.items.contains_key(&item) => {
                        if !text.is_empty() {
                            sink.emit(Body::ItemOutput {
                                item,
                                text: text.to_owned(),
                            });
                        }
                    }
                    (Some(_), None) => sink.malformed("delta without text"),
                    _ => sink.malformed("delta for no open block"),
                }
            }
            Some("message_stop") => {
                for item in std::mem::take(&mut self.streaming) {
                    self.end_item(sink, &item, ItemEnd::Completed, None);
                }
                self.message = None;
            }
            Some("content_block_stop" | "message_delta") => {}
            _ => sink.unrecognized("stream event"),
        }
    }

    /// One finished content block of a model message.
    fn assistant(&mut self, sink: &mut Sink, message: &Value) {
        let id = message["message"]["id"].as_str();
        let blocks = message["message"]["content"].as_array();
        let (Some(id), Some(blocks)) = (id, blocks) else {
            return sink.malformed("assistant message without an ID or content");
        };
        let end = if message["aborted"] == json!(true) {
            ItemEnd::Unresolved
        } else {
            ItemEnd::Completed
        };
        for block in blocks {
            match block["type"].as_str() {
                Some("text") => self.block(sink, id, false, block["text"].as_str(), end),
                Some("thinking" | "redacted_thinking") => {
                    self.block(sink, id, true, block["thinking"].as_str(), end);
                }
                Some("tool_use") => {
                    let parts = (block["id"].as_str(), block["name"].as_str());
                    let (Some(tool_use), Some(name)) = parts else {
                        sink.malformed("tool call without an ID or name");
                        continue;
                    };
                    let kind = item_kind(name, &block["input"]);
                    let item = ItemId(tool_use.to_owned());
                    if self.start_item(sink, item.clone(), kind, None) {
                        if let Some(item) = self.items.get_mut(&item) {
                            item.call = Some((name.to_owned(), block["input"].clone()));
                        }
                        self.show_waiting(sink);
                    }
                }
                _ => sink.unrecognized("content block"),
            }
        }
    }

    fn block(
        &mut self,
        sink: &mut Sink,
        message: &str,
        reasoning: bool,
        text: Option<&str>,
        end: ItemEnd,
    ) {
        let text = text.filter(|t| !t.is_empty()).map(str::to_owned);
        let streamed = self.streaming.iter().find(|item| {
            let open = self.items.get(item).and_then(|i| i.streamed.as_ref());
            open.is_some_and(|(id, r)| id == message && *r == reasoning)
        });
        let item = match streamed.cloned() {
            Some(item) => item,
            // Subagent messages are not streamed.
            None => {
                self.next_block += 1;
                let item = ItemId(format!("{message}:b{}", self.next_block));
                let kind = if reasoning {
                    ItemKind::Reasoning
                } else {
                    ItemKind::Message
                };
                if !self.start_item(sink, item.clone(), kind, None) {
                    return;
                }
                item
            }
        };
        self.end_item(sink, &item, end, text);
    }

    fn user(&mut self, sink: &mut Sink, message: &Value) {
        let content = &message["message"]["content"];
        let echo = message["isReplay"] == json!(true);
        // A subagent's prompt, which its `Agent` call already shows.
        let delegated = !message["parent_tool_use_id"].is_null();
        if let Some(text) = content.as_str() {
            if !delegated {
                self.text(sink, text, echo);
            }
            return;
        }
        let Some(blocks) = content.as_array() else {
            return sink.malformed("user message without content");
        };
        for block in blocks {
            match block["type"].as_str() {
                Some("text") if delegated => {}
                Some("text") => {
                    self.text(sink, block["text"].as_str().unwrap_or_default(), echo);
                }
                Some("tool_result") => self.tool_result(sink, block),
                _ => sink.unrecognized("user content block"),
            }
        }
    }

    /// An echo shows that input we wrote was taken.
    fn text(&mut self, sink: &mut Sink, text: &str, echo: bool) {
        let at = self.submitted.iter().position(|(_, sent)| sent == text);
        match at.filter(|_| echo).and_then(|at| self.submitted.remove(at)) {
            Some((op, _)) => {
                let turn = self.ensure_turn(sink);
                sink.emit(Body::OpAcknowledged {
                    op,
                    turn: Some(turn),
                });
            }
            None if text.starts_with("[Request interrupted by user") => {}
            None => sink.unrecognized("user text"),
        }
    }

    fn tool_result(&mut self, sink: &mut Sink, block: &Value) {
        let Some(tool_use) = block["tool_use_id"].as_str() else {
            return sink.malformed("tool result without a call ID");
        };
        let item = ItemId(tool_use.to_owned());
        if !self.items.contains_key(&item) {
            return sink.malformed("tool result for no open call");
        }
        let failed = block["is_error"] == json!(true);
        self.refuse_for_call(sink, tool_use);
        // A refused call that nevertheless succeeded was not declined.
        let end = if self.denied.remove(tool_use) && failed {
            ItemEnd::Declined
        } else if failed && self.interrupting {
            // Claude Code says "rejected" even for a command that had started.
            ItemEnd::Unresolved
        } else if failed {
            ItemEnd::Failed
        } else {
            ItemEnd::Completed
        };
        self.end_item(sink, &item, end, result_text(&block["content"]));
    }

    fn result(&mut self, sink: &mut Sink, message: &Value, subtype: &str) {
        let turn = self.ensure_turn(sink);
        self.announce(sink, true);
        for waiting in std::mem::take(&mut self.waiting) {
            sink.reply(
                waiting.callback,
                mcp::deny(&waiting.rpc_id, "The turn ended."),
            );
            sink.unrecognized("permission request for no call in the stream");
        }
        self.asked.clear();
        for pending in std::mem::take(&mut self.pending) {
            sink.reply(
                pending.callback,
                mcp::deny(&pending.rpc_id, "The turn ended."),
            );
            sink.emit(Body::RequestClosed {
                request: pending.id,
                close: RequestClose::WithoutAnswer,
            });
        }
        for item in std::mem::take(&mut self.items).into_keys() {
            sink.item_ended(item, ItemEnd::Unresolved, None);
        }
        self.streaming.clear();
        self.message = None;
        self.denied.clear();

        // `usage` covers this turn but not its subagents. `modelUsage` covers
        // them, as a total for the whole session, so it gives the turn's share
        // once an earlier total is known. A resumed session has none at first.
        let total = Tokens::session(&message["modelUsage"]);
        let before = self
            .total
            .or(self.open.resume.is_none().then_some(Tokens::default()));
        let turn_tokens = total
            .zip(before)
            .and_then(|(total, before)| total.since(before))
            .map(Tokens::reported)
            .or_else(|| Tokens::turn(&message["usage"]));
        self.total = total.or(self.total);
        if let Some((input_tokens, cached_input_tokens, output_tokens)) = turn_tokens {
            sink.emit(Body::Usage {
                turn: turn.clone(),
                input_tokens,
                cached_input_tokens,
                output_tokens,
            });
        }

        let terminal = message["terminal_reason"].as_str().unwrap_or_default();
        let end = if terminal.starts_with("aborted") {
            TurnEnd::Interrupted
        } else if message["stop_reason"] == json!("tool_deferred") {
            TurnEnd::Failed {
                message: "a hook deferred a tool call".into(),
            }
        } else if message["is_error"] == json!(true) || subtype != "success" {
            TurnEnd::Failed {
                message: message["result"].as_str().unwrap_or(subtype).to_owned(),
            }
        } else {
            TurnEnd::Completed
        };
        self.turn = None;
        self.interrupting = false;
        sink.emit(Body::TurnEnded { turn, end });
    }

    fn control_response(&mut self, sink: &mut Sink, response: &Value) {
        let id = response["request_id"].as_str();
        if let Some(id) = id.filter(|id| self.is_settings_query(id)) {
            return self.settings(sink, id, response);
        }
        if id.is_some() && id == self.abandoned.as_deref() {
            return;
        }
        let Some(op) = id.and_then(|id| self.interrupts.remove(id)) else {
            return sink.malformed("reply to a control request that is not open");
        };
        match response["subtype"].as_str() {
            Some("success") => sink.emit(Body::OpAcknowledged { op, turn: None }),
            Some("error") => {
                self.interrupting = false;
                let message = response["error"].as_str().unwrap_or("no message");
                sink.reject(op, Rejection::Provider, message);
            }
            // It may or may not have stopped, so answers stay refused.
            _ => sink.emit(Body::OpUnresolved { op }),
        }
    }

    fn callback(&mut self, sink: &mut Sink, callback: u64, body: &[u8]) {
        match mcp::read(body) {
            None => {
                sink.answer_callback(callback, CallbackReply::Refused);
                sink.malformed("callback that is not an MCP message");
            }
            Some(Message::Reply(reply)) => sink.reply(callback, reply.to_string().into_bytes()),
            Some(Message::Notification) => {
                sink.answer_callback(callback, CallbackReply::Accepted);
            }
            Some(Message::Cancelled(rpc_id)) => {
                sink.answer_callback(callback, CallbackReply::Accepted);
                if let Some(at) = self.waiting.iter().position(|w| w.rpc_id == rpc_id) {
                    let waiting = self.waiting.remove(at);
                    sink.reply(
                        waiting.callback,
                        mcp::deny(&waiting.rpc_id, "The call was cancelled."),
                    );
                }
                if let Some(at) = self.pending.iter().position(|p| p.rpc_id == rpc_id) {
                    let pending = self.pending.remove(at);
                    sink.reply(
                        pending.callback,
                        mcp::deny(&pending.rpc_id, "The call was cancelled."),
                    );
                    sink.emit(Body::RequestClosed {
                        request: pending.id,
                        close: RequestClose::WithoutAnswer,
                    });
                }
            }
            Some(Message::Ask { rpc_id, ask: None }) => {
                sink.reply(
                    callback,
                    mcp::deny(&rpc_id, "The request was not understood."),
                );
                sink.unrecognized("permission request refused");
            }
            Some(Message::Ask {
                rpc_id,
                ask: Some(ask),
            }) => self.permission_call(sink, callback, rpc_id, ask),
        }
    }

    fn permission_call(&mut self, sink: &mut Sink, callback: u64, rpc_id: Value, ask: Ask) {
        if self.closing {
            return sink.reply(
                callback,
                mcp::deny(&rpc_id, "The host is closing the session."),
            );
        }
        if self.interrupting {
            return sink.reply(callback, mcp::deny(&rpc_id, "The turn is interrupted."));
        }
        // A prompt about a network host, not a tool call. No call in the stream
        // would ever match it, and the turn would wait.
        if ask.tool == "SandboxNetworkAccess" {
            sink.reply(
                callback,
                mcp::deny(&rpc_id, "Network prompts are not shown."),
            );
            return sink.unrecognized("sandbox network prompt refused");
        }
        // One call is asked about once. A second may be forged.
        if !self.asked.insert(ask.tool_use_id.clone()) {
            sink.reply(
                callback,
                mcp::deny(&rpc_id, "This call was already asked about."),
            );
            return sink.unrecognized("second permission request for one call");
        }
        let query = self.reads_settings.then(|| self.query_settings(sink));
        let setting = query.is_none().then_some(Setting::Unreadable);
        self.waiting.push(Waiting {
            callback,
            rpc_id,
            ask,
            query,
            setting,
        });
        self.show_waiting(sink);
    }

    /// Shows every waiting call that the stream and the settings now allow.
    fn show_waiting(&mut self, sink: &mut Sink) {
        let mut at = 0;
        while at < self.waiting.len() {
            let waiting = &self.waiting[at];
            let item = ItemId(waiting.ask.tool_use_id.clone());
            let call = self.items.get(&item).and_then(|item| item.call.as_ref());
            let matches =
                call.map(|(tool, input)| *tool == waiting.ask.tool && *input == waiting.ask.input);
            match (matches, waiting.setting) {
                (Some(true), Some(setting)) => {
                    let waiting = self.waiting.remove(at);
                    self.open_request(sink, waiting, setting);
                }
                (Some(false), _) => {
                    let waiting = self.waiting.remove(at);
                    sink.reply(
                        waiting.callback,
                        mcp::deny(&waiting.rpc_id, "The request does not match the call."),
                    );
                    sink.unrecognized("permission request that differs from its call");
                }
                _ => at += 1,
            }
        }
    }

    fn open_request(&mut self, sink: &mut Sink, waiting: Waiting, setting: Setting) {
        self.announce(sink, true);
        let sandbox = self.sandbox(setting);
        self.note_change(sink, sandbox);
        let Waiting {
            callback,
            rpc_id,
            ask,
            ..
        } = waiting;
        let text = |key: &str| ask.input[key].as_str().map(str::to_owned);
        let questions = (ask.tool == "AskUserQuestion")
            .then(|| questions(&ask.input))
            .flatten();
        let mut reason = None;
        // No answer to a question can grant anything, so it is not an approval.
        let (request, asked_questions) = match questions {
            Some((fields, asked)) => (RequestKind::Question { fields }, asked),
            None => {
                let subject = match item_kind(&ask.tool, &ask.input) {
                    ItemKind::Command { command, cwd } => {
                        let limit = ask.input["timeout"].as_u64();
                        let limit = limit.map(|ms| format!("Time limit: {ms} ms"));
                        let said = text("description").into_iter().chain(limit);
                        let said: Vec<String> = said.collect();
                        reason = (!said.is_empty()).then(|| said.join("\n"));
                        Subject::Command { command, cwd }
                    }
                    _ => Subject::OtherTool {
                        name: ask.tool.clone(),
                        input: ask.input.to_string(),
                    },
                };
                let leaves = ask.input["dangerouslyDisableSandbox"] == json!(true);
                // `Some(false)` only while the run is still what it was declared
                // to be.
                let expands_access = match (self.declared, sandbox) {
                    _ if self.changed => None,
                    (Sandbox::Inactive, Sandbox::Inactive) => Some(false),
                    (Sandbox::Active | Sandbox::Unknown, Sandbox::Active) if leaves => Some(true),
                    _ => None,
                };
                let approval = Approval {
                    subject,
                    expands_access,
                    choices: vec![
                        choice(ALLOW, "Allow once", true),
                        choice(DENY, "Deny", false),
                    ],
                };
                (RequestKind::Approval(approval), Vec::new())
            }
        };
        self.next_request += 1;
        let id = RequestId(format!("{}-{}", self.run.0, self.next_request));
        let item = ItemId(ask.tool_use_id.clone());
        sink.emit(Body::RequestOpened(Request {
            id: id.clone(),
            turn: self.turn.clone(),
            item: Some(item),
            reason,
            ask: request,
        }));
        self.pending.push(Pending {
            id,
            callback,
            rpc_id,
            tool_use_id: ask.tool_use_id,
            input: ask.input,
            questions: asked_questions,
        });
    }

    fn answer(&mut self, sink: &mut Sink, op: OpId, request: &RequestId, answer: &Answer) {
        let at = self.pending.iter().position(|p| p.id == *request);
        // Claude Code is about to withdraw it. A late "allow" must not race that.
        let Some(at) = at.filter(|_| !self.interrupting) else {
            return sink.reject(
                op,
                Rejection::RequestNotPending,
                "the request is not pending",
            );
        };
        let pending = &self.pending[at];
        let body = match answer {
            Answer::Choice(choice) if choice.0 == DENY && pending.questions.is_empty() => {
                self.denied.insert(pending.tool_use_id.clone());
                Some(mcp::deny(&pending.rpc_id, "The user denied this request."))
            }
            Answer::Choice(choice) if choice.0 == ALLOW && pending.questions.is_empty() => {
                Some(mcp::allow(&pending.rpc_id, &pending.input))
            }
            Answer::Choice(_) => None,
            Answer::Fields(fields) => answered(&pending.questions, fields).map(|answers| {
                let mut input = pending.input.clone();
                input["answers"] = answers;
                mcp::allow(&pending.rpc_id, &input)
            }),
        };
        let Some(body) = body else {
            return sink.reject(
                op,
                Rejection::InvalidAnswer,
                "the request did not offer that",
            );
        };
        let pending = self.pending.remove(at);
        sink.reply(pending.callback, body);
        sink.emit(Body::RequestClosed {
            request: pending.id,
            close: RequestClose::AfterAnswer,
        });
        sink.emit(Body::OpSent { op });
    }

    fn withdraw(&mut self, sink: &mut Sink, op: OpId, request: &RequestId) {
        let at = self.pending.iter().position(|p| p.id == *request);
        // An interrupt already has Claude Code withdrawing it.
        let Some(at) = at.filter(|_| !self.interrupting) else {
            return sink.reject(
                op,
                Rejection::RequestNotPending,
                "the request is not pending",
            );
        };
        let pending = self.pending.remove(at);
        self.denied.insert(pending.tool_use_id);
        sink.reply(
            pending.callback,
            mcp::deny(
                &pending.rpc_id,
                "The request was withdrawn without a decision.",
            ),
        );
        sink.emit(Body::RequestClosed {
            request: pending.id,
            close: RequestClose::WithoutAnswer,
        });
        sink.emit(Body::OpSent { op });
    }

    fn control(&mut self, sink: &mut Sink, subtype: &str) -> String {
        self.next_control += 1;
        let id = format!("zrig-{}-{}", self.run.0, self.next_control);
        sink.write(&json!({"type": "control_request", "request_id": id,
            "request": {"subtype": subtype}}));
        id
    }

    // Undocumented. Settings reload while a session runs, so ask each time.
    fn query_settings(&mut self, sink: &mut Sink) -> String {
        self.control(sink, "get_settings")
    }

    fn is_settings_query(&self, id: &str) -> bool {
        self.first_query.as_deref() == Some(id)
            || self.waiting.iter().any(|w| w.query.as_deref() == Some(id))
    }

    /// "Not on" counts as no sandbox only where that was checked.
    fn sandbox(&self, setting: Setting) -> Sandbox {
        match setting {
            Setting::On => Sandbox::Active,
            Setting::NotOn if self.capabilities.is_probed() => Sandbox::Inactive,
            Setting::NotOn | Setting::Unreadable => Sandbox::Unknown,
        }
    }

    /// Sends `SessionReady` once the sandbox has been read, or now if it cannot
    /// wait any longer.
    fn announce(&mut self, sink: &mut Sink, now: bool) {
        if self.reads_settings && self.opening.is_none() && !now {
            return;
        }
        let Some((session, version)) = self.unannounced.take() else {
            return;
        };
        self.declared = self
            .opening
            .map_or(Sandbox::Unknown, |setting| self.sandbox(setting));
        self.current = self.declared;
        let resumed = self.open.resume.is_some() && !self.is_other_session(&session);
        sink.emit(Body::SessionReady {
            session: Some(ProviderSessionId(session)),
            resumed,
            provider_version: version,
            sandbox: self.declared,
        });
        if !self.capabilities.is_probed() {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: format!(
                    "Claude Code {} on {} has not been probed; tested with {}",
                    self.capabilities.provider_version,
                    self.capabilities.host,
                    self.capabilities.probed_on()
                ),
            });
        }
    }

    /// `SessionReady` holds for the whole run, but settings reload during one.
    fn note_change(&mut self, sink: &mut Sink, sandbox: Sandbox) {
        if std::mem::replace(&mut self.current, sandbox) == sandbox {
            return;
        }
        // From here access stays unknown, even if the setting changes back, and
        // approvals already shown are withdrawn.
        self.changed = true;
        let (open, questions) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition::<Vec<_>, _>(|pending| pending.questions.is_empty());
        self.pending = questions;
        for pending in open {
            self.denied.insert(pending.tool_use_id);
            let message = "The sandbox setting changed. The request was withdrawn.";
            sink.reply(pending.callback, mcp::deny(&pending.rpc_id, message));
            sink.emit(Body::RequestClosed {
                request: pending.id,
                close: RequestClose::WithoutAnswer,
            });
        }
        let message = match sandbox {
            Sandbox::Active => "Claude Code's sandbox was turned on during this run",
            Sandbox::Inactive => "Claude Code's sandbox was turned off during this run",
            Sandbox::Unknown => "Claude Code's sandbox setting can no longer be read",
        };
        sink.emit(Body::Notice {
            level: Level::Warning,
            message: message.into(),
        });
    }

    // The reply holds the user's settings. Read one flag and keep nothing else.
    fn settings(&mut self, sink: &mut Sink, id: &str, response: &Value) {
        let effective = &response["response"]["effective"];
        let sandbox = &effective["sandbox"];
        // Only an absent or false flag says it is off. Anything odd says nothing.
        let setting = if response["subtype"] != json!("success")
            || !effective.is_object()
            || !(sandbox.is_null() || sandbox.is_object())
        {
            Setting::Unreadable
        } else {
            match &sandbox["enabled"] {
                Value::Null | Value::Bool(false) => Setting::NotOn,
                Value::Bool(true) => Setting::On,
                _ => Setting::Unreadable,
            }
        };
        if self.first_query.as_deref() == Some(id) {
            self.first_query = None;
            self.opening = Some(setting);
            self.announce(sink, false);
        }
        let mut waiting = self.waiting.iter_mut();
        if let Some(waiting) = waiting.find(|w| w.query.as_deref() == Some(id)) {
            waiting.setting = Some(setting);
        }
        self.show_waiting(sink);
    }

    /// Refuses every call not yet shown.
    fn refuse_waiting(&mut self, sink: &mut Sink, why: &str) {
        for waiting in std::mem::take(&mut self.waiting) {
            sink.reply(waiting.callback, mcp::deny(&waiting.rpc_id, why));
        }
    }

    /// A call that has ended takes no more answers, whether or not Claude Code
    /// has withdrawn its request.
    fn refuse_for_call(&mut self, sink: &mut Sink, tool_use: &str) {
        if let Some(at) = self
            .waiting
            .iter()
            .position(|w| w.ask.tool_use_id == tool_use)
        {
            let waiting = self.waiting.remove(at);
            sink.reply(
                waiting.callback,
                mcp::deny(&waiting.rpc_id, "The call has ended."),
            );
        }
        if let Some(at) = self.pending.iter().position(|p| p.tool_use_id == tool_use) {
            let pending = self.pending.remove(at);
            sink.reply(
                pending.callback,
                mcp::deny(&pending.rpc_id, "The call has ended."),
            );
            sink.emit(Body::RequestClosed {
                request: pending.id,
                close: RequestClose::WithoutAnswer,
            });
        }
    }

    /// Withdraws every request before closing input. Ending input alone leaves a
    /// request that can still be allowed.
    fn close(&mut self, sink: &mut Sink) {
        self.closing = true;
        self.refuse_waiting(sink, "The host is closing the session.");
        for pending in std::mem::take(&mut self.pending) {
            self.denied.insert(pending.tool_use_id);
            sink.reply(
                pending.callback,
                mcp::deny(&pending.rpc_id, "The host is closing the session."),
            );
            sink.emit(Body::RequestClosed {
                request: pending.id,
                close: RequestClose::WithoutAnswer,
            });
        }
        sink.out.push(Output::CloseInput);
    }

    fn finish(&mut self, sink: &mut Sink, exit: Exit) {
        self.ended = true;
        if let Some(Frame::Bad(detail)) = self.framer.finish() {
            sink.malformed(detail);
        }
        let unresolved = std::mem::take(&mut self.submitted)
            .into_iter()
            .map(|(op, _)| op)
            .chain(std::mem::take(&mut self.interrupts).into_values());
        self.announce(sink, true);
        for op in unresolved {
            sink.emit(Body::OpUnresolved { op });
        }
        for waiting in std::mem::take(&mut self.waiting) {
            sink.answer_callback(waiting.callback, CallbackReply::Refused);
        }
        for pending in std::mem::take(&mut self.pending) {
            sink.answer_callback(pending.callback, CallbackReply::Refused);
            sink.emit(Body::RequestClosed {
                request: pending.id,
                close: RequestClose::RunEnded,
            });
        }
        for item in std::mem::take(&mut self.items).into_keys() {
            sink.item_ended(item, ItemEnd::Unresolved, None);
        }
        if let Some(turn) = self.turn.take() {
            sink.emit(Body::TurnEnded {
                turn,
                end: TurnEnd::Lost,
            });
        }
        let resumable = self
            .session
            .clone()
            .filter(|_| self.stored)
            .map(ProviderSessionId);
        sink.emit(Body::RunEnded { exit, resumable });
    }
}

fn choice(id: &str, label: &str, allows: bool) -> Choice {
    Choice {
        id: ChoiceId(id.into()),
        label: label.into(),
        allows,
        scope: Scope::Once,
        ends_turn: false,
    }
}

/// A shell command is shown as one only when nothing else about it would be
/// hidden.
fn item_kind(tool: &str, input: &Value) -> ItemKind {
    const SHOWN: [&str; 3] = ["command", "description", "timeout"];
    let plain = tool == "Bash"
        && only_keys(input, &SHOWN)
        && input.get("description").is_none_or(Value::is_string)
        && input.get("timeout").is_none_or(Value::is_u64);
    match input["command"].as_str().filter(|_| plain) {
        Some(command) => ItemKind::Command {
            command: command.to_owned(),
            cwd: None,
        },
        None => ItemKind::OtherTool {
            name: tool.to_owned(),
            input: input.to_string(),
        },
    }
}

fn only_keys(value: &Value, known: &[&str]) -> bool {
    value
        .as_object()
        .is_some_and(|map| map.keys().all(|key| known.contains(&key.as_str())))
}

type Questions = (Vec<Field>, Vec<(String, bool)>);

/// `None` unless every question can be shown as one. Otherwise the whole input
/// is shown, as for any other tool.
fn questions(input: &Value) -> Option<Questions> {
    if !only_keys(input, &["questions"]) {
        return None;
    }
    let mut fields = Vec::new();
    let mut asked = Vec::new();
    for (index, question) in input["questions"].as_array()?.iter().enumerate() {
        let prompt = question["question"].as_str()?.to_owned();
        let multiple = question["multiSelect"] == json!(true);
        let listed = question["options"].as_array()?;
        // `header` is only a short label for the question.
        let known = only_keys(question, &["question", "header", "options", "multiSelect"])
            && listed
                .iter()
                .all(|option| only_keys(option, &["label", "description", "preview"]));
        if !known {
            return None;
        }
        let options = listed
            .iter()
            .map(|option| option["label"].as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?;
        fields.push(Field {
            id: format!("q{index}"),
            prompt: explained(&prompt, listed),
            options,
            allows_other: true,
            multiple,
            secret: false,
        });
        asked.push((prompt, multiple));
    }
    (!asked.is_empty()).then_some((fields, asked))
}

/// The question with what it says about each option, which may matter to the
/// answer and has no field of its own.
fn explained(prompt: &str, options: &[Value]) -> String {
    let mut shown = prompt.to_owned();
    for option in options {
        let label = option["label"].as_str().unwrap_or_default();
        for key in ["description", "preview"] {
            if let Some(more) = option[key].as_str().filter(|more| !more.is_empty()) {
                shown.push_str(&format!("\n{label}: {more}"));
            }
        }
    }
    shown
}

/// The `answers` the tool expects, keyed by question text. `None` unless every
/// question has an acceptable answer.
fn answered(questions: &[(String, bool)], fields: &BTreeMap<String, Vec<String>>) -> Option<Value> {
    if questions.is_empty() || fields.len() != questions.len() {
        return None;
    }
    let mut answers = serde_json::Map::new();
    for (index, (prompt, multiple)) in questions.iter().enumerate() {
        let values = fields.get(&format!("q{index}"))?;
        if values.is_empty() || (values.len() > 1 && !multiple) {
            return None;
        }
        answers.insert(prompt.clone(), json!(values.join(", ")));
    }
    Some(Value::Object(answers))
}

type Reported = (Option<u64>, Option<u64>, Option<u64>);

/// Claude Code reports cached input apart from the rest.
#[derive(Clone, Copy, Default)]
struct Tokens {
    fresh: u64,
    read: u64,
    written: u64,
    output: u64,
}

impl Tokens {
    /// The session total, summed over the models it used.
    fn session(models: &Value) -> Option<Self> {
        let models = models.as_object().filter(|models| !models.is_empty())?;
        models.values().try_fold(Self::default(), |sum, model| {
            Some(Self {
                fresh: sum.fresh + model["inputTokens"].as_u64()?,
                read: sum.read + model["cacheReadInputTokens"].as_u64()?,
                written: sum.written + model["cacheCreationInputTokens"].as_u64()?,
                output: sum.output + model["outputTokens"].as_u64()?,
            })
        })
    }

    /// `None` if a total went backwards.
    fn since(self, before: Self) -> Option<Self> {
        Some(Self {
            fresh: self.fresh.checked_sub(before.fresh)?,
            read: self.read.checked_sub(before.read)?,
            written: self.written.checked_sub(before.written)?,
            output: self.output.checked_sub(before.output)?,
        })
    }

    /// Input, the cached part of it, and output.
    fn reported(self) -> Reported {
        let input = self.fresh + self.read + self.written;
        (Some(input), Some(self.read), Some(self.output))
    }

    /// From one result's `usage`, where a count may be missing.
    fn turn(usage: &Value) -> Option<Reported> {
        usage.as_object()?;
        let count = |key: &str| usage[key].as_u64();
        let read = count("cache_read_input_tokens");
        let input = count("input_tokens").map(|fresh| {
            fresh + read.unwrap_or(0) + count("cache_creation_input_tokens").unwrap_or(0)
        });
        Some((input, read, count("output_tokens")))
    }
}

fn result_text(content: &Value) -> Option<String> {
    if let Some(text) = content.as_str() {
        return Some(text.to_owned());
    }
    let parts: Vec<&str> = content
        .as_array()?
        .iter()
        .filter_map(|block| block["text"].as_str())
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}
