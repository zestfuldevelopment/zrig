use crate::mcp::{self, Ask, Message};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use zrig_provider::{
    Answer, ApprovalPosture, Body, CapabilityRecord, Choice, ChoiceId, Connection, Event, Exit,
    Field, Frame, Input, ItemEnd, ItemId, ItemKind, Level, LineFramer, OpId, OpenSession,
    Operation, Output, ProviderSessionId, Rejection, Request, RequestClose, RequestId, RunId,
    Scope, Subject, TurnEnd, TurnId,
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

/// Whether Claude Code's Bash sandbox is on, as far as it has told us.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sandbox {
    Off,
    On,
    Unknown,
}

/// Shown where a person decides, so they do not think the run is contained.
const NO_SANDBOX: &str = "Runs without a sandbox";

/// A permission call not yet shown. It waits for the tool call it names to
/// appear in the stream, and for a fresh reading of the sandbox setting.
struct Waiting {
    callback: u64,
    rpc_id: Value,
    ask: Ask,
    /// The settings request made for this call.
    query: String,
    sandbox: Option<Sandbox>,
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
    /// The last reading, to report a change once.
    sandbox: Option<Sandbox>,
    /// The settings request made when the session opened.
    first_query: Option<String>,
    /// Tool calls refused by a decision made here.
    denied: BTreeSet<String>,
    /// Input written and not yet echoed back, oldest first.
    submitted: VecDeque<(OpId, String)>,
    /// Interrupt control requests not yet answered.
    interrupts: BTreeMap<String, OpId>,
    interrupting: bool,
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

    fn reply(&mut self, id: u64, body: Vec<u8>) {
        self.out.push(Output::CallbackReply {
            id,
            body: Some(body),
        });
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

    // Claude Code says nothing until it gets input.
    fn start(&mut self, _out: &mut Vec<Output>) {}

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
                sink.out.push(Output::CallbackReply { id, body: None });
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
    ) -> Self {
        Self {
            run,
            stored: open.resume.is_some(),
            open,
            capabilities,
            host,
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
            sandbox: None,
            first_query: None,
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
            sink.emit(Body::SessionReady {
                session: Some(ProviderSessionId(session.to_owned())),
                resumed: self.open.resume.is_some(),
                provider_version: version.map(str::to_owned),
            });
            // To say early that nothing contains this run.
            self.first_query = Some(self.query_settings(sink));
        }
        let other = self.open.resume.as_ref().is_some_and(|r| r.0 != session);
        if other && !self.closing {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: "Claude Code did not resume the session asked for".into(),
            });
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
        let end = if self.denied.remove(tool_use) {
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

        let usage = &message["usage"];
        if usage.is_object() {
            let count = |key: &str| usage[key].as_u64();
            let cached = count("cache_read_input_tokens");
            // Claude reports cached input apart from the rest. The total
            // includes it.
            let input = count("input_tokens").map(|fresh| {
                fresh + cached.unwrap_or(0) + count("cache_creation_input_tokens").unwrap_or(0)
            });
            sink.emit(Body::Usage {
                turn: turn.clone(),
                input_tokens: input,
                cached_input_tokens: cached,
                output_tokens: count("output_tokens"),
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
        let Some(op) = id.and_then(|id| self.interrupts.remove(id)) else {
            return sink.malformed("reply to a control request that is not open");
        };
        if response["subtype"] == json!("success") {
            sink.emit(Body::OpAcknowledged { op, turn: None });
        } else {
            self.interrupting = false;
            let message = response["error"].as_str().unwrap_or("no message");
            sink.reject(op, Rejection::Provider, message);
        }
    }

    fn callback(&mut self, sink: &mut Sink, callback: u64, body: &[u8]) {
        match mcp::read(body) {
            None => {
                sink.out.push(Output::CallbackReply {
                    id: callback,
                    body: None,
                });
                sink.malformed("callback that is not an MCP message");
            }
            Some(Message::Reply(reply)) => sink.reply(callback, reply.to_string().into_bytes()),
            // An empty body is "202 Accepted".
            Some(Message::Notification) => sink.reply(callback, Vec::new()),
            Some(Message::Cancelled(rpc_id)) => {
                sink.reply(callback, Vec::new());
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
        // One call is asked about once. A second may be forged.
        if !self.asked.insert(ask.tool_use_id.clone()) {
            sink.reply(
                callback,
                mcp::deny(&rpc_id, "This call was already asked about."),
            );
            return sink.unrecognized("second permission request for one call");
        }
        let query = self.query_settings(sink);
        self.waiting.push(Waiting {
            callback,
            rpc_id,
            ask,
            query,
            sandbox: None,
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
            match (matches, waiting.sandbox) {
                (Some(true), Some(sandbox)) => {
                    let waiting = self.waiting.remove(at);
                    self.open_request(sink, waiting, sandbox);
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

    fn open_request(&mut self, sink: &mut Sink, waiting: Waiting, sandbox: Sandbox) {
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
        let mut choices = Vec::new();
        let (subject, asked_questions) = match questions {
            Some((fields, asked)) => (Subject::Question { fields }, asked),
            None => {
                choices.push(choice(ALLOW, "Allow once", true));
                let subject = match item_kind(&ask.tool, &ask.input) {
                    ItemKind::Command { command, cwd } => {
                        reason = text("description").map(|said| format!("Claude says: {said}"));
                        Subject::Command { command, cwd }
                    }
                    _ => Subject::OtherTool {
                        name: ask.tool.clone(),
                        input: ask.input.to_string(),
                    },
                };
                (subject, Vec::new())
            }
        };
        choices.push(choice(DENY, "Deny", false));
        let expands_access = match sandbox {
            Sandbox::Off => Some(false),
            Sandbox::On => (ask.input["dangerouslyDisableSandbox"] == json!(true)).then_some(true),
            Sandbox::Unknown => None,
        };
        if sandbox == Sandbox::Off && !matches!(subject, Subject::Question { .. }) {
            reason = Some(match reason {
                Some(said) => format!("{NO_SANDBOX}. {said}"),
                None => NO_SANDBOX.into(),
            });
        }
        self.next_request += 1;
        let id = RequestId(format!("{}-{}", self.run.0, self.next_request));
        let item = ItemId(ask.tool_use_id.clone());
        sink.emit(Body::RequestOpened(Request {
            id: id.clone(),
            turn: self.turn.clone(),
            item: Some(item),
            subject,
            reason,
            expands_access,
            choices,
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
            Answer::Choice(choice) if choice.0 == DENY => {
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
        self.first_query.as_deref() == Some(id) || self.waiting.iter().any(|w| w.query == id)
    }

    // The reply holds the user's settings. Read one flag and keep nothing else.
    fn settings(&mut self, sink: &mut Sink, id: &str, response: &Value) {
        let effective = &response["response"]["effective"];
        let probed = self.capabilities.is_probed();
        let reading = if response["subtype"] != json!("success") || !effective.is_object() {
            Sandbox::Unknown
        } else if effective["sandbox"]["enabled"] == json!(true) {
            Sandbox::On
        } else if probed {
            Sandbox::Off
        } else {
            // "Absent means off" has only been checked on the probed version.
            Sandbox::Unknown
        };
        if self.sandbox.replace(reading) != Some(reading) {
            let (level, message) = match reading {
                Sandbox::Off => (Level::Warning, NO_SANDBOX),
                Sandbox::On => (Level::Info, "Claude Code's Bash sandbox is turned on"),
                Sandbox::Unknown => (Level::Warning, "Whether a sandbox is on is unknown"),
            };
            sink.emit(Body::Notice {
                level,
                message: message.into(),
            });
        }
        if self.first_query.as_deref() == Some(id) {
            self.first_query = None;
        }
        if let Some(waiting) = self.waiting.iter_mut().find(|w| w.query == id) {
            waiting.sandbox = Some(reading);
        }
        self.show_waiting(sink);
    }

    /// Withdraws every request before closing input. Ending input alone leaves a
    /// request that can still be allowed.
    fn close(&mut self, sink: &mut Sink) {
        self.closing = true;
        for waiting in std::mem::take(&mut self.waiting) {
            sink.reply(
                waiting.callback,
                mcp::deny(&waiting.rpc_id, "The host is closing the session."),
            );
        }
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
        for op in unresolved {
            sink.emit(Body::OpUnresolved { op });
        }
        for waiting in std::mem::take(&mut self.waiting) {
            sink.out.push(Output::CallbackReply {
                id: waiting.callback,
                body: None,
            });
        }
        for pending in std::mem::take(&mut self.pending) {
            sink.out.push(Output::CallbackReply {
                id: pending.callback,
                body: None,
            });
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
        && input
            .as_object()
            .is_some_and(|map| map.keys().all(|key| SHOWN.contains(&key.as_str())));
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

type Questions = (Vec<Field>, Vec<(String, bool)>);

/// `None` unless every question can be shown.
fn questions(input: &Value) -> Option<Questions> {
    let mut fields = Vec::new();
    let mut asked = Vec::new();
    for (index, question) in input["questions"].as_array()?.iter().enumerate() {
        let prompt = question["question"].as_str()?.to_owned();
        let multiple = question["multiSelect"] == json!(true);
        let options = question["options"]
            .as_array()?
            .iter()
            .map(|option| option["label"].as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?;
        fields.push(Field {
            id: format!("q{index}"),
            prompt: prompt.clone(),
            options,
            allows_other: true,
            multiple,
            secret: false,
        });
        asked.push((prompt, multiple));
    }
    (!asked.is_empty()).then_some((fields, asked))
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
