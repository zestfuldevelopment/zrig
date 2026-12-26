use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use crate::{READS, shows_other_programs};
use zrig_provider::{
    Access, Answer, Approval, ApprovalPosture, Approver, Ask, Basis, Body, CallbackReply,
    CapabilityRecord, Choice, ChoiceId, Connection, Event, Exit, FileChange, Frame, Input, ItemEnd,
    ItemId, ItemKind, Level, Limit, LineFramer, OpId, OpenSession, Operation, Output, Probed,
    ProviderSessionId, Rejection, Request, RequestClose, RequestId, RunId, Sandbox, Scope, SignIn,
    Subject, TurnEnd, TurnId,
};

/// Bounds one message. Resume asks for no history, so messages stay small.
const LINE_LIMIT: usize = 16 * 1024 * 1024;

/// Known notifications that carry nothing the interface expresses. Anything
/// else unknown is reported.
const IGNORED: &[&str] = &[
    "account/rateLimits/updated",
    "account/updated",
    "app/list/updated",
    "hook/completed",
    "hook/started",
    "mcpServer/startupStatus/updated",
    "remoteControl/status/changed",
    "skills/changed",
    "thread/goal/cleared",
    "thread/name/updated",
    "thread/readState/changed",
    "thread/started",
    "thread/status/changed",
    "turn/diff/updated",
    "turn/moderationMetadata",
];

/// Codex sends these only if somebody other than the user reviews a request, whatever the
/// session's own settings say. An app's settings and an organisation's rules can cause it.
pub const REVIEW_EVENTS: [&str; 4] = [
    "item/autoApprovalReview/started",
    "item/autoApprovalReview/completed",
    "autoApprovalReview/strictReviewRequired",
    "guardianWarning",
];

/// How to go on where no session opens in the mode in which Codex reads by itself. The
/// session is in that mode already, and a host keeps its mode, so it is stopped first.
const WAY_ON: &str = " After `zrig stop`, you can go on with `zrig --mode edits`.";
/// The ID of the sandbox check. Other requests are numbered.
const SANDBOX_CHECK: &str = "sandbox-check";

/// The IDs of the questions whether everything that zrig switches off is off. The last one
/// is about the person's MCP servers.
const SETTINGS_CHECK: &str = "settings-check";
const FEATURES_CHECK: &str = "features-check";
const SERVERS_CHECK: &str = "servers-check";

/// A request this adapter sent and the provider has not answered.
enum Sent {
    Initialize,
    Account,
    Open { resumed: bool },
    Submit(OpId),
    Interrupt(OpId),
}

/// A request the provider sent and has not closed.
struct Pending {
    id: RequestId,
    /// Codex's JSON-RPC ID. A number or a string, and reused by the next process.
    rpc_id: Value,
    /// The exact decision to send for each offered choice.
    decisions: BTreeMap<ChoiceId, Value>,
    item: Option<ItemId>,
    turn: Option<TurnId>,
    /// The files of a change that was called within the sandbox. Checked again before
    /// it is allowed.
    within: Vec<String>,
    state: Reply,
}

enum Reply {
    Awaited,
    /// The item or turn has ended, so only a withdrawal still makes sense.
    TooLate,
    /// Sent, by this operation if the host asked for it. `close` is how the
    /// request closes once Codex says so.
    Sent {
        op: Option<OpId>,
        close: RequestClose,
    },
}

pub(crate) struct CodexConnection {
    run: RunId,
    /// See [`Codex::examines`](crate::Codex::examines).
    examines: bool,
    /// See [`Codex::private`](crate::Codex::private).
    private: Vec<PathBuf>,
    open: OpenSession,
    capabilities: CapabilityRecord,
    host: String,
    framer: LineFramer,
    next_rpc_id: u64,
    next_request: u64,
    sent: BTreeMap<u64, Sent>,
    version: Option<String>,
    thread: Option<String>,
    /// The approval policy and sandbox Codex says are in force.
    policy: Option<String>,
    sandbox: Option<String>,
    /// Whether commands in that sandbox can use the network, if Codex said so.
    network: Option<bool>,
    /// The checks of what is switched off that Codex has not answered.
    settling: Vec<&'static str>,
    /// The person's MCP servers, and whether each is on in their own settings.
    servers: BTreeMap<String, bool>,
    /// The thread is open, and Codex has not said yet that these servers are off in it.
    /// Holds whether the session was resumed, and its sandbox.
    serving: Option<(bool, Value)>,
    /// The name of the settings that Codex made that sandbox from, if they have one.
    profile: Option<String>,
    /// The sandbox check has been sent, and whether the session was resumed. The
    /// session is not ready until the check is answered.
    checking: Option<bool>,
    /// A command started in the sandbox when the session opened.
    sandbox_starts: bool,
    /// That command could open something private.
    reads_private: bool,
    /// Everything Codex reported that decides what is asked and what is allowed.
    settings: [Value; 4],
    turns: Vec<TurnId>,
    /// Every turn started in this run.
    started: BTreeSet<TurnId>,
    /// Turns that Codex has named in its answer to a message and that have not begun, with
    /// the interrupts for them. Codex refuses an interrupt until it says that the turn has
    /// begun.
    coming: BTreeMap<TurnId, Vec<OpId>>,
    /// The thread's running token total at the last update.
    tokens: Option<u64>,
    /// Codex has saved the first message, so it can go on with this thread. It opens the
    /// thread a little sooner, but then knows nothing of the message.
    stored: bool,
    /// Open items and the turn each belongs to.
    items: BTreeMap<ItemId, (TurnId, ItemKind)>,
    /// The edits that Codex has asked about, and whether an answer that allows was sent.
    asked: BTreeMap<ItemId, bool>,
    /// Every item that Codex sent a request about, also one that was refused at once.
    requested: BTreeSet<ItemId>,
    /// Ended turns, items and requests. One that is announced again stays ended.
    over: BTreeSet<String>,
    pending: Vec<Pending>,
    /// Input that arrived before the thread was open. Not sent yet.
    held: Vec<(OpId, String)>,
    /// The person knows that another conversation runs beside this one. Said once a turn.
    told_of_another: bool,
    closing: bool,
    /// Settings that Codex reported before it said which conversation is this one.
    early_settings: Vec<Value>,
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
}

impl Connection for CodexConnection {
    fn run(&self) -> RunId {
        self.run
    }

    fn capabilities(&self) -> &CapabilityRecord {
        &self.capabilities
    }

    fn start(&mut self, out: &mut Vec<Output>) {
        let mut sink = Sink { run: self.run, out };
        let params = json!({"clientInfo": {
            "name": "zrig", "title": "zrig", "version": env!("CARGO_PKG_VERSION"),
        }});
        self.request(&mut sink, "initialize", params, Sent::Initialize);
    }

    /// Codex owes the thread, and then the answers to the checks after it.
    fn opening(&self) -> bool {
        !self.closing && !self.ended && (self.thread.is_none() || self.is_checking())
    }

    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>) {
        let mut sink = Sink { run: self.run, out };
        if self.ended || self.closing {
            return sink.reject(op, Rejection::NotReady, "the provider is closed");
        }
        if matches!(operation, Operation::Shutdown) {
            self.close(&mut sink);
            return sink.emit(Body::OpSent { op });
        }
        let Some(thread) = self.thread.clone().filter(|_| !self.is_checking()) else {
            return match operation {
                Operation::Submit { text } => self.held.push((op, text)),
                _ => sink.reject(op, Rejection::NotReady, "the session is not open yet"),
            };
        };
        match operation {
            Operation::Submit { text } => self.submit(&mut sink, &thread, op, &text),
            Operation::Interrupt { turn } => {
                if self.turns.contains(&turn) {
                    self.interrupt(&mut sink, &thread, op, &turn);
                } else if let Some(waiting) = self.coming.get_mut(&turn) {
                    waiting.push(op);
                } else {
                    sink.reject(op, Rejection::TurnNotActive, "that turn is not running");
                }
            }
            Operation::Answer { request, answer } => {
                self.settle(&mut sink, op, &request, Some(&answer));
            }
            Operation::Withdraw { request } => self.settle(&mut sink, op, &request, None),
            Operation::Shutdown => unreachable!("handled above"),
        }
    }

    fn receive(&mut self, input: Input, out: &mut Vec<Output>) {
        if self.ended {
            return;
        }
        let mut sink = Sink { run: self.run, out };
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
            Input::Callback { id, .. } => {
                sink.out.push(Output::CallbackReply {
                    id,
                    reply: CallbackReply::Refused,
                });
                sink.malformed("callback, which this provider does not use");
            }
            Input::Exited(exit) => self.finish(&mut sink, exit),
        }
    }
}

/// Codex says this about a thread that another Codex has open. There is no code for it.
const STILL_OPEN: &str = "already has an active writer";

impl CodexConnection {
    pub(crate) fn new(
        run: RunId,
        open: OpenSession,
        capabilities: CapabilityRecord,
        host: String,
        examines: bool,
        private: Vec<PathBuf>,
    ) -> Self {
        Self {
            run,
            examines,
            private,
            stored: open.resume.is_some(),
            open,
            // Nothing counts as observed before Codex has said its version.
            capabilities: capabilities.narrowed("unknown", &host),
            host,
            framer: LineFramer::new(LINE_LIMIT),
            next_rpc_id: 1,
            next_request: 1,
            sent: BTreeMap::new(),
            version: None,
            thread: None,
            policy: None,
            sandbox: None,
            network: None,
            settling: Vec::new(),
            servers: BTreeMap::new(),
            serving: None,
            profile: None,
            checking: None,
            sandbox_starts: false,
            reads_private: false,
            settings: Default::default(),
            turns: Vec::new(),
            started: BTreeSet::new(),
            coming: BTreeMap::new(),
            tokens: None,
            items: BTreeMap::new(),
            asked: BTreeMap::new(),
            requested: BTreeSet::new(),
            over: BTreeSet::new(),
            pending: Vec::new(),
            held: Vec::new(),
            told_of_another: false,
            closing: false,
            early_settings: Vec::new(),
            ended: false,
        }
    }

    fn request(&mut self, sink: &mut Sink, method: &str, params: Value, sent: Sent) {
        let id = self.next_rpc_id;
        self.next_rpc_id += 1;
        self.sent.insert(id, sent);
        sink.write(&json!({"id": id, "method": method, "params": params}));
    }

    /// Replies to one request. No answer means that the host withdrew it.
    fn settle(&mut self, sink: &mut Sink, op: OpId, request: &RequestId, answer: Option<&Answer>) {
        // Codex silently ignores a second reply, so refuse it here.
        let Some(at) = self.pending.iter().position(|p| match p.state {
            Reply::Awaited => p.id == *request,
            Reply::TooLate => p.id == *request && answer.is_none(),
            Reply::Sent { .. } => false,
        }) else {
            return sink.reject(
                op,
                Rejection::RequestNotPending,
                "the request is not pending",
            );
        };
        let mut files = self.pending[at].within.iter();
        let elsewhere = files.find_map(|path| self.leads_elsewhere(path));
        let pending = &mut self.pending[at];
        let decline = json!("decline");
        let (decision, close) = match answer {
            Some(Answer::Choice(choice)) => {
                (pending.decisions.get(choice), RequestClose::AfterAnswer)
            }
            Some(Answer::Fields(_)) => (None, RequestClose::AfterAnswer),
            // Codex has no reply that means "nobody decided". This one ends only
            // the request, while `cancel` also ends the turn.
            None => (Some(&decline), RequestClose::WithoutAnswer),
        };
        let Some(decision) = decision else {
            return sink.reject(
                op,
                Rejection::InvalidAnswer,
                "the request did not offer that",
            );
        };
        // The host withdraws a request whose answer was rejected.
        if let Some(why) = elsewhere.filter(|_| decision == "accept") {
            let message = format!("The approval was not sent. Since you were asked: {why}");
            return sink.reject(op, Rejection::InvalidAnswer, message);
        }
        sink.write(&json!({"id": pending.rpc_id, "result": {"decision": decision}}));
        if decision != "decline"
            && decision != "cancel"
            && let Some(allowed) = pending
                .item
                .as_ref()
                .and_then(|item| self.asked.get_mut(item))
        {
            *allowed = true;
        }
        pending.state = Reply::Sent {
            op: Some(op),
            close,
        };
    }

    fn message(&mut self, sink: &mut Sink, message: &Value) {
        let empty = Value::Null;
        let params = message.get("params").unwrap_or(&empty);
        match (
            message.get("method").and_then(Value::as_str),
            message.get("id"),
        ) {
            (Some(method), Some(id)) => self.server_request(sink, method, id, params),
            (Some(method), None) => self.notification(sink, method, params),
            (None, Some(id)) if self.settling.iter().any(|check| *id == json!(check)) => {
                self.settling.retain(|check| *id != json!(check));
                if !self.closing {
                    self.settled(sink, id, &message["result"]);
                }
            }
            (None, Some(id)) if self.checking.is_some() && *id == json!(SANDBOX_CHECK) => {
                let resumed = self.checking.take() == Some(true);
                if !self.closing {
                    self.checked(sink, resumed, message);
                }
            }
            (None, Some(id)) => {
                let Some(sent) = id.as_u64().and_then(|id| self.sent.remove(&id)) else {
                    return sink.malformed(format!("reply to a request that is not open: {id}"));
                };
                // Nothing new starts once the input is closed.
                if self.closing && !matches!(sent, Sent::Submit(_) | Sent::Interrupt(_)) {
                    return;
                }
                let part = |key: &str| message.get(key).filter(|value| !value.is_null());
                match (part("result"), part("error")) {
                    (Some(result), None) if sent.accepts(result) => self.reply(sink, sent, result),
                    (None, Some(error))
                        if error["code"].is_i64() && error["message"].is_string() =>
                    {
                        self.failed_reply(sink, sent, error);
                    }
                    _ => self.unusable_reply(sink, sent),
                }
            }
            (None, None) => sink.malformed("message with neither method nor id"),
        }
    }

    fn reply(&mut self, sink: &mut Sink, sent: Sent, result: &Value) {
        match sent {
            Sent::Initialize => {
                // For example `zrig/0.179.0 (...)`.
                self.version = text(result, "/userAgent")
                    .and_then(|agent| agent.split_once('/'))
                    .and_then(|(_, rest)| rest.split_whitespace().next())
                    .map(str::to_owned);
                let version = self.version.as_deref().unwrap_or("unknown");
                self.capabilities = self.capabilities.narrowed(version, &self.host);
                let limits = [Limit::Sandbox, Limit::Approver, Limit::FileChange];
                if !limits.into_iter().all(|limit| self.holds(limit)) {
                    sink.emit(Body::Notice {
                        level: Level::Warning,
                        message: format!(
                            "zrig has not checked approvals with Codex {version} on {}, so it \
                             cannot tell which requests stay inside the sandbox. Checked: {}.",
                            self.host,
                            self.capabilities.fully_observed_on(),
                        ),
                    });
                }
                sink.write(&json!({"method": "initialized"}));
                self.request(sink, "account/read", json!({}), Sent::Account);
                self.settling = vec![SETTINGS_CHECK, FEATURES_CHECK];
                let cwd = self.open.cwd.to_string_lossy();
                sink.write(&json!({"id": SETTINGS_CHECK, "method": "config/read",
                    "params": {"cwd": cwd}}));
                sink.write(
                    &json!({"id": FEATURES_CHECK, "method": "experimentalFeature/list",
                    "params": {"limit": 1_000}}),
                );
            }
            // The reply also holds an email address and account IDs. Take only
            // the state.
            Sent::Account => sink.emit(Body::SignIn {
                state: match (result.get("account"), result.get("requiresOpenaiAuth")) {
                    (Some(Value::Object(_)), _) => SignIn::SignedIn,
                    (_, Some(Value::Bool(true))) => SignIn::SignedOut,
                    (_, Some(Value::Bool(false))) => SignIn::NotRequired,
                    _ => SignIn::Unknown,
                },
            }),
            Sent::Open { resumed } => match text(result, "/thread/id") {
                Some(thread) => {
                    let asked = self.open.resume.as_ref();
                    if asked.is_some_and(|asked| asked.0 != thread) {
                        sink.emit(Body::Notice {
                            level: Level::Warning,
                            message: "Codex opened another session than the one asked for, so it \
                                      was closed."
                                .into(),
                        });
                        return self.close(sink);
                    }
                    // The user's own configuration can override the request.
                    self.settings = settings(result, "sandbox");
                    self.policy = text(result, "/approvalPolicy").map(str::to_owned);
                    self.sandbox = text(result, "/sandbox/type").map(str::to_owned);
                    self.network = result
                        .pointer("/sandbox/networkAccess")
                        .and_then(Value::as_bool);
                    self.profile = profile(result);
                    let agreed = limits(self.open.approvals).is_none() || self.keeps_limits();
                    if self.settings[2] != "user" || !agreed {
                        // Not where it is about who decides: the older mode needs that too.
                        let mut message = self.refusal().to_owned();
                        let reads = self.open.approvals == ApprovalPosture::AskToEdit;
                        if reads && self.settings[2] == "user" {
                            message += WAY_ON;
                        }
                        sink.emit(Body::Notice {
                            level: Level::Warning,
                            message,
                        });
                        return self.close(sink);
                    }
                    self.thread = Some(thread.to_owned());
                    for params in std::mem::take(&mut self.early_settings) {
                        self.notification(sink, "thread/settings/updated", &params);
                    }
                    if self.closing {
                        return;
                    }
                    if self.reads_by_itself() {
                        self.serving = Some((resumed, result["sandbox"].clone()));
                        self.settling = vec![SERVERS_CHECK];
                        return sink.write(
                            &json!({"id": SERVERS_CHECK, "method": "mcpServerStatus/list",
                            "params": {"threadId": thread, "detail": "toolsAndAuthOnly",
                                "limit": 1_000}}),
                        );
                    }
                    self.check_sandbox(sink, resumed, &result["sandbox"]);
                }
                None => sink.malformed("thread reply without an ID"),
            },
            Sent::Submit(op) => {
                let turn = text(result, "/turn/id").map(TurnId::from);
                if let Some(turn) = &turn
                    && !self.started.contains(turn)
                    && !self.over.contains(&format!("turn {}", turn.0))
                {
                    self.coming.entry(turn.clone()).or_default();
                }
                sink.emit(Body::OpAcknowledged { op, turn });
            }
            Sent::Interrupt(op) => sink.emit(Body::OpAcknowledged { op, turn: None }),
        }
    }

    /// One answer holds all the person's settings, which can include keys. Only one value and
    /// the names of the MCP servers are looked at. Nothing of it is passed on, except that
    /// Codex gets those names back. It also has the features as they were written, but an
    /// older name can overrule those. The other answer has what holds.
    fn settled(&mut self, sink: &mut Sink, check: &Value, result: &Value) {
        let message = if *check == json!(SERVERS_CHECK) {
            // Servers can come from elsewhere too, so each one that Codex knows counts.
            let is_off = |server: &Value| {
                let tools = server["tools"].as_object();
                server["runtimeStatus"] == "disabled" && tools.is_some_and(|tools| tools.is_empty())
            };
            let all = result["data"].as_array();
            if result["nextCursor"].is_null() && all.is_some_and(|all| all.iter().all(is_off)) {
                if let Some((resumed, sandbox)) = self.serving.take() {
                    self.check_sandbox(sink, resumed, &sandbox);
                }
                return;
            }
            "zrig could not make sure that your MCP servers are off, so the session was closed. \
             They can run without asking you, and could pass on what Codex reads by itself. \
             After `zrig stop`, you can go on with `zrig --mode edits`."
        } else {
            let is_off = |name: &&str| {
                let mut all = result["data"].as_array().into_iter().flatten();
                let feature = all.find(|feature| feature["name"] == **name);
                feature.is_some_and(|feature| feature["enabled"] == false)
            };
            let off = if *check == json!(SETTINGS_CHECK) {
                let servers = result["config"]["mcp_servers"].as_object();
                let on = |(name, server): (&String, &Value)| {
                    (name.clone(), server["enabled"] != json!(false))
                };
                self.servers = servers.into_iter().flatten().map(on).collect();
                result["config"]["web_search"] == "disabled"
            } else {
                let features = [
                    "apps",
                    "plugins",
                    "image_generation",
                    "multi_agent_v2",
                    "multi_env_copy_file",
                ];
                features.iter().all(is_off)
            };
            if off {
                if self.settling.is_empty() {
                    self.open_thread(sink);
                }
                return;
            }
            "zrig could not make sure that Codex's web search, apps, plugins, image generation and \
             helper agents are off, so the session was closed. They can do things without asking \
             you."
        };
        sink.emit(Body::Notice {
            level: Level::Warning,
            message: message.into(),
        });
        self.close(sink);
    }

    /// In every mode but one, Codex reads without asking. What it can pass on without asking
    /// then has to be off. A mode that comes later belongs here until it is shown to ask.
    fn reads_by_itself(&self) -> bool {
        self.open.approvals != ApprovalPosture::AskFirst
    }

    /// Codex owes an answer about the thread that it has opened.
    fn is_checking(&self) -> bool {
        self.serving.is_some() || self.checking.is_some()
    }

    fn check_sandbox(&mut self, sink: &mut Sink, resumed: bool, sandbox: &Value) {
        if self.can_check_sandbox() {
            self.checking = Some(resumed);
            sink.write(&self.sandbox_check(sandbox));
        } else {
            self.ready(sink, resumed);
        }
    }

    /// Why a session cannot open with what Codex reported.
    fn refusal(&self) -> &'static str {
        if self.settings[2] != "user" {
            return "Codex did not agree that you decide about its requests, so the session was \
                    closed.";
        }
        let reads = self.open.approvals == ApprovalPosture::AskToEdit;
        let policy = limits(self.open.approvals).map(|(policy, _)| policy);
        if self.policy.as_deref() != policy {
            return if reads {
                "Codex did not agree to ask before each edit, so the session was closed."
            } else {
                "Codex did not agree to ask before running commands, so the session was closed."
            };
        }
        if reads || self.sandbox.as_deref() != Some("readOnly") {
            return "Codex did not agree to the sandbox that zrig asked for, so the session was \
                    closed.";
        }
        // Codex does this on Windows until a sandbox is chosen in its settings.
        if self.host.starts_with("windows") {
            "Codex offers only a read-only sandbox on this computer, so the session was closed. \
             First choose a Windows sandbox in Codex's settings. OpenAI describes the choices: \
             https://learn.chatgpt.com/docs/windows/windows-sandbox"
        } else {
            "Codex offered only a read-only sandbox, so the session was closed. zrig asked for one \
             that can write in the workspace."
        }
    }

    /// Whether a harmless command can show that the sandbox starts. On Windows it was
    /// not tried. The result alone never makes a sandbox count as active: that also
    /// needs [`Limit::Sandbox`].
    fn can_check_sandbox(&self) -> bool {
        matches!(self.sandbox.as_deref(), Some("workspaceWrite" | "readOnly"))
            && (self.host.starts_with("linux") || self.is_mac())
    }

    fn is_mac(&self) -> bool {
        self.host.starts_with("macos")
    }

    /// Where Codex reads by itself, the command has to read the workspace and none of the
    /// private places. Without a sandbox named here, Codex uses the one that the process
    /// was started with, which is the only one that can leave them out.
    fn sandbox_check(&self, sandbox: &Value) -> Value {
        // Opens each and enters it if it is a folder. It never reads or prints what is there.
        const OPENS: &str = "(: <\"$0\") && cd \"$0\" || exit 1; \
                             for p; do (: <\"$p\") && exit 3; (cd \"$p\") && exit 3; done; exit 0";
        let cwd = self.open.cwd.to_string_lossy();
        let mut params = json!({"command": ["true"], "cwd": cwd, "timeoutMs": 3_000});
        if self.open.approvals == ApprovalPosture::AskToEdit {
            let private = self.private.iter().map(|place| place.to_string_lossy());
            let command = ["sh".into(), "-c".into(), OPENS.into(), cwd.clone()];
            params["command"] = command.into_iter().chain(private).collect();
        } else {
            params["sandboxPolicy"] = sandbox.clone();
        }
        json!({"id": SANDBOX_CHECK, "method": "command/exec", "params": params})
    }

    /// Codex can only leave out what is there, under its real path. With a link in it, no
    /// command starts. And what is not there would pass the check.
    fn can_hide_private(&self) -> bool {
        let can = |place: &PathBuf| {
            place.to_str().is_some()
                && !self.open.cwd.starts_with(place)
                && (place.canonicalize()).is_ok_and(|real| is_itself(place, &real))
        };
        !self.private.is_empty() && self.private.iter().all(can)
    }

    /// Codex reports a sandbox even where it cannot start. Its own warning only says
    /// that `bwrap` is missing, whether or not commands run.
    fn checked(&mut self, sink: &mut Sink, resumed: bool, message: &Value) {
        let exit = message.pointer("/result/exitCode").and_then(Value::as_i64);
        self.sandbox_starts = exit == Some(0);
        self.reads_private = exit == Some(3);
        if !self.ready(sink, resumed) {
            return;
        }
        let message = match exit {
            Some(0) => return,
            // The time ran out.
            Some(124) | None => {
                "zrig could not check whether Codex's sandbox starts on this computer. Commands \
                 may fail. You can still talk to Codex."
            }
            // Its sandbox is part of macOS, so there is nothing to set up.
            Some(_) if self.is_mac() => {
                "Codex cannot run commands on this computer, because its sandbox does not start. You \
                 can still talk to Codex. This can happen when zrig itself runs inside a sandbox."
            }
            Some(_) => {
                "Codex cannot run commands on this computer, because its sandbox does not start. You \
                 can still talk to Codex. To set the sandbox up, follow OpenAI's steps: \
                 https://learn.chatgpt.com/docs/sandboxing"
            }
        };
        sink.emit(Body::Notice {
            level: Level::Warning,
            message: message.into(),
        });
    }

    /// The thread that a later run can continue, once it is open and has something in it.
    fn resumable(&self) -> Option<ProviderSessionId> {
        let thread = self.thread.clone();
        let thread = thread.filter(|_| self.stored && !self.is_checking());
        thread.map(ProviderSessionId)
    }

    /// Said once a run, because the thread stays the same.
    fn tell_resumable(&self, sink: &mut Sink) {
        if let Some(session) = self.resumable() {
            sink.emit(Body::Resumable { session });
        }
    }

    /// Why no turn may start: Codex would run commands without asking, and nothing shows
    /// that its sandbox holds them. It depends on what Codex reports, and not on what the
    /// host asked for, so that no way to open a session can miss it.
    fn unheld(&self) -> Option<String> {
        if self.examines || self.asks_first() {
            return None;
        }
        if self.open.approvals == ApprovalPosture::AskToEdit && !self.can_hide_private() {
            return Some(format!(
                "Codex would read files here without asking, and zrig could not keep it away from \
                 zrig's own files and your keys. So the session was closed before the first \
                 turn.{WAY_ON}"
            ));
        }
        if self.sandbox_state() == Sandbox::Active {
            return None;
        }
        let limited = matches!(self.sandbox.as_deref(), Some("workspaceWrite" | "readOnly"));
        let reads = self.open.approvals == ApprovalPosture::AskToEdit;
        // Where it reads by itself, there is a way on, and the person has to be told it. The
        // session is in that mode already, and a host keeps its mode, so it is stopped first.
        let only_the_check = limited && self.network == Some(false) && self.holds(Limit::Sandbox);
        if reads && !self.reads_private && only_the_check {
            return Some(
                "The check of Codex's sandbox didn't pass, so zrig didn't start it in this mode. \
                 After `zrig stop`, `zrig --mode edits` starts without it. One known reason: Codex \
                 settings that leave `PATH` out of the environment of commands \
                 (`shell_environment_policy`)."
                    .into(),
            );
        }
        let why = if reads && self.reads_private {
            "a test command could open zrig's own files or your keys".into()
        } else if !limited {
            "Codex is set to work without a sandbox that zrig knows".into()
        } else if self.network == Some(true) {
            "its sandbox lets commands use the network".into()
        } else if self.network.is_none() {
            "Codex did not say whether commands can use the network".into()
        } else if !self.holds(Limit::Sandbox) {
            let version = self.version.as_deref().unwrap_or("of an unknown version");
            format!(
                "zrig has not checked the sandbox of Codex {version} on {}",
                self.host
            )
        } else {
            "zrig could not see its sandbox start on this computer".into()
        };
        // Every update of Codex ends here, until that version has been checked.
        let way_on = if reads { WAY_ON } else { "" };
        Some(format!(
            "Codex would run commands here without asking, and {why}. So the session was closed \
             before the first turn.{way_on}"
        ))
    }

    /// False if the session was closed instead.
    fn ready(&mut self, sink: &mut Sink, resumed: bool) -> bool {
        let Some(thread) = self.thread.clone() else {
            return false;
        };
        if let Some(message) = self.unheld() {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message,
            });
            self.close(sink);
            return false;
        }
        sink.emit(Body::SessionReady {
            session: Some(ProviderSessionId(thread.clone())),
            resumed,
            provider_version: self.version.clone(),
            sandbox: self.sandbox_state(),
            approver: self.approver(),
        });
        if self.stored {
            self.tell_resumable(sink);
        }
        let limited = matches!(self.sandbox.as_deref(), Some("workspaceWrite" | "readOnly"));
        if limited && self.network != Some(false) {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: if self.network == Some(true) {
                    "Codex lets commands use the network, so zrig cannot tell what they reach, and \
                     you cannot approve anything in this session."
                } else {
                    "Codex did not say whether commands can use the network, so you cannot approve \
                     anything in this session."
                }
                .into(),
            });
        }
        // What `zrig` says before a start reaches only the person at that terminal.
        if self.open.approvals == ApprovalPosture::AskToEdit {
            let variables = if shows_other_programs(&self.host) {
                " A command can read other programs' command lines and variables, where keys \
                 can be. That goes to OpenAI too."
            } else {
                ""
            };
            sink.emit(Body::Notice {
                level: Level::Info,
                message: format!(
                    "Codex reads files and pictures by itself, .env files too, also outside the \
                     project. It asks before each edit. Its commands and its picture tool can't open zrig's own \
                     files or common places for keys.{variables}{}",
                    match self.servers.values().filter(|on| **on).count() {
                        0 => String::new(),
                        1 => " Your MCP server is off in this session.".into(),
                        some => format!(" Your {some} MCP servers are off in this session."),
                    }
                ),
            });
        }
        if !self.reads_by_itself() && self.servers.values().any(|on| *on) {
            sink.emit(Body::Notice {
                level: Level::Info,
                message:
                    "MCP servers that you've set up in Codex can run without asking you. What \
                          they do is up to them."
                        .into(),
            });
        }
        if self.sandbox_state() == Sandbox::Active {
            sink.emit(Body::Notice {
                level: Level::Info,
                message: "Your own Codex rules and hooks can let commands and edits through \
                          without asking, also outside the sandbox. zrig does not check whether \
                          you have any that do."
                    .into(),
            });
        }
        for (op, text) in std::mem::take(&mut self.held) {
            self.submit(sink, &thread, op, &text);
        }
        true
    }

    /// The reply proves neither success nor failure.
    fn unusable_reply(&mut self, sink: &mut Sink, sent: Sent) {
        sink.malformed("reply without a usable result or error");
        match sent {
            Sent::Submit(op) | Sent::Interrupt(op) => sink.emit(Body::OpUnresolved { op }),
            Sent::Account => sink.emit(Body::SignIn {
                state: SignIn::Unknown,
            }),
            Sent::Initialize | Sent::Open { .. } => self.close(sink),
        }
    }

    fn failed_reply(&mut self, sink: &mut Sink, sent: Sent, error: &Value) {
        let message = text(error, "/message").unwrap_or_default().to_owned();
        match sent {
            Sent::Submit(op) | Sent::Interrupt(op) => {
                sink.reject(op, Rejection::Provider, message);
            }
            Sent::Account => sink.emit(Body::SignIn {
                state: SignIn::Unknown,
            }),
            Sent::Initialize | Sent::Open { .. } => {
                let still_open = message.contains(STILL_OPEN);
                sink.emit(Body::Notice {
                    level: Level::Warning,
                    message,
                });
                if still_open {
                    sink.emit(Body::Notice {
                        level: Level::Warning,
                        message: "Another Codex still has this conversation open. After a crash \
                                  the old one can run on for a while. Wait a moment, then start \
                                  zrig again."
                            .into(),
                    });
                }
                self.close(sink);
            }
        }
    }

    fn submit(&mut self, sink: &mut Sink, thread: &str, op: OpId, text: &str) {
        let params = json!({"threadId": thread, "input": [{"type": "text", "text": text}]});
        self.request(sink, "turn/start", params, Sent::Submit(op));
    }

    fn interrupt(&mut self, sink: &mut Sink, thread: &str, op: OpId, turn: &TurnId) {
        let params = json!({"threadId": thread, "turnId": turn});
        self.request(sink, "turn/interrupt", params, Sent::Interrupt(op));
    }

    /// Interrupts that were never sent, so they had no effect.
    fn never_began(sink: &mut Sink, waiting: impl IntoIterator<Item = OpId>) {
        for op in waiting {
            sink.reject(
                op,
                Rejection::TurnNotActive,
                "not sent: that turn had not begun",
            );
        }
    }

    fn close(&mut self, sink: &mut Sink) {
        if std::mem::replace(&mut self.closing, true) {
            return;
        }
        for (op, _) in std::mem::take(&mut self.held) {
            sink.reject(op, Rejection::NotReady, "closed before the session opened");
        }
        let coming = std::mem::take(&mut self.coming);
        Self::never_began(sink, coming.into_values().flatten());
        // `cancel` also interrupts the turn, so the model does not carry on.
        for pending in &mut self.pending {
            if !matches!(pending.state, Reply::Sent { .. }) {
                sink.write(&json!({"id": pending.rpc_id, "result": {"decision": "cancel"}}));
                pending.state = Reply::Sent {
                    op: None,
                    close: RequestClose::WithoutAnswer,
                };
            }
        }
        sink.out.push(Output::CloseInput);
    }

    fn open_thread(&mut self, sink: &mut Sink) {
        // Otherwise Codex can have a subagent decide, by a setting of the user's own or by
        // itself: since 0.180.0 that is its default for some sessions. So every session
        // names the user, whatever else it leaves to Codex.
        //
        // With the network a command in the sandbox can reach more than the workspace. The
        // user's own configuration can allow it, so zrig switches it off, for its own
        // sessions only. A named permission profile is not affected, but a session that
        // asks first uses none. `sandbox_state` looks at what Codex then reports.
        let mut params = json!({
            "cwd": self.open.cwd.to_string_lossy(),
            "approvalsReviewer": "user",
            "config": {},
        });
        // Without the trust setting, a writable sandbox in a Git repository makes
        // Codex save the project as trusted in the user's configuration.
        //
        // Codex asks before each command in a project marked untrusted. The policy
        // named `untrusted` did the same and is retired. The sandbox was not
        // carried over on resume, so send both settings each time.
        //
        // To let it read by itself, the policy is named: then it asks only about what its
        // sandbox does not allow. In one that cannot write, that is every edit.
        if limits(self.open.approvals).is_some() {
            let cwd = self.open.cwd.to_string_lossy();
            // An agent asks in a conversation of its own, which the adapter does not
            // follow. All its requests would be refused, so Codex works without agents.
            params["config"]["projects"] = json!({cwd: {"trust_level": "untrusted"}});
            params["config"]["agents"] = json!({"enabled": false});
        }
        // They run outside the sandbox and can work without asking, so what Codex has read
        // by itself could leave with them.
        if self.reads_by_itself() && !self.servers.is_empty() {
            let off = |name: &String| (name.clone(), json!({"enabled": false}));
            params["config"]["mcp_servers"] = self.servers.keys().map(off).collect();
        }
        if self.open.approvals == ApprovalPosture::AskFirst {
            params["sandbox"] = json!("workspace-write");
        }
        if self.open.approvals == ApprovalPosture::AskToEdit {
            params["approvalPolicy"] = json!("on-request");
            // This names a read-only sandbox without the private places, see
            // `Codex::hides`. Codex takes either this or the older settings.
            params["config"]["default_permissions"] = json!(READS);
        } else {
            params["config"]["sandbox_workspace_write"] = json!({"network_access": false});
        }
        match self.open.resume.clone() {
            Some(session) => {
                params["threadId"] = json!(session);
                // The policy is carried over, also from a run that read by itself. The
                // setting of the project does not replace it then, and this does.
                if self.open.approvals == ApprovalPosture::AskFirst {
                    params["approvalPolicy"] = json!("untrusted");
                }
                params["excludeTurns"] = json!(true);
                self.request(sink, "thread/resume", params, Sent::Open { resumed: true });
            }
            None => self.request(sink, "thread/start", params, Sent::Open { resumed: false }),
        }
    }

    fn server_request(&mut self, sink: &mut Sink, method: &str, rpc_id: &Value, params: &Value) {
        if let Some(item) = text(params, "/itemId").filter(|_| self.is_ours(params)) {
            self.requested.insert(ItemId::from(item));
        }
        // The input is closed, so there is no way to reply. Codex is exiting.
        if self.closing {
            return sink.unrecognized(format!("request during shutdown: {method}"));
        }
        let item = text(params, "/itemId").map(ItemId::from);
        let turn = text(params, "/turnId").map(TurnId::from);
        // Only a request for a running item of a running turn can be answered.
        let running = item
            .as_ref()
            .and_then(|item| self.items.get(item))
            .filter(|(owner, _)| turn.as_ref() == Some(owner) && self.turns.contains(owner))
            .filter(|_| !self.over.contains(&format!("request {rpc_id}")))
            .map(|(_, kind)| kind);
        let subject = match (method, running) {
            ("item/commandExecution/requestApproval", Some(_)) => {
                text(params, "/command").map(|command| Subject::Command {
                    command: command.to_owned(),
                    cwd: text(params, "/cwd").map(str::to_owned),
                })
            }
            // The request names only the item, so the changes come from there.
            ("item/fileChange/requestApproval", Some(ItemKind::FileChange { changes }))
                if !changes.is_empty() =>
            {
                Some(Subject::FileChange {
                    changes: changes.clone(),
                })
            }
            _ => None,
        };
        // Refuse what cannot be shown in full or is already over. Codex treats an
        // error as "no".
        let (Some(subject), true) = (subject, self.is_ours(params)) else {
            sink.write(&json!({"id": rpc_id, "error": {
                "code": -32601, "message": "not supported by this client",
            }}));
            if self.is_from_another(params) {
                return self.tell_of_another(sink);
            }
            return sink.unrecognized(format!("request refused: {method}"));
        };
        let mut offered = match params.get("availableDecisions").and_then(Value::as_array) {
            Some(offered) => offered.clone(),
            None => vec![json!("accept"), json!("cancel")],
        };
        // Always documented, and the only refusal that lets the turn go on. Codex
        // accepts it even when its list leaves it out.
        if !offered.contains(&json!("decline")) {
            offered.push(json!("decline"));
        }
        let mut choices = Vec::new();
        let mut decisions = BTreeMap::new();
        for decision in offered {
            match choice(&decision, choices.len()) {
                Some(choice) => {
                    decisions.insert(choice.id.clone(), decision);
                    choices.push(choice);
                }
                None => {
                    let name = decision
                        .as_str()
                        .or_else(|| Some(decision.as_object()?.keys().next()?.as_str()));
                    let name = name.unwrap_or("unnamed");
                    sink.unrecognized(format!("approval choice not offered: {name}"));
                }
            }
        }
        let id = RequestId(format!("{}-{}", self.run.0, self.next_request));
        self.next_request += 1;
        let access = self.access(&subject, params);
        let files = match &subject {
            Subject::FileChange { changes } => files(changes).cloned().collect(),
            _ => Vec::new(),
        };
        if let (Subject::FileChange { .. }, Some(item)) = (&subject, &item) {
            self.asked.entry(item.clone()).or_insert(false);
        }
        self.pending.push(Pending {
            id: id.clone(),
            item: item.clone(),
            turn: turn.clone(),
            within: if matches!(access, Access::Within(_)) {
                files
            } else {
                Vec::new()
            },
            state: Reply::Awaited,
            rpc_id: rpc_id.clone(),
            decisions,
        });
        sink.emit(Body::RequestOpened(Request {
            id,
            turn,
            item,
            // Only what Codex says. The views show it as the provider's words.
            reason: text(params, "/reason").map(str::to_owned),
            ask: Ask::Approval(Approval {
                subject,
                access,
                choices,
            }),
        }));
    }

    /// With this policy, Codex asked before it started anything.
    fn asks_first(&self) -> bool {
        self.policy.as_deref() == Some("untrusted")
    }

    /// Codex asks before it starts an edit. Without a sandbox that can write, that also
    /// holds where commands run unasked.
    fn asks_before_edits(&self) -> bool {
        let reads = Some(self.reported()) == limits(ApprovalPosture::AskToEdit);
        self.asks_first() || reads
    }

    /// The policy and the sandbox that Codex says are in force.
    fn reported(&self) -> (&str, &str) {
        let [policy, sandbox] = [&self.policy, &self.sandbox].map(|said| said.as_deref());
        (policy.unwrap_or_default(), sandbox.unwrap_or_default())
    }

    /// Codex reports exactly what the posture of this session needs.
    fn keeps_limits(&self) -> bool {
        let hides = self.open.approvals != ApprovalPosture::AskToEdit
            || self.profile.as_deref() == Some(READS);
        hides && limits(self.open.approvals) == Some(self.reported())
    }

    /// Within the limits only where probes showed that an allowed operation stayed in
    /// them. For a command nothing shows that: Codex uses the same request, with no marker,
    /// to ask to run one outside the sandbox. An edit writes only the files that it names.
    /// Where the sandbox cannot write, Codex makes an allowed one outside it, so only the
    /// checks of the paths keep it in the workspace.
    fn access(&self, subject: &Subject, params: &Value) -> Access {
        const PLAIN: &[&str] = &[
            "availableDecisions",
            "command",
            "commandActions",
            "cwd",
            "environmentId",
            "itemId",
            "kind",
            "proposedExecpolicyAmendment",
            "startedAtMs",
            "threadId",
            "turnId",
        ];
        // Undocumented prefix, so its absence proves nothing.
        let retry = text(params, "/approvalId").is_some_and(|id| id.starts_with("sandbox-retry:"));
        let extra = [
            "networkApprovalContext",
            "additionalPermissions",
            "grantRoot",
        ];
        if retry
            || extra
                .iter()
                .any(|key| params.get(key).is_some_and(|value| !value.is_null()))
        {
            return Access::Expands;
        }
        // A reason, or any field not seen in a plain request, makes it unknown.
        let known =
            |(key, value): (&String, &Value)| value.is_null() || PLAIN.contains(&key.as_str());
        let plain = params
            .as_object()
            .is_some_and(|fields| fields.iter().all(known));
        let inside = match subject {
            // When the model asks to leave the sandbox without a reason, Codex
            // sends the same request as for a command that stays inside.
            Subject::Command { .. } => false,
            Subject::FileChange { changes } => {
                self.holds(Limit::FileChange)
                    && self.keeps_limits()
                    && files(changes).all(|path| self.is_plain_workspace_path(path))
            }
            Subject::OtherTool { .. } => false,
        };
        match &self.version {
            Some(version) if self.sandbox_state() == Sandbox::Active && plain && inside => {
                Access::Within(Basis::ProbedCase(Probed {
                    provider_version: version.clone(),
                    host: self.host.clone(),
                }))
            }
            _ => Access::Unknown,
        }
    }

    /// Not before Codex has said its version.
    fn holds(&self, limit: Limit) -> bool {
        self.version.is_some() && self.capabilities.holds(limit)
    }

    /// Codex names the sandbox, probes showed that these two hold, and a command
    /// started in it. The setting without one was never probed, so it is unknown. So is
    /// one that lets commands use the network, or does not say.
    fn sandbox_state(&self) -> Sandbox {
        match self.sandbox.as_deref() {
            Some("workspaceWrite" | "readOnly")
                if self.holds(Limit::Sandbox)
                    && self.sandbox_starts
                    && self.network == Some(false) =>
            {
                Sandbox::Active
            }
            _ => Sandbox::Unknown,
        }
    }

    /// Whom Codex names for the session. Probes saw only `user`, and then every request
    /// came to the host. No session opens or stays open if Codex names anyone else for it.
    /// An app can have a reviewer of its own, and Codex's answer does not show that. The
    /// first of the [`REVIEW_EVENTS`] then closes the session, maybe after a decision.
    fn approver(&self) -> Approver {
        match self.settings[2].as_str() {
            Some("user") if self.holds(Limit::Approver) => Approver::User,
            _ => Approver::Unknown,
        }
    }

    /// Below the workspace, with no `..`, no dot folder and nothing that could lead
    /// elsewhere. Codex protects some dot folders, such as `.git`, even in a writable
    /// workspace.
    fn is_plain_workspace_path(&self, path: &str) -> bool {
        self.in_workspace(path).is_some_and(|inside| {
            inside.components().all(|part| match part {
                Component::Normal(name) => !name.to_string_lossy().starts_with('.'),
                _ => false,
            })
        }) && self.leads_elsewhere(path).is_none()
    }

    fn in_workspace<'a>(&self, path: &'a str) -> Option<&'a Path> {
        Path::new(path).strip_prefix(&self.open.cwd).ok()
    }

    /// Why a change to this path in the workspace could reach another file than the one
    /// that is shown. The name alone does not say. Something can still change between
    /// this check and the write.
    fn leads_elsewhere(&self, path: &str) -> Option<&'static str> {
        const UNCLEAR: Option<&str> = Some("It cannot be checked where a path leads.");
        let inside = self.in_workspace(path)?;
        // Deleting or replacing it would change the folder around it.
        if inside.components().next().is_none() {
            return Some("A path is the workspace folder itself.");
        }
        // Whoever opened the session gave the real folder. Where a link led at some
        // earlier time is not compared, because a run that resumes cannot know it.
        match self.open.cwd.canonicalize() {
            Ok(real) if is_itself(&self.open.cwd, &real) => {}
            Ok(_) => return Some("The path of the workspace folder is not its real path."),
            Err(_) => return UNCLEAR,
        }
        let mut path = self.open.cwd.clone();
        for part in inside.components() {
            let folder = path.clone();
            path.push(part);
            let found = match path.symlink_metadata() {
                Ok(found) => found,
                // A new file. Nothing exists below a folder that does not.
                Err(error) if error.kind() == ErrorKind::NotFound => return None,
                Err(_) => return UNCLEAR,
            };
            match is_listed(&folder, part.as_os_str()) {
                Some(true) => {}
                Some(false) => {
                    return Some("A path finds a file or folder that is spelled differently.");
                }
                None => return UNCLEAR,
            }
            if found.is_symlink() {
                return Some("A path goes through a link, so another file could be changed.");
            }
            if found.is_file() {
                match has_other_names(&found) {
                    Some(false) => {}
                    Some(true) => {
                        return Some(
                            "A file also has another name, so a file somewhere else could be \
                             changed.",
                        );
                    }
                    None => return UNCLEAR,
                }
            } else if !found.is_dir() {
                return UNCLEAR;
            }
        }
        None
    }

    fn is_ours(&self, params: &Value) -> bool {
        self.thread.is_some() && text(params, "/threadId") == self.thread.as_deref()
    }

    /// It belongs to another conversation in the same Codex, such as an agent's.
    fn is_from_another(&self, params: &Value) -> bool {
        self.thread.is_some() && text(params, "/threadId").is_some() && !self.is_ours(params)
    }

    fn tell_of_another(&mut self, sink: &mut Sink) {
        if !std::mem::replace(&mut self.told_of_another, true) {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: "Codex is running another conversation beside this one, for example an \
                          agent. zrig cannot show you what it asks for, so zrig refuses that."
                    .into(),
            });
        }
    }

    /// Somebody other than the user reviews what Codex asks for.
    fn reviewed(&mut self, sink: &mut Sink, message: Option<&str>) {
        if let Some(message) = message {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: message.to_owned(),
            });
        }
        if !self.closing {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: "Codex let a reviewer of its own decide instead of you, so the session \
                          was closed. It may already have allowed something."
                    .into(),
            });
            self.close(sink);
        }
    }

    fn notification(&mut self, sink: &mut Sink, method: &str, params: &Value) {
        if IGNORED.contains(&method) {
            return;
        }
        // Also for another conversation, and before this one is open.
        if REVIEW_EVENTS.contains(&method) {
            return self.reviewed(sink, text(params, "/message"));
        }
        if method == "thread/settings/updated" && self.thread.is_none() && !self.closing {
            return self.early_settings.push(params.clone());
        }
        if self.is_from_another(params) {
            return self.tell_of_another(sink);
        }
        if params.get("threadId").is_some_and(|id| !id.is_null()) && !self.is_ours(params) {
            return sink.unrecognized(format!("{method} for another thread"));
        }
        let turn = text(params, "/turnId")
            .or_else(|| text(params, "/turn/id"))
            .map(TurnId::from);
        let item = text(params, "/itemId")
            .or_else(|| text(params, "/item/id"))
            .map(ItemId::from);
        let ended = match (method, &turn, &item) {
            ("turn/started" | "turn/completed", Some(turn), _) => Some(format!("turn {}", turn.0)),
            ("item/started" | "item/completed", _, Some(item)) => Some(format!("item {}", item.0)),
            _ => None,
        };
        if let Some(ended) = ended {
            if method.ends_with("/started") && self.over.contains(&ended) {
                return sink.unrecognized(format!("{method} after its end"));
            }
            if method.ends_with("/completed") {
                self.over.insert(ended);
            }
            if method == "turn/completed"
                && let Some(waiting) = turn.as_ref().and_then(|turn| self.coming.remove(turn))
            {
                Self::never_began(sink, waiting);
            }
        }
        match (method, turn, item) {
            ("turn/started", Some(turn), _) if !self.turns.contains(&turn) => {
                self.turns.push(turn.clone());
                self.started.insert(turn.clone());
                self.told_of_another = false;
                let waiting = self.coming.remove(&turn).unwrap_or_default();
                sink.emit(Body::TurnStarted { turn: turn.clone() });
                if let Some(thread) = self.thread.clone() {
                    for op in waiting {
                        self.interrupt(sink, &thread, op, &turn);
                    }
                }
            }
            ("turn/completed", Some(turn), _) if self.turns.contains(&turn) => {
                self.turns.retain(|open| *open != turn);
                self.too_late(|pending| pending.turn.as_ref() == Some(&turn));
                let end = match text(params, "/turn/status") {
                    Some("completed") => TurnEnd::Completed,
                    Some("interrupted") => TurnEnd::Interrupted,
                    status => TurnEnd::Failed {
                        message: text(params, "/turn/error/message")
                            .map_or_else(|| format!("turn status {status:?}"), str::to_owned),
                    },
                };
                if end == TurnEnd::Interrupted {
                    self.edits_stopped(sink, &turn);
                }
                sink.emit(Body::TurnEnded { turn, end });
            }
            ("item/started", Some(turn), Some(item))
                if self.turns.contains(&turn) && !self.items.contains_key(&item) =>
            {
                let kind = item_kind(&params["item"]);
                self.items
                    .insert(item.clone(), (turn.clone(), kind.clone()));
                sink.emit(Body::ItemStarted { turn, item, kind });
                if let Some(message) = self.picture_elsewhere(&params["item"]) {
                    sink.emit(Body::Notice {
                        level: Level::Warning,
                        message,
                    });
                }
            }
            // May arrive after the turn has ended.
            ("item/completed", _, Some(item)) if self.items.contains_key(&item) => {
                let ended = self.items.remove(&item);
                self.too_late(|pending| pending.item.as_ref() == Some(&item));
                let refused_is_nothing =
                    self.asks_before_edits() && self.holds(Limit::RefusedFileChange);
                let warning = self
                    .unasked(&item, ended.as_ref(), &params["item"])
                    .or_else(|| self.led_elsewhere(&item, ended.as_ref()));
                sink.emit(item_ended(
                    item,
                    &params["item"],
                    self.version.is_some(),
                    refused_is_nothing,
                ));
                if let Some(message) = warning {
                    sink.emit(Body::Notice {
                        level: Level::Warning,
                        message,
                    });
                }
                let said = matches!(ended, Some((_, ItemKind::UserMessage)));
                if said && !std::mem::replace(&mut self.stored, true) {
                    self.tell_resumable(sink);
                }
            }
            (
                "item/agentMessage/delta"
                | "item/commandExecution/outputDelta"
                | "item/reasoning/summaryTextDelta",
                _,
                Some(item),
            ) if self.items.contains_key(&item) => match text(params, "/delta") {
                Some(delta) => sink.emit(Body::ItemOutput {
                    item,
                    text: delta.to_owned(),
                }),
                None => sink.malformed(format!("{method} without text")),
            },
            ("item/fileChange/patchUpdated", _, Some(item)) if self.items.contains_key(&item) => {
                self.patch_updated(sink, item, params);
            }
            ("thread/settings/updated", ..) => {
                // The host has been told what holds for this run, and may have shown
                // requests on that basis.
                let now = settings(&params["threadSettings"], "sandboxPolicy");
                let same = profile(&params["threadSettings"]) == self.profile
                    || self.open.approvals != ApprovalPosture::AskToEdit;
                if !(same && now == self.settings) && !self.closing {
                    let message = if same && now[..3] == self.settings[..3] {
                        "Codex changed the folder it works in, so the session was closed."
                    } else {
                        "Codex changed its approval or sandbox settings, so the session was closed."
                    };
                    sink.emit(Body::Notice {
                        level: Level::Warning,
                        message: message.into(),
                    });
                    self.close(sink);
                }
            }
            ("serverRequest/resolved", ..) => {
                let rpc_id = params.get("requestId");
                if let Some(id) = rpc_id {
                    self.over.insert(format!("request {id}"));
                }
                // Refused requests were never opened, so they resolve quietly.
                if let Some(at) = self.pending.iter().position(|p| Some(&p.rpc_id) == rpc_id) {
                    let closed = self.pending.remove(at);
                    let (op, close) = match closed.state {
                        Reply::Sent { op, close } => (op, close),
                        Reply::Awaited | Reply::TooLate => (None, RequestClose::WithoutAnswer),
                    };
                    // Codex says the request is over, not what it did with the
                    // reply.
                    if let Some(op) = op {
                        sink.emit(Body::OpSent { op });
                    }
                    sink.emit(Body::RequestClosed {
                        request: closed.id,
                        close,
                    });
                }
            }
            ("thread/tokenUsage/updated", Some(turn), _) => {
                // Codex repeats an update when a turn is interrupted, and sends
                // the last one again after a resume, for a turn of the old run.
                let total = params
                    .pointer("/tokenUsage/total/totalTokens")
                    .and_then(Value::as_u64);
                let repeated = total.is_some() && total == self.tokens;
                self.tokens = total;
                if repeated || !self.started.contains(&turn) {
                    return;
                }
                let count =
                    |key: &str| params.pointer(&format!("/tokenUsage/last/{key}"))?.as_u64();
                sink.emit(Body::Usage {
                    turn,
                    input_tokens: count("inputTokens"),
                    cached_input_tokens: count("cachedInputTokens"),
                    output_tokens: count("outputTokens"),
                    estimated_cost_usd_micros: None,
                    // Whether subagents and a cut-off call are counted is not known.
                    partial: true,
                });
            }
            ("error", ..) => {
                let retrying = params["willRetry"] == json!(true);
                sink.emit(Body::Notice {
                    level: if retrying {
                        Level::Retrying
                    } else {
                        Level::Warning
                    },
                    message: text(params, "/error/message")
                        .unwrap_or("no message")
                        .to_owned(),
                });
            }
            // zrig itself uses this older name, see `OFF`. The person can do nothing about it.
            ("deprecationNotice", ..)
                if text(params, "/summary")
                    .is_some_and(|summary| summary.starts_with("`[features].connectors`")) => {}
            ("warning" | "configWarning" | "deprecationNotice", ..) => {
                let message = text(params, "/message").or_else(|| text(params, "/summary"));
                sink.emit(Body::Notice {
                    level: Level::Warning,
                    message: message.unwrap_or(method).to_owned(),
                });
            }
            (
                "turn/started"
                | "turn/completed"
                | "item/started"
                | "item/completed"
                | "item/agentMessage/delta"
                | "item/commandExecution/outputDelta"
                | "item/reasoning/summaryTextDelta"
                | "item/fileChange/patchUpdated"
                | "thread/tokenUsage/updated",
                ..,
            ) => sink.malformed(format!("{method} is a duplicate or refers to nothing open")),
            _ => sink.unrecognized(method),
        }
    }

    /// What to say about an edit that Codex made in a session that asks first, without a
    /// request for it. Probes saw that only with a hook of the user's own. Codex does not
    /// say what allowed it. A refused edit changed nothing, and one that an interrupt cut
    /// off may only have been waiting to ask, so neither is mentioned.
    fn unasked(
        &self,
        id: &ItemId,
        shown: Option<&(TurnId, ItemKind)>,
        item: &Value,
    ) -> Option<String> {
        if item["type"] != "fileChange" || !self.asks_before_edits() || self.requested.contains(id)
        {
            return None;
        }
        let mut message = match text(item, "/status") {
            Some("completed") => "Codex made this edit without asking you",
            Some("failed") => {
                "Codex tried this edit without asking you, and may have made a part of it"
            }
            _ => return None,
        }
        .to_owned();
        let paths: Vec<&str> = match shown {
            Some((_, ItemKind::FileChange { changes })) => {
                files(changes).map(String::as_str).collect()
            }
            _ => Vec::new(),
        };
        let inside = |path: &&str| {
            self.in_workspace(path)
                .is_some_and(|path| !path.components().any(|part| part == Component::ParentDir))
        };
        let (inside, outside): (Vec<&str>, Vec<&str>) = paths.iter().copied().partition(inside);
        let in_git = |path: &&str| {
            let parts = self
                .in_workspace(path)
                .into_iter()
                .flat_map(Path::components);
            { parts }.any(|part| part.as_os_str().eq_ignore_ascii_case(".git"))
        };
        let in_git: Vec<&str> = inside.iter().copied().filter(in_git).collect();
        message += &some_of(": ", &paths);
        message += ". A hook of your own may have allowed it.";
        if !outside.is_empty() {
            message += &some_of(" Outside the project: ", &outside);
            message += ".";
        }
        if !in_git.is_empty() {
            message += &some_of(" In .git: ", &in_git);
            message += ".";
        }
        if let Some(why) = inside.iter().find_map(|path| self.leads_elsewhere(path)) {
            message += " ";
            message += why;
        }
        Some(message)
    }

    /// What to say about a picture that Codex opens, unless it is surely in the workspace.
    /// Codex does not ask for one, in any mode.
    fn picture_elsewhere(&self, item: &Value) -> Option<String> {
        if item["type"] != "imageView" {
            return None;
        }
        let path = text(item, "/path").unwrap_or_default();
        let real = Path::new(path).canonicalize();
        let place = match (real, self.open.cwd.canonicalize()) {
            (Ok(real), Ok(workspace)) if real.starts_with(&workspace) => return None,
            (Ok(_), Ok(_)) => "This picture is outside the project",
            _ => "zrig can't tell whether this picture is in the project",
        };
        Some(format!(
            "{place}, and Codex opens it without asking: {path}"
        ))
    }

    /// What to say if a path of an allowed edit leads elsewhere now. It did not when it was
    /// allowed. Between that check and the write something can put a link in its place, and
    /// where the sandbox cannot write, Codex makes the edit outside it. So this comes too
    /// late to stop it, but the person can look.
    fn led_elsewhere(&self, id: &ItemId, shown: Option<&(TurnId, ItemKind)>) -> Option<String> {
        let Some((_, ItemKind::FileChange { changes })) = shown else {
            return None;
        };
        if self.asked.get(id) != Some(&true) {
            return None;
        }
        let paths: Vec<&str> = files(changes).map(String::as_str).collect();
        let why = paths.iter().find_map(|path| self.leads_elsewhere(path))?;
        let paths = some_of("", &paths);
        Some(format!(
            "zrig looked again after this edit: {paths}. {why} It was not so when you allowed the \
             edit. Check what was changed."
        ))
    }

    fn too_late(&mut self, ended: impl Fn(&Pending) -> bool) {
        for pending in self.pending.iter_mut().filter(|pending| ended(pending)) {
            if matches!(pending.state, Reply::Awaited) {
                pending.state = Reply::TooLate;
            }
        }
    }

    /// Codex does not say how an edit ended that was open when its turn was interrupted.
    /// Probes showed that it writes nothing more then, and that one it had asked about
    /// first had not begun unless it was allowed. A command goes on, so it stays open.
    fn edits_stopped(&mut self, sink: &mut Sink, turn: &TurnId) {
        if !self.holds(Limit::RefusedFileChange) {
            return;
        }
        let edits = self
            .items
            .iter()
            .filter(|(_, (of, kind))| of == turn && matches!(kind, ItemKind::FileChange { .. }));
        let edits: Vec<ItemId> = edits.map(|(item, _)| item.clone()).collect();
        for item in edits {
            let ended = self.items.remove(&item);
            let warning = self.led_elsewhere(&item, ended.as_ref());
            let refused = self.asks_before_edits() && self.asked.get(&item) == Some(&false);
            sink.emit(Body::ItemEnded {
                item,
                end: if refused {
                    ItemEnd::NotRun
                } else {
                    ItemEnd::Ended
                },
                exit_code: None,
                text: None,
            });
            if let Some(message) = warning {
                sink.emit(Body::Notice {
                    level: Level::Warning,
                    message,
                });
            }
        }
    }

    /// Documented, and never seen in a probe. A request that was already shown no
    /// longer matches, so it is declined.
    fn patch_updated(&mut self, sink: &mut Sink, item: ItemId, params: &Value) {
        let kind = file_change(&params["changes"]);
        match self.items.get_mut(&item) {
            Some((_, shown)) if *shown != kind => *shown = kind,
            _ => return,
        }
        for pending in &mut self.pending {
            let shown = !matches!(pending.state, Reply::Sent { .. });
            if shown && !self.closing && pending.item.as_ref() == Some(&item) {
                sink.write(&json!({"id": pending.rpc_id, "result": {"decision": "decline"}}));
                pending.state = Reply::Sent {
                    op: None,
                    close: RequestClose::WithoutAnswer,
                };
                sink.emit(Body::Notice {
                    level: Level::Warning,
                    message: "The file change was altered after it was shown, so it was declined."
                        .into(),
                });
            }
        }
    }

    fn finish(&mut self, sink: &mut Sink, exit: Exit) {
        self.ended = true;
        if let Some(Frame::Bad(detail)) = self.framer.finish() {
            sink.malformed(detail);
        }
        // Held input was never sent, so it did not take effect.
        for (op, _) in std::mem::take(&mut self.held) {
            sink.reject(
                op,
                Rejection::NotReady,
                "the provider exited before the session opened",
            );
        }
        let coming = std::mem::take(&mut self.coming);
        Self::never_began(sink, coming.into_values().flatten());
        for sent in std::mem::take(&mut self.sent).into_values() {
            if let Sent::Submit(op) | Sent::Interrupt(op) = sent {
                sink.emit(Body::OpUnresolved { op });
            }
        }
        for pending in std::mem::take(&mut self.pending) {
            if let Reply::Sent { op: Some(op), .. } = pending.state {
                sink.emit(Body::OpUnresolved { op });
            }
            sink.emit(Body::RequestClosed {
                request: pending.id,
                close: RequestClose::RunEnded,
            });
        }
        for item in std::mem::take(&mut self.items).into_keys() {
            sink.emit(Body::ItemEnded {
                item,
                end: ItemEnd::Unresolved,
                exit_code: None,
                text: None,
            });
        }
        for turn in std::mem::take(&mut self.turns) {
            sink.emit(Body::TurnEnded {
                turn,
                end: TurnEnd::Lost,
            });
        }
        let resumable = self.resumable();
        sink.emit(Body::RunEnded { exit, resumable });
    }
}

impl Sent {
    /// Whether the result has what the schema requires and the adapter relies on.
    fn accepts(&self, result: &Value) -> bool {
        let has = |pointer: &str| text(result, pointer).is_some_and(|text| !text.is_empty());
        match self {
            Self::Initialize => has("/userAgent"),
            Self::Account => result["requiresOpenaiAuth"].is_boolean(),
            Self::Open { .. } => {
                has("/thread/id") && has("/sandbox/type") && !result["approvalPolicy"].is_null()
            }
            Self::Submit(_) => has("/turn/id"),
            Self::Interrupt(_) => result.is_object(),
        }
    }
}

/// Every path that a change names.
fn files(changes: &[FileChange]) -> impl Iterator<Item = &String> {
    changes
        .iter()
        .flat_map(|change| [Some(&change.path), change.moved_to.as_ref()])
        .flatten()
}

/// The policy and the sandbox that a posture needs, as Codex reports them. None if the
/// user's own settings decide.
fn limits(approvals: ApprovalPosture) -> Option<(&'static str, &'static str)> {
    match approvals {
        ApprovalPosture::AskFirst => Some(("untrusted", "workspaceWrite")),
        ApprovalPosture::AskToEdit => Some(("on-request", "readOnly")),
        ApprovalPosture::ProviderDefault => None,
    }
}

/// The first few paths after `before`, and how many more there are. Nothing without any.
fn some_of(before: &str, paths: &[&str]) -> String {
    const SHOWN: usize = 3;
    let more = paths.len().saturating_sub(SHOWN);
    let shown = paths[..paths.len() - more].join(", ");
    match (paths.len(), more) {
        (0, _) => String::new(),
        (_, 0) => format!("{before}{shown}"),
        _ => format!("{before}{shown} and {more} more"),
    }
}

/// Whether `real`, which a folder resolved to, is the path it was given with, to the
/// letter. Windows writes `C:\app` as `\\?\C:\app` there. The two are the same only
/// if Windows reads nothing else into the short one, as it does with a dot at the end.
/// A network folder has to be given in the long form.
fn is_itself(given: &Path, real: &Path) -> bool {
    let short = real
        .to_str()
        .and_then(|text| text.strip_prefix(r"\\?\"))
        .filter(|rest| matches!(rest.as_bytes(), [b'A'..=b'Z', b':', b'\\', ..]));
    let given = given.as_os_str();
    given == real.as_os_str()
        || short.is_some_and(|short| given == short)
            && std::path::absolute(given).is_ok_and(|read| read.as_os_str() == given)
}

/// Whether the folder has an entry with exactly this name. A file system that ignores
/// case, or that knows short names, also finds a file under a name that is not its own.
/// `None` when the folder cannot be read.
fn is_listed(folder: &Path, name: &OsStr) -> Option<bool> {
    for entry in folder.read_dir().ok()? {
        if entry.ok()?.file_name() == name {
            return Some(true);
        }
    }
    Some(false)
}

/// Whether hard links give a file more than one name, where the system says so.
#[cfg(unix)]
fn has_other_names(file: &std::fs::Metadata) -> Option<bool> {
    Some(std::os::unix::fs::MetadataExt::nlink(file) > 1)
}

#[cfg(not(unix))]
fn has_other_names(_: &std::fs::Metadata) -> Option<bool> {
    None
}

fn text<'a>(value: &'a Value, pointer: &str) -> Option<&'a str> {
    value.pointer(pointer)?.as_str()
}

/// `None` when the interface cannot say exactly what the choice grants. Codex's
/// lasting choices cover later commands that are not shown: a command prefix, or
/// whatever its session cache matches.
fn choice(decision: &Value, index: usize) -> Option<Choice> {
    let (label, allows, ends_turn) = match decision.as_str()? {
        "accept" => ("Allow once", true, false),
        "decline" => ("Deny", false, false),
        "cancel" => ("Deny and stop the turn", false, true),
        _ => return None,
    };
    Some(Choice {
        id: ChoiceId(format!("c{index}")),
        label: label.into(),
        allows,
        scope: Scope::Once,
        ends_turn,
    })
}

fn item_kind(item: &Value) -> ItemKind {
    let own = |pointer: &str| text(item, pointer).unwrap_or_default().to_owned();
    match text(item, "/type") {
        Some("userMessage") => ItemKind::UserMessage,
        Some("agentMessage") => ItemKind::Message,
        Some("reasoning") => ItemKind::Reasoning,
        Some("commandExecution") => ItemKind::Command {
            command: own("/command"),
            cwd: text(item, "/cwd").map(str::to_owned),
        },
        Some("fileChange") => file_change(&item["changes"]),
        // Codex opens it without asking, also outside the workspace.
        Some("imageView") => ItemKind::OtherTool {
            name: "imageView".into(),
            input: own("/path"),
        },
        other => ItemKind::OtherTool {
            name: other.unwrap_or("unknown").to_owned(),
            input: String::new(),
        },
    }
}

/// The name of the settings that the sandbox comes from. OpenAI may still change this
/// field. Without it, no session opens that reads by itself.
fn profile(from: &Value) -> Option<String> {
    text(from, "/activePermissionProfile/id").map(str::to_owned)
}

/// `null` for a part that is missing.
fn settings(from: &Value, sandbox: &str) -> [Value; 4] {
    ["approvalPolicy", sandbox, "approvalsReviewer", "cwd"].map(|name| from[name].clone())
}

/// A change that cannot be shown in full is kept as plain text. The adapter then
/// refuses a request to approve it.
fn file_change(changes: &Value) -> ItemKind {
    let known = |value: &Value, names: &[&str]| {
        let fields = value.as_object()?;
        let all = fields
            .iter()
            .all(|(name, value)| value.is_null() || names.contains(&&**name));
        all.then_some(())
    };
    let one = |change: &Value| {
        known(change, &["path", "kind", "diff"])?;
        known(&change["kind"], &["type", "move_path"])?;
        let path = text(change, "/path").filter(|path| !path.is_empty())?;
        let kind = text(change, "/kind/type")?;
        let moved_to = match &change["kind"]["move_path"] {
            Value::Null => None,
            Value::String(to) if kind == "update" && !to.is_empty() => Some(to.clone()),
            _ => return None,
        };
        matches!(kind, "add" | "delete" | "update").then_some(())?;
        Some(FileChange {
            path: path.to_owned(),
            moved_to,
            change: kind.to_owned(),
            diff: text(change, "/diff")?.to_owned(),
        })
    };
    let complete = changes
        .as_array()
        .and_then(|changes| changes.iter().map(one).collect());
    match complete {
        Some(changes) => ItemKind::FileChange { changes },
        None => ItemKind::OtherTool {
            name: "fileChange".into(),
            input: changes.to_string(),
        },
    }
}

/// `has_version`: Codex has said its version, which it does before it does anything.
/// `refused_is_nothing`: it was seen with this version, on this system and with this policy
/// that a refused edit had changed nothing.
fn item_ended(id: ItemId, item: &Value, has_version: bool, refused_is_nothing: bool) -> Body {
    let final_text = text(item, "/text").or_else(|| text(item, "/aggregatedOutput"));
    Body::ItemEnded {
        item: id,
        end: match text(item, "/status") {
            // Messages have no status.
            Some("completed") | None => ItemEnd::Completed,
            Some("failed") => ItemEnd::Failed,
            // Otherwise Codex can start a change and ask only when the sandbox stops it.
            // Refused then, it is `declined` too, with a part of it done.
            Some("declined") if !refused_is_nothing && item["type"] == "fileChange" => {
                ItemEnd::Ended
            }
            // The answer or an interrupt came before it ran. A command that failed in the
            // sandbox and was not allowed a second try is `failed`.
            Some("declined") if has_version => ItemEnd::NotRun,
            Some(_) => ItemEnd::Ended,
        },
        exit_code: item["exitCode"].as_i64(),
        text: final_text.map(str::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a file system that ignores case the file is found under both names.
    #[test]
    fn rig_auth_003_a_file_is_listed_only_under_its_own_spelling() {
        let folder = std::env::temp_dir().join(format!("zrig-listed-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::write(folder.join("a"), "").expect("file");
        let listed = ["a", "A", "b"].map(|name| is_listed(&folder, OsStr::new(name)));
        let missing = is_listed(&folder.join("b"), OsStr::new("a"));
        std::fs::remove_dir_all(&folder).expect("removed");
        assert_eq!(listed, [Some(true), Some(false), Some(false)]);
        assert_eq!(missing, None);
    }

    #[test]
    fn rig_auth_003_a_folder_is_only_itself_when_every_letter_is_the_same() {
        for (given, real, expected) in [
            ("/app", "/app", true),
            ("/link", "/app", false),
            ("/x/../app", "/app", false),
            ("app", "/app", false),
            (r"\\?\/app", "/app", false),
            (r"\\?\C:\app.", r"\\?\C:\app.", true),
            (r"\\?\UNC\host\app", r"\\?\UNC\host\app", true),
            (r"UNC\host\app", r"\\?\UNC\host\app", false),
            (r"\\host\app", r"\\?\UNC\host\app", false),
            (r"Volume{1}\app", r"\\?\Volume{1}\app", false),
            // Only Windows reads these as paths.
            (r"C:\app", r"\\?\C:\app", cfg!(windows)),
            (r"C:\app.", r"\\?\C:\app.", false),
            (r"C:\app ", r"\\?\C:\app ", false),
            (r"C:\app.\x", r"\\?\C:\app.\x", false),
            (r"C:\x\..\app", r"\\?\C:\x\..\app", false),
            ("C:/app", r"\\?\C:\app", false),
            (r"C:app", r"\\?\C:\app", false),
        ] {
            let same = is_itself(Path::new(given), Path::new(real));
            assert_eq!(same, expected, "{given} and {real}");
        }
    }

    /// Taking one limit away changes what rests on it, and nothing else.
    #[test]
    fn rig_auth_003_each_limit_needs_its_own_evidence() {
        // A real folder, in which the change adds a file.
        let folder = std::env::temp_dir().canonicalize().expect("folder");
        let added = folder.join("zrig-added").display().to_string();
        let open = OpenSession {
            cwd: folder,
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let seen = |without: Option<Limit>| {
            let mut record = crate::capabilities::record();
            record.observed[0]
                .limits
                .retain(|limit| Some(*limit) != without);
            let (version, host) = (record.provider_version.clone(), record.host.clone());
            let mut run =
                CodexConnection::new(RunId(1), open.clone(), record, host, false, Vec::new());
            let mut out = Vec::new();
            let mut sink = Sink {
                run: RunId(1),
                out: &mut out,
            };
            let agent = json!({"userAgent": format!("zrig/{version} (test)")});
            run.reply(&mut sink, Sent::Initialize, &agent);
            let warned = out.iter().any(|output| {
                matches!(output, Output::Event(event)
                    if matches!(event.body, Body::Notice { level: Level::Warning, .. }))
            });
            run.policy = Some("untrusted".into());
            run.sandbox = Some("workspaceWrite".into());
            run.network = Some(false);
            run.sandbox_starts = true;
            run.settings[2] = json!("user");
            let change = FileChange {
                path: added.clone(),
                moved_to: None,
                change: "update".into(),
                diff: String::new(),
            };
            let subject = Subject::FileChange {
                changes: vec![change],
            };
            let within = matches!(run.access(&subject, &json!({})), Access::Within(_));
            let sandbox = run.sandbox_state() == Sandbox::Active;
            let user = run.approver() == Approver::User;
            let mut out = Vec::new();
            let mut sink = Sink {
                run: RunId(1),
                out: &mut out,
            };
            run.thread = Some("thread-1".into());
            let refused = json!({"threadId": "thread-1", "turnId": "turn-1",
                "item": {"id": "item-1", "type": "fileChange", "changes": [], "status": "declined"}});
            run.items.insert(
                "item-1".into(),
                ("turn-1".into(), ItemKind::FileChange { changes: vec![] }),
            );
            run.notification(&mut sink, "item/completed", &refused);
            let not_run = out.iter().any(|output| {
                matches!(output, Output::Event(event)
                    if matches!(event.body, Body::ItemEnded { end: ItemEnd::NotRun, .. }))
            });
            (warned, sandbox, user, within, not_run)
        };
        assert_eq!(seen(None), (false, true, true, true, true));
        let without = |limit| seen(Some(limit));
        assert_eq!(without(Limit::Sandbox), (true, false, true, false, true));
        assert_eq!(without(Limit::Approver), (true, true, false, true, true));
        assert_eq!(without(Limit::FileChange), (true, true, true, false, true));
        // Nobody is warned about this one. The end of the edit says that it is unknown.
        let refused = Limit::RefusedFileChange;
        assert_eq!(without(refused), (false, true, true, true, false));
    }
}
