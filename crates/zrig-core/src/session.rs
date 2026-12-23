//! The host's side of one session: what follows from each input.

use crate::digest::{digest, sha256};
use crate::project;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zrig_proto::*;

/// What the host tells a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// The first step of a new session.
    Created,
    /// The first step after the host has started again, which no provider run
    /// survives. When events were lost, the host puts `history.lost` in front of what
    /// follows from this.
    Restarted,
    /// Gives an actor access, or changes its label and rights. A revoked actor stays
    /// revoked.
    Admit {
        actor: ActorId,
        label: String,
        can: Vec<CommandKind>,
    },
    Revoke {
        actor: ActorId,
    },
    /// `actor` is who the connection has proved to be. `digest` is the host's keyed
    /// hash of the command. It tells a retry from another command with the same ID.
    Command {
        actor: ActorId,
        command: Command,
        digest: String,
    },
    /// Starts a provider run, unless one is live.
    StartRun {
        label: String,
    },
    /// What run `run` reports. Nothing follows once that run has ended.
    Signal {
        run: u64,
        signal: Signal,
    },
}

/// Stands for a name that an adapter uses for a turn, an item or a request.
///
/// Such a name means something only within one run. The host gives each new one the
/// next number and keeps the table until the run ends. The session makes its IDs from
/// these numbers, so it needs no table itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name(pub u64);

/// What a provider run reports, in the terms of the protocol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signal {
    /// The host can hand the run a message. Send it as soon as that is so, because
    /// some providers say nothing until they get one. Send it again when anything in
    /// it changes.
    Ready {
        capabilities: BTreeMap<String, Support>,
        sandbox: Option<Sandbox>,
        approver: Option<Approver>,
        provider: Option<RunProvider>,
    },
    /// News about a dispatch, or that the host gave up waiting for some. `turn` is the
    /// one that a message started or joined.
    Dispatch {
        dispatch: DispatchId,
        status: DispatchStatus,
        detail: Option<String>,
        turn: Option<Name>,
    },

    TurnStarted {
        turn: Name,
    },
    TurnEnded {
        turn: Name,
        outcome: TurnOutcome,
        detail: Option<String>,
    },

    ItemStarted {
        item: Name,
        turn: Option<Name>,
        kind: ItemKind,
        text: String,
        operation: Option<Operation>,
    },
    ItemOutput {
        item: Name,
        text: String,
    },
    /// `text` is the whole text, when the provider sent it.
    ItemEnded {
        item: Name,
        outcome: ItemOutcome,
        text: Option<String>,
        exit_code: Option<i64>,
    },

    /// The provider asks, or changes what it asks under this name.
    RequestOpened {
        request: Name,
        turn: Option<Name>,
        item: Option<Name>,
        ask: Ask,
    },
    /// The provider no longer waits. Leave it out for a request that ends with the
    /// run.
    RequestClosed {
        request: Name,
        after_answer: bool,
    },

    /// Text for a person, also about output that nobody understood.
    Notice {
        text: String,
    },
    /// Always the last one.
    Ended {
        reason: RunEnd,
        exit_code: Option<i64>,
        detail: Option<String>,
    },
}

/// What follows from one input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// One commit. The host makes it durable as a whole and gives each event to
    /// [`Session::apply`].
    pub events: Vec<EventBody>,
    /// What to do then, in this order.
    pub tasks: Vec<Task>,
    /// The answer to a command. Send it after the events up to `recorded`.
    pub reply: Option<Reply>,
}

/// Something for the host to do. After a crash none of it is done again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Task {
    /// Start the provider. Then report [`Signal::Ready`], or [`Signal::Ended`] if it
    /// does not start.
    StartRun { run: u64 },
    /// Hand this to the provider, once. Then report [`Signal::Dispatch`].
    Dispatch {
        run: u64,
        dispatch: DispatchId,
        call: Call,
    },
    /// Refuse a request that nobody may allow, with a denial that holds once.
    Decline {
        run: u64,
        request: Name,
        option: OptionId,
    },
    /// End a request without an answer, in the way that its provider expects. The
    /// provider may have closed it already.
    Withdraw { run: u64, request: Name },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Submit { text: String },
    Answer { request: Name, answer: Answer },
    Interrupt { turn: Name },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub outcome: Outcome,
    /// Where an earlier commit recorded this outcome. `None` when this step records
    /// it, or when nothing does.
    pub recorded: Option<u64>,
}

/// One session as the host keeps it: the state that every view shows, and the
/// receipts that stop a second dispatch.
///
/// [`decide`](Self::decide) says what follows from an input and changes nothing.
/// Only [`apply`](Self::apply) does, so replaying a log gives the same session again.
/// To compact a log, serialize it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// The end of the log. `None` before the first event.
    end: Option<End>,
    state: State,
    receipts: BTreeMap<CommandId, Receipt>,
    /// For the latest run.
    names: Names,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct End {
    session: SessionId,
    cursor: Cursor,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Receipt {
    actor: ActorId,
    digest: String,
    outcome: Outcome,
    sequence: u64,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Takes in the next event of the log.
    pub fn apply(&mut self, event: &Event) {
        let body = event.decode();
        match &body {
            Ok(EventBody::CommandRecorded(recorded)) => {
                let receipt = Receipt {
                    actor: recorded.actor.clone(),
                    digest: recorded.digest.clone(),
                    outcome: recorded.outcome.clone(),
                    // A receipt is the last event of its commit.
                    sequence: event.cursor.sequence,
                };
                self.receipts.insert(recorded.command.clone(), receipt);
            }
            Ok(EventBody::RunStarting(_)) => self.names = Names::new(&event.id),
            _ => {}
        }
        project::apply_decoded(&mut self.state, event, body.ok());
        self.end = Some(End {
            session: event.session.clone(),
            cursor: event.cursor.clone(),
        });
    }

    /// What follows from `input`. `new_id` gives a new text on every call that is
    /// valid as an ID and never repeats.
    pub fn decide(&self, input: Input, new_id: &mut dyn FnMut() -> String) -> Step {
        let state = &self.state;
        let mut work = Work {
            state,
            run: project::live_run(state),
            names: &self.names,
            new_id,
            step: Step::default(),
        };
        match input {
            Input::Command {
                actor,
                command,
                digest,
            } => {
                let reply = self.command(&mut work, actor, command, digest);
                work.step.reply = Some(reply);
            }
            Input::Revoke { actor } => {
                if project::admitted(state, &actor).is_ok() {
                    work.write(ActorRevoked { actor });
                }
            }
            // Nothing else may follow events that this version cannot use.
            _ if project::is_frozen(state) => {}
            Input::Created => {
                if self.end.is_none() {
                    work.write(SessionCreated { title: None });
                }
            }
            Input::Restarted => {
                work.write(SessionRestarted {});
                if let Some(run) = work.run {
                    work.write(RunEnded {
                        run: run.id,
                        reason: RunEnd::Lost,
                        exit_code: None,
                        detail: None,
                    });
                }
            }
            Input::Admit { actor, label, can } => {
                let known = state.actors.iter().find(|known| known.id == actor);
                let changes = known.is_none_or(|known| {
                    !known.revoked && (known.label != label || known.can != can)
                });
                if changes {
                    work.write(ActorAdmitted { actor, label, can });
                }
            }
            Input::StartRun { label } => {
                if work.run.is_none() {
                    let run = state.run.as_ref().map_or(1, |run| run.id + 1);
                    work.write(RunStarting { run, label });
                    work.step.tasks.push(Task::StartRun { run });
                }
            }
            Input::Signal { run, signal } => {
                if let Some(run) = work.run.filter(|live| live.id == run) {
                    work.signal(run, signal);
                }
            }
        }
        work.step
    }

    fn command(&self, work: &mut Work, actor: ActorId, command: Command, digest: String) -> Reply {
        let refused = |reason| Reply {
            outcome: Outcome::Refused { reason },
            recorded: None,
        };
        if let Err(reason) = self.check(&actor, &command) {
            return refused(reason);
        }
        if let Some(receipt) = self.receipts.get(&command.id) {
            if receipt.actor != actor || receipt.digest != digest {
                return refused(Reason::IdReused);
            }
            return Reply {
                outcome: receipt.outcome.clone(),
                recorded: Some(receipt.sequence),
            };
        }
        if let Err(reason) = project::check_actor(&self.state, &actor, &command.body.kind()) {
            return refused(reason);
        }

        let id = &command.id;
        let accepted = match command.body {
            CommandBody::Submit(submit) => work.submit(&actor, id, submit),
            CommandBody::Decide(decide) => work.answer(&actor, id, decide),
            CommandBody::Interrupt(interrupt) => work.interrupt(&actor, id, interrupt),
            CommandBody::Other(_) => return refused(Reason::UnknownCommand),
        };
        let outcome = match accepted {
            Ok(()) => Outcome::Accepted,
            Err(reason) => Outcome::Rejected { reason },
        };
        work.write(CommandRecorded {
            actor,
            command: command.id,
            digest,
            outcome: outcome.clone(),
        });
        Reply {
            outcome,
            recorded: None,
        }
    }

    /// What comes before a receipt is looked up, in the order of the contract.
    fn check(&self, actor: &ActorId, command: &Command) -> Result<(), Reason> {
        project::admitted(&self.state, actor)?;
        let blank = matches!(&command.body, CommandBody::Submit(s) if s.text.trim().is_empty());
        if command.schema != SCHEMA || blank {
            return Err(Reason::Malformed);
        }
        if matches!(command.body, CommandBody::Other(_)) {
            return Err(Reason::UnknownCommand);
        }
        let end = self.end.as_ref();
        if end.is_none_or(|end| end.session != command.session) {
            return Err(Reason::WrongSession);
        }
        if end.is_none_or(|end| end.cursor.incarnation != command.incarnation) {
            return Err(Reason::WrongIncarnation);
        }
        project::check_fence(&self.state, actor, &command.fence)
    }
}

/// One step in the making. Nothing in it is part of `state` yet.
struct Work<'a> {
    state: &'a State,
    /// The live run.
    run: Option<&'a Run>,
    names: &'a Names,
    new_id: &'a mut dyn FnMut() -> String,
    step: Step,
}

impl<'a> Work<'a> {
    fn write(&mut self, body: impl Into<EventBody>) {
        self.step.events.push(body.into());
    }

    fn new_id<T>(&mut self, new: impl FnOnce(String) -> Result<T, InvalidId>) -> T {
        new((self.new_id)()).expect("the host's source gives valid IDs")
    }

    // Commands

    /// Records the intent, and gives the host the one task for it.
    fn dispatch(&mut self, run: u64, command: &CommandId, target: Target, call: Call) {
        let dispatch = self.new_id(DispatchId::new);
        self.write(DispatchIntended {
            dispatch: dispatch.clone(),
            command: command.clone(),
            run,
            target,
        });
        self.step.tasks.push(Task::Dispatch {
            run,
            dispatch,
            call,
        });
    }

    fn submit(
        &mut self,
        actor: &ActorId,
        command: &CommandId,
        submit: Submit,
    ) -> Result<(), Reason> {
        project::check_submit(self.state, actor)?;
        let run = self.run.ok_or(Reason::NotReady)?.id;
        let item = self.new_id(ItemId::new);
        self.write(ItemAdded {
            item: item.clone(),
            turn: None,
            kind: ItemKind::UserMessage,
            text: submit.text.clone(),
            operation: None,
            outcome: Some(ItemOutcome::Completed),
            by: Some(actor.clone()),
            command: Some(command.clone()),
        });
        let call = Call::Submit { text: submit.text };
        self.dispatch(run, command, Target::Item(item), call);
        Ok(())
    }

    fn answer(
        &mut self,
        actor: &ActorId,
        command: &CommandId,
        decide: Decide,
    ) -> Result<(), Reason> {
        project::check_decide(self.state, actor, &decide.request, decide.revision)?;
        let run = self.run.ok_or(Reason::NotReady)?.id;
        let mut requests = self.state.requests.iter();
        let request = requests
            .rfind(|request| request.id == decide.request)
            .ok_or(Reason::UnknownRequest)?;
        if request.digest != decide.digest {
            return Err(Reason::OperationChanged);
        }
        if !fits(&request.ask, &decide.answer) {
            return Err(Reason::InvalidAnswer);
        }
        let name = self.names.of_request(&request.id);
        let name = name.ok_or(Reason::UnknownRequest)?;
        self.write(RequestDecided {
            request: decide.request.clone(),
            revision: decide.revision,
            answer: decide.answer.clone(),
            by: actor.clone(),
            command: command.clone(),
        });
        let call = Call::Answer {
            request: name,
            answer: decide.answer,
        };
        self.dispatch(run, command, Target::Request(decide.request), call);
        Ok(())
    }

    fn interrupt(
        &mut self,
        actor: &ActorId,
        command: &CommandId,
        interrupt: Interrupt,
    ) -> Result<(), Reason> {
        let turn = interrupt.turn;
        project::check_interrupt(self.state, actor, &turn)?;
        let run = self.run.ok_or(Reason::NotReady)?.id;
        let name = self.names.of_turn(&turn).ok_or(Reason::UnknownTurn)?;
        self.write(InterruptRequested {
            turn: turn.clone(),
            by: actor.clone(),
            command: command.clone(),
        });
        // The interrupt goes first, so that the provider does not carry on with a
        // refused tool in between.
        let call = Call::Interrupt { turn: name };
        self.dispatch(run, command, Target::Turn(turn.clone()), call);
        self.withdraw_all(run, &turn);
        Ok(())
    }

    /// Tells the provider about the requests that a turn takes with it. The event that
    /// stops or ends the turn already withdraws them for everyone else.
    fn withdraw_all(&mut self, run: u64, turn: &TurnId) {
        let requests = self.state.requests.iter();
        let pending = requests.filter(|request| {
            request.status == RequestStatus::Pending && request.turn.as_ref() == Some(turn)
        });
        let names = pending.filter_map(|request| self.names.of_request(&request.id));
        let tasks = names.map(|request| Task::Withdraw { run, request });
        self.step.tasks.extend(tasks);
    }

    // The provider

    fn signal(&mut self, run: &Run, signal: Signal) {
        match signal {
            Signal::Ready {
                capabilities,
                sandbox,
                approver,
                provider,
            } => {
                let capabilities = still_known(&run.capabilities, capabilities);
                let same = run.status == RunStatus::Ready
                    && run.capabilities == capabilities
                    && run.sandbox == sandbox
                    && run.approver == approver
                    && run.provider == provider;
                if !same {
                    self.write(RunReady {
                        run: run.id,
                        capabilities,
                        sandbox,
                        approver,
                        provider,
                    });
                }
            }
            Signal::Dispatch {
                dispatch,
                status,
                detail,
                turn,
            } => self.news(run, dispatch, status, detail, turn),

            Signal::TurnStarted { turn } => {
                self.turn(run, turn);
            }
            Signal::TurnEnded {
                turn,
                outcome,
                detail,
            } => {
                let turn = self.turn(run, turn);
                if find_turn(self.state, &turn).is_some_and(|turn| turn.outcome.is_some()) {
                    return;
                }
                self.write(TurnEnded {
                    turn: turn.clone(),
                    outcome,
                    detail,
                });
                self.withdraw_all(run.id, &turn);
            }

            Signal::ItemStarted {
                item,
                turn,
                kind,
                text,
                operation,
            } => {
                let item = self.names.item(item);
                if find_item(self.state, &item).is_some() {
                    return;
                }
                let turn = turn.map(|turn| self.turn(run, turn));
                self.write(ItemAdded {
                    item,
                    turn,
                    kind,
                    text,
                    operation,
                    outcome: None,
                    by: None,
                    command: None,
                });
            }
            Signal::ItemOutput { item, text } => {
                let item = self.names.item(item);
                match find_item(self.state, &item) {
                    _ if text.is_empty() => {}
                    Some(known) if known.outcome.is_none() => self.write(ItemDelta { item, text }),
                    // What comes too late or belongs nowhere is still shown.
                    _ => self.notice(text),
                }
            }
            Signal::ItemEnded {
                item,
                outcome,
                text,
                exit_code,
            } => {
                let item = self.names.item(item);
                let known = find_item(self.state, &item);
                let text = text.filter(|text| known.is_none_or(|known| known.text != *text));
                if known.is_some_and(|known| known.outcome.is_none()) {
                    self.write(ItemEnded {
                        item,
                        outcome,
                        text,
                        exit_code: in_range(exit_code),
                    });
                } else if let Some(text) = text {
                    self.notice(text);
                }
            }

            Signal::RequestOpened {
                request,
                turn,
                item,
                ask,
            } => self.ask(run, request, turn, item, ask),
            Signal::RequestClosed {
                request,
                after_answer,
            } => self.close(run, request, after_answer),

            Signal::Notice { text } => self.notice(text),
            Signal::Ended {
                reason,
                exit_code,
                detail,
            } => self.write(RunEnded {
                run: run.id,
                reason,
                exit_code: in_range(exit_code),
                detail,
            }),
        }
    }

    /// The turn with this name. A provider that mentions one has started it.
    fn turn(&mut self, run: &Run, name: Name) -> TurnId {
        let turn = self.names.turn(name);
        if find_turn(self.state, &turn).is_none() {
            self.write(TurnStarted {
                turn: turn.clone(),
                run: run.id,
            });
        }
        turn
    }

    fn notice(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        let item = self.new_id(ItemId::new);
        self.write(ItemAdded {
            item,
            turn: None,
            kind: ItemKind::Notice,
            text,
            operation: None,
            outcome: Some(ItemOutcome::Completed),
            by: None,
            command: None,
        });
    }

    /// Records news that changes something. The same news again, and news that comes
    /// after a final one, does not.
    fn news(
        &mut self,
        run: &Run,
        dispatch: DispatchId,
        status: DispatchStatus,
        detail: Option<String>,
        turn: Option<Name>,
    ) {
        let Some((target, now)) = find_dispatch(self.state, &dispatch) else {
            return;
        };
        if !project::can_become(now, status) {
            return;
        }
        let turn = turn.filter(|_| matches!(target, Target::Item(_)));
        let turn = turn.map(|turn| self.turn(run, turn));
        self.write(DispatchUpdated {
            dispatch,
            target,
            status,
            detail,
            turn,
        });
    }

    fn ask(&mut self, run: &Run, name: Name, turn: Option<Name>, item: Option<Name>, ask: Ask) {
        let turn = turn.map(|turn| self.turn(run, turn));
        let item = item.map(|item| self.names.item(item));
        let item = item.filter(|item| find_item(self.state, item).is_some());
        // One that has ended stays as it is. The provider still waits, so what it
        // asks now is a new request.
        let named = || self.requests(name);
        let (request, revision) = match named().next_back() {
            Some(open) if open.status == RequestStatus::Pending => {
                if open.ask == ask && open.turn == turn && open.item == item {
                    return;
                }
                (open.id.clone(), open.revision + 1)
            }
            _ => (self.names.request(name, named().count() + 1), 1),
        };
        let refusal = refusal(self.state, run, turn.as_ref(), &ask);
        let denial = denial(&ask).cloned();
        self.write(RequestOpened {
            request: request.clone(),
            revision,
            turn,
            item,
            digest: digest(&ask),
            ask,
        });
        let Some(reason) = refusal else { return };
        // To cancel a request can mean to cancel its turn. While that goes on, the
        // provider gets a plain denial if it offers one.
        let goes_on = matches!(
            reason,
            WithdrawReason::ExpandsAccess | WithdrawReason::NotAnswerable
        );
        self.write(RequestWithdrawn {
            request,
            revision,
            reason,
        });
        let (run, request) = (run.id, name);
        self.step.tasks.push(match denial.filter(|_| goes_on) {
            Some(option) => Task::Decline {
                run,
                request,
                option,
            },
            None => Task::Withdraw { run, request },
        });
    }

    /// Every request with this name, the latest last.
    fn requests(&self, name: Name) -> impl DoubleEndedIterator<Item = &'a Request> + use<'a> {
        let (requests, names) = (self.state.requests.iter(), self.names);
        requests.filter(move |request| names.of_request(&request.id) == Some(name))
    }

    fn close(&mut self, run: &Run, name: Name, after_answer: bool) {
        let Some(request) = self.requests(name).next_back() else {
            return;
        };
        match &request.decision {
            None if request.status == RequestStatus::Pending => self.write(RequestWithdrawn {
                request: request.id.clone(),
                revision: request.revision,
                reason: WithdrawReason::Provider,
            }),
            // Without an answer, the dispatch itself is reported as refused.
            Some(Decision {
                dispatch: Some(dispatch),
                ..
            }) if after_answer => {
                self.news(run, dispatch.id.clone(), DispatchStatus::Closed, None, None);
            }
            _ => {}
        }
    }
}

/// The IDs of what an adapter calls by names of its own, for one run. Only a session
/// reads them back. To everyone else they are opaque.
///
/// They come from the event that started the run. An event ID is never used again. So
/// these are not either, even if an older copy of the log is put back and the run
/// number comes again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct Names(String);

const FITS: &str = "3 letters, 16 digits and two numbers fit an ID";

impl Names {
    fn new(start: &EventId) -> Self {
        Self(sha256(start.as_str())[..16].to_owned())
    }

    fn turn(&self, name: Name) -> TurnId {
        TurnId::new(format!("trn_{}_{}", self.0, name.0)).expect(FITS)
    }

    fn item(&self, name: Name) -> ItemId {
        ItemId::new(format!("itm_{}_{}", self.0, name.0)).expect(FITS)
    }

    /// A provider can ask again under a name whose request has ended. `nth` counts
    /// from 1.
    fn request(&self, name: Name, nth: usize) -> RequestId {
        RequestId::new(format!("req_{}_{}_{nth}", self.0, name.0)).expect(FITS)
    }

    fn of_turn(&self, turn: &TurnId) -> Option<Name> {
        self.number(turn.as_str().strip_prefix("trn_")?)
    }

    fn of_request(&self, request: &RequestId) -> Option<Name> {
        let (id, _) = request.as_str().rsplit_once('_')?;
        self.number(id.strip_prefix("req_")?)
    }

    fn number(&self, id: &str) -> Option<Name> {
        let number = id.strip_prefix(&self.0)?.strip_prefix('_')?;
        number.parse().ok().map(Name)
    }
}

fn find_turn<'a>(state: &'a State, id: &TurnId) -> Option<&'a Turn> {
    state.turns.iter().rfind(|turn| turn.id == *id)
}

fn find_item<'a>(state: &'a State, id: &ItemId) -> Option<&'a Item> {
    state.items.iter().rfind(|item| item.id == *id)
}

/// What was dispatched under this ID, and what became of it so far.
fn find_dispatch(state: &State, id: &DispatchId) -> Option<(Target, DispatchStatus)> {
    let status = |dispatch: &Option<Dispatch>| {
        let dispatch = dispatch.as_ref().filter(|dispatch| dispatch.id == *id)?;
        Some(dispatch.status)
    };
    let mut messages = state.items.iter().rev();
    let mut requests = state.requests.iter().rev();
    let mut turns = state.turns.iter().rev();
    messages
        .find_map(|item| Some((Target::Item(item.id.clone()), status(&item.dispatch)?)))
        .or_else(|| {
            requests.find_map(|request| {
                let decision = request.decision.as_ref()?;
                Some((
                    Target::Request(request.id.clone()),
                    status(&decision.dispatch)?,
                ))
            })
        })
        .or_else(|| {
            turns.find_map(|turn| {
                let mut interrupts = turn.interrupts.iter();
                let status = interrupts.find_map(|interrupt| status(&interrupt.dispatch))?;
                Some((Target::Turn(turn.id.clone()), status))
            })
        })
}

/// What the run supports from now on.
///
/// A clear answer stays until the adapter gives another. Support that is no longer
/// certain counts as lost, because `unknown` would not block a decision.
fn still_known(
    before: &BTreeMap<String, Support>,
    mut now: BTreeMap<String, Support>,
) -> BTreeMap<String, Support> {
    let is_clear = |support: &Support| matches!(support, Support::Supported | Support::Unsupported);
    // No reader takes a member name that is not ASCII.
    now.retain(|name, _| name.is_ascii());
    for (name, _) in before.iter().filter(|(_, support)| is_clear(support)) {
        if !now.get(name).is_some_and(is_clear) {
            now.insert(name.clone(), Support::Unsupported);
        }
    }
    now
}

/// No reader takes a larger number.
fn in_range(exit_code: Option<i64>) -> Option<i64> {
    exit_code.filter(|code| code.unsigned_abs() <= MAX_INTEGER)
}

/// Why the host ends this request at once. Otherwise the provider would wait for an
/// answer that nobody can give.
fn refusal(state: &State, run: &Run, turn: Option<&TurnId>, ask: &Ask) -> Option<WithdrawReason> {
    let known = turn.filter(|turn| find_turn(state, turn).is_some());
    let over = known.and_then(|turn| project::check_turn(state, turn).err());
    let reason = over.or_else(|| {
        let clear = is_clear(ask).then_some(()).ok_or(Reason::NotAnswerable);
        clear.and_then(|()| project::check_ask(run, ask)).err()
    });
    reason.map(|reason| match reason {
        Reason::Interrupted => WithdrawReason::Interrupted,
        Reason::TurnEnded => WithdrawReason::TurnEnded,
        Reason::ExpandsAccess => WithdrawReason::ExpandsAccess,
        _ => WithdrawReason::NotAnswerable,
    })
}

/// Whether an answer can tell the options or the questions apart.
fn is_clear(ask: &Ask) -> bool {
    let (ids, count): (BTreeSet<&str>, usize) = match ask {
        Ask::Approval { options, .. } => (
            options.iter().map(|option| option.id.as_str()).collect(),
            options.len(),
        ),
        Ask::Question { questions } => (
            questions.iter().map(|q| q.id.as_str()).collect(),
            questions.len(),
        ),
    };
    ids.len() == count
}

/// The option that refuses and does nothing else. It lets the turn go on if the
/// provider has such a one.
fn denial(ask: &Ask) -> Option<&OptionId> {
    let Ask::Approval { options, .. } = ask else {
        return None;
    };
    let once =
        |option: &&ApprovalOption| option.effect == Effect::Deny && option.scope == Scope::Once;
    let denials = options.iter().filter(once).filter(|_| is_clear(ask));
    let mildest = denials.min_by_key(|option| option.ends_turn);
    mildest.map(|option| &option.id)
}

/// Whether the request offered this answer.
fn fits(ask: &Ask, answer: &Answer) -> bool {
    match (ask, answer) {
        (Ask::Approval { .. }, Answer::Option { option }) => project::offered(ask)
            .iter()
            .any(|offered| offered.id == *option),
        (Ask::Question { questions }, Answer::Answers { answers }) => {
            answers.len() == questions.len()
                && questions.iter().all(|question| {
                    let mut given = answers.iter().filter(|a| a.question == question.id);
                    given
                        .next()
                        .is_some_and(|answer| suits(question, &answer.values))
                })
        }
        _ => false,
    }
}

fn suits(question: &Question, values: &[String]) -> bool {
    let distinct: BTreeSet<&String> = values.iter().collect();
    let count_fits = values.len() == 1 || (question.multiple && !values.is_empty());
    count_fits
        && distinct.len() == values.len()
        && values.iter().all(|value| {
            question.options.contains(value) || (question.free_text && !value.trim().is_empty())
        })
}
