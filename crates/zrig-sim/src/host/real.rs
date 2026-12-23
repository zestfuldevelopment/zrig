//! The real session logic in the world of [`host`](super), with a provider that
//! does something plausible, and a model of what each command may do.
//!
//! The model is written from `docs/design/session-protocol.md`, not from the code.
//! It reads nothing but the stored events and what the clients sent.

use zrig_core::{Call, Input as Told, Name, Session, Signal, Step, Task};

use super::*;

/// [`Session`], and the log for the checker.
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Scripted {
    session: Session,
    log: Vec<Event>,
}

impl Driven for Scripted {
    const REAL: bool = true;
}

impl Logic for Scripted {
    type Provider = Provider;
    type Effect = Effect;

    fn new() -> Self {
        Self {
            session: Session::new(),
            log: vec![],
        }
    }

    fn load(saved: &RawValue) -> Result<Self, String> {
        serde_json::from_str(saved.get()).map_err(|e| e.to_string())
    }

    fn save(&self) -> Result<Box<RawValue>, String> {
        serde_json::value::to_raw_value(self).map_err(|e| e.to_string())
    }

    fn state(&self) -> &State {
        self.session.state()
    }

    fn apply(&mut self, event: &Event) {
        self.session.apply(event);
        self.log.push(event.clone());
    }

    fn decide(&self, cause: Cause<Provider>, ids: &mut Ids) -> Decision<Effect> {
        noting(cause, |cause| self.answer(cause, ids))
    }
}

impl Scripted {
    fn answer(&self, cause: Cause<Provider>, ids: &mut Ids) -> Decision<Effect> {
        let told = match cause {
            Cause::Created => Told::Created,
            Cause::Restarted { .. } => Told::Restarted,
            Cause::Admit { actor, label, can } => Told::Admit { actor, label, can },
            Cause::Revoke { actor } => Told::Revoke { actor },
            Cause::Command {
                actor,
                command,
                digest,
            } => Told::Command {
                actor,
                command,
                digest,
            },
            Cause::Tick => return Decision::default(),
            Cause::Provider(Provider::Took(dispatch, status)) => self.took(dispatch, status),
            Cause::Provider(Provider::Acts(roll)) => match self.act(roll) {
                Some(told) => told,
                None => return Decision::default(),
            },
        };
        let live = self.state().run.as_ref();
        let live = live.filter(|run| run.status != RunStatus::Ended);
        let dead = match &told {
            Told::Signal { run, .. } => live.is_none_or(|live| live.id != *run).then_some(*run),
            _ => None,
        };
        let Step {
            events,
            tasks,
            reply,
        } = self.session.decide(told, &mut || ids.text());
        if let (Some(run), false) = (dead, events.is_empty() && tasks.is_empty()) {
            let what = format!("run {run} has ended, and what it says has an effect: {events:?}");
            NOTES.with_borrow_mut(|notes| notes.dead.push(what));
        }
        let effects = tasks.into_iter().map(|task| match task {
            Task::StartRun { run } => Effect::Start(run),
            Task::Dispatch {
                run,
                dispatch,
                call,
            } => Effect::Call(run, dispatch, call),
            other => Effect::Tell(format!("{other:?}")),
        });
        Decision {
            events,
            effects: effects.collect(),
            reply: reply.map(|r| Reply {
                outcome: r.outcome,
                recorded: r.recorded,
            }),
        }
    }

    /// The run that was given this dispatch says what became of it.
    fn took(&self, dispatch: DispatchId, status: DispatchStatus) -> Told {
        let mut intents = self.log.iter().rev().filter_map(|e| match e.decode() {
            Ok(EventBody::DispatchIntended(e)) if e.dispatch == dispatch => Some(e),
            _ => None,
        });
        let intent = intents.next().expect("it was handed over");
        let starts =
            matches!(intent.target, Target::Item(_)) && status == DispatchStatus::Acknowledged;
        let turn = starts.then(|| Name(self.state().turns.len() as u64 + 1));
        let signal = Signal::Dispatch {
            dispatch,
            status,
            detail: None,
            turn,
        };
        Told::Signal {
            run: intent.run,
            signal,
        }
    }

    /// What the provider does next. It numbers turns and items by where they are
    /// in the state, so it needs no table.
    fn act(&self, roll: u64) -> Option<Told> {
        let state = self.state();
        let live = state.run.as_ref().filter(|r| r.status != RunStatus::Ended);
        let Some(run) = live else {
            let label = "fake".into();
            return Some(Told::StartRun { label });
        };
        let (kind, more) = (roll % 24, roll / 24);
        let ready = |more: u64| {
            let support = |n: u64| match more / n % 8 {
                0 => Support::Unsupported,
                1 => Support::Unknown,
                _ => Support::Supported,
            };
            Signal::Ready {
                capabilities: [("interrupt", 1), ("command_approval", 8)]
                    .map(|(name, n)| (name.to_owned(), support(n)))
                    .into(),
                sandbox: Some(if (more / 64).is_multiple_of(4) {
                    Sandbox::Inactive
                } else {
                    Sandbox::Active
                }),
                approver: Some(Approver::User),
                provider: None,
            }
        };
        let last = |of: &dyn Fn(&Turn) -> bool| {
            let at = state.turns.iter().rposition(|t| t.run == run.id && of(t))?;
            Some(Name(at as u64 + 1))
        };
        let active = last(&|t| t.outcome.is_none());
        let next_turn = Name(state.turns.len() as u64 + 1);
        let next_item = Name(state.items.len() as u64 + 1);
        // The session names a request after the run and the name it was given.
        let name_of = |request: &Request| {
            let mut parts = request.id.as_str().rsplit('_');
            parts.nth(1)?.parse().ok().map(Name)
        };
        let since = state.turns.iter().filter(|t| t.run < run.id).count();
        let ours = |r: &&Request| {
            let turn = |t: &Turn| Some(&t.id) == r.turn.as_ref();
            state
                .turns
                .iter()
                .position(turn)
                .is_none_or(|at| at >= since)
        };
        let request = state.requests.iter().rfind(ours).and_then(name_of);
        let signal = if run.status == RunStatus::Starting {
            ready(more)
        } else {
            match kind {
                0 | 1 => Signal::TurnEnded {
                    turn: active?,
                    outcome: [TurnOutcome::Completed, TurnOutcome::Failed][more as usize % 2],
                    detail: None,
                },
                2..=6 => Signal::RequestOpened {
                    request: Name(state.requests.len() as u64 + 1),
                    // Also for a turn that has ended, or for none.
                    turn: match more % 8 {
                        0 => last(&|t| t.outcome.is_some()),
                        1 => None,
                        _ => Some(active?),
                    },
                    item: None,
                    ask: ask(more / 8),
                },
                // It changes what it asks, or asks again under the same name.
                7..=9 => Signal::RequestOpened {
                    request: request?,
                    turn: active,
                    item: None,
                    ask: ask(more),
                },
                10 | 11 => Signal::RequestClosed {
                    request: request?,
                    after_answer: more.is_multiple_of(2),
                },
                12..=14 => Signal::TurnStarted {
                    turn: active.unwrap_or(next_turn),
                },
                15 | 16 => Signal::ItemStarted {
                    item: next_item,
                    turn: active,
                    kind: ItemKind::Tool,
                    text: String::new(),
                    operation: None,
                },
                17 => Signal::ItemOutput {
                    item: Name(more % next_item.0 + 1),
                    text: "x".repeat((more % 90) as usize),
                },
                18 | 19 => Signal::ItemEnded {
                    item: Name(more % next_item.0 + 1),
                    outcome: ItemOutcome::Completed,
                    text: more.is_multiple_of(2).then(|| "done".into()),
                    exit_code: None,
                },
                20 => Signal::Notice {
                    text: "note".into(),
                },
                21 => ready(more),
                22 if more.is_multiple_of(3) => Signal::Ended {
                    reason: RunEnd::Exited,
                    exit_code: Some(1),
                    detail: None,
                },
                // Something that an earlier run said too late.
                _ => {
                    let signal = Signal::TurnStarted { turn: next_turn };
                    let run = run.id - 1;
                    return Some(Told::Signal { run, signal });
                }
            }
        };
        Some(Told::Signal {
            run: run.id,
            signal,
        })
    }
}

fn ask(roll: u64) -> Ask {
    let access = [
        Some(Access::NeverSandboxed),
        Some(Access::NoMarker),
        Some(Access::NoSandbox),
        Some(Access::ProbedCase),
        Some(Access::NoMarker),
        Some(Access::Expands),
        None,
        Some(Access::NoMarker),
    ];
    let option = |id: &str, effect, scope| ApprovalOption {
        id: make!(OptionId, "{id}"),
        label: id.into(),
        effect,
        scope,
        ends_turn: false,
    };
    use zrig_core::proto::Effect::{Allow, Deny};
    let mut options = vec![
        option("allow", Allow, Scope::Once),
        option("always", Allow, Scope::Persistent),
    ];
    if !(roll / 64).is_multiple_of(4) {
        options.push(option("deny", Deny, Scope::Once));
    }
    Ask::Approval {
        operation: Operation::Command {
            command: format!("make {}", roll / 8 % 8),
            directory: None,
        },
        reason: None,
        access: access[roll as usize % 8].clone(),
        options,
    }
}

// ---- what the protocol says ----

struct Running {
    id: u64,
    live: bool,
    ready: bool,
    interrupts: bool,
    approvals: bool,
    sandbox: Option<Sandbox>,
}

struct Turned {
    active: bool,
    interrupts: Vec<DispatchId>,
}

struct Asking {
    revision: u64,
    digest: String,
    ask: Ask,
    turn: Option<TurnId>,
    status: RequestStatus,
}

struct Given {
    status: DispatchStatus,
    /// Only a message can hold up the next one.
    message: bool,
    turn: Option<TurnId>,
}

#[derive(Default)]
pub(super) struct Model {
    run: Option<Running>,
    turns: BTreeMap<TurnId, Turned>,
    requests: BTreeMap<RequestId, Asking>,
    dispatches: BTreeMap<DispatchId, Given>,
    /// Situations that occurred.
    pub seen: Vec<&'static str>,
}

/// What the clients sent and the provider said.
pub(super) struct Outside<'a> {
    pub made: &'a BTreeMap<CommandId, (ActorId, Command)>,
    pub heard: &'a BTreeMap<DispatchId, Vec<DispatchStatus>>,
}

fn check(holds: bool, what: impl FnOnce() -> String) -> Result<(), String> {
    if holds { Ok(()) } else { Err(what()) }
}

impl Model {
    /// The whole log, then a comparison with what every view shows.
    pub fn judge(&mut self, events: &[Event], state: &State, by: &Outside) -> Result<(), String> {
        for commit in events.split_inclusive(|e| e.ends_commit) {
            self.commit(commit, by).map_err(|what| {
                let at = commit[0].cursor.sequence;
                format!("the commit at {at}: {what}")
            })?;
        }
        let items = state.items.iter().filter_map(|i| i.dispatch.as_ref());
        let decisions = state.requests.iter().filter_map(|r| r.decision.as_ref());
        let decisions = decisions.filter_map(|d| d.dispatch.as_ref());
        let interrupts = state.turns.iter().flat_map(|t| &t.interrupts);
        let interrupts = interrupts.filter_map(|i| i.dispatch.as_ref());
        let shown = items.chain(decisions).chain(interrupts);
        let shown: BTreeMap<_, _> = shown.map(|d| (&d.id, d.status)).collect();
        for (id, given) in &self.dispatches {
            let status = given.status;
            let shown = shown.get(id);
            check(shown == Some(&status), || {
                format!("{id} is {status:?} and is shown as {shown:?}")
            })?;
        }
        for request in &state.requests {
            let status = self.requests.get(&request.id).map(|r| r.status);
            check(status == Some(request.status), || {
                format!("{} is {status:?}, shown {:?}", request.id, request.status)
            })?;
        }
        Ok(())
    }

    fn commit(&mut self, commit: &[Event], by: &Outside) -> Result<(), String> {
        let bodies = commit.iter().map(|e| e.decode());
        let bodies: Vec<_> = bodies
            .collect::<Result<_, _>>()
            .map_err(|e| format!("{e:?}"))?;
        if let Some(EventBody::CommandRecorded(recorded)) = bodies.last() {
            self.command(recorded, &bodies, by)?;
        } else {
            let of_a_command = |body: &&EventBody| {
                matches!(
                    body,
                    EventBody::RequestDecided(_)
                        | EventBody::InterruptRequested(_)
                        | EventBody::DispatchIntended(_)
                        | EventBody::CommandRecorded(_)
                )
            };
            let found = bodies.iter().find(of_a_command);
            check(found.is_none(), || format!("{found:?} without its command"))?;
        }
        for (at, body) in bodies.iter().enumerate() {
            if let EventBody::RequestWithdrawn(e) = body {
                // The host gives a reason for one that it opens in the same step.
                // Any other was closed by the provider.
                let opened = bodies[..at]
                    .iter()
                    .any(|b| matches!(b, EventBody::RequestOpened(o) if o.request == e.request));
                let request = self.requests.get(&e.request);
                let expected = match request.and_then(|r| self.blocked(r)) {
                    _ if !opened => WithdrawReason::Provider,
                    Some(Reason::Interrupted) => WithdrawReason::Interrupted,
                    Some(Reason::TurnEnded) => WithdrawReason::TurnEnded,
                    Some(Reason::ExpandsAccess) => WithdrawReason::ExpandsAccess,
                    Some(_) => WithdrawReason::NotAnswerable,
                    None => return Err(format!("{} is withdrawn for nothing", e.request)),
                };
                check(e.reason == expected, || {
                    format!(
                        "{} is withdrawn as {:?}, not {expected:?}",
                        e.request, e.reason
                    )
                })?;
            }
            self.apply(body, by)?;
        }
        // Nobody could answer these, and the provider would wait.
        for body in &bodies {
            let EventBody::RequestOpened(opened) = body else {
                continue;
            };
            let request = &self.requests[&opened.request];
            if request.status == RequestStatus::Pending
                && let Some(reason) = self.blocked(request)
            {
                return Err(format!("{} stays open, though {reason:?}", opened.request));
            }
        }
        Ok(())
    }

    /// Whether the outcome is the one of the contract, and the commit has what goes
    /// with it and nothing else.
    fn command(
        &mut self,
        recorded: &CommandRecorded,
        bodies: &[EventBody],
        by: &Outside,
    ) -> Result<(), String> {
        let id = &recorded.command;
        let Some((actor, made)) = by.made.get(id) else {
            return Err(format!("nobody sent {id}"));
        };
        // Another device used this ID for a message, and only that is left.
        let other = CommandBody::Submit(Submit { text: "go".into() });
        let body = if *actor == recorded.actor {
            &made.body
        } else {
            &other
        };
        let expected = self.outcome(body);
        check(recorded.outcome == expected, || {
            format!("{id} is {:?}, not {expected:?}: {body:?}", recorded.outcome)
        })?;
        self.seen.push(match (&expected, body) {
            (Outcome::Accepted, CommandBody::Submit(_)) => "message accepted",
            (Outcome::Accepted, CommandBody::Decide(_)) => "decision accepted",
            (Outcome::Accepted, _) => "interrupt accepted",
            (Outcome::Rejected { reason }, _) => match reason {
                Reason::NotReady => "rejected: not ready",
                Reason::Busy => "rejected: busy",
                Reason::TurnEnded => "rejected: turn ended",
                Reason::Unsupported => "rejected: unsupported",
                Reason::AlreadyRequested => "rejected: already requested",
                Reason::AlreadyDecided => "rejected: already decided",
                Reason::Withdrawn => "rejected: withdrawn",
                Reason::StaleRevision => "rejected: stale revision",
                Reason::ExpandsAccess => "rejected: expands access",
                Reason::OperationChanged => "rejected: operation changed",
                Reason::InvalidAnswer => "rejected: invalid answer",
                _ => "rejected: another reason",
            },
            _ => "refused and recorded",
        });
        if expected != Outcome::Accepted {
            return check(bodies.len() == 1, || {
                format!("{id} has an effect: {bodies:?}")
            });
        }
        let live = self.run.as_ref().map(|run| run.id);
        let good = match (body, bodies) {
            (
                CommandBody::Submit(sent),
                [
                    EventBody::ItemAdded(item),
                    EventBody::DispatchIntended(intent),
                    _,
                ],
            ) => {
                item.text == sent.text
                    && item.kind == ItemKind::UserMessage
                    && item.by.as_ref() == Some(&recorded.actor)
                    && item.command.as_ref() == Some(id)
                    && intent.target == Target::Item(item.item.clone())
                    && (Some(intent.run), &intent.command) == (live, id)
            }
            (
                CommandBody::Decide(sent),
                [
                    EventBody::RequestDecided(d),
                    EventBody::DispatchIntended(intent),
                    _,
                ],
            ) => {
                d.request == sent.request
                    && d.revision == sent.revision
                    && d.answer == sent.answer
                    && (&d.by, &d.command) == (&recorded.actor, id)
                    && intent.target == Target::Request(d.request.clone())
                    && (Some(intent.run), &intent.command) == (live, id)
            }
            (
                CommandBody::Interrupt(sent),
                [
                    EventBody::InterruptRequested(i),
                    EventBody::DispatchIntended(intent),
                    _,
                ],
            ) => {
                i.turn == sent.turn
                    && (&i.by, &i.command) == (&recorded.actor, id)
                    && intent.target == Target::Turn(i.turn.clone())
                    && (Some(intent.run), &intent.command) == (live, id)
            }
            _ => false,
        };
        check(good, || format!("{id} is {body:?} and has {bodies:?}"))
    }

    /// The table "Order of the checks".
    fn outcome(&self, body: &CommandBody) -> Outcome {
        let ready = self.run.as_ref().is_some_and(|run| run.live && run.ready);
        let reason = match body {
            CommandBody::Submit(_) => {
                let waits = |d: &Given| d.message && d.status == DispatchStatus::Pending;
                let busy =
                    self.turns.values().any(|t| t.active) || self.dispatches.values().any(waits);
                match (ready, busy) {
                    (false, _) => Some(Reason::NotReady),
                    (_, true) => Some(Reason::Busy),
                    _ => None,
                }
            }
            CommandBody::Interrupt(i) => match self.turns.get(&i.turn) {
                None => Some(Reason::UnknownTurn),
                Some(turn) if !turn.active => Some(Reason::TurnEnded),
                _ if !ready => Some(Reason::NotReady),
                _ if !self.run.as_ref().is_some_and(|run| run.interrupts) => {
                    Some(Reason::Unsupported)
                }
                Some(turn) => {
                    let failed = |id: &DispatchId| {
                        matches!(
                            self.dispatches[id].status,
                            DispatchStatus::Refused | DispatchStatus::Unresolved
                        )
                    };
                    let again = turn.interrupts.iter().all(failed);
                    (!again).then_some(Reason::AlreadyRequested)
                }
            },
            CommandBody::Decide(d) => match self.requests.get(&d.request) {
                None => Some(Reason::UnknownRequest),
                Some(request) => match request.status {
                    RequestStatus::Decided => Some(Reason::AlreadyDecided),
                    RequestStatus::Withdrawn => Some(Reason::Withdrawn),
                    _ if request.revision != d.revision => Some(Reason::StaleRevision),
                    _ => self.blocked(request).or_else(|| {
                        let answer = match &d.answer {
                            Answer::Option { option } => option.as_str(),
                            _ => "",
                        };
                        if request.digest != d.digest {
                            Some(Reason::OperationChanged)
                        } else if !offers(&request.ask, answer) {
                            Some(Reason::InvalidAnswer)
                        } else {
                            None
                        }
                    }),
                },
            },
            CommandBody::Other(_) => Some(Reason::UnknownCommand),
        };
        reason.map_or(Outcome::Accepted, |reason| Outcome::Rejected { reason })
    }

    /// Why nobody can answer this pending request now.
    fn blocked(&self, request: &Asking) -> Option<Reason> {
        if let Some(turn) = request.turn.as_ref().map(|t| &self.turns[t]) {
            let refused = |id: &DispatchId| self.dispatches[id].status == DispatchStatus::Refused;
            if !turn.interrupts.iter().all(refused) {
                return Some(Reason::Interrupted);
            }
            if !turn.active {
                return Some(Reason::TurnEnded);
            }
        }
        let Some(run) = self.run.as_ref().filter(|run| run.live && run.ready) else {
            return Some(Reason::NotReady);
        };
        if !run.approvals {
            return Some(Reason::Unsupported);
        }
        let Ask::Approval { access, .. } = &request.ask else {
            return Some(Reason::NotAnswerable);
        };
        let inactive = run.sandbox == Some(Sandbox::Inactive);
        // The table of the bases that count.
        let within = match access {
            Some(Access::NeverSandboxed) => true,
            Some(Access::NoSandbox) => inactive,
            Some(Access::NoMarker) => !inactive,
            Some(Access::ProbedCase) => run.sandbox == Some(Sandbox::Active),
            _ => false,
        };
        (!within).then_some(Reason::ExpandsAccess)
    }

    fn apply(&mut self, body: &EventBody, by: &Outside) -> Result<(), String> {
        match body {
            EventBody::RunStarting(e) => {
                check(self.run.as_ref().is_none_or(|run| !run.live), || {
                    format!("run {} starts next to a live one", e.run)
                })?;
                self.run = Some(Running {
                    id: e.run,
                    live: true,
                    ready: false,
                    interrupts: false,
                    approvals: true,
                    sandbox: None,
                });
            }
            EventBody::RunReady(e) => {
                let run = self.run.as_mut().filter(|run| run.live && run.id == e.run);
                let run = run.ok_or("a run is ready that is not live")?;
                let support = |name: &str| e.capabilities.get(name);
                run.ready = true;
                run.interrupts = support("interrupt") == Some(&Support::Supported);
                run.approvals = support("command_approval") != Some(&Support::Unsupported);
                run.sandbox = e.sandbox.clone();
            }
            EventBody::RunEnded(e) => {
                let run = self.run.as_mut().filter(|run| run.live && run.id == e.run);
                run.ok_or("a run ends that is not live")?.live = false;
                let turns = &self.turns;
                for given in self.dispatches.values_mut() {
                    let doubt = given.turn.as_ref().is_none_or(|t| turns[t].active);
                    if given.status == DispatchStatus::Pending
                        || (given.status == DispatchStatus::Sent && doubt)
                    {
                        given.status = DispatchStatus::Unresolved;
                        self.seen.push("dispatch left in doubt");
                    }
                }
                self.turns.values_mut().for_each(|turn| turn.active = false);
                self.withdraw(|_| true);
            }
            EventBody::TurnStarted(e) => {
                let run = self.run.as_ref().filter(|run| run.live && run.id == e.run);
                check(run.is_some(), || format!("{} in a dead run", e.turn))?;
                let turn = Turned {
                    active: true,
                    interrupts: vec![],
                };
                let twice = self.turns.insert(e.turn.clone(), turn).is_some();
                check(!twice, || format!("{} starts twice", e.turn))?;
            }
            EventBody::TurnEnded(e) => {
                let turn = self.turns.get_mut(&e.turn).filter(|turn| turn.active);
                turn.ok_or("a turn ends that is not active")?.active = false;
                self.withdraw(|request| request.turn.as_ref() == Some(&e.turn));
            }
            EventBody::InterruptRequested(e) => {
                self.withdraw(|request| request.turn.as_ref() == Some(&e.turn));
            }
            EventBody::RequestOpened(e) => {
                let before = self.requests.get(&e.request);
                let next = match before {
                    None => 1,
                    Some(open) if open.status == RequestStatus::Pending => open.revision + 1,
                    Some(_) => return Err(format!("{} is opened again", e.request)),
                };
                if next > 1 {
                    self.seen.push("request changed while it was open");
                }
                check(e.revision == next, || format!("{} skips one", e.request))?;
                check(e.digest == zrig_core::digest(&e.ask), || {
                    format!("{} has the digest of something else", e.request)
                })?;
                let request = Asking {
                    revision: e.revision,
                    digest: e.digest.clone(),
                    ask: e.ask.clone(),
                    turn: e.turn.clone(),
                    status: RequestStatus::Pending,
                };
                self.requests.insert(e.request.clone(), request);
            }
            EventBody::RequestDecided(e) => {
                let request = self.requests.get_mut(&e.request);
                request.ok_or("a decision on nothing")?.status = RequestStatus::Decided;
            }
            EventBody::RequestWithdrawn(e) => {
                let request = self.requests.get_mut(&e.request);
                let request = request.filter(|r| r.status == RequestStatus::Pending);
                request.ok_or("nothing to withdraw")?.status = RequestStatus::Withdrawn;
            }
            EventBody::DispatchIntended(e) => {
                let turn = match &e.target {
                    Target::Request(id) => self.requests[id].turn.clone(),
                    Target::Turn(id) => Some(id.clone()),
                    Target::Item(_) => None,
                };
                if let Target::Turn(id) = &e.target {
                    let turn = self.turns.get_mut(id).ok_or("an unknown turn")?;
                    turn.interrupts.push(e.dispatch.clone());
                }
                let given = Given {
                    status: DispatchStatus::Pending,
                    message: matches!(e.target, Target::Item(_)),
                    turn,
                };
                self.dispatches.insert(e.dispatch.clone(), given);
            }
            EventBody::DispatchUpdated(e) => {
                use DispatchStatus::*;
                let id = &e.dispatch;
                let given = self.dispatches.get_mut(id).ok_or("news about nothing")?;
                let (from, to) = (given.status, e.status);
                let may = match from {
                    Pending => to != Pending,
                    Sent => matches!(to, Closed | Acknowledged | Refused | Unresolved),
                    Closed => matches!(to, Acknowledged | Refused),
                    Acknowledged | Refused => false,
                    Unresolved => matches!(to, Closed | Acknowledged | Refused),
                };
                check(may, || format!("{id} goes from {from:?} to {to:?}"))?;
                // The provider closes a request, not a dispatch.
                let heard = by.heard.get(id);
                let said = to == Closed || heard.is_some_and(|said| said.contains(&to));
                check(said, || format!("nobody said that {id} is {to:?}"))?;
                given.status = to;
                if e.turn.is_some() {
                    given.turn.clone_from(&e.turn);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn withdraw(&mut self, which: impl Fn(&Asking) -> bool) {
        for request in self.requests.values_mut() {
            if request.status == RequestStatus::Pending && which(request) {
                request.status = RequestStatus::Withdrawn;
                self.seen.push("request ended with its turn or run");
            }
        }
    }
}

/// Whether a person may choose this. A grant for longer than the session is never
/// offered.
fn offers(ask: &Ask, answer: &str) -> bool {
    let Ask::Approval { options, .. } = ask else {
        return false;
    };
    let mut options = options.iter().filter(|o| o.scope != Scope::Persistent);
    options.any(|o| o.id.as_str() == answer)
}

/// Whether the provider is asked for what the person sent, in the version that they
/// saw.
pub(super) fn carries(call: &Call, body: &CommandBody) -> bool {
    match (call, body) {
        (Call::Submit { text }, CommandBody::Submit(sent)) => *text == sent.text,
        (Call::Answer { request, answer }, CommandBody::Decide(sent)) => {
            (&request.digest, answer) == (&sent.digest, &sent.answer)
        }
        (Call::Interrupt { .. }, CommandBody::Interrupt(_)) => true,
        _ => false,
    }
}
