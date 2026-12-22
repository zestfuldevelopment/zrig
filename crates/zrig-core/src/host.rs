//! The host's side of one session: inputs in, one atomic commit and its effects
//! out.

use crate::project::{self, apply_decoded};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zrig_proto::*;

/// The clock and randomness for one step.
#[derive(Clone, Copy, Debug)]
pub struct Stamp {
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    /// Every ID made in the step comes from this. It must never repeat within a
    /// session, across restarts included, so draw all 128 bits at random.
    pub nonce: u128,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Give an actor access, or change what it can do. A revoked actor cannot be
    /// admitted again.
    Admit {
        actor: ActorId,
        label: String,
        can: Vec<CommandKind>,
    },
    Revoke {
        actor: ActorId,
    },
    /// `actor` is who the transport says is on the connection.
    Command {
        actor: ActorId,
        command: Command,
    },
    /// Start a provider run. Does nothing while a run is starting or ready.
    StartRun {
        label: String,
    },
    /// What provider run `run` reported. Ignored unless that run is current.
    Provider {
        run: u64,
        signal: Signal,
    },
    /// Give this once, first, after replaying a log. The provider run did not
    /// survive. `incarnation` is the store's. When it differs from the session's,
    /// the store lost committed events. Comparing the two also covers a host that
    /// stopped again before it could record the loss.
    Restart {
        incarnation: IncarnationId,
    },
}

/// A provider event in protocol terms. The strings that name turns, items and
/// requests are the adapter's own. They mean something only within one run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signal {
    /// The run takes input. Send it as soon as the provider has started, because
    /// some providers say nothing until they get input. Send it again when the
    /// capabilities change.
    Ready {
        capabilities: BTreeMap<String, Support>,
    },

    /// The provider will never confirm this dispatch.
    Sent {
        dispatch: DispatchId,
    },
    /// The provider confirmed it. `turn` is the turn a message started or joined.
    Acknowledged {
        dispatch: DispatchId,
        turn: Option<String>,
    },
    /// The provider said no and nothing happened.
    Refused {
        dispatch: DispatchId,
        detail: Option<String>,
    },
    /// Nobody can say whether it took effect. A host also reports this when it
    /// gives up waiting.
    Unresolved {
        dispatch: DispatchId,
        detail: Option<String>,
    },

    TurnStarted {
        turn: String,
    },
    TurnEnded {
        turn: String,
        outcome: TurnOutcome,
        detail: Option<String>,
    },

    ItemStarted {
        item: String,
        turn: Option<String>,
        kind: ItemKind,
        text: String,
        operation: Option<Operation>,
    },
    ItemOutput {
        item: String,
        text: String,
    },
    ItemEnded {
        item: String,
        outcome: ItemOutcome,
        /// The provider's final text, when it sent one.
        text: Option<String>,
        exit_code: Option<i64>,
    },

    /// A new request. When a request with this name is still open, this replaces
    /// it and the host issues the next revision.
    RequestOpened {
        request: String,
        turn: Option<String>,
        item: Option<String>,
        ask: Ask,
    },
    RequestClosed {
        request: String,
        close: RequestClose,
    },

    /// Text for a person, output that could not be understood included.
    Notice {
        turn: Option<String>,
        text: String,
    },
    /// Always last.
    Ended {
        reason: RunEnd,
        exit_code: Option<i64>,
        detail: Option<String>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestClose {
    /// The provider closed it after an answer was sent.
    Confirmed,
    /// An answer was sent and this provider never confirms one.
    Sent,
    /// It closed before an answer was sent.
    Unanswered,
}

/// Something to do once the commit is durable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Answer the connection that sent the command, after every event up to the
    /// result's sequence.
    Reply(CommandResult),
    /// Start the provider, then report `Ready` or `Ended`.
    StartRun { run: u64 },
    /// Hand this to the provider once. Never repeat it.
    Dispatch {
        run: u64,
        dispatch: DispatchId,
        command: CommandId,
        call: Call,
    },
    /// The host refuses this request itself while its turn goes on. Answer with
    /// `option`, which denies it once. The log says that no person decided it.
    Decline {
        run: u64,
        request: String,
        option: OptionId,
    },
    /// The host will not answer this request. If the provider still has it open,
    /// the adapter completes it as cancelled, never as a choice somebody made.
    Withdraw { run: u64, request: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Submit { text: String },
    Answer { request: String, answer: Answer },
    Interrupt { turn: String },
}

/// The result of one input.
#[derive(Debug)]
#[must_use = "the events must be made durable and the effects carried out"]
pub struct Step {
    needs: u64,
    events: Vec<Event>,
    revoked: Option<ActorId>,
    effects: Vec<Effect>,
}

/// A step whose events are durable. Act on the fields in this order.
#[derive(Debug, PartialEq, Eq)]
pub struct Released {
    /// Send this actor nothing more. Drop what is queued for it and close its
    /// connections with `revoked`.
    pub revoked: Option<ActorId>,
    /// Publish these.
    pub events: Vec<Event>,
    pub effects: Vec<Effect>,
}

impl Step {
    /// The commit. Store it as one record, so that all of it survives a crash or
    /// none of it does. Empty when nothing changed.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The sequence that must be durable before the step can be released. It
    /// covers earlier steps too, because an answer can depend on them.
    pub fn needs(&self) -> u64 {
        self.needs
    }

    /// Gives up the events and effects once everything up to `durable` is
    /// synced. Release steps in the order in which they were made.
    pub fn release(self, durable: u64) -> Result<Released, Step> {
        if durable < self.needs {
            return Err(self);
        }
        Ok(Released {
            revoked: self.revoked,
            events: self.events,
            effects: self.effects,
        })
    }
}

/// Why a log cannot be replayed. The host must not open the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplayError {
    Empty,
    /// The first event is not `session.created` at sequence 1.
    Start,
    /// An event for another session.
    Session {
        sequence: u64,
    },
    /// A gap, a repeat or an unexplained change of incarnation.
    Order {
        expected: u64,
    },
}

impl std::fmt::Display for ReplayError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("the log has no events"),
            Self::Start => f.write_str("the log does not start with session.created"),
            Self::Session { sequence } => write!(f, "event {sequence} is for another session"),
            Self::Order { expected } => write!(f, "event {expected} is missing or out of place"),
        }
    }
}

impl std::error::Error for ReplayError {}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Recorded {
    actor: ActorId,
    body: CommandBody,
    outcome: Outcome,
    sequence: u64,
}

/// The adapter's names in the current run. A run does not survive its host, so
/// these are not saved.
#[derive(Clone, Debug, Default)]
struct Names {
    turns: BTreeMap<String, TurnId>,
    items: BTreeMap<String, ItemId>,
    requests: BTreeMap<String, RequestId>,
}

/// The authoritative state of a session.
///
/// It changes only by folding events, so replaying the log gives the same value
/// as the live one. Serialize it to compact a log. Command results are part of
/// it, so a late retry is still recognised afterwards.
///
/// After a step this value is ahead of the disk until the step's events are
/// durable. If they cannot be made durable, drop it and replay the log.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    id: SessionId,
    cursor: Cursor,
    last: EventId,
    /// The last sequence before the current incarnation. Later events can be
    /// sent to a client one by one. Earlier ones cannot.
    base: u64,
    state: State,
    commands: BTreeMap<CommandId, Recorded>,
    /// Dispatches of the current run whose outcome is not final.
    dispatches: BTreeMap<DispatchId, Target>,
    #[serde(skip)]
    names: Names,
}

impl Session {
    pub fn create(
        id: SessionId,
        incarnation: IncarnationId,
        stamp: Stamp,
        title: Option<String>,
    ) -> (Self, Step) {
        let cursor = Cursor {
            incarnation,
            sequence: 1,
        };
        let event = Event::new(
            id,
            cursor,
            make_id("evt", stamp.nonce, 0, EventId::new),
            stamp.at,
            &SessionCreated { title }.into(),
        );
        let session = Self::start(&event);
        let step = Step {
            needs: 1,
            events: vec![event],
            revoked: None,
            effects: Vec::new(),
        };
        (session, step)
    }

    fn start(first: &Event) -> Self {
        let mut session = Self {
            id: first.session.clone(),
            cursor: first.cursor.clone(),
            last: first.id.clone(),
            base: 0,
            state: State::default(),
            commands: BTreeMap::new(),
            dispatches: BTreeMap::new(),
            names: Names::default(),
        };
        session.fold(first);
        session
    }

    /// Rebuild a session from its whole log. Give it [`Input::Restart`] next.
    pub fn replay<'a>(events: impl IntoIterator<Item = &'a Event>) -> Result<Self, ReplayError> {
        let mut events = events.into_iter();
        let first = events.next().ok_or(ReplayError::Empty)?;
        let created = matches!(first.decode(), Ok(EventBody::SessionCreated(_)));
        if first.cursor.sequence != 1 || !created {
            return Err(ReplayError::Start);
        }
        let mut session = Self::start(first);
        session.extend(events)?;
        Ok(session)
    }

    /// Continue a saved session with the events that were stored after it.
    pub fn extend<'a>(
        &mut self,
        events: impl IntoIterator<Item = &'a Event>,
    ) -> Result<(), ReplayError> {
        for event in events {
            let expected = self.cursor.sequence + 1;
            if event.session != self.id {
                return Err(ReplayError::Session {
                    sequence: event.cursor.sequence,
                });
            }
            let same = event.cursor.incarnation == self.cursor.incarnation;
            let lost = matches!(event.decode(), Ok(EventBody::HistoryLost(_)));
            if event.cursor.sequence != expected || same == lost {
                return Err(ReplayError::Order { expected });
            }
            self.fold(event);
        }
        Ok(())
    }

    pub fn id(&self) -> &SessionId {
        &self.id
    }

    pub fn cursor(&self) -> &Cursor {
        &self.cursor
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// The log holds a required event that this version cannot apply. The session
    /// can be read. Every command is refused and every other input is ignored, so
    /// that nothing is written on top of history this host misunderstands.
    pub fn is_frozen(&self) -> bool {
        project::is_frozen(&self.state)
    }

    /// Canonical state for a client. Send it only once its sequence is durable.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            schema: SCHEMA,
            session: self.id.clone(),
            cursor: self.cursor.clone(),
            event: Some(self.last.clone()),
            state: self.state.clone(),
        }
    }

    /// How to answer a client that attaches. `head` is the latest durable
    /// sequence. `id_at` looks up the event stored at a sequence, or nothing if
    /// it has been compacted away. A host may send a snapshot where this says
    /// events, but never the reverse.
    pub fn attached(
        &self,
        after: Option<&Position>,
        head: u64,
        id_at: impl Fn(u64) -> Option<EventId>,
    ) -> Attached {
        let next = match after {
            None if self.base == 0 && id_at(1).is_some() => Next::Events,
            None => Next::Snapshot,
            Some(after) => {
                let sequence = after.cursor.sequence;
                if after.cursor.incarnation != self.cursor.incarnation || sequence > head {
                    Next::Diverged
                } else {
                    match id_at(sequence) {
                        Some(id) if id == after.event => Next::Events,
                        Some(_) => Next::Diverged,
                        None => Next::Snapshot,
                    }
                }
            }
        };
        Attached {
            session: self.id.clone(),
            incarnation: self.cursor.incarnation.clone(),
            head,
            next,
        }
    }

    pub fn step(&mut self, stamp: Stamp, input: Input) -> Step {
        let mut work = Work {
            session: self,
            stamp,
            made: 0,
            events: Vec::new(),
            revoked: None,
            effects: Vec::new(),
        };
        match input {
            Input::Command { actor, command } => work.command(actor, command),
            _ if work.session.is_frozen() => {}
            Input::Admit { actor, label, can } => work.admit(actor, label, can),
            Input::Revoke { actor } => work.revoke(actor),
            Input::StartRun { label } => work.start_run(label),
            Input::Provider { run, signal } => {
                if work.live_run() == Some(run) {
                    work.signal(run, signal);
                }
            }
            Input::Restart { incarnation } => work.restart(incarnation),
        }
        let Work {
            events,
            revoked,
            effects,
            ..
        } = work;
        Step {
            needs: self.cursor.sequence,
            events,
            revoked,
            effects,
        }
    }

    /// The only way this value changes.
    fn fold(&mut self, event: &Event) {
        let body = event.decode().ok();
        match &body {
            Some(EventBody::CommandRecorded(e)) => {
                self.commands.insert(
                    e.command.id.clone(),
                    Recorded {
                        actor: e.actor.clone(),
                        body: e.command.body.clone(),
                        outcome: e.outcome.clone(),
                        sequence: event.cursor.sequence,
                    },
                );
            }
            Some(EventBody::DispatchIntended(e)) => {
                self.dispatches.insert(e.dispatch.clone(), e.target.clone());
            }
            Some(EventBody::DispatchUpdated(e)) => {
                if matches!(
                    e.status,
                    DispatchStatus::Acknowledged | DispatchStatus::Refused
                ) {
                    self.dispatches.remove(&e.dispatch);
                }
            }
            // Nothing can reconcile a dispatch once its run is gone.
            Some(EventBody::RunEnded(_)) => self.dispatches.clear(),
            Some(EventBody::HistoryLost(_)) => {
                self.base = event.cursor.sequence - 1;
                // Commands from the old incarnation are refused, so their
                // results are not needed.
                self.commands.clear();
            }
            _ => {}
        }
        self.cursor = event.cursor.clone();
        self.last = event.id.clone();
        apply_decoded(&mut self.state, event, body);
    }
}

fn make_id<T>(
    prefix: &str,
    nonce: u128,
    n: u32,
    new: impl FnOnce(String) -> Result<T, InvalidId>,
) -> T {
    new(format!("{prefix}_{nonce:x}_{n}")).expect("prefix, hex digits and a number make a valid ID")
}

/// One step in progress. Each event is folded in as it is made, so later parts
/// of the step see the effect of earlier ones.
struct Work<'a> {
    session: &'a mut Session,
    stamp: Stamp,
    made: u32,
    events: Vec<Event>,
    revoked: Option<ActorId>,
    effects: Vec<Effect>,
}

impl Work<'_> {
    fn new_id<T>(&mut self, prefix: &str, new: impl FnOnce(String) -> Result<T, InvalidId>) -> T {
        self.made += 1;
        make_id(prefix, self.stamp.nonce, self.made, new)
    }

    fn emit(&mut self, body: impl Into<EventBody>) {
        let id = self.new_id("evt", EventId::new);
        let cursor = Cursor {
            incarnation: self.session.cursor.incarnation.clone(),
            sequence: self.session.cursor.sequence + 1,
        };
        self.emit_at(cursor, id, body.into());
    }

    fn emit_at(&mut self, cursor: Cursor, id: EventId, body: EventBody) {
        let event = Event::new(self.session.id.clone(), cursor, id, self.stamp.at, &body);
        let before = self.session.state.unsupported.len();
        self.session.fold(&event);
        debug_assert_eq!(
            before,
            self.session.state.unsupported.len(),
            "made an event that does not apply: {body:?}"
        );
        self.events.push(event);
    }

    fn live_run(&self) -> Option<u64> {
        self.session
            .state
            .run
            .as_ref()
            .filter(|run| run.status != RunStatus::Ended)
            .map(|run| run.id)
    }

    // Access

    fn admit(&mut self, actor: ActorId, label: String, can: Vec<CommandKind>) {
        let known = self.session.state.actors.iter().find(|a| a.id == actor);
        if known.is_none_or(|known| !known.revoked && (known.label != label || known.can != can)) {
            self.emit(ActorAdmitted { actor, label, can });
        }
    }

    fn revoke(&mut self, actor: ActorId) {
        let mut actors = self.session.state.actors.iter();
        if actors.any(|a| a.id == actor && !a.revoked) {
            self.emit(ActorRevoked {
                actor: actor.clone(),
            });
        }
        self.revoked = Some(actor);
    }

    // Commands

    fn command(&mut self, actor: ActorId, command: Command) {
        let session = &self.session;
        if session
            .state
            .actors
            .iter()
            .any(|a| a.id == actor && a.revoked)
        {
            // Not even a refusal is sent to a revoked actor.
            self.revoked = Some(actor);
            return;
        }
        let refusal = if !session.state.actors.iter().any(|a| a.id == actor) {
            Some(Reason::NotAdmitted)
        } else if command.schema != SCHEMA || is_blank(&command.body) {
            Some(Reason::Malformed)
        } else if matches!(command.body, CommandBody::Other(_)) {
            Some(Reason::UnknownCommand)
        } else if command.session != session.id {
            Some(Reason::WrongSession)
        } else if command.incarnation != session.cursor.incarnation {
            Some(Reason::WrongIncarnation)
        } else {
            None
        };
        if let Some(reason) = refusal {
            return self.reply(command.id, Outcome::Refused { reason }, None);
        }

        if let Some(first) = session.commands.get(&command.id) {
            let (outcome, sequence) = if first.actor == actor && first.body == command.body {
                (first.outcome.clone(), Some(first.sequence))
            } else {
                let reason = Reason::IdReused;
                (Outcome::Refused { reason }, None)
            };
            return self.reply(command.id, outcome, sequence);
        }
        if let Err(reason) = project::check_actor(&session.state, &actor, &command.body.kind()) {
            return self.reply(command.id, Outcome::Refused { reason }, None);
        }

        let accepted = match &command.body {
            CommandBody::Submit(submit) => self.submit(&actor, &command.id, submit),
            CommandBody::Decide(decide) => self.decide(&actor, &command.id, decide),
            CommandBody::Interrupt(interrupt) => self.interrupt(&actor, &command.id, interrupt),
            CommandBody::Other(_) => Err(Reason::UnknownCommand),
        };
        let outcome = match accepted {
            Ok(()) => Outcome::Accepted,
            Err(reason) => Outcome::Rejected { reason },
        };
        let id = command.id.clone();
        self.emit(CommandRecorded {
            actor,
            command,
            outcome: outcome.clone(),
        });
        let sequence = self.session.cursor.sequence;
        self.reply(id, outcome, Some(sequence));
    }

    fn reply(&mut self, command: CommandId, outcome: Outcome, sequence: Option<u64>) {
        let result = CommandResult {
            session: self.session.id.clone(),
            command,
            outcome,
            sequence,
        };
        self.effects.insert(0, Effect::Reply(result));
    }

    /// Commit the intent and queue the one call for it.
    fn dispatch(&mut self, command: &CommandId, target: Target, call: Call) {
        let Some(run) = self.live_run() else { return };
        let dispatch = self.new_id("dsp", DispatchId::new);
        self.emit(DispatchIntended {
            dispatch: dispatch.clone(),
            command: command.clone(),
            run,
            target,
        });
        self.effects.push(Effect::Dispatch {
            run,
            dispatch,
            command: command.clone(),
            call,
        });
    }

    fn submit(
        &mut self,
        actor: &ActorId,
        command: &CommandId,
        submit: &Submit,
    ) -> Result<(), Reason> {
        project::check_submit(&self.session.state, actor)?;
        let item = self.new_id("itm", ItemId::new);
        self.emit(ItemAdded {
            item: item.clone(),
            turn: None,
            kind: ItemKind::UserMessage,
            text: submit.text.clone(),
            operation: None,
            outcome: Some(ItemOutcome::Completed),
            by: Some(actor.clone()),
            command: Some(command.clone()),
        });
        let text = submit.text.clone();
        self.dispatch(command, Target::Item(item), Call::Submit { text });
        Ok(())
    }

    fn decide(
        &mut self,
        actor: &ActorId,
        command: &CommandId,
        decide: &Decide,
    ) -> Result<(), Reason> {
        let state = &self.session.state;
        project::check_decide(state, actor, &decide.request, decide.revision)?;
        let request = state
            .requests
            .iter()
            .rfind(|r| r.id == decide.request)
            .ok_or(Reason::UnknownRequest)?;
        if request.digest != decide.digest {
            return Err(Reason::OperationChanged);
        }
        if !offers(&request.ask, &decide.answer) {
            return Err(Reason::InvalidAnswer);
        }
        let name =
            name_of(&self.session.names.requests, &decide.request).ok_or(Reason::UnknownRequest)?;
        self.emit(RequestDecided {
            request: decide.request.clone(),
            revision: decide.revision,
            answer: decide.answer.clone(),
            by: actor.clone(),
            command: command.clone(),
        });
        let call = Call::Answer {
            request: name,
            answer: decide.answer.clone(),
        };
        self.dispatch(command, Target::Request(decide.request.clone()), call);
        Ok(())
    }

    fn interrupt(
        &mut self,
        actor: &ActorId,
        command: &CommandId,
        interrupt: &Interrupt,
    ) -> Result<(), Reason> {
        let turn = &interrupt.turn;
        project::check_interrupt(&self.session.state, actor, turn)?;
        let name = name_of(&self.session.names.turns, turn).ok_or(Reason::UnknownTurn)?;
        // The interrupt is dispatched before the withdrawals, so that the
        // provider does not carry on with a refused tool in between.
        let withdrawn = self.withdraw_turn(turn, WithdrawReason::Interrupted);
        self.emit(InterruptRequested {
            turn: turn.clone(),
            by: actor.clone(),
            command: command.clone(),
        });
        self.dispatch(
            command,
            Target::Turn(turn.clone()),
            Call::Interrupt { turn: name },
        );
        self.effects.extend(withdrawn);
        Ok(())
    }

    /// Withdraw every pending request of a turn. Returns what to tell the
    /// adapter.
    fn withdraw_turn(&mut self, turn: &TurnId, reason: WithdrawReason) -> Vec<Effect> {
        let pending: Vec<(RequestId, u64)> = self
            .session
            .state
            .requests
            .iter()
            .filter(|r| r.status == RequestStatus::Pending && r.turn.as_ref() == Some(turn))
            .map(|r| (r.id.clone(), r.revision))
            .collect();
        pending
            .into_iter()
            .filter_map(|(request, revision)| self.withdraw(request, revision, reason.clone()))
            .collect()
    }

    fn withdraw(
        &mut self,
        request: RequestId,
        revision: u64,
        reason: WithdrawReason,
    ) -> Option<Effect> {
        let name = name_of(&self.session.names.requests, &request);
        self.emit(RequestWithdrawn {
            request,
            revision,
            reason,
        });
        Some(Effect::Withdraw {
            run: self.live_run()?,
            request: name?,
        })
    }

    // Provider runs

    fn start_run(&mut self, label: String) {
        if self.live_run().is_some() {
            return;
        }
        let run = self.session.state.run.as_ref().map_or(1, |run| run.id + 1);
        self.emit(RunStarting { run, label });
        self.effects.push(Effect::StartRun { run });
    }

    fn signal(&mut self, run: u64, signal: Signal) {
        match signal {
            Signal::Ready { capabilities } => {
                let current = self.session.state.run.as_ref();
                if current
                    .is_some_and(|r| r.status == RunStatus::Ready && r.capabilities == capabilities)
                {
                    return;
                }
                self.emit(RunReady { run, capabilities });
            }

            Signal::Sent { dispatch } => {
                self.update_dispatch(dispatch, DispatchStatus::Sent, None, None);
            }
            Signal::Acknowledged { dispatch, turn } => {
                self.update_dispatch(dispatch, DispatchStatus::Acknowledged, None, turn);
            }
            Signal::Refused { dispatch, detail } => {
                self.update_dispatch(dispatch, DispatchStatus::Refused, detail, None);
            }
            Signal::Unresolved { dispatch, detail } => {
                self.update_dispatch(dispatch, DispatchStatus::Unresolved, detail, None);
            }

            Signal::TurnStarted { turn } => {
                self.turn(run, turn);
            }
            Signal::TurnEnded {
                turn,
                outcome,
                detail,
            } => {
                let turn = self.turn(run, turn);
                if !self.is_active(&turn) {
                    return;
                }
                let withdrawn = self.withdraw_turn(&turn, WithdrawReason::TurnEnded);
                self.emit(TurnEnded {
                    turn,
                    outcome,
                    detail,
                });
                self.effects.extend(withdrawn);
            }

            Signal::ItemStarted {
                item,
                turn,
                kind,
                text,
                operation,
            } => {
                if self.session.names.items.contains_key(&item) {
                    return;
                }
                let turn = turn.map(|turn| self.turn(run, turn));
                let id = self.new_id("itm", ItemId::new);
                self.emit(ItemAdded {
                    item: id.clone(),
                    turn,
                    kind,
                    text,
                    operation,
                    outcome: None,
                    by: None,
                    command: None,
                });
                self.session.names.items.insert(item, id);
            }
            Signal::ItemOutput { item, text } => {
                if text.is_empty() {
                    return;
                }
                match self.open_item(&item) {
                    Some(item) => self.emit(ItemDelta { item, text }),
                    // Output that belongs nowhere is still shown.
                    None => self.notice(None, text),
                }
            }
            Signal::ItemEnded {
                item,
                outcome,
                text,
                exit_code,
            } => {
                let Some(item) = self.open_item(&item) else {
                    let unknown = !self.session.names.items.contains_key(&item);
                    if let (true, Some(text)) = (unknown, text) {
                        self.notice(None, text);
                    }
                    return;
                };
                let items = &self.session.state.items;
                let shown = items.iter().rfind(|i| i.id == item).map(|i| &i.text);
                let text = text.filter(|text| Some(text) != shown);
                self.emit(ItemEnded {
                    item,
                    outcome,
                    text,
                    exit_code,
                });
            }

            Signal::RequestOpened {
                request,
                turn,
                item,
                ask,
            } => self.open_request(run, request, turn, item, ask),
            Signal::RequestClosed { request, close } => self.close_request(&request, close),

            Signal::Notice { turn, text } => {
                let turn = turn.map(|turn| self.turn(run, turn));
                self.notice(turn, text);
            }
            Signal::Ended {
                reason,
                exit_code,
                detail,
            } => self.end_run(reason, exit_code, detail),
        }
    }

    /// The turn with this name. A provider that mentions a turn has started it.
    fn turn(&mut self, run: u64, name: String) -> TurnId {
        if let Some(turn) = self.session.names.turns.get(&name) {
            return turn.clone();
        }
        let turn = self.new_id("trn", TurnId::new);
        self.emit(TurnStarted {
            turn: turn.clone(),
            run,
        });
        self.session.names.turns.insert(name, turn.clone());
        turn
    }

    fn is_active(&self, turn: &TurnId) -> bool {
        let mut turns = self.session.state.turns.iter().rev();
        turns.any(|t| t.id == *turn && t.outcome.is_none())
    }

    fn open_item(&self, name: &str) -> Option<ItemId> {
        let id = self.session.names.items.get(name)?;
        let item = self.session.state.items.iter().rfind(|i| i.id == *id)?;
        item.outcome.is_none().then(|| id.clone())
    }

    fn notice(&mut self, turn: Option<TurnId>, text: String) {
        let item = self.new_id("itm", ItemId::new);
        self.emit(ItemAdded {
            item,
            turn,
            kind: ItemKind::Notice,
            text,
            operation: None,
            outcome: Some(ItemOutcome::Completed),
            by: None,
            command: None,
        });
    }

    fn update_dispatch(
        &mut self,
        dispatch: DispatchId,
        status: DispatchStatus,
        detail: Option<String>,
        turn: Option<String>,
    ) {
        let Some(target) = self.session.dispatches.get(&dispatch).cloned() else {
            return;
        };
        let current = self.dispatch_status(&target);
        let news = match current {
            Some(DispatchStatus::Pending) => true,
            Some(DispatchStatus::Sent | DispatchStatus::Unresolved) => matches!(
                status,
                DispatchStatus::Acknowledged | DispatchStatus::Refused
            ),
            _ => false,
        };
        if !news {
            return;
        }
        let run = self.live_run();
        let turn = match (&target, turn, run) {
            (Target::Item(_), Some(turn), Some(run)) => Some(self.turn(run, turn)),
            _ => None,
        };
        self.emit(DispatchUpdated {
            dispatch,
            target,
            status,
            detail,
            turn,
        });
    }

    fn dispatch_status(&self, target: &Target) -> Option<DispatchStatus> {
        let state = &self.session.state;
        match target {
            Target::Item(id) => state.items.iter().rfind(|i| i.id == *id)?.dispatch.as_ref(),
            Target::Request(id) => {
                let request = state.requests.iter().rfind(|r| r.id == *id)?;
                request.decision.as_ref()?.dispatch.as_ref()
            }
            Target::Turn(id) => {
                let turn = state.turns.iter().rfind(|t| t.id == *id)?;
                turn.interrupt.as_ref()?.dispatch.as_ref()
            }
        }
        .map(|dispatch| dispatch.status)
    }

    fn open_request(
        &mut self,
        run: u64,
        name: String,
        turn: Option<String>,
        item: Option<String>,
        ask: Ask,
    ) {
        let turn = turn.map(|turn| self.turn(run, turn));
        let item = item.and_then(|item| self.session.names.items.get(&item).cloned());
        if !is_well_formed(&ask) {
            self.notice(
                turn,
                "The provider asked something that cannot be shown here.".to_owned(),
            );
            self.effects.push(Effect::Withdraw { run, request: name });
            return;
        }

        let refused = match project::check_ask(&ask) {
            Ok(()) => None,
            Err(Reason::ExpandsAccess) => Some(WithdrawReason::ExpandsAccess),
            Err(_) => Some(WithdrawReason::NotAnswerable),
        };
        let denial = project::denial(&ask).map(|option| option.id.clone());
        let known = self.session.names.requests.get(&name);
        let open = known.and_then(|id| {
            let mut requests = self.session.state.requests.iter().rev();
            requests.find(|r| r.id == *id && r.status == RequestStatus::Pending)
        });
        let (request, revision) = match open {
            Some(open) if open.ask == ask && open.turn == turn && open.item == item => return,
            Some(open) => (open.id.clone(), open.revision + 1),
            // An earlier request with this name has ended. Its decision must not
            // answer this one.
            None => (self.new_id("req", RequestId::new), 1),
        };
        self.session.names.requests.insert(name, request.clone());
        self.emit(RequestOpened {
            request: request.clone(),
            revision,
            turn: turn.clone(),
            item,
            digest: digest(&ask),
            ask,
        });

        // Nobody may approve work for a turn that was told to stop or is over.
        let over = turn.and_then(|turn| {
            let turn = self.session.state.turns.iter().rfind(|t| t.id == turn)?;
            if turn.outcome.is_some() {
                return Some(WithdrawReason::TurnEnded);
            }
            let dispatch = turn.interrupt.as_ref()?.dispatch.as_ref()?;
            (dispatch.status != DispatchStatus::Refused).then_some(WithdrawReason::Interrupted)
        });
        // Cancelling a request can mean cancelling its turn, so while the turn goes
        // on the provider gets a plain denial if it offers one.
        let denial = denial.filter(|_| over.is_none());
        let Some(reason) = over.or(refused) else {
            return;
        };
        let effect = match (self.withdraw(request, revision, reason), denial) {
            (Some(Effect::Withdraw { run, request }), Some(option)) => Some(Effect::Decline {
                run,
                request,
                option,
            }),
            (effect, _) => effect,
        };
        self.effects.extend(effect);
    }

    fn close_request(&mut self, name: &str, close: RequestClose) {
        let Some(id) = self.session.names.requests.get(name).cloned() else {
            return;
        };
        let requests = &self.session.state.requests;
        let Some(request) = requests.iter().rfind(|r| r.id == id) else {
            return;
        };
        match (request.status, &request.decision) {
            (RequestStatus::Pending, _) => {
                let revision = request.revision;
                self.emit(RequestWithdrawn {
                    request: id,
                    revision,
                    reason: WithdrawReason::Provider,
                });
            }
            (RequestStatus::Decided, Some(decision)) => {
                let Some(dispatch) = &decision.dispatch else {
                    return;
                };
                let (status, detail) = match close {
                    RequestClose::Confirmed => (DispatchStatus::Acknowledged, None),
                    RequestClose::Sent => (DispatchStatus::Sent, None),
                    RequestClose::Unanswered => (
                        DispatchStatus::Refused,
                        Some("The provider closed the request before it was answered.".to_owned()),
                    ),
                };
                let dispatch = dispatch.id.clone();
                self.update_dispatch(dispatch, status, detail, None);
            }
            _ => {}
        }
    }

    /// End the run and close everything it left open. `run.ended` comes first, so
    /// that a view which has applied only part of the commit offers nothing.
    fn end_run(&mut self, reason: RunEnd, exit_code: Option<i64>, detail: Option<String>) {
        let Some(run) = self.live_run() else { return };
        let unconfirmed: Vec<(DispatchId, Target)> = self
            .session
            .dispatches
            .iter()
            .filter(|(_, target)| self.dispatch_status(target) == Some(DispatchStatus::Pending))
            .map(|(dispatch, target)| (dispatch.clone(), target.clone()))
            .collect();
        self.emit(RunEnded {
            run,
            reason,
            exit_code,
            detail,
        });
        for (dispatch, target) in unconfirmed {
            self.emit(DispatchUpdated {
                dispatch,
                target,
                status: DispatchStatus::Unresolved,
                detail: None,
                turn: None,
            });
        }

        let state = &self.session.state;
        let requests: Vec<(RequestId, u64)> = state
            .requests
            .iter()
            .filter(|r| r.status == RequestStatus::Pending)
            .map(|r| (r.id.clone(), r.revision))
            .collect();
        let items: Vec<ItemId> = state
            .items
            .iter()
            .filter(|i| i.outcome.is_none())
            .map(|i| i.id.clone())
            .collect();
        let turns: Vec<TurnId> = state
            .turns
            .iter()
            .filter(|t| t.outcome.is_none())
            .map(|t| t.id.clone())
            .collect();
        for (request, revision) in requests {
            self.withdraw(request, revision, WithdrawReason::RunEnded);
        }
        for item in items {
            self.emit(ItemEnded {
                item,
                outcome: ItemOutcome::Unresolved,
                text: None,
                exit_code: None,
            });
        }
        for turn in turns {
            self.emit(TurnEnded {
                turn,
                outcome: TurnOutcome::Lost,
                detail: None,
            });
        }
        self.session.names = Names::default();
    }

    fn restart(&mut self, incarnation: IncarnationId) {
        self.session.names = Names::default();
        if incarnation != self.session.cursor.incarnation {
            let id = self.new_id("evt", EventId::new);
            let cursor = Cursor {
                incarnation,
                sequence: self.session.cursor.sequence + 1,
            };
            self.emit_at(cursor, id, HistoryLost {}.into());
            self.notice(None, "Part of this session's history was lost.".to_owned());
        }
        self.emit(SessionRestarted {});
        self.end_run(RunEnd::Lost, None, None);
    }
}

fn is_blank(body: &CommandBody) -> bool {
    matches!(body, CommandBody::Submit(submit) if submit.text.trim().is_empty())
}

fn name_of<T: PartialEq>(names: &BTreeMap<String, T>, id: &T) -> Option<String> {
    let mut names = names.iter();
    names
        .find(|(_, known)| *known == id)
        .map(|(name, _)| name.clone())
}

/// Options and questions can be told apart by their IDs.
fn is_well_formed(ask: &Ask) -> bool {
    fn distinct<'a>(ids: impl Iterator<Item = &'a str>) -> bool {
        let mut ids: Vec<&str> = ids.collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        ids.len() == count
    }
    match ask {
        Ask::Approval { options, .. } => distinct(options.iter().map(|o| o.id.as_str())),
        Ask::Question { questions } => distinct(questions.iter().map(|q| q.id.as_str())),
    }
}

/// Whether the request offered this answer.
fn offers(ask: &Ask, answer: &Answer) -> bool {
    match (ask, answer) {
        (Ask::Approval { .. }, Answer::Option { option }) => project::offered(ask)
            .iter()
            .any(|offered| offered.id == *option),
        (Ask::Question { questions }, Answer::Answers { answers }) => {
            answers.len() == questions.len()
                && questions.iter().all(|question| {
                    let mut given = answers.iter().filter(|a| a.question == question.id);
                    let (Some(answer), None) = (given.next(), given.next()) else {
                        return false;
                    };
                    let values = &answer.values;
                    let count_fits = values.len() == 1 || (question.multiple && values.len() > 1);
                    count_fits
                        && values.iter().enumerate().all(|(index, value)| {
                            let offered = question.options.contains(value)
                                || (question.free_text && !value.trim().is_empty());
                            offered && !values[..index].contains(value)
                        })
                })
        }
        _ => false,
    }
}

/// `sha256:` and the hash of the canonical JSON of `ask`. It covers everything a
/// decision agrees to: the operation, whether it expands access, and the options.
///
/// Canonical JSON here is RFC 8785. These values hold only objects, arrays,
/// strings and booleans.
pub fn digest(ask: &Ask) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;

    let value =
        serde_json::to_value(ask).expect("this type has string keys and no failing serializers");
    let mut text = String::new();
    canonical(&value, &mut text);
    let mut digest = "sha256:".to_owned();
    for byte in Sha256::digest(text.as_bytes()) {
        write!(digest, "{byte:02x}").expect("writing to a string cannot fail");
    }
    digest
}

/// Sorts members itself. A `serde_json` feature chosen elsewhere in the
/// workspace can change the order in which its own map iterates.
fn canonical(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Object(members) => {
            let mut members: Vec<_> = members.iter().collect();
            members.sort_unstable_by_key(|(name, _)| name.encode_utf16().collect::<Vec<u16>>());
            out.push('{');
            for (index, (name, value)) in members.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(name.as_str()).to_string());
                out.push(':');
                canonical(value, out);
            }
            out.push('}');
        }
        Value::Array(values) => {
            out.push('[');
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canonical(value, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}
