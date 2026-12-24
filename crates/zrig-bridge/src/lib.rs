//! Translates between one provider adapter and the session logic.
//!
//! What an adapter reports becomes a [`Signal`] for the session. What the session wants
//! done becomes an [`Operation`] for the adapter. There is no I/O here, and nothing is
//! decided. Above all, the bridge does not judge whether something may be approved: what
//! an adapter does not know stays unknown, and the session refuses it.
//!
//! `docs/design/bridge.md` has the whole mapping in one table.
//!
//! Every match names each case, and every struct of an adapter is taken apart by all of
//! its fields. So whatever is new in `zrig-provider` does not compile here until someone
//! has said what becomes of it.

#![warn(clippy::wildcard_enum_match_arm)]

use std::collections::BTreeMap;
use zrig_core::proto::{self, DispatchId, DispatchStatus, OptionId, RunProvider, Tested, Usage};
use zrig_core::{Asked, Call, Name, Signal, Task};
use zrig_provider::{
    Access, Answer, Approval, Approver, Ask, Basis, Body, Capability, CapabilityRecord, Choice,
    ChoiceId, Event, Exit, Field, FileChange, ItemEnd, ItemId, ItemKind, OpId, Operation, Probed,
    ProviderSessionId, Rejection, Request, RequestClose, RequestId, RunId, Sandbox, Scope, SignIn,
    StoppedBy, Subject, Support, TurnEnd, TurnId,
};

/// The translation for one provider run.
///
/// Give it every event of the connection and every task of the session, each as soon as
/// it is there and in order. It compares a task with the last event that it was given. So
/// the host may publish the signals later than it gets them.
#[derive(Clone, Debug)]
pub struct Bridge {
    run: RunId,
    turns: Names<TurnId>,
    items: Names<ItemId>,
    requests: BTreeMap<RequestId, Asking>,
    /// Messages for the provider that it has not repeated yet.
    submitted: Vec<(OpId, String)>,
    /// Open user messages of the provider, each with its turn and its text so far.
    user_messages: BTreeMap<ItemId, (TurnId, String)>,
    /// What each turn has used so far.
    usage: BTreeMap<Name, Usage>,
    /// What nobody has asked for except the host.
    own: BTreeMap<OpId, Own>,
    own_count: u64,
    /// Whether the session has heard that the run takes messages.
    is_ready: bool,
    capabilities: BTreeMap<String, proto::Support>,
    sandbox: Option<proto::Sandbox>,
    approver: Option<proto::Approver>,
    provider: RunProvider,
    /// The provider has said that it goes on with the session it was asked for.
    continues: bool,
    session: Option<ProviderSessionId>,
    resumable: Option<ProviderSessionId>,
}

/// A request of the provider.
#[derive(Clone, Debug)]
struct Asking {
    /// Its latest version.
    asked: Asked,
    /// What the answers of the session stand for. `None` once it has closed.
    answers: Option<Answers>,
}

/// An operation that is not a dispatch, so its news is not for the log.
#[derive(Clone, Copy, Debug)]
enum Own {
    Decline(Asked),
    Withdraw(Asked),
    Shutdown,
}

#[derive(Clone, Debug)]
enum Answers {
    Choices(BTreeMap<OptionId, ChoiceId>),
    /// The ID of each field, by the ID of its question.
    Fields(BTreeMap<String, String>),
}

impl Bridge {
    /// `record` is what the adapter says about itself before the provider has spoken.
    pub fn new(run: RunId, record: &CapabilityRecord) -> Self {
        // Nobody knows yet which version answers. What this adapter never supports is
        // certain, and the rest is not.
        let mut capabilities = supports(record.support_by_capability());
        capabilities.retain(|_, support| *support == proto::Support::Unsupported);
        Self {
            run,
            turns: Names::default(),
            items: Names::default(),
            requests: BTreeMap::new(),
            submitted: Vec::new(),
            user_messages: BTreeMap::new(),
            usage: BTreeMap::new(),
            own: BTreeMap::new(),
            own_count: 0,
            is_ready: false,
            capabilities,
            sandbox: None,
            approver: None,
            provider: provider(None, record),
            continues: false,
            session: None,
            resumable: None,
        }
    }

    /// The run takes messages now, although the provider has said nothing yet. Some never
    /// do before they get one.
    ///
    /// Leave it out while the provider still owes an answer. The run is then ready once
    /// that has come.
    pub fn started(&mut self) -> Vec<Signal> {
        vec![self.ready()]
    }

    /// The provider's own ID for its session, once it has given one. The log does not
    /// have it, because it means nothing to a view.
    pub fn session(&self) -> Option<&ProviderSessionId> {
        self.session.as_ref()
    }

    /// What a later run can continue, from the moment at which the adapter says so. Look
    /// again after every event and keep it, because a host that dies hears of no end.
    ///
    /// `None` does not mean that there is nothing. A run that was asked to resume and
    /// fails before it is ready names no session. The one it was asked for stays.
    pub fn resumable(&self) -> Option<&ProviderSessionId> {
        self.resumable.as_ref()
    }

    /// `record` is what the connection says about its capabilities now.
    pub fn event(&mut self, event: Event, record: &CapabilityRecord) -> Vec<Signal> {
        let Event { run, body } = event;
        // The end of another run has settled all that it could still say.
        if run != self.run {
            return Vec::new();
        }
        let mut signals = self.signals(body, record);
        if !self.is_ready && signals.iter().any(shows_work) {
            signals.insert(0, self.ready());
        }
        signals
    }

    fn signals(&mut self, body: Body, record: &CapabilityRecord) -> Vec<Signal> {
        let signal = match body {
            Body::SessionReady {
                session,
                resumed,
                provider_version,
                sandbox: is,
                approver: by,
            } => {
                (self.session, self.continues) = (session, resumed);
                self.provider = provider(provider_version, record);
                self.capabilities = supports(record.support_by_capability());
                (self.sandbox, self.approver) = (sandbox(is), approver(by));
                self.ready()
            }
            Body::LimitsChanged {
                sandbox: is,
                approver: by,
            } => {
                (self.sandbox, self.approver) = (sandbox(is), approver(by));
                return self.changed();
            }
            Body::CapabilitiesChanged { support } => {
                self.capabilities = supports(support);
                return self.changed();
            }
            Body::SignIn { state } => match state {
                SignIn::SignedOut => notice("The provider is signed out."),
                // Nobody has to do anything.
                SignIn::SignedIn | SignIn::NotRequired | SignIn::Unknown => return Vec::new(),
            },

            Body::OpAcknowledged { op, turn } => {
                let turn = turn.map(|turn| self.turns.number(turn));
                return self.news(&op, DispatchStatus::Acknowledged, None, turn);
            }
            Body::OpSent { op } => return self.news(&op, DispatchStatus::Sent, None, None),
            Body::OpRejected {
                op,
                reason,
                message,
            } => {
                self.submitted.retain(|(sent, _)| *sent != op);
                if let Some(own) = self.own.remove(&op) {
                    return self.own_rejected(own, reason, message);
                }
                let why = why(reason, message);
                return self.news(&op, DispatchStatus::Refused, Some(why), None);
            }
            Body::OpUnresolved { op } => {
                return self.news(&op, DispatchStatus::Unresolved, None, None);
            }

            Body::TurnStarted { turn } => Signal::TurnStarted {
                turn: self.turns.number(turn),
            },
            Body::TurnEnded { turn, end } => {
                let (outcome, detail) = match end {
                    TurnEnd::Completed => (proto::TurnOutcome::Completed, None),
                    TurnEnd::Interrupted => (proto::TurnOutcome::Interrupted, None),
                    TurnEnd::Failed { message } => (proto::TurnOutcome::Failed, Some(message)),
                    // The end of the run says this of every turn that still goes on. If the
                    // turn ended before, an answer that was sent would not be in doubt.
                    TurnEnd::Lost => return Vec::new(),
                };
                Signal::TurnEnded {
                    turn: self.turns.number(turn),
                    outcome,
                    detail,
                }
            }

            Body::ItemStarted { turn, item, kind } => {
                let (kind, operation) = match kind {
                    // It counts when its text is complete.
                    ItemKind::UserMessage => {
                        self.user_messages.insert(item, (turn, String::new()));
                        return Vec::new();
                    }
                    ItemKind::Message => (proto::ItemKind::AgentMessage, None),
                    ItemKind::Reasoning => (proto::ItemKind::Reasoning, None),
                    ItemKind::Command { command, cwd } => tool(Subject::Command { command, cwd }),
                    ItemKind::FileChange { changes } => tool(Subject::FileChange { changes }),
                    ItemKind::OtherTool { name, input } => tool(Subject::OtherTool { name, input }),
                };
                Signal::ItemStarted {
                    item: self.items.number(item),
                    turn: Some(self.turns.number(turn)),
                    kind,
                    text: String::new(),
                    operation,
                }
            }
            Body::ItemOutput { item, text } => {
                if let Some((_, so_far)) = self.user_messages.get_mut(&item) {
                    so_far.push_str(&text);
                    return Vec::new();
                }
                Signal::ItemOutput {
                    item: self.items.number(item),
                    text,
                }
            }
            Body::ItemEnded {
                item,
                end,
                exit_code,
                text,
            } => {
                if let Some((turn, so_far)) = self.user_messages.remove(&item) {
                    return self.user_message(turn, item, text.unwrap_or(so_far), end);
                }
                let (outcome, stopped_by) = outcome(end);
                Signal::ItemEnded {
                    item: self.items.number(item),
                    outcome,
                    stopped_by,
                    text,
                    exit_code,
                }
            }

            Body::RequestOpened(request) => return self.asks(request),
            Body::RequestClosed { request, close } => {
                let Some(request) = self.requests.get_mut(&request) else {
                    return Vec::new();
                };
                request.answers = None;
                let after_answer = match close {
                    RequestClose::AfterAnswer => true,
                    RequestClose::WithoutAnswer => false,
                    // The end of the run closes it for everyone.
                    RequestClose::RunEnded => return Vec::new(),
                };
                Signal::RequestClosed {
                    request: request.asked.name,
                    after_answer,
                }
            }

            Body::Usage {
                turn,
                input_tokens,
                cached_input_tokens,
                output_tokens,
                estimated_cost_usd_micros,
                partial,
            } => {
                let turn = self.turns.number(turn);
                let new = Usage {
                    input_tokens,
                    cached_input_tokens,
                    output_tokens,
                    estimated_cost_usd_micros,
                    partial,
                };
                let so_far = self.usage.get(&turn);
                let usage = so_far.map_or(new, |so_far| add(so_far, &new));
                self.usage.insert(turn, usage);
                Signal::Usage { turn, usage }
            }
            Body::LimitReached { resets_at } => Signal::Limit {
                text: "The provider reports that a limit is reached.".to_owned(),
                resets_at,
            },
            Body::Notice { level: _, message } => notice(message),
            Body::Unrecognized { label } => notice(format!(
                "The provider sent something that zrig does not know: {label}"
            )),
            Body::Malformed { detail } => notice(format!(
                "The provider sent something that zrig cannot read: {detail}"
            )),

            // The host keeps it, not the log.
            Body::Resumable { session } => {
                self.resumable = Some(session);
                return Vec::new();
            }
            Body::RunEnded { exit, resumable } => {
                let Exit { code } = exit;
                // The end need not repeat what was said before.
                self.resumable = resumable.or(self.resumable.take());
                for request in self.requests.values_mut() {
                    request.answers = None;
                }
                Signal::Ended {
                    reason: proto::RunEnd::Exited,
                    exit_code: code.map(i64::from),
                    detail: None,
                }
            }
        };
        vec![signal]
    }

    /// What the adapter has to do for a task. Without an operation there is nothing to
    /// do, and the signals say what the session has to hear about that.
    pub fn task(&mut self, task: Task) -> (Option<(OpId, Operation)>, Vec<Signal>) {
        let run = match &task {
            Task::StartRun { run, .. }
            | Task::Dispatch { run, .. }
            | Task::Decline { run, .. }
            | Task::Withdraw { run, .. } => *run,
        };
        // RIG-CMD-006: what was meant for another run must not reach this one. The end
        // of that run has settled it.
        if run != self.run.0 {
            return (None, Vec::new());
        }
        match task {
            // The host has started the provider before it made this bridge.
            Task::StartRun { .. } => (None, Vec::new()),
            Task::Dispatch { dispatch, call, .. } => {
                let op = OpId(dispatch.as_str().to_owned());
                match self.call(&op, call) {
                    Ok(operation) => (Some((op, operation)), Vec::new()),
                    Err(reason) => {
                        let refused = Signal::Dispatch {
                            dispatch,
                            status: DispatchStatus::Refused,
                            detail: Some(why(reason, String::new())),
                            turn: None,
                        };
                        (None, vec![refused])
                    }
                }
            }
            Task::Decline {
                request, option, ..
            } => {
                let answer = self.answer(request, proto::Answer::Option { option });
                let operation = answer.map(|answer| (self.own_op(Own::Decline(request)), answer));
                (operation, Vec::new())
            }
            Task::Withdraw { request, .. } => {
                // One that has closed or changed since then needs nothing.
                let open = self.open(request).map(|(id, _)| id.clone());
                let operation = open.map(|id| {
                    let op = self.own_op(Own::Withdraw(request));
                    (op, Operation::Withdraw { request: id })
                });
                (operation, Vec::new())
            }
        }
    }

    /// Asks the provider to exit.
    pub fn shutdown(&mut self) -> (OpId, Operation) {
        (self.own_op(Own::Shutdown), Operation::Shutdown)
    }

    fn call(&mut self, op: &OpId, call: Call) -> Result<Operation, Rejection> {
        match call {
            Call::Submit { text } => {
                self.submitted.push((op.clone(), text.clone()));
                Ok(Operation::Submit { text })
            }
            Call::Answer { request, answer } => {
                let operation = self.answer(request, answer);
                operation.ok_or(Rejection::RequestNotPending)
            }
            Call::Interrupt { turn } => {
                let turn = self.turns.id(turn).ok_or(Rejection::TurnNotActive)?;
                Ok(Operation::Interrupt { turn: turn.clone() })
            }
        }
    }

    /// No ID in the protocol has a colon, so this is never the ID of a dispatch.
    fn own_op(&mut self, own: Own) -> OpId {
        self.own_count += 1;
        let op = OpId(format!("host:{}", self.own_count));
        self.own.insert(op.clone(), own);
        op
    }

    /// The log says that a request has ended. If it is still open, the provider may not
    /// know that, and someone should.
    fn own_rejected(&self, own: Own, reason: Rejection, message: String) -> Vec<Signal> {
        let request = match (own, reason) {
            // The provider is about to exit, or has done so.
            (Own::Shutdown, _) | (_, Rejection::NotReady) => return Vec::new(),
            // An adapter also says this after it has ended the request itself.
            (Own::Withdraw(_), Rejection::RequestNotPending) => return Vec::new(),
            // It has reached the provider, so the withdrawal after it did nothing.
            (Own::Decline(request), Rejection::Provider) => request,
            // The withdrawal after it ends the request.
            (Own::Decline(_), _) => return Vec::new(),
            (Own::Withdraw(request), _) => request,
        };
        if self.open(request).is_none() {
            return Vec::new();
        }
        let text = "The provider may still wait for an answer to a request that has ended here.";
        vec![notice(format!("{text} {}", why(reason, message)))]
    }

    /// RIG-AUTH-003: only while the provider still asks exactly this version.
    fn open(&self, asked: Asked) -> Option<(&RequestId, &Answers)> {
        let mut requests = self.requests.iter();
        let (id, request) = requests.find(|(_, request)| request.asked == asked)?;
        Some((id, request.answers.as_ref()?))
    }

    fn answer(&self, asked: Asked, answer: proto::Answer) -> Option<Operation> {
        let (request, answers) = self.open(asked)?;
        Some(Operation::Answer {
            request: request.clone(),
            answer: answers.of(answer)?,
        })
    }

    /// What became of an operation.
    fn news(
        &mut self,
        op: &OpId,
        status: DispatchStatus,
        detail: Option<String>,
        turn: Option<Name>,
    ) -> Vec<Signal> {
        // An answer that was sent is all there is to do, and the end of the run settles
        // the rest.
        if self.own.remove(op).is_some() {
            return Vec::new();
        }
        // Only the host makes operations, so any other ID is that of a dispatch.
        let Ok(dispatch) = DispatchId::new(op.0.as_str()) else {
            return Vec::new();
        };
        vec![Signal::Dispatch {
            dispatch,
            status,
            detail,
            turn,
        }]
    }

    /// Some providers repeat each message that they get. The session has those already.
    /// Any other one is news.
    fn user_message(
        &mut self,
        turn: TurnId,
        item: ItemId,
        text: String,
        end: ItemEnd,
    ) -> Vec<Signal> {
        let mut submitted = self.submitted.iter();
        if let Some(index) = submitted.position(|(_, sent)| sent.trim() == text.trim()) {
            self.submitted.remove(index);
            return Vec::new();
        }
        // The run ended before it had said anything.
        if text.trim().is_empty() {
            return Vec::new();
        }
        let item = self.items.number(item);
        let started = Signal::ItemStarted {
            item,
            turn: Some(self.turns.number(turn)),
            kind: proto::ItemKind::UserMessage,
            text,
            operation: None,
        };
        let (outcome, stopped_by) = outcome(end);
        let ended = Signal::ItemEnded {
            item,
            outcome,
            stopped_by,
            text: None,
            exit_code: None,
        };
        vec![started, ended]
    }

    fn asks(&mut self, request: Request) -> Vec<Signal> {
        let Request {
            id,
            turn,
            item,
            reason,
            ask,
        } = request;
        let mut signals = Vec::new();
        // The count goes on after the request has closed. The session relies on that.
        let known = self.requests.get(&id).map(|known| known.asked);
        let new = Asked {
            name: Name(self.requests.len() as u64),
            version: 1,
        };
        let asked = known.map_or(new, |Asked { name, version }| Asked {
            name,
            version: version + 1,
        });
        let (ask, answers) = match ask {
            Ask::Approval(approval) => {
                let Approval {
                    subject,
                    access: adds,
                    choices,
                } = approval;
                let mut ids = BTreeMap::new();
                let options = choices.into_iter().zip(1..).map(|(choice, number)| {
                    let id = OptionId::new(format!("opt_{}_{number}", asked.version));
                    let id = id.expect("two numbers fit an ID");
                    let (choice, option) = option(id.clone(), choice);
                    ids.insert(id, choice);
                    option
                });
                let ask = proto::Ask::Approval {
                    options: options.collect(),
                    operation: operation(subject),
                    reason,
                    access: access(&adds),
                };
                (ask, Answers::Choices(ids))
            }
            Ask::Question { fields } => {
                // A question has no place for a reason of its own.
                signals.extend(reason.map(notice));
                let mut ids = BTreeMap::new();
                let questions = fields.into_iter().zip(1..).map(|(field, number)| {
                    let id = format!("q_{}_{number}", asked.version);
                    let (field, question) = question(id.clone(), field);
                    ids.insert(id, field);
                    question
                });
                let questions = questions.collect();
                (proto::Ask::Question { questions }, Answers::Fields(ids))
            }
        };
        let answers = Some(answers);
        self.requests.insert(id, Asking { asked, answers });
        signals.push(Signal::RequestOpened {
            request: asked,
            turn: turn.map(|turn| self.turns.number(turn)),
            item: item.map(|item| self.items.number(item)),
            ask,
        });
        signals
    }

    /// What the provider says about itself does not make its run ready. The session gets
    /// it with whatever does.
    fn changed(&mut self) -> Vec<Signal> {
        let ready = self.is_ready.then(|| self.ready());
        ready.into_iter().collect()
    }

    fn ready(&mut self) -> Signal {
        self.is_ready = true;
        Signal::Ready {
            capabilities: self.capabilities.clone(),
            sandbox: self.sandbox.clone(),
            approver: self.approver.clone(),
            provider: Some(self.provider.clone()),
            continues: self.continues,
        }
    }
}

impl Answers {
    fn of(&self, answer: proto::Answer) -> Option<Answer> {
        match (self, answer) {
            (Self::Choices(choices), proto::Answer::Option { option }) => {
                Some(Answer::Choice(choices.get(&option)?.clone()))
            }
            (Self::Fields(fields), proto::Answer::Answers { answers }) => {
                let values = answers.into_iter().map(|answer| {
                    let field = fields.get(&answer.question)?;
                    Some((field.clone(), answer.values))
                });
                Some(Answer::Fields(values.collect::<Option<_>>()?))
            }
            (Self::Choices(_), proto::Answer::Answers { .. })
            | (Self::Fields(_), proto::Answer::Option { .. }) => None,
        }
    }
}

/// Numbers what an adapter names, in the order in which it comes up.
#[derive(Clone, Debug)]
struct Names<T>(BTreeMap<T, Name>);

impl<T> Default for Names<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: Ord> Names<T> {
    fn number(&mut self, id: T) -> Name {
        let next = Name(self.0.len() as u64);
        *self.0.entry(id).or_insert(next)
    }

    fn id(&self, name: Name) -> Option<&T> {
        let mut names = self.0.iter();
        names.find(|(_, number)| **number == name).map(|(id, _)| id)
    }
}

/// Whether the provider is at work: there is a turn or a request. Nobody can stop the one
/// or answer the other before the run is ready.
fn shows_work(signal: &Signal) -> bool {
    match signal {
        Signal::TurnStarted { .. } | Signal::TurnEnded { .. } | Signal::RequestOpened { .. } => {
            true
        }
        Signal::Dispatch { turn, .. } | Signal::ItemStarted { turn, .. } => turn.is_some(),
        Signal::Delayed
        | Signal::InterruptDelayed { .. }
        | Signal::Ready { .. }
        | Signal::Usage { .. }
        | Signal::ItemOutput { .. }
        | Signal::ItemEnded { .. }
        | Signal::RequestClosed { .. }
        | Signal::Notice { .. }
        | Signal::Limit { .. }
        | Signal::Ended { .. } => false,
    }
}

/// What a turn has used with the next report of its adapter. If only one of the two has a
/// number, nobody knows what the other part used, so the numbers are partial.
fn add(so_far: &Usage, new: &Usage) -> Usage {
    let mut partial = so_far.partial || new.partial;
    let mut sum = |so_far: Option<u64>, new: Option<u64>| {
        partial |= so_far.is_some() != new.is_some();
        match (so_far, new) {
            (Some(so_far), Some(new)) => Some(so_far.saturating_add(new)),
            (one, other) => one.or(other),
        }
    };
    Usage {
        input_tokens: sum(so_far.input_tokens, new.input_tokens),
        cached_input_tokens: sum(so_far.cached_input_tokens, new.cached_input_tokens),
        output_tokens: sum(so_far.output_tokens, new.output_tokens),
        estimated_cost_usd_micros: sum(
            so_far.estimated_cost_usd_micros,
            new.estimated_cost_usd_micros,
        ),
        partial,
    }
}

fn notice(text: impl Into<String>) -> Signal {
    Signal::Notice { text: text.into() }
}

/// The adapter's own words, or else what its reason means.
fn why(reason: Rejection, message: String) -> String {
    if !message.is_empty() {
        return message;
    }
    let text = match reason {
        Rejection::NotReady => "The provider takes nothing at the moment.",
        Rejection::RequestNotPending => "The provider no longer asks this.",
        Rejection::InvalidAnswer => "The provider did not offer this answer.",
        Rejection::TurnNotActive => "This turn is not running.",
        Rejection::Unsupported => "The provider cannot do this.",
        Rejection::Provider => "The provider refused.",
    };
    text.to_owned()
}

fn provider(version: Option<String>, record: &CapabilityRecord) -> RunProvider {
    let CapabilityRecord {
        adapter: _,
        adapter_version: _,
        transport: _,
        // Only a guess until the provider has said its version, and then the event has it.
        provider_version: _,
        host,
        // Asked below for the places where everything was tested.
        observed: _,
        // `supports` has these.
        entries: _,
    } = record;
    let tested = record.fully_observed().map(|probed| {
        let Probed {
            provider_version,
            host,
        } = probed;
        Tested {
            version: provider_version.clone(),
            host: host.clone(),
        }
    });
    RunProvider {
        version,
        host: host.clone(),
        tested: tested.collect(),
    }
}

/// Under the names of the protocol. The session logic looks for some of them.
fn supports(support: BTreeMap<Capability, Support>) -> BTreeMap<String, proto::Support> {
    let support = support.into_iter().map(|(capability, support)| {
        let name = match capability {
            Capability::StreamText => "stream_text",
            Capability::StreamToolOutput => "stream_tool_output",
            Capability::Interrupt => "interrupt",
            Capability::InterruptStopsTools => "interrupt_stops_tools",
            Capability::SignInState => "sign_in_state",
            Capability::CommandApproval => "command_approval",
            Capability::FileChangeApproval => "file_change_approval",
            Capability::Question => "question",
            Capability::Resume => "resume",
            Capability::ResumePendingRequest => "resume_pending_request",
            Capability::InputDuringTurn => "input_during_turn",
            Capability::Usage => "usage",
        };
        let support = match support {
            Support::Supported => proto::Support::Supported,
            Support::Unsupported => proto::Support::Unsupported,
            Support::Unknown => proto::Support::Unknown,
        };
        (name.to_owned(), support)
    });
    support.collect()
}

fn sandbox(sandbox: Sandbox) -> Option<proto::Sandbox> {
    match sandbox {
        Sandbox::Active => Some(proto::Sandbox::Active),
        Sandbox::Inactive => Some(proto::Sandbox::Inactive),
        Sandbox::Unknown => None,
    }
}

fn approver(approver: Approver) -> Option<proto::Approver> {
    match approver {
        Approver::User => Some(proto::Approver::User),
        Approver::Provider => Some(proto::Approver::Provider),
        Approver::Unknown => None,
    }
}

/// RIG-AUTH-003: `None` says that nobody knows, and the session refuses that. The version
/// and host of a test are in [`RunProvider`].
fn access(access: &Access) -> Option<proto::Access> {
    match access {
        Access::Unknown => None,
        Access::Expands => Some(proto::Access::Expands),
        Access::Within(basis) => Some(match basis {
            Basis::NoSandbox => proto::Access::NoSandbox,
            Basis::NoMarker(_) => proto::Access::NoMarker,
            Basis::NeverSandboxed(_) => proto::Access::NeverSandboxed,
            Basis::ProbedCase(_) => proto::Access::ProbedCase,
        }),
    }
}

/// What the adapter says about the end of an item, and nothing more. What the session
/// asked for before, such as an interrupt, does not count.
fn outcome(end: ItemEnd) -> (proto::ItemOutcome, Option<proto::StoppedBy>) {
    let by = |by| {
        Some(match by {
            StoppedBy::Person => proto::StoppedBy::Person,
            StoppedBy::TimeLimit => proto::StoppedBy::TimeLimit,
            StoppedBy::Unknown => proto::StoppedBy::Unknown,
        })
    };
    match end {
        ItemEnd::Completed => (proto::ItemOutcome::Completed, None),
        ItemEnd::Failed => (proto::ItemOutcome::Failed, None),
        ItemEnd::Cancelled(stopped) => (proto::ItemOutcome::Cancelled, by(stopped)),
        ItemEnd::NotRun => (proto::ItemOutcome::NotRun, None),
        ItemEnd::CancelledBeforeStart(stopped) => (proto::ItemOutcome::NotRun, by(stopped)),
        ItemEnd::Ended => (proto::ItemOutcome::Ended, None),
        ItemEnd::Unresolved => (proto::ItemOutcome::Unresolved, None),
    }
}

fn option(id: OptionId, choice: Choice) -> (ChoiceId, proto::ApprovalOption) {
    let Choice {
        id: choice,
        label,
        allows,
        scope,
        ends_turn,
    } = choice;
    let option = proto::ApprovalOption {
        id,
        label,
        effect: if allows {
            proto::Effect::Allow
        } else {
            proto::Effect::Deny
        },
        scope: match scope {
            Scope::Once => proto::Scope::Once,
            Scope::Session => proto::Scope::Session,
            Scope::Persistent => proto::Scope::Persistent,
        },
        ends_turn,
    };
    (choice, option)
}

fn question(id: String, field: Field) -> (String, proto::Question) {
    let Field {
        id: field,
        prompt,
        options,
        allows_other,
        multiple,
        secret,
    } = field;
    let question = proto::Question {
        id,
        prompt,
        options,
        free_text: allows_other,
        multiple,
        secret,
    };
    (field, question)
}

fn tool(subject: Subject) -> (proto::ItemKind, Option<proto::Operation>) {
    (proto::ItemKind::Tool, Some(operation(subject)))
}

fn operation(subject: Subject) -> proto::Operation {
    match subject {
        Subject::Command { command, cwd } => proto::Operation::Command {
            command,
            directory: cwd,
        },
        Subject::FileChange { changes } => proto::Operation::FileChange {
            changes: changes.into_iter().map(file_change).collect(),
        },
        Subject::OtherTool { name, input } => proto::Operation::Tool { name, input },
    }
}

fn file_change(from: FileChange) -> proto::FileChange {
    let FileChange {
        path,
        moved_to,
        change,
        diff,
    } = from;
    proto::FileChange {
        path,
        moved_to,
        change,
        diff,
    }
}
