use crate::access::{Judge, Reach, one_line};
use crate::mcp::{self, Ask, Message};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::time::Duration;
use zrig_provider::{
    Access, Answer, Approval, ApprovalPosture, Approver, Ask as RequestKind, Basis, Body,
    Capability, CapabilityRecord, Choice, ChoiceId, Connection, Event, Exit, Field, Frame, Input,
    ItemEnd, ItemId, ItemKind, Level, Limit, LineFramer, OpId, OpenSession, Operation, Output,
    Probed, ProviderSessionId, Rejection, Request, RequestClose, RequestId, RunId, Sandbox, Scope,
    StoppedBy, Subject, TurnEnd, TurnId,
};

/// Claude Code stops a command and what hangs from it. A process that has cut
/// itself loose goes on, observed with `setsid` in a subshell.
const STOPPED: &str = "Claude Code stopped the command. Something it had started to run on its \
                       own may still be running.";

/// Calls that wait at once, shown or not. Any more are refused.
const OPEN_CALLS: usize = 64;

/// How long a permission request may wait for the stream to show its call. In 26
/// requests with 2.1.356 the call was there first, by 5 to 9 ms.
const UNSHOWN_WAIT: Duration = Duration::from_secs(5);

/// What a call is told that the stream never showed.
const UNSHOWN: &str = "zrig couldn't show this to the user.";

/// Bounds one message. A tool result can hold a whole file.
const LINE_LIMIT: usize = 32 * 1024 * 1024;

/// Said at the start of a run, whether or not a sandbox is on.
const NOT_ALL_INSIDE: &str = "A sandbox, if one is on, may not hold every command: your own \
     Claude Code settings can let some run outside it without asking you.";

/// How much of a command or path a notice quotes.
const SHOWN_IN_A_NOTICE: usize = 200;

const ALLOW: &str = "allow";
const DENY: &str = "deny";

/// Events that carry nothing the interface expresses. Anything else unknown is
/// reported.
const IGNORED: &[&str] = &[
    "command_lifecycle",
    "system/background_tasks_changed",
    "system/task_progress",
    "system/thinking_tokens",
];

/// A permission call not yet shown. It waits for the tool call it names to
/// appear in the stream.
struct Waiting {
    /// What the host wakes the adapter with when the wait has lasted too long.
    number: u64,
    rpc_id: Value,
    ask: Ask,
}

/// A request that has been shown and not answered or withdrawn.
struct Pending {
    id: RequestId,
    /// As it was shown, to replace it with.
    request: Request,
    /// How many times it has been replaced.
    replaced: u32,
    rpc_id: Value,
    tool_use_id: String,
    input: Value,
    /// The text and `multiSelect` of each question, when the tool asks some.
    questions: Vec<(String, bool)>,
}

impl Pending {
    /// Shows the request again. Its answers get new IDs, so that one made to
    /// what was shown before cannot apply.
    fn replace(&mut self, sink: &mut Sink, access: Option<Access>) {
        let RequestKind::Approval(approval) = &mut self.request.ask else {
            return;
        };
        self.replaced += 1;
        approval.choices = choices(self.replaced);
        approval.access = access.unwrap_or_else(|| approval.access.clone());
        sink.emit(Body::RequestOpened(self.request.clone()));
    }
}

#[derive(Default)]
struct Item {
    /// The message a streamed block belongs to, and whether it is reasoning.
    streamed: Option<(String, bool)>,
    /// The name and input of a tool call.
    call: Option<(String, Value)>,
    /// The call of the agent that made this one.
    parent: Option<ItemId>,
    /// Set when Claude Code runs the call's task in the background, so that its
    /// result only says that it started.
    background: Option<Background>,
}

#[derive(Default)]
struct Background {
    /// The call's result has arrived.
    launched: bool,
    /// How the task ended, if it did so before the result arrived.
    ended: Option<(ItemEnd, Option<String>)>,
}

pub(crate) struct ClaudeConnection {
    run: RunId,
    open: OpenSession,
    capabilities: CapabilityRecord,
    host: String,
    judge: Judge,
    /// The interrupt sent to stop a session that was not the one asked for.
    abandoned: Option<String>,
    framer: LineFramer,
    side_framer: LineFramer,
    /// Nothing more on the side channel is read or answered.
    side_lost: bool,
    next_wake: u64,
    session: Option<String>,
    turn: Option<TurnId>,
    next_turn: u64,
    next_request: u64,
    next_control: u64,
    next_block: u64,
    /// The message now streaming.
    message: Option<String>,
    items: BTreeMap<ItemId, Item>,
    /// The call each task named by Claude Code came from.
    tasks: BTreeMap<String, ItemId>,
    /// Streamed blocks of the current message, oldest first.
    streaming: VecDeque<ItemId>,
    waiting: Vec<Waiting>,
    pending: Vec<Pending>,
    /// What zrig has done about each call, of this turn or still open.
    marks: BTreeMap<String, Mark>,
    /// The user has been told that an agent's command ran unasked.
    told_of_command: bool,
    told_of_workflow: bool,
    /// The same, of one that failed, which may not have run.
    told_of_failed_command: bool,
    /// One of this run's hooks has reported, or the user has been told that
    /// none did.
    hooks_known: bool,
    /// Who decides, once the session is ready.
    approver: Option<Approver>,
    /// The sandbox policy may no longer be what it was when the run started, so
    /// no later request is known to stay within it.
    widened: bool,
    /// Input written and not yet echoed back, oldest first.
    submitted: VecDeque<(OpId, String)>,
    /// Interrupt control requests not yet answered.
    interrupts: BTreeMap<String, OpId>,
    interrupting: bool,
    /// A reached limit has been reported in this turn.
    limit_reported: bool,
    /// The session's totals at the last result of this run that gave them.
    total: Option<Total>,
    /// The last result's totals cannot be subtracted from, so the next turn's
    /// share is not known.
    uncounted: bool,
    /// The session has had a turn, so Claude Code should be able to resume it.
    stored: bool,
    /// The host has been told that the session can be resumed.
    said_resumable: bool,
    closing: bool,
    ended: bool,
}

/// What zrig has done about one call. It lasts as long as the call does.
#[derive(Default)]
struct Mark {
    /// A hook of this run looked at it.
    looked_at: bool,
    request: Asked,
    /// Its request was still unanswered at a person's interrupt. It was never
    /// allowed, so the call never ran.
    unanswered: bool,
}

/// What has become of Claude Code's permission request for a call. It only
/// moves forward, so a second request cannot change it.
#[derive(Default)]
enum Asked {
    #[default]
    Not,
    /// Held until its call is in the stream.
    Held,
    /// Refused without a person seeing it. `told` is what the request was
    /// answered. The user hears it too if `say` is set.
    RefusedUnshown {
        told: String,
        say: bool,
    },
    Shown,
    /// Shown, and then refused.
    Refused {
        told: String,
    },
}

impl Asked {
    /// Notes a refusal that was sent. The first one stands.
    fn refuse(&mut self, why: &str, say: bool) {
        let told = why.to_owned();
        match self {
            Self::Not | Self::Held => *self = Self::RefusedUnshown { told, say },
            Self::Shown => *self = Self::Refused { told },
            Self::RefusedUnshown { .. } | Self::Refused { .. } => {}
        }
    }

    /// What the request was told, if it was refused, and whether to say so.
    fn refusal(&self) -> Option<(&str, bool)> {
        match self {
            Self::RefusedUnshown { told, say } => Some((told, *say)),
            Self::Refused { told } => Some((told, false)),
            Self::Not | Self::Held | Self::Shown => None,
        }
    }

    /// Whether a request was opened, so that a person could be asked.
    fn shown(&self) -> bool {
        matches!(self, Self::Shown | Self::Refused { .. })
    }
}

/// An `is_error` that is there but says neither yes nor no. It is never read as
/// success.
fn unclear(is_error: &Value) -> bool {
    !matches!(is_error, Value::Null | Value::Bool(_))
}

fn say_stopped(sink: &mut Sink) {
    sink.emit(Body::Notice {
        level: Level::Warning,
        message: STOPPED.into(),
    });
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

    /// One message to the program on the side channel.
    fn reply(&mut self, mut message: Vec<u8>) {
        message.push(b'\n');
        self.out.push(Output::WriteSide(message));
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
    fn start(&mut self, _: &mut Vec<Output>) {}

    /// Claude Code prints nothing before the first message.
    fn opening(&self) -> bool {
        false
    }

    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>) {
        let mut sink = Sink { run: self.run, out };
        self.operation(&mut sink, op, operation);
    }

    fn receive(&mut self, input: Input, out: &mut Vec<Output>) {
        let mut sink = Sink { run: self.run, out };
        if self.ended {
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
            Input::Side(bytes) => self.side(&mut sink, &bytes),
            Input::SideClosed => self.lose_side(&mut sink),
            Input::Wake(number) => self.refuse_unshown(&mut sink, number),
            Input::Exited(exit) => self.finish(&mut sink, exit),
        }
    }
}

impl ClaudeConnection {
    fn operation(&mut self, sink: &mut Sink, op: OpId, operation: Operation) {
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
                self.answer(sink, op, &request, &answer);
            }
            Operation::Interrupt { turn } => {
                if self.turn.as_ref() != Some(&turn) {
                    return sink.reject(op, Rejection::TurnNotActive, "that turn is not running");
                }
                let id = self.control(sink, "interrupt");
                self.interrupts.insert(id, op);
                self.interrupting = true;
                let shown = self.pending.iter().map(|p| p.tool_use_id.clone());
                let waiting = self.waiting.iter().map(|w| w.ask.tool_use_id.clone());
                for call in shown.chain(waiting).collect::<Vec<_>>() {
                    self.marks.entry(call).or_default().unanswered = true;
                }
                self.refuse_waiting(sink, "The turn is interrupted.");
            }
            Operation::Withdraw { request } => self.withdraw(sink, op, &request),
            // Claude Code confirms neither this nor an answer.
            Operation::Shutdown => {
                self.close(sink);
                sink.emit(Body::OpSent { op });
            }
        }
    }

    pub(crate) fn new(
        run: RunId,
        open: OpenSession,
        capabilities: CapabilityRecord,
        host: String,
        judge: Judge,
    ) -> Self {
        Self {
            run,
            total: None,
            uncounted: false,
            stored: open.resume.is_some(),
            said_resumable: false,
            open,
            capabilities,
            host,
            judge,
            abandoned: None,
            framer: LineFramer::new(LINE_LIMIT),
            side_framer: LineFramer::new(LINE_LIMIT),
            side_lost: false,
            next_wake: 0,
            session: None,
            turn: None,
            next_turn: 0,
            next_request: 0,
            next_control: 0,
            next_block: 0,
            message: None,
            items: BTreeMap::new(),
            tasks: BTreeMap::new(),
            streaming: VecDeque::new(),
            waiting: Vec::new(),
            pending: Vec::new(),
            marks: BTreeMap::new(),
            told_of_command: false,
            told_of_workflow: false,
            told_of_failed_command: false,
            hooks_known: false,
            approver: None,
            widened: false,
            submitted: VecDeque::new(),
            interrupts: BTreeMap::new(),
            interrupting: false,
            limit_reported: false,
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
        let new = Item {
            streamed,
            call: None,
            parent: None,
            background: None,
        };
        self.items.insert(item.clone(), new);
        sink.emit(Body::ItemStarted { turn, item, kind });
        true
    }

    fn end_item(&mut self, sink: &mut Sink, item: &ItemId, end: ItemEnd, text: Option<String>) {
        if self.items.remove(item).is_some() {
            self.marks.remove(&item.0);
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
            // Most status events are about something else.
            ("system", Some("status")) if message["permissionMode"].is_null() => {}
            ("system", Some("status")) => self.mode(sink, message),
            ("system", Some("task_started")) => self.task_started(message),
            ("system", Some("task_updated")) => self.task_updated(message),
            ("system", Some("task_notification")) => self.task_notification(sink, message),
            ("system", Some("api_retry")) => sink.emit(Body::Notice {
                level: Level::Retrying,
                message: "retrying after a provider error".into(),
            }),
            ("stream_event", _) => self.stream(sink, message),
            ("assistant", _) => self.assistant(sink, message),
            ("user", _) => self.user(sink, message),
            ("result", Some(subtype)) => self.result(sink, message, subtype),
            ("control_response", _) => self.control_response(sink, &message["response"]),
            ("rate_limit_event", _) => self.rate_limit(sink, &message["rate_limit_info"]),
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

    fn task_started(&mut self, message: &Value) {
        let Some(tool_use) = message["tool_use_id"].as_str() else {
            return;
        };
        let item = ItemId(tool_use.to_owned());
        if let Some(task) = message["task_id"].as_str() {
            self.tasks.insert(task.to_owned(), item.clone());
        }
        if message["is_backgrounded"] == json!(true) {
            self.in_background(&item);
        }
    }

    // A foreground task can be moved to the background later.
    fn task_updated(&mut self, message: &Value) {
        if message["patch"]["is_backgrounded"] == json!(true)
            && let Some(task) = message["task_id"].as_str()
            && let Some(item) = self.tasks.get(task).cloned()
        {
            self.in_background(&item);
        }
    }

    fn in_background(&mut self, item: &ItemId) {
        if let Some(item) = self.items.get_mut(item) {
            item.background.get_or_insert_default();
        }
    }

    fn task_notification(&mut self, sink: &mut Sink, message: &Value) {
        let by_task = message["task_id"].as_str();
        let item = match message["tool_use_id"].as_str() {
            Some(tool_use) => Some(ItemId(tool_use.to_owned())),
            None => by_task.and_then(|task| self.tasks.get(task).cloned()),
        };
        let Some(item) = item else {
            return;
        };
        // With a `reason` the task was not stopped: its process was lost. Only
        // a probed version is known to name one.
        let was_stopped = message["reason"].is_null()
            && self.capabilities.is_fully_observed()
            && self.is_bash(&item);
        let end = match message["status"].as_str() {
            Some("completed") => ItemEnd::Completed,
            Some("failed") => ItemEnd::Failed,
            Some("stopped") if was_stopped => ItemEnd::Cancelled(StoppedBy::Unknown),
            // Stopped part way, or a status not known here.
            _ => ItemEnd::Unresolved,
        };
        let Some(background) = self
            .items
            .get_mut(&item)
            .and_then(|item| item.background.as_mut())
        else {
            return;
        };
        let summary = message["summary"].as_str().map(str::to_owned);
        if matches!(end, ItemEnd::Cancelled(_)) {
            say_stopped(sink);
        }
        if background.launched {
            self.end_item(sink, &item, end, summary);
        } else {
            background.ended = Some((end, summary));
        }
    }

    // Repeated at the start of every turn.
    fn init(&mut self, sink: &mut Sink, message: &Value) {
        let Some(session) = message["session_id"].as_str() else {
            return sink.malformed("init without a session ID");
        };
        // Nothing about another session is reported, so that a host cannot
        // continue it by mistake.
        if self.is_other_session(session) {
            if !self.closing {
                self.abandon(sink, "Claude Code did not resume the session asked for");
            }
            return;
        }
        if self.session.is_none() {
            self.session = Some(session.to_owned());
            let version = message["claude_code_version"].as_str();
            self.capabilities = self
                .capabilities
                .narrowed(version.unwrap_or("unknown"), &self.host);
            self.ready(sink, session, version, approver(message));
        }
        self.mode(sink, message);
    }

    fn ready(&mut self, sink: &mut Sink, session: &str, version: Option<&str>, by: Approver) {
        self.approver = Some(by);
        sink.emit(Body::SessionReady {
            session: Some(ProviderSessionId(session.to_owned())),
            resumed: self.open.resume.is_some(),
            provider_version: version.map(str::to_owned),
            // No documented request or event says whether it is on.
            sandbox: Sandbox::Unknown,
            approver: by,
        });
        // A session that was just resumed is there to be resumed again.
        if self.open.resume.is_some() {
            self.say_resumable(sink);
        }
        // The session protocol asks this of an adapter that knows it.
        sink.emit(Body::Notice {
            level: Level::Info,
            message: NOT_ALL_INSIDE.into(),
        });
        if !self.capabilities.is_fully_observed() {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: format!(
                    "Claude Code {} on {} has not been fully probed; tested with {}",
                    self.capabilities.provider_version,
                    self.capabilities.host,
                    self.capabilities.fully_observed_on()
                ),
            });
        }
    }

    /// Claude Code writes a session down a moment after the stream shows what
    /// is in it, and says nothing when it has. It had by the time a turn ended,
    /// so a new session is only said to be there then.
    fn say_resumable(&mut self, sink: &mut Sink) {
        if let Some(session) = &self.session
            && !std::mem::replace(&mut self.said_resumable, true)
        {
            sink.emit(Body::Resumable {
                session: ProviderSessionId(session.clone()),
            });
        }
    }

    /// The permission mode an event names.
    fn mode(&mut self, sink: &mut Sink, message: &Value) {
        if self.approver.is_none() {
            return;
        }
        let by = approver(message);
        if self.approver.replace(by) != Some(by) {
            self.limits_changed(sink);
        }
        if by == Approver::Provider
            && self.open.approvals == ApprovalPosture::AskFirst
            && !self.closing
        {
            self.abandon(sink, "Claude Code may approve actions without asking");
        }
    }

    /// Stops whatever is running and closes the session.
    fn abandon(&mut self, sink: &mut Sink, why: &str) {
        sink.emit(Body::Notice {
            level: Level::Warning,
            message: why.into(),
        });
        // Input already sent may be running.
        self.abandoned = Some(self.control(sink, "interrupt"));
        self.interrupting = true;
        self.close(sink);
    }

    /// Says that earlier judgements may not hold, and replaces every open
    /// approval before anything else.
    fn limits_changed(&mut self, sink: &mut Sink) {
        let Some(approver) = self.approver else {
            return;
        };
        sink.emit(Body::LimitsChanged {
            sandbox: Sandbox::Unknown,
            approver,
        });
        for pending in &mut self.pending {
            let stale = self.widened
                && matches!(&pending.request.ask,
                    RequestKind::Approval(a) if matches!(a.access, Access::Within(_)));
            pending.replace(sink, stale.then_some(Access::Unknown));
        }
    }

    /// The policy may have changed: nothing is known to stay within it now.
    fn widen(&mut self, sink: &mut Sink) {
        if !std::mem::replace(&mut self.widened, true) {
            self.limits_changed(sink);
        }
    }

    /// Claude Code refuses a call whose hook fails or is late, and tells only
    /// the model why.
    ///
    /// Only for a call the hook looks at: there are hooks only when asking
    /// first, and a call a person was asked about had passed its hook.
    fn say_refused_by_hook(&mut self, sink: &mut Sink, item: &ItemId) {
        let shown = self.marks.get(&item.0).is_some_and(|m| m.request.shown());
        if self.open.approvals != ApprovalPosture::AskFirst || shown {
            return;
        }
        let call = self.items.get(item).and_then(|item| item.call.as_ref());
        let Some((tool, input)) = call.filter(|(tool, _)| mcp::is_checked(tool)) else {
            return;
        };
        let which = self.judge.path(tool, input);
        let which = which.or_else(|| input["command"].as_str());
        let which: String = one_line(which.unwrap_or_default())
            .chars()
            .take(SHOWN_IN_A_NOTICE)
            .collect();
        sink.emit(Body::Notice {
            level: Level::Warning,
            message: format!(
                "Claude Code could not get zrig's check for this and did not run it. If it goes \
                 on happening, start the session again: {which}"
            ),
        });
    }

    /// The user's own rules and hooks, and an agent's own definition, can let
    /// a call through without asking. Nobody was asked, so the user is told:
    /// of every change to a file, of every call that expands what the session
    /// may do, and once of an agent's command.
    ///
    /// Running unasked is out of the ordinary only when asking first, save for
    /// a call that expands what the session may do.
    fn say_if_unasked(&mut self, sink: &mut Sink, item: &ItemId, failed: bool) {
        let mark = self.marks.get(&item.0);
        let looked_at = mark.is_some_and(|m| m.looked_at);
        if mark.is_some_and(|m| m.request.shown()) {
            return;
        }
        let Some(Item {
            call: Some((tool, input)),
            parent,
            ..
        }) = self.items.get(item)
        else {
            return;
        };
        let expands = matches!(self.judge.reach(tool, input), Reach::More);
        let path = self.judge.path(tool, input);
        let runs_commands = matches!(tool.as_str(), "Bash" | "PowerShell" | "Monitor");
        let command = input["command"].as_str();
        let asks_first = self.open.approvals == ApprovalPosture::AskFirst;
        let (said, which) = match (path, command) {
            (Some(path), _) if expands => (
                "Claude Code did not ask you about a change to its own configuration. If it \
                 ran, your own rules, hooks or an agent's settings allowed it",
                path,
            ),
            (None, command) if expands => (
                "Claude Code did not ask you about a command that asked to leave the sandbox. \
                 If it ran, your own rules, hooks or an agent's settings allowed it",
                command.unwrap_or_default(),
            ),
            // Claude Code writes its own notes and plans unasked.
            (Some(path), _) if asks_first && !failed && !self.judge.is_note(Path::new(path)) => (
                "Claude Code changed a file without asking you. Your own rules, hooks or an \
                 agent's settings can allow that",
                path,
            ),
            // An agent's command that no hook looked at may have run under its
            // own mode. One that was looked at runs unasked only as the
            // session's own would. A failed one may not have run at all, and
            // nothing in its result tells the two apart safely.
            (None, Some(command))
                if asks_first
                    && runs_commands
                    && parent.is_some()
                    && !looked_at
                    && !self.told_of_command
                    && !(failed && self.told_of_failed_command) =>
            {
                let said = if failed {
                    self.told_of_failed_command = true;
                    "Claude Code did not ask you about an agent's command, and zrig's check did \
                     not see it. If it ran, it may only read, or your rules or the agent's \
                     settings allowed it"
                } else {
                    self.told_of_command = true;
                    "Claude Code ran an agent's command without asking you, and without zrig's \
                     check. It may only read, or your rules or the agent's settings allow it. \
                     This is said once"
                };
                (said, command)
            }
            _ => return,
        };
        // The model writes it, so it is kept short and to one line.
        let which: String = one_line(which).chars().take(SHOWN_IN_A_NOTICE).collect();
        sink.emit(Body::Notice {
            level: Level::Warning,
            message: format!("{said}: {which}"),
        });
    }

    /// Whether a call that is running or has run could have changed the policy.
    fn could_have_widened(&self, item: &ItemId) -> bool {
        let call = self.items.get(item).and_then(|item| item.call.as_ref());
        call.is_some_and(|(tool, input)| self.judge.reach(tool, input).may_change_the_policy())
    }

    /// What allowing `tool` gives, taking the rest of the run into account.
    fn access(&self, tool: &str, input: &Value, item: &ItemId) -> Access {
        let elsewhere = || {
            let mut others = self.items.keys().filter(|other| {
                let mark = self.marks.get(&other.0);
                let refused = mark.is_some_and(|m| matches!(m.request, Asked::Refused { .. }));
                *other != item && !refused
            });
            others.any(|other| self.could_have_widened(other))
        };
        match self.judge.reach(tool, input) {
            Reach::More => return Access::Expands,
            Reach::Outside => {}
            // A command without the mark may well stay inside, but no document
            // says that the mark is the only way out.
            Reach::Unmarked | Reach::Unclear | Reach::Unjudged => return Access::Unknown,
        }
        // Only on a version and host where edits were probed.
        if self.capabilities.holds(Limit::FileChange) && !self.widened && !elsewhere() {
            Access::Within(Basis::NeverSandboxed(Probed {
                provider_version: self.capabilities.provider_version.clone(),
                host: self.capabilities.host.clone(),
            }))
        } else {
            Access::Unknown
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
        // The hook at the prompt is answered before the model is asked, so
        // silence until now means that hooks do not run.
        if self.open.approvals == ApprovalPosture::AskFirst
            && !std::mem::replace(&mut self.hooks_known, true)
        {
            sink.emit(Body::Notice {
                level: Level::Warning,
                message: "Claude Code's settings keep zrig's check from running: an agent with \
                          its own permission mode can change files without asking you. You are \
                          told after it has."
                    .into(),
            });
        }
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
                            let background = starts_in_background(name, &block["input"]);
                            item.background = background.then(Background::default);
                            let parent = message["parent_tool_use_id"].as_str();
                            item.parent = parent.map(|id| ItemId(id.to_owned()));
                        }
                        self.show_waiting(sink);
                        self.say_if_workflow(sink, name);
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
        // What Claude Code says of a result covers the whole line.
        let report = match blocks.as_slice() {
            [_] => &message["tool_use_result"],
            _ => &Value::Null,
        };
        for block in blocks {
            match block["type"].as_str() {
                Some("text") if delegated => {}
                Some("text") => {
                    self.text(sink, block["text"].as_str().unwrap_or_default(), echo);
                }
                Some("tool_result") => self.tool_result(sink, block, report),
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

    fn tool_result(&mut self, sink: &mut Sink, block: &Value, report: &Value) {
        let Some(tool_use) = block["tool_use_id"].as_str() else {
            return sink.malformed("tool result without a call ID");
        };
        let item = ItemId(tool_use.to_owned());
        if !self.items.contains_key(&item) {
            return sink.malformed("tool result for no open call");
        }
        let failed = block["is_error"] == json!(true);
        let unclear = unclear(&block["is_error"]);
        let text = result_text(&block["content"]);
        // The call did not run where zrig refused it and its result is what
        // the request was told. A refusal alone does not show it: the request
        // may not have been Claude Code's, and the call may have run all the same.
        let refusal = self.marks.get(tool_use).and_then(|m| m.request.refusal());
        let refusal = refusal
            .filter(|(told, _)| {
                failed && text.as_deref().is_some_and(|text| text.starts_with(told))
            })
            .map(|(told, say)| (told.to_owned(), say));
        let declined = refusal.is_some();
        match refusal {
            Some((message, true)) => sink.emit(Body::Notice {
                level: Level::Warning,
                message,
            }),
            Some(_) => {}
            None => {
                if failed && text.as_deref().is_some_and(mcp::hook_refused) {
                    self.say_refused_by_hook(sink, &item);
                }
                self.say_if_unasked(sink, &item, failed);
            }
        }
        self.refuse_for_call(sink, tool_use);
        // Asked or not, and even if it failed part way.
        if !declined && self.could_have_widened(&item) {
            self.widen(sink);
        }
        // A command moved to the background did not ask for it, and the event
        // that says so may name no call.
        let task = report["backgroundTaskId"].as_str();
        let status = report["status"].as_str();
        if task.is_some() || matches!(status, Some("async_launched" | "remote_launched")) {
            self.in_background(&item);
            if let Some(task) = task {
                self.tasks.insert(task.to_owned(), item.clone());
            }
        }
        if !failed
            && !unclear
            && !declined
            && let Some(background) = self
                .items
                .get_mut(&item)
                .and_then(|item| item.background.as_mut())
        {
            // The result only says that the task started.
            background.launched = true;
            match background.ended.take() {
                Some((end, summary)) => self.end_item(sink, &item, end, summary),
                None => {
                    if let Some(text) = text {
                        sink.emit(Body::ItemOutput { item, text });
                    }
                }
            }
            return;
        }
        let unanswered = self.marks.get(tool_use).is_some_and(|m| m.unanswered);
        // What Claude Code says of a call that a person interrupted. The words
        // are observed, not documented. A command's own output starts with its
        // exit code, so cannot pass for them.
        let rejected = text.as_deref().filter(|text| {
            failed
                && self.capabilities.is_fully_observed()
                && text.starts_with("The user doesn't want to proceed with this tool use.")
        });
        // It adds that a call was stopped while it ran, seen of shell commands.
        let ran = rejected.is_some_and(|text| text.contains("this call was stopped while running"));
        let stopped = ran && self.abandoned.is_none() && self.is_bash(&item);
        let end = if stopped && self.interrupting {
            ItemEnd::Cancelled(StoppedBy::Person)
        } else if rejected.is_some() && unanswered && !ran {
            // Nobody had allowed it.
            ItemEnd::CancelledBeforeStart(StoppedBy::Person)
        } else if declined {
            ItemEnd::NotRun
        } else if unclear {
            ItemEnd::Unresolved
        } else if failed && self.interrupting {
            // Claude Code says "rejected" even for a command that had started.
            ItemEnd::Unresolved
        } else if failed {
            ItemEnd::Failed
        } else {
            ItemEnd::Completed
        };
        if matches!(end, ItemEnd::Cancelled(_)) {
            say_stopped(sink);
        }
        self.end_item(sink, &item, end, text);
    }

    fn result(&mut self, sink: &mut Sink, message: &Value, subtype: &str) {
        let turn = self.ensure_turn(sink);
        for waiting in std::mem::take(&mut self.waiting) {
            let call = &waiting.ask.tool_use_id;
            self.refuse(sink, call, &waiting.rpc_id, "The turn ended.");
            sink.unrecognized("permission request for no call in the stream");
        }
        for pending in std::mem::take(&mut self.pending) {
            let call = &pending.tool_use_id;
            self.refuse(sink, call, &pending.rpc_id, "The turn ended.");
            sink.emit(Body::RequestClosed {
                request: pending.id,
                close: RequestClose::WithoutAnswer,
            });
        }
        // A call with no result may still have run.
        let open: Vec<ItemId> = self.items.keys().cloned().collect();
        if open.iter().any(|item| self.could_have_widened(item)) {
            self.widen(sink);
        }
        // A background task and what its agent is doing go on past the turn.
        let ended: Vec<ItemId> = open
            .into_iter()
            .filter(|item| !self.outlives_turn(item))
            .collect();
        for item in ended {
            self.end_item(sink, &item, ItemEnd::Unresolved, None);
        }
        // A background agent's calls are still open, so their marks still hold.
        let items = &self.items;
        self.marks
            .retain(|id, _| items.contains_key(&ItemId(id.clone())));
        self.streaming.clear();
        self.message = None;

        let terminal = message["terminal_reason"].as_str().unwrap_or_default();
        let end = if terminal.starts_with("aborted") {
            TurnEnd::Interrupted
        } else if message["stop_reason"] == json!("tool_deferred") {
            TurnEnd::Failed {
                message: "a hook deferred a tool call".into(),
            }
        } else if unclear(&message["is_error"]) {
            TurnEnd::Failed {
                message: "Claude Code did not say clearly whether the turn succeeded".into(),
            }
        } else if message["is_error"] == json!(true) || subtype != "success" {
            TurnEnd::Failed {
                message: message["result"].as_str().unwrap_or(subtype).to_owned(),
            }
        } else {
            TurnEnd::Completed
        };
        // Only a turn that ran to its end has surely reported every call.
        let reason = &message["terminal_reason"];
        let whole = end == TurnEnd::Completed && (reason.is_null() || terminal == "completed");
        self.usage(sink, message, whole, turn.clone());
        self.turn = None;
        self.interrupting = false;
        if end == TurnEnd::Completed {
            self.say_resumable(sink);
        }
        self.limit_reported = false;
        self.forget_unanswered();
        sink.emit(Body::TurnEnded { turn, end });
    }

    /// Said of one interrupt only: from here a request may be allowed again.
    fn forget_unanswered(&mut self) {
        for mark in self.marks.values_mut() {
            mark.unanswered = false;
        }
    }

    /// Stopping is only seen to stop a shell command.
    fn is_bash(&self, item: &ItemId) -> bool {
        let call = self.items.get(item).and_then(|item| item.call.as_ref());
        call.is_some_and(|(tool, _)| tool == "Bash")
    }

    fn outlives_turn(&self, item: &ItemId) -> bool {
        let mut at = self.items.get(item);
        // Bounded, in case the calls name each other.
        for _ in 0..self.items.len() {
            let Some(item) = at else {
                break;
            };
            if item.background.as_ref().is_some_and(|b| b.launched) {
                return true;
            }
            at = item.parent.as_ref().and_then(|id| self.items.get(id));
        }
        false
    }

    /// Reports what the turn that this result ends has used.
    fn usage(&mut self, sink: &mut Sink, message: &Value, whole: bool, turn: TurnId) {
        // `usage` covers this turn but not its subagents. `modelUsage` covers
        // them, as a total for the whole session, so it gives the turn's share
        // once an earlier total is known. A resumed session has none at first.
        let total = Tokens::session(&message["modelUsage"]).map(|tokens| Total {
            tokens,
            cost: micros(&message["total_cost_usd"]),
        });
        let before = match self.total {
            _ if self.uncounted => None,
            Some(total) => Some(total),
            None => self.open.resume.is_none().then_some(Total::NOTHING),
        };
        let share = total
            .zip(before)
            .and_then(|(total, before)| total.since(before));
        // Subtracting from an older total would count a turn twice.
        self.uncounted = total.is_none() || (before.is_some() && share.is_none());
        self.total = total.or(self.total);
        let counted = share
            .map(|(tokens, cost)| (tokens.reported(), cost))
            .or_else(|| Some((Tokens::turn(&message["usage"])?, None)));
        let Some(((input_tokens, cached_input_tokens, output_tokens), cost)) = counted else {
            return;
        };
        // A turn cut short may have lost a call, and an agent still running has
        // not been counted yet. Only shell commands left running use no model.
        let agent_running = self.items.values().any(|item| {
            let call = item.call.as_ref();
            call.is_some_and(|(tool, _)| {
                !matches!(tool.as_str(), "Bash" | "PowerShell" | "Monitor")
            })
        });
        // Claude Code gave a cost that cannot be passed on, or be worked out.
        let cost_lost = cost.is_none() && !message["total_cost_usd"].is_null();
        sink.emit(Body::Usage {
            turn,
            input_tokens,
            cached_input_tokens,
            output_tokens,
            estimated_cost_usd_micros: cost,
            partial: share.is_none() || !whole || cost_lost || agent_running,
        });
    }

    /// Only an outright rejection is passed on, once in a turn, and of it only
    /// the reset time, which is in Unix seconds. The message also holds
    /// identifiers.
    fn rate_limit(&mut self, sink: &mut Sink, info: &Value) {
        if info["status"] != json!("rejected") || self.limit_reported {
            return;
        }
        // Another unit, such as milliseconds, would give a wild date.
        let resets_at = info["resetsAt"]
            .as_u64()
            .filter(|at| (1_000_000_000..100_000_000_000).contains(at));
        self.limit_reported = true;
        sink.emit(Body::LimitReached { resets_at });
    }

    fn control_response(&mut self, sink: &mut Sink, response: &Value) {
        let id = response["request_id"].as_str();
        if id.is_some() && id == self.abandoned.as_deref() {
            return;
        }
        let Some(op) = id.and_then(|id| self.interrupts.remove(id)) else {
            return sink.malformed("reply to a control request that is not open");
        };
        match response["subtype"].as_str() {
            Some("success") => sink.emit(Body::OpAcknowledged { op, turn: None }),
            Some("error") => {
                // Another that is still open may yet stop the turn.
                if self.interrupts.is_empty() {
                    self.interrupting = false;
                    self.forget_unanswered();
                }
                let message = response["error"].as_str().unwrap_or("no message");
                sink.reject(op, Rejection::Provider, message);
            }
            // It may or may not have stopped, so answers stay refused.
            _ => sink.emit(Body::OpUnresolved { op }),
        }
    }

    fn side(&mut self, sink: &mut Sink, bytes: &[u8]) {
        for frame in self.side_framer.push(bytes) {
            if self.side_lost {
                return;
            }
            // Without the line's ID nothing can answer it, and Claude Code would
            // wait for as long as it gives a permission call.
            let message = match frame {
                Frame::Bad(detail) => Err(detail),
                Frame::Line(line) => match serde_json::from_str::<Value>(&line) {
                    // The messages of a batch could not be answered one by one.
                    Ok(Value::Array(_)) => Err("a batch on the side channel".into()),
                    read => read.map_err(|error| format!("not JSON on the side channel: {error}")),
                },
            };
            match message {
                Ok(message) => self.side_message(sink, &message),
                Err(detail) => {
                    sink.malformed(detail);
                    sink.out.push(Output::CloseSide);
                    self.lose_side(sink);
                }
            }
        }
    }

    fn side_message(&mut self, sink: &mut Sink, message: &Value) {
        match mcp::read(message) {
            None => sink.malformed("side channel line that is not an MCP message"),
            Some(Message::Reply(reply)) => sink.reply(reply.to_string().into_bytes()),
            Some(Message::Hook { reply, call }) => {
                self.hooks_known = true;
                if let Some(call) = call {
                    self.marks.entry(call).or_default().looked_at = true;
                }
                sink.reply(reply.to_string().into_bytes());
            }
            Some(Message::Notification) => {}
            Some(Message::Cancelled(rpc_id)) => {
                if let Some(at) = self.waiting.iter().position(|w| w.rpc_id == rpc_id) {
                    let waiting = self.waiting.remove(at);
                    sink.reply(mcp::deny(&waiting.rpc_id, "The call was cancelled."));
                }
                if let Some(at) = self.pending.iter().position(|p| p.rpc_id == rpc_id) {
                    let pending = self.pending.remove(at);
                    sink.reply(mcp::deny(&pending.rpc_id, "The call was cancelled."));
                    sink.emit(Body::RequestClosed {
                        request: pending.id,
                        close: RequestClose::WithoutAnswer,
                    });
                }
            }
            Some(Message::Ask { rpc_id, ask: None }) => {
                sink.reply(mcp::deny(&rpc_id, "The request was not understood."));
                sink.unrecognized("permission request refused");
            }
            Some(Message::Ask {
                rpc_id,
                ask: Some(ask),
            }) => self.permission_call(sink, rpc_id, ask),
        }
    }

    /// Nothing on the side channel can be answered any more. Claude Code would
    /// start the program again, and whatever then took zrig's place would be
    /// obeyed, so the run does not go on.
    fn lose_side(&mut self, sink: &mut Sink) {
        if std::mem::replace(&mut self.side_lost, true) {
            return;
        }
        self.waiting.clear();
        for pending in std::mem::take(&mut self.pending) {
            sink.emit(Body::RequestClosed {
                request: pending.id,
                close: RequestClose::WithoutAnswer,
            });
        }
        // While the host is closing the session, Claude Code ends it itself.
        if std::mem::replace(&mut self.closing, true) {
            return;
        }
        for capability in [
            Capability::CommandApproval,
            Capability::FileChangeApproval,
            Capability::Question,
        ] {
            self.capabilities
                .withdraw(capability, "the side channel closed");
        }
        sink.emit(Body::CapabilitiesChanged {
            support: self.capabilities.support_by_capability(),
        });
        sink.emit(Body::Notice {
            level: Level::Warning,
            message:
                "The channel that Claude Code asks you on is not open, so nothing more can be \
                 approved. Another program could take its place, so zrig ends this run. A command \
                 that was running may go on."
                    .into(),
        });
        sink.out.push(Output::Kill);
    }

    /// A call that the stream still has not shown can be answered by nobody, and
    /// its turn would wait for ever. Nothing but the request says what it is, so
    /// it is refused and not asked about.
    fn refuse_unshown(&mut self, sink: &mut Sink, number: u64) {
        let Some(at) = self.waiting.iter().position(|w| w.number == number) else {
            return;
        };
        let waiting = self.waiting.remove(at);
        let call = &waiting.ask.tool_use_id;
        self.refuse(sink, call, &waiting.rpc_id, UNSHOWN);
        // The name comes from the request alone, which another program could have
        // written. So it goes into zrig's sentence only if it can't be one itself.
        let tool = &waiting.ask.tool;
        let in_a_name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        let named = (1..=60).contains(&tool.len()) && tool.chars().all(in_a_name);
        let what = if named {
            format!("a call to {tool}")
        } else {
            "a call".to_owned()
        };
        sink.emit(Body::Notice {
            level: Level::Warning,
            message: format!(
                "zrig refused {what} that it couldn't show you: Claude Code asked about it \
                 but did not send the call itself."
            ),
        });
    }

    fn permission_call(&mut self, sink: &mut Sink, rpc_id: Value, ask: Ask) {
        // A prompt about a network host, not a tool call. No call in the stream
        // would ever match it, and the turn would wait. It is refused first, so
        // that no call counts as asked about on its account.
        if ask.tool == "SandboxNetworkAccess" {
            sink.reply(mcp::deny(&rpc_id, "Network prompts are not shown."));
            return sink.unrecognized("sandbox network prompt refused");
        }
        // One call is asked about once. A second may be forged, and changes
        // nothing.
        let mark = self.marks.entry(ask.tool_use_id.clone()).or_default();
        if !matches!(mark.request, Asked::Not) {
            sink.reply(mcp::deny(&rpc_id, "This call was already asked about."));
            return sink.unrecognized("second permission request for one call");
        }
        let call = &ask.tool_use_id;
        if self.closing {
            let why = "The host is closing the session.";
            return self.refuse(sink, call, &rpc_id, why);
        }
        if self.interrupting {
            let why = "The turn is interrupted.";
            return self.refuse(sink, call, &rpc_id, why);
        }
        if self.approver.is_none() {
            let why = "The session is not ready.";
            self.refuse(sink, call, &rpc_id, why);
            return sink.unrecognized("permission request before the session began");
        }
        if self.waiting.len() + self.pending.len() >= OPEN_CALLS {
            let why = "Too many requests are open.";
            return self.refuse(sink, call, &rpc_id, why);
        }
        mark.request = Asked::Held;
        self.next_wake += 1;
        let number = self.next_wake;
        let waiting = Waiting {
            number,
            rpc_id,
            ask,
        };
        self.waiting.push(waiting);
        self.show_waiting(sink);
        if self.waiting.iter().any(|w| w.number == number) {
            sink.out.push(Output::WakeAfter {
                number,
                after: UNSHOWN_WAIT,
            });
        }
    }

    /// The launch turns workflows off. Whoever wanted one should know why
    /// there is none.
    fn say_if_workflow(&mut self, sink: &mut Sink, tool: &str) {
        if tool == "Workflow" && !std::mem::replace(&mut self.told_of_workflow, true) {
            sink.emit(Body::Notice {
                level: Level::Info,
                message: "Claude asked for a workflow. zrig has workflows turned off, because \
                          it could not ask you about what their agents do."
                    .into(),
            });
        }
    }

    /// Shows every waiting call that the stream now allows.
    fn show_waiting(&mut self, sink: &mut Sink) {
        let mut at = 0;
        while at < self.waiting.len() {
            let waiting = &self.waiting[at];
            let item = ItemId(waiting.ask.tool_use_id.clone());
            let call = self.items.get(&item).and_then(|item| item.call.as_ref());
            let matches =
                call.map(|(tool, input)| *tool == waiting.ask.tool && *input == waiting.ask.input);
            match matches {
                Some(true) => {
                    let waiting = self.waiting.remove(at);
                    self.open_request(sink, waiting);
                }
                Some(false) => {
                    let waiting = self.waiting.remove(at);
                    self.refuse_mismatch(sink, waiting);
                }
                None => at += 1,
            }
        }
    }

    /// Refuses a request that is not for the call as the stream has it. The
    /// user is told once the call's result shows that it was Claude Code's.
    fn refuse_mismatch(&mut self, sink: &mut Sink, waiting: Waiting) {
        let item = ItemId(waiting.ask.tool_use_id.clone());
        let sent = self.items.get(&item).and_then(|item| item.call.as_ref());
        let paths = sent.and_then(|(tool, input)| {
            let sent = self.judge.path(tool, input)?;
            let asked = self.judge.path(&waiting.ask.tool, &waiting.ask.input)?;
            (sent != asked).then(|| (one_line(sent), one_line(asked)))
        });
        let why = match paths {
            Some((sent, asked)) => format!(
                "zrig refused this edit without showing it: Claude Code asked about \
                 `{asked}`, but the call says `{sent}`. Give the full path, with no `~`, \
                 `.`, `..` or surrounding space."
            ),
            None => "zrig refused this without showing it: what Claude Code asked about \
                     differs from the call."
                .to_owned(),
        };
        sink.reply(mcp::deny(&waiting.rpc_id, &why));
        sink.unrecognized("permission request that differs from its call");
        let mark = self.marks.entry(waiting.ask.tool_use_id).or_default();
        mark.request.refuse(&why, true);
    }

    fn open_request(&mut self, sink: &mut Sink, waiting: Waiting) {
        let Waiting { rpc_id, ask, .. } = waiting;
        let mark = self.marks.entry(ask.tool_use_id.clone()).or_default();
        mark.request = Asked::Shown;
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
                        // Neither shows in the command itself.
                        let flag = |key: &str, says: &str| {
                            (ask.input[key] == json!(true)).then(|| says.to_owned())
                        };
                        // The model writes the description, so it comes last, on
                        // one line, under its own name.
                        let described = text("description")
                            .map(|said| format!("Claude's description: {}", one_line(&said)));
                        let said = limit
                            .into_iter()
                            .chain(flag("run_in_background", "Runs in the background"))
                            .chain(flag(
                                "dangerouslyDisableSandbox",
                                "Runs outside the sandbox",
                            ))
                            .chain(described);
                        let said: Vec<String> = said.collect();
                        reason = (!said.is_empty()).then(|| said.join("\n"));
                        Subject::Command { command, cwd }
                    }
                    _ => {
                        reason = self.judge.destination(&ask.tool, &ask.input);
                        Subject::OtherTool {
                            name: ask.tool.clone(),
                            input: ask.input.to_string(),
                        }
                    }
                };
                let item = ItemId(ask.tool_use_id.clone());
                let approval = Approval {
                    subject,
                    access: self.access(&ask.tool, &ask.input, &item),
                    choices: choices(0),
                };
                (RequestKind::Approval(approval), Vec::new())
            }
        };
        self.next_request += 1;
        let id = RequestId(format!("{}-{}", self.run.0, self.next_request));
        let item = ItemId(ask.tool_use_id.clone());
        let request = Request {
            id: id.clone(),
            turn: self.turn.clone(),
            item: Some(item),
            reason,
            ask: request,
        };
        sink.emit(Body::RequestOpened(request.clone()));
        self.pending.push(Pending {
            id,
            request,
            replaced: 0,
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
        // Whether the answer is one of the choices as last shown, and allows.
        let chosen = match (answer, &pending.request.ask) {
            (Answer::Choice(choice), RequestKind::Approval(approval)) => {
                let offered = approval.choices.iter().find(|c| c.id == *choice);
                offered.map(|c| c.allows)
            }
            _ => None,
        };
        let allows = chosen == Some(true);
        if let Some((access, reason)) = allows.then(|| self.judged_again(at)).flatten() {
            self.pending[at].request.reason = reason;
            self.pending[at].replace(sink, Some(access));
            return sink.reject(
                op,
                Rejection::InvalidAnswer,
                "what the request would do has changed; it was replaced",
            );
        }
        let pending = &self.pending[at];
        let body = match (answer, chosen) {
            (_, Some(false)) => {
                let why = "The user denied this request.";
                let mark = self.marks.entry(pending.tool_use_id.clone()).or_default();
                mark.request.refuse(why, false);
                Some(mcp::deny(&pending.rpc_id, why))
            }
            (_, Some(true)) => Some(mcp::allow(&pending.rpc_id, &pending.input)),
            (Answer::Fields(fields), None) => answered(&pending.questions, fields).map(|answers| {
                let mut input = pending.input.clone();
                input["answers"] = answers;
                mcp::allow(&pending.rpc_id, &input)
            }),
            (Answer::Choice(_), None) => None,
        };
        let Some(body) = body else {
            return sink.reject(
                op,
                Rejection::InvalidAnswer,
                "the request did not offer that",
            );
        };
        let pending = self.pending.remove(at);
        sink.reply(body);
        sink.emit(Body::RequestClosed {
            request: pending.id,
            close: RequestClose::AfterAnswer,
        });
        sink.emit(Body::OpSent { op });
        // It can take effect while other requests are being decided.
        let expands = matches!(&pending.request.ask,
            RequestKind::Approval(approval) if approval.access == Access::Expands);
        if allows && expands {
            self.widen(sink);
        }
    }

    /// A path can lead somewhere else by the time the user answers. `Some` is
    /// the new access and reason of an approval that no longer holds as shown:
    /// it would write elsewhere, or no longer stays within.
    fn judged_again(&self, at: usize) -> Option<(Access, Option<String>)> {
        let pending = &self.pending[at];
        let RequestKind::Approval(approval) = &pending.request.ask else {
            return None;
        };
        let shown = &pending.request.reason;
        let item = ItemId(pending.tool_use_id.clone());
        let call = self.items.get(&item).and_then(|item| item.call.as_ref());
        let Some((tool, input)) = call else {
            let was_within = matches!(approval.access, Access::Within(_));
            return was_within.then(|| (Access::Unknown, shown.clone()));
        };
        let now = self.access(tool, input, &item);
        // Only a file tool's reason comes from its destination.
        if self.judge.writes_files(tool) {
            let destination = self.judge.destination(tool, input);
            if destination != *shown {
                return Some((now, destination));
            }
        }
        let left =
            matches!(approval.access, Access::Within(_)) && !matches!(now, Access::Within(_));
        left.then(|| (now, shown.clone()))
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
        let why = "The request was withdrawn without a decision.";
        let call = &pending.tool_use_id;
        self.refuse(sink, call, &pending.rpc_id, why);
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

    /// Refuses a request, and notes it on its call.
    fn refuse(&mut self, sink: &mut Sink, call: &str, rpc_id: &Value, why: &str) {
        sink.reply(mcp::deny(rpc_id, why));
        let mark = self.marks.entry(call.to_owned()).or_default();
        mark.request.refuse(why, false);
    }

    /// Refuses every call not yet shown.
    fn refuse_waiting(&mut self, sink: &mut Sink, why: &str) {
        for waiting in std::mem::take(&mut self.waiting) {
            let call = &waiting.ask.tool_use_id;
            self.refuse(sink, call, &waiting.rpc_id, why);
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
            sink.reply(mcp::deny(&waiting.rpc_id, "The call has ended."));
        }
        if let Some(at) = self.pending.iter().position(|p| p.tool_use_id == tool_use) {
            let pending = self.pending.remove(at);
            sink.reply(mcp::deny(&pending.rpc_id, "The call has ended."));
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
            let why = "The host is closing the session.";
            let call = &pending.tool_use_id;
            self.refuse(sink, call, &pending.rpc_id, why);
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
        self.waiting.clear();
        for pending in std::mem::take(&mut self.pending) {
            sink.emit(Body::RequestClosed {
                request: pending.id,
                close: RequestClose::RunEnded,
            });
        }
        self.marks.clear();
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

/// Who decides what Claude Code would ask about, by the mode an event names.
fn approver(message: &Value) -> Approver {
    match message["permissionMode"].as_str() {
        Some("default" | "manual") => Approver::User,
        Some("acceptEdits" | "auto" | "bypassPermissions") => Approver::Provider,
        // `plan` and `dontAsk` approve nothing, and neither asks as usual.
        _ => Approver::Unknown,
    }
}

fn choices(replaced: u32) -> Vec<Choice> {
    let id = |name: &str| match replaced {
        0 => name.to_owned(),
        n => format!("{name}-{n}"),
    };
    vec![
        choice(&id(ALLOW), "Allow once", true),
        choice(&id(DENY), "Deny", false),
    ]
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

/// Whether a call's own input says that it only starts something. Its result is
/// then no outcome, whether or not a task event can be tied to the call.
fn starts_in_background(tool: &str, input: &Value) -> bool {
    let asked = input.get("run_in_background");
    tool == "Monitor" || !matches!(asked, None | Some(Value::Null | Value::Bool(false)))
}

/// A shell command is shown as one only when nothing else about it would be
/// hidden.
fn item_kind(tool: &str, input: &Value) -> ItemKind {
    const SHOWN: [&str; 5] = [
        "command",
        "description",
        "timeout",
        "run_in_background",
        "dangerouslyDisableSandbox",
    ];
    let plain = tool == "Bash"
        && only_keys(input, &SHOWN)
        && input.get("description").is_none_or(Value::is_string)
        && input.get("timeout").is_none_or(Value::is_u64)
        && ["run_in_background", "dangerouslyDisableSandbox"]
            .iter()
            .all(|key| input.get(key).is_none_or(Value::is_boolean));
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

/// The largest number that every client holds exactly. What is past it is not
/// reported.
const EXACT: u64 = (1 << 53) - 1;

/// Claude Code reports cached input apart from the rest.
#[derive(Clone, Copy, Default)]
struct Tokens {
    fresh: u64,
    read: u64,
    written: u64,
    output: u64,
}

impl Tokens {
    /// The session total, summed over the models it used. `None` also where it
    /// is past [`EXACT`].
    fn session(models: &Value) -> Option<Self> {
        let models = models.as_object().filter(|models| !models.is_empty())?;
        models.values().try_fold(Self::default(), |sum, model| {
            Some(Self {
                fresh: sum.fresh.checked_add(model["inputTokens"].as_u64()?)?,
                read: sum
                    .read
                    .checked_add(model["cacheReadInputTokens"].as_u64()?)?,
                written: sum
                    .written
                    .checked_add(model["cacheCreationInputTokens"].as_u64()?)?,
                output: sum.output.checked_add(model["outputTokens"].as_u64()?)?,
            })
            .filter(|sum| sum.input().is_some_and(|input| input <= EXACT) && sum.output <= EXACT)
        })
    }

    /// All input, cached or not.
    fn input(self) -> Option<u64> {
        self.fresh.checked_add(self.read)?.checked_add(self.written)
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
        (self.input(), Some(self.read), Some(self.output))
    }

    /// From one result's `usage`, where a count may be missing.
    fn turn(usage: &Value) -> Option<Reported> {
        usage.as_object()?;
        let exact = |count: &u64| *count <= EXACT;
        let count = |key: &str| usage[key].as_u64().filter(exact);
        // Cached input that is not said adds nothing. Said in a form that cannot
        // be read, it leaves the sum unknown.
        let cached = |key: &str| {
            if usage[key].is_null() {
                Some(0)
            } else {
                count(key)
            }
        };
        // Three counts that are each exact cannot overflow.
        let input = count("input_tokens")
            .zip(cached("cache_read_input_tokens"))
            .zip(cached("cache_creation_input_tokens"))
            .map(|((fresh, read), written)| fresh + read + written)
            .filter(exact);
        Some((
            input,
            count("cache_read_input_tokens"),
            count("output_tokens"),
        ))
    }
}

/// The session's totals so far.
#[derive(Clone, Copy)]
struct Total {
    tokens: Tokens,
    /// Claude Code's own estimate, in millionths of a US dollar.
    cost: Option<u64>,
}

impl Total {
    const NOTHING: Self = Self {
        tokens: Tokens {
            fresh: 0,
            read: 0,
            written: 0,
            output: 0,
        },
        cost: Some(0),
    };

    /// What was used since `before`, and its cost if both say one. `None` if a
    /// count or the cost went backwards.
    fn since(self, before: Self) -> Option<(Tokens, Option<u64>)> {
        let cost = match self.cost.zip(before.cost) {
            Some((now, before)) => Some(now.checked_sub(before)?),
            None => None,
        };
        Some((self.tokens.since(before.tokens)?, cost))
    }
}

/// Dollars as a whole number of millionths. `None` also where that is past
/// [`EXACT`].
fn micros(dollars: &Value) -> Option<u64> {
    let dollars = dollars.as_f64().filter(|d| d.is_finite() && *d >= 0.0)?;
    let micros = (dollars * 1e6).round();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    (micros < (EXACT + 1) as f64).then_some(micros as u64)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything else that the adapter knows about this version and host stays.
    #[test]
    fn rig_auth_003_an_edit_needs_the_evidence_about_edits() {
        let judge = Judge {
            // `/work/a` leads nowhere on Windows, and this is not about paths.
            resolve: |path| Some(path.to_owned()),
            config_dirs: Vec::new(),
            user_dir: None,
            cwd: "/work".into(),
        };
        let open = OpenSession {
            cwd: "/work".into(),
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let access = |record: CapabilityRecord| {
            let host = record.host.clone();
            let run = ClaudeConnection::new(RunId(1), open.clone(), record, host, judge.clone());
            let input = json!({"file_path": "/work/a", "content": "x"});
            run.access("Write", &input, &ItemId("1".into()))
        };
        let mut record = crate::capabilities::record();
        let within = access(record.clone());
        assert!(matches!(within, Access::Within(Basis::NeverSandboxed(_))));
        record.observed[0].limits = [Limit::Sandbox, Limit::Approver].into();
        assert_eq!(access(record), Access::Unknown);
    }
}
