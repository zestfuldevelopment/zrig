//! The adapter for [`Process`](crate::process::Process).

use std::collections::{BTreeMap, BTreeSet};

use zrig_provider::*;

use crate::wire::{About, FromProcess, ToProcess};

const VERSION: &str = "0";
const HOST: &str = "simulated";

fn probed() -> Probed {
    Probed {
        provider_version: VERSION.into(),
        host: HOST.into(),
    }
}

/// The fake provider, as a host sees it.
#[derive(Clone, Debug)]
pub struct Fake {
    /// Whether the process confirms what it is sent.
    pub confirms: bool,
    /// `Unknown` stands for a version that nobody has checked.
    pub can_interrupt: Support,
    pub can_resume: bool,
}

impl Provider for Fake {
    fn capabilities(&self) -> CapabilityRecord {
        let support = |capability| match capability {
            Capability::Interrupt => self.can_interrupt,
            Capability::Resume if self.can_resume => Support::Supported,
            Capability::StreamText
            | Capability::CommandApproval
            | Capability::FileChangeApproval
            | Capability::Question
            | Capability::Usage => Support::Supported,
            _ => Support::Unsupported,
        };
        let entry = |capability| Entry {
            support: support(capability),
            stability: Stability::NotApplicable,
            evidence: Evidence::None,
            note: "scripted".into(),
        };
        let entries: BTreeMap<_, _> = Capability::ALL.map(|c| (c, entry(c))).into();
        CapabilityRecord {
            adapter: "fake".into(),
            adapter_version: "0".into(),
            transport: "json lines".into(),
            provider_version: VERSION.into(),
            host: HOST.into(),
            observed: vec![Observation {
                on: probed(),
                entries: entries.clone(),
                limits: [Limit::Sandbox, Limit::FileChange].into(),
            }],
            entries,
        }
    }

    fn launch(&self, open: &OpenSession, _: Option<&Callback>) -> Option<LaunchSpec> {
        let resume = open.resume.iter();
        Some(LaunchSpec {
            program: "fake-provider".into(),
            args: resume
                .flat_map(|session| ["--resume".into(), session.0.clone().into()])
                .collect(),
            cwd: open.cwd.clone(),
            pass_env: vec![],
            set_env: vec![],
        })
    }

    fn connect(&self, run: RunId, open: &OpenSession) -> Box<dyn Connection> {
        Box::new(Adapter {
            run,
            confirms: self.confirms,
            refuses: open.resume.is_some() && !self.can_resume,
            capabilities: self.capabilities(),
            framer: LineFramer::new(64 * 1024),
            stage: Stage::Starting,
            said_ready: false,
            wanted: open.resume.clone(),
            session: None,
            sandbox: None,
            held: None,
            submitted: false,
            unconfirmed: BTreeMap::new(),
            turn: None,
            turns: BTreeSet::new(),
            items: BTreeMap::new(),
            request: None,
            requests: BTreeSet::new(),
            refused: BTreeSet::new(),
            used: BTreeMap::new(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Starting,
    Ready,
    /// Input is closed or about to be.
    Closing,
    Ended,
}

struct Request {
    number: u64,
    version: u32,
    turn: u64,
    item: Option<u64>,
    about: About,
    /// An answer or a cancellation was sent.
    settled: Option<RequestClose>,
}

struct Adapter {
    run: RunId,
    confirms: bool,
    /// It was asked to resume and cannot.
    refuses: bool,
    capabilities: CapabilityRecord,
    framer: LineFramer,
    stage: Stage,
    said_ready: bool,
    /// The session it was asked to resume.
    wanted: Option<ProviderSessionId>,
    session: Option<ProviderSessionId>,
    /// Set once the session is ready.
    sandbox: Option<Sandbox>,
    /// A message from before the process was ready.
    held: Option<(OpId, String)>,
    /// A message was written and its turn has not started.
    submitted: bool,
    /// Each with the turn it was for. A message has none yet.
    unconfirmed: BTreeMap<OpId, Option<u64>>,
    turn: Option<u64>,
    turns: BTreeSet<u64>,
    /// The value says whether the item is still open.
    items: BTreeMap<u64, bool>,
    request: Option<Request>,
    requests: BTreeSet<u64>,
    /// Never shown, and the process has not closed them yet.
    refused: BTreeSet<u64>,
    /// Tokens already reported, by turn.
    used: BTreeMap<u64, u64>,
}

type Out = Vec<Output>;

impl Adapter {
    fn emit(&self, out: &mut Out, body: Body) {
        out.push(Output::Event(Event {
            run: self.run,
            body,
        }));
    }

    fn reject(&self, out: &mut Out, op: OpId, reason: Rejection) {
        let message = String::new();
        self.emit(
            out,
            Body::OpRejected {
                op,
                reason,
                message,
            },
        );
    }

    fn write(&self, out: &mut Out, message: &ToProcess) {
        let mut line = serde_json::to_vec(message).expect("messages have string keys");
        line.push(b'\n');
        out.push(Output::Write(line));
    }

    /// Hand over an operation that the process may confirm.
    fn send(&mut self, out: &mut Out, op: OpId, turn: Option<u64>, message: &ToProcess) {
        self.write(out, message);
        if self.confirms {
            self.unconfirmed.insert(op, turn);
        } else {
            self.emit(out, Body::OpSent { op });
        }
    }

    // The process starts its numbers again in each run, so the run is part of
    // every ID.
    fn turn_id(&self, turn: u64) -> TurnId {
        TurnId(format!("{}-t{turn}", self.run.0))
    }

    fn item_id(&self, item: u64) -> ItemId {
        ItemId(format!("{}-i{item}", self.run.0))
    }

    fn request_id(&self, request: u64) -> RequestId {
        RequestId(format!("{}-r{request}", self.run.0))
    }

    fn submit(&mut self, out: &mut Out, op: OpId, text: String) {
        self.submitted = true;
        let id = op.0.clone();
        self.send(out, op, None, &ToProcess::Submit { id, text });
    }

    /// Tell the process to stop waiting, at most once.
    fn cancel(&mut self, out: &mut Out, id: Option<&RequestId>) -> bool {
        let run = self.run.0;
        let Some(request) = &mut self.request else {
            return false;
        };
        let request_id = RequestId(format!("{run}-r{}", request.number));
        if request.settled.is_some() || id.is_some_and(|id| *id != request_id) {
            return false;
        }
        request.settled = Some(RequestClose::WithoutAnswer);
        let request = request.number;
        self.write(out, &ToProcess::Cancel { request });
        true
    }

    fn answer(&mut self, out: &mut Out, op: OpId, id: &RequestId, answer: &Answer) {
        let request = self.request.as_ref().filter(|r| r.settled.is_none());
        let request = request.filter(|r| self.runs(r.turn, r.item));
        let Some(request) = request.filter(|r| self.request_id(r.number) == *id) else {
            return self.reject(out, op, Rejection::RequestNotPending);
        };
        let (version, turn) = (request.version, request.turn);
        let question = request.about == About::Question;
        let allow = match answer {
            Answer::Choice(choice) if !question => {
                if choice.0 == format!("{version}-allow") {
                    true
                } else if choice.0 == format!("{version}-deny") {
                    false
                } else {
                    return self.reject(out, op, Rejection::InvalidAnswer);
                }
            }
            Answer::Fields(fields)
                if question && fields.keys().eq([&format!("{version}-text")]) =>
            {
                true
            }
            _ => return self.reject(out, op, Rejection::InvalidAnswer),
        };
        let message = ToProcess::Answer {
            id: op.0.clone(),
            request: request.number,
            version,
            allow,
        };
        if let Some(request) = &mut self.request {
            request.settled = Some(RequestClose::AfterAnswer);
        }
        self.send(out, op, Some(turn), &message);
    }

    fn close_request(&mut self, out: &mut Out, by: Option<RequestClose>) {
        if let Some(request) = self.request.take() {
            let close = by.or(request.settled);
            let close = close.unwrap_or(RequestClose::WithoutAnswer);
            let request = self.request_id(request.number);
            self.emit(out, Body::RequestClosed { request, close });
        }
    }

    fn can_answer(&self, about: About) -> bool {
        let needs = match about {
            About::Command => Capability::CommandApproval,
            About::File => Capability::FileChangeApproval,
            About::Question => Capability::Question,
        };
        self.capabilities.support(needs) == Support::Supported
    }

    /// Whether what a request belongs to is still going on.
    fn runs(&self, turn: u64, item: Option<u64>) -> bool {
        self.turn == Some(turn) && item.is_none_or(|item| self.items.get(&item) == Some(&true))
    }

    /// End the run without having used it.
    fn give_up(&mut self, out: &mut Out, message: &str) {
        let message = message.to_owned();
        let level = Level::Warning;
        self.emit(out, Body::Notice { level, message });
        if let Some((held, _)) = self.held.take() {
            self.reject(out, held, Rejection::NotReady);
        }
        self.stage = Stage::Closing;
        out.push(Output::CloseInput);
    }

    /// The operation is not the one that was shown. The process ignores an answer
    /// that is already on its way, and has to be told to stop waiting.
    fn altered(&mut self, out: &mut Out, item: u64) {
        let open = self.request.as_mut();
        let Some(request) = open.filter(|r| r.item == Some(item)) else {
            return self.unexpected(out, "item altered");
        };
        let cancelled = request.settled == Some(RequestClose::WithoutAnswer);
        request.settled.get_or_insert(RequestClose::WithoutAnswer);
        let request = request.number;
        if !cancelled && self.stage != Stage::Closing {
            self.write(out, &ToProcess::Cancel { request });
        }
        let message = "the operation changed after it was shown, so it was refused".into();
        let level = Level::Warning;
        self.emit(out, Body::Notice { level, message });
    }

    /// Valid input that does not fit what came before.
    fn unexpected(&self, out: &mut Out, label: &str) {
        let label = label.to_owned();
        self.emit(out, Body::Unrecognized { label });
    }

    fn line(&mut self, out: &mut Out, line: &str) {
        let message = match serde_json::from_str(line) {
            Ok(message) => message,
            Err(error) => {
                let detail = format!("{:?} error", error.classify());
                return self.emit(out, Body::Malformed { detail });
            }
        };
        match message {
            FromProcess::Ready {
                session,
                resumed,
                sandbox,
                approver,
            } => {
                if std::mem::replace(&mut self.said_ready, true) {
                    return self.unexpected(out, "ready again");
                }
                let session = session.map(ProviderSessionId);
                if self.wanted.is_some() && !(resumed && session == self.wanted) {
                    if self.stage == Stage::Starting {
                        self.give_up(out, "the provider did not resume the session");
                    } else {
                        self.unexpected(out, "ready for another session");
                    }
                    return;
                }
                self.session = session;
                self.sandbox = Some(sandbox);
                let session = self.session.clone();
                self.emit(
                    out,
                    Body::SessionReady {
                        session,
                        resumed,
                        provider_version: Some(VERSION.into()),
                        sandbox,
                        approver,
                    },
                );
                if self.stage == Stage::Starting {
                    self.stage = Stage::Ready;
                    if let Some((op, text)) = self.held.take() {
                        self.submit(out, op, text);
                    }
                }
            }
            FromProcess::Took { id, ok } => {
                let op = OpId(id);
                let Some(turn) = self.unconfirmed.remove(&op) else {
                    return self.unexpected(out, "receipt for nothing");
                };
                if ok != Some(true) {
                    return self.emit(out, Body::OpUnresolved { op });
                }
                // A late receipt still belongs to the turn it was sent for.
                let turn = turn.or(self.turn).map(|turn| self.turn_id(turn));
                self.emit(out, Body::OpAcknowledged { op, turn });
            }
            FromProcess::Turn { turn } => {
                if self.turn.is_some() || !self.turns.insert(turn) {
                    return self.unexpected(out, "turn started again");
                }
                self.submitted = false;
                self.turn = Some(turn);
                let turn = self.turn_id(turn);
                self.emit(out, Body::TurnStarted { turn });
            }
            FromProcess::Ended { turn, interrupted } => {
                if self.turn != Some(turn) {
                    return self.unexpected(out, "turn ended again");
                }
                self.turn = None;
                let turn = self.turn_id(turn);
                let end = if interrupted {
                    TurnEnd::Interrupted
                } else {
                    TurnEnd::Completed
                };
                self.emit(out, Body::TurnEnded { turn, end });
            }
            FromProcess::Text { turn, item, text } => {
                if self.start_item(out, turn, item, ItemKind::Message) {
                    let item_id = self.item_id(item);
                    self.emit(
                        out,
                        Body::ItemOutput {
                            item: item_id,
                            text,
                        },
                    );
                    self.end_item(out, item, ItemEnd::Completed);
                }
            }
            FromProcess::Tool {
                turn,
                item,
                about,
                command,
            } => {
                let kind = match about {
                    About::File => ItemKind::FileChange {
                        changes: vec![file_change(command)],
                    },
                    _ => ItemKind::Command { command, cwd: None },
                };
                self.start_item(out, turn, item, kind);
            }
            FromProcess::Done { item, declined } => {
                let end = if declined {
                    ItemEnd::NotRun
                } else {
                    ItemEnd::Completed
                };
                self.end_item(out, item, end);
            }
            FromProcess::Altered { item, .. } => self.altered(out, item),
            FromProcess::Settings { sandbox, approver } => {
                if self.sandbox.is_none() {
                    return self.unexpected(out, "settings before the session");
                }
                self.sandbox = Some(sandbox);
                self.emit(out, Body::LimitsChanged { sandbox, approver });
                // A question grants nothing, so it stays.
                let open = self.request.as_ref();
                if let Some(request) = open.filter(|r| r.about != About::Question) {
                    let (request, settled) = (request.number, request.settled);
                    self.close_request(out, None);
                    self.refused.insert(request);
                    // The process ignores an answer to an older version, so it
                    // may still wait although one was sent.
                    if self.stage == Stage::Ready && settled != Some(RequestClose::WithoutAnswer) {
                        self.write(out, &ToProcess::Cancel { request });
                    }
                }
            }
            FromProcess::Ask {
                turn,
                item,
                request,
                version,
                about,
                command,
                expands,
            } => self.asked(
                out,
                (turn, item),
                (request, version),
                about,
                command,
                expands,
            ),
            FromProcess::Closed { request } => {
                if self.refused.remove(&request) {
                    return;
                }
                if self.request.as_ref().is_none_or(|r| r.number != request) {
                    return self.unexpected(out, "request closed again");
                }
                self.close_request(out, None);
            }
            FromProcess::Used { turn, tokens } => {
                if !self.turns.contains(&turn) {
                    return self.unexpected(out, "usage for an unknown turn");
                }
                let total = self.used.entry(turn).or_default();
                let before = *total;
                if tokens > before {
                    *total = tokens;
                    let turn = self.turn_id(turn);
                    self.emit(
                        out,
                        Body::Usage {
                            turn,
                            input_tokens: None,
                            cached_input_tokens: None,
                            output_tokens: Some(tokens - before),
                            estimated_cost_usd_micros: None,
                            partial: false,
                        },
                    );
                }
            }
            FromProcess::Lost { capability } => {
                self.capabilities.withdraw(capability, "lost in this run");
                let support = self.capabilities.support_by_capability();
                self.emit(out, Body::CapabilitiesChanged { support });
                // Nobody can answer it now, so the process must stop waiting.
                if self.stage == Stage::Ready
                    && self
                        .request
                        .as_ref()
                        .is_some_and(|r| !self.can_answer(r.about))
                {
                    self.cancel(out, None);
                }
            }
        }
    }

    fn start_item(&mut self, out: &mut Out, turn: u64, item: u64, kind: ItemKind) -> bool {
        if !self.turns.contains(&turn) || self.items.contains_key(&item) {
            self.unexpected(out, "item started again");
            return false;
        }
        self.items.insert(item, true);
        let (turn, item) = (self.turn_id(turn), self.item_id(item));
        self.emit(out, Body::ItemStarted { turn, item, kind });
        true
    }

    fn end_item(&mut self, out: &mut Out, item: u64, end: ItemEnd) {
        match self.items.get_mut(&item) {
            Some(open @ true) => *open = false,
            _ => return self.unexpected(out, "item ended again"),
        }
        self.finish_item(out, item, end);
    }

    fn finish_item(&self, out: &mut Out, item: u64, end: ItemEnd) {
        let item = self.item_id(item);
        self.emit(
            out,
            Body::ItemEnded {
                item,
                end,
                exit_code: None,
                text: None,
            },
        );
    }

    fn asked(
        &mut self,
        out: &mut Out,
        (turn, item): (u64, Option<u64>),
        (number, version): (u64, u32),
        about: About,
        command: String,
        expands: Option<bool>,
    ) {
        let newer = match &self.request {
            Some(open) => open.number == number && open.version < version,
            None => self.requests.insert(number),
        };
        if !newer {
            return self.unexpected(out, "request asked again");
        }
        let answerable = self.can_answer(about);
        if !answerable || !self.runs(turn, item) || self.stage != Stage::Ready {
            if self.request.as_ref().is_none_or(|r| r.number != number) {
                self.refused.insert(number);
            }
            if self.stage == Stage::Ready {
                self.write(out, &ToProcess::Cancel { request: number });
            }
            let why = if answerable {
                "request for something that has ended"
            } else {
                "request that cannot be answered"
            };
            return self.unexpected(out, why);
        }
        // An answer already on its way was for the older version. The process
        // ignores it and still waits.
        self.request = Some(Request {
            number,
            version,
            turn,
            item,
            about,
            settled: None,
        });
        let choice = |name: &str, allows| Choice {
            id: ChoiceId(format!("{version}-{name}")),
            label: name.into(),
            allows,
            scope: Scope::Once,
            ends_turn: false,
        };
        let subject = match about {
            About::Command => Subject::Command { command, cwd: None },
            About::File => Subject::FileChange {
                changes: vec![file_change(command)],
            },
            About::Question => {
                let field = Field {
                    id: format!("{version}-text"),
                    prompt: command,
                    options: vec![],
                    allows_other: true,
                    multiple: false,
                    secret: false,
                };
                let ask = Ask::Question {
                    fields: vec![field],
                };
                return self.open(out, (turn, item), number, ask);
            }
        };
        let access = match (self.sandbox, expands) {
            // The process's own word counts, whatever the sandbox state is.
            (_, Some(true)) => Access::Expands,
            (Some(Sandbox::Inactive), _) => Access::Within(Basis::NoSandbox),
            (Some(Sandbox::Active), Some(false)) => Access::Within(Basis::ProbedCase(probed())),
            _ => Access::Unknown,
        };
        let approval = Approval {
            subject,
            access,
            choices: vec![choice("allow", true), choice("deny", false)],
        };
        self.open(out, (turn, item), number, Ask::Approval(approval));
    }

    fn open(&self, out: &mut Out, (turn, item): (u64, Option<u64>), number: u64, ask: Ask) {
        let request = zrig_provider::Request {
            id: self.request_id(number),
            turn: Some(self.turn_id(turn)),
            item: item.map(|item| self.item_id(item)),
            reason: None,
            ask,
        };
        self.emit(out, Body::RequestOpened(request));
    }

    fn exited(&mut self, out: &mut Out, exit: Exit) {
        if let Some(Frame::Bad(detail)) = self.framer.finish() {
            self.emit(out, Body::Malformed { detail });
        }
        if let Some((op, _)) = self.held.take() {
            self.reject(out, op, Rejection::NotReady);
        }
        for op in std::mem::take(&mut self.unconfirmed).into_keys() {
            self.emit(out, Body::OpUnresolved { op });
        }
        self.close_request(out, Some(RequestClose::RunEnded));
        for (item, open) in std::mem::take(&mut self.items) {
            if open {
                self.finish_item(out, item, ItemEnd::Unresolved);
            }
        }
        if let Some(turn) = self.turn.take() {
            let (turn, end) = (self.turn_id(turn), TurnEnd::Lost);
            self.emit(out, Body::TurnEnded { turn, end });
        }
        self.stage = Stage::Ended;
        let resumable = self
            .session
            .clone()
            .filter(|_| self.capabilities.support(Capability::Resume) == Support::Supported);
        self.emit(out, Body::RunEnded { exit, resumable });
    }
}

fn file_change(path: String) -> FileChange {
    FileChange {
        moved_to: Some(format!("{path}.moved")),
        path,
        change: "move".into(),
        diff: String::new(),
    }
}

impl Connection for Adapter {
    fn run(&self) -> RunId {
        self.run
    }

    fn capabilities(&self) -> &CapabilityRecord {
        &self.capabilities
    }

    fn start(&mut self, out: &mut Out) {
        if self.refuses {
            self.give_up(out, "this provider cannot resume");
        }
    }

    fn opening(&self) -> bool {
        self.stage == Stage::Starting
    }

    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Out) {
        if matches!(self.stage, Stage::Closing | Stage::Ended) {
            return self.reject(out, op, Rejection::NotReady);
        }
        match operation {
            // Input during a turn is not supported.
            Operation::Submit { .. }
                if self.turn.is_some() || self.submitted || self.held.is_some() =>
            {
                self.reject(out, op, Rejection::Unsupported);
            }
            Operation::Submit { text } if self.stage == Stage::Starting => {
                self.held = Some((op, text));
            }
            Operation::Submit { text } => self.submit(out, op, text),
            Operation::Answer { request, answer } => self.answer(out, op, &request, &answer),
            Operation::Withdraw { request } => {
                if self.cancel(out, Some(&request)) {
                    self.emit(out, Body::OpSent { op });
                } else {
                    self.reject(out, op, Rejection::RequestNotPending);
                }
            }
            Operation::Interrupt { turn } => {
                let active = self.turn.filter(|active| self.turn_id(*active) == turn);
                let support = self.capabilities.support(Capability::Interrupt);
                match active {
                    None => self.reject(out, op, Rejection::TurnNotActive),
                    Some(_) if support == Support::Unsupported => {
                        self.reject(out, op, Rejection::Unsupported);
                    }
                    Some(turn) => {
                        let id = op.0.clone();
                        self.send(out, op, Some(turn), &ToProcess::Interrupt { id, turn });
                    }
                }
            }
            Operation::Shutdown => {
                self.cancel(out, None);
                if let Some((held, _)) = self.held.take() {
                    self.reject(out, held, Rejection::NotReady);
                }
                self.stage = Stage::Closing;
                self.emit(out, Body::OpSent { op });
                out.push(Output::CloseInput);
            }
        }
    }

    fn receive(&mut self, input: Input, out: &mut Out) {
        if self.stage == Stage::Ended {
            return;
        }
        match input {
            Input::Stdout(bytes) => {
                for frame in self.framer.push(&bytes) {
                    match frame {
                        Frame::Line(line) => self.line(out, &line),
                        Frame::Bad(detail) => self.emit(out, Body::Malformed { detail }),
                    }
                }
            }
            Input::Callback { id, .. } => out.push(Output::CallbackReply {
                id,
                reply: CallbackReply::Refused,
            }),
            Input::Exited(exit) => self.exited(out, exit),
        }
    }
}
