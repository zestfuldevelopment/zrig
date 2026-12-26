//! The real session logic in the world of [`host`](super), and a model of what each
//! command may do.
//!
//! The model is written from `docs/design/session-protocol.md`, not from the code.
//! It reads nothing but the stored events and what the clients sent.

use zrig_core::{Call, Session, Start, Sum, Task, total_usage};
use zrig_host::logic::Run;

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
    /// Whether the log says of the latest run that its provider was asked to go on with its
    /// session, and that it does. `more` comes after the log.
    fn goes_on(&self, more: &[EventBody]) -> (bool, bool) {
        let log = self
            .log
            .iter()
            .rev()
            .filter_map(|event| event.decode().ok());
        let mut confirmed = None;
        for body in more.iter().rev().cloned().chain(log) {
            match body {
                EventBody::RunReady(e) => confirmed = confirmed.or(Some(e.continues)),
                EventBody::RunStarting(e) => return (e.continues, confirmed == Some(true)),
                _ => {}
            }
        }
        (false, false)
    }

    fn answer(&self, cause: Cause<Provider>, ids: &mut Ids) -> Decision<Effect> {
        let cause = match cause {
            Cause::Created => Cause::Created,
            Cause::Restarted { lost_from } => Cause::Restarted { lost_from },
            Cause::Admit { actor, label, can } => Cause::Admit { actor, label, can },
            Cause::Revoke { actor } => Cause::Revoke { actor },
            Cause::Command {
                actor,
                command,
                digest,
            } => Cause::Command {
                actor,
                command,
                digest,
            },
            Cause::Tick => Cause::Tick,
            Cause::Provider(Provider::StartRun(start)) => Cause::Provider(Run::Start(start)),
            Cause::Provider(Provider::Says(run, signal)) => {
                Cause::Provider(Run::Signal { run, signal })
            }
            // Only the stand-in decides by itself what its provider does.
            Cause::Provider(_) => return Decision::default(),
        };
        let live = self.state().run.as_ref();
        let live = live.filter(|run| run.status != RunStatus::Ended);
        let dead = match &cause {
            Cause::Provider(Run::Signal { run, .. }) => {
                live.is_none_or(|live| live.id != *run).then_some(*run)
            }
            _ => None,
        };
        let start = match &cause {
            Cause::Provider(Run::Start(start)) if live.is_none() => Some(start.clone()),
            _ => None,
        };
        // RIG-SES-003: it confirms only what it was asked for.
        let goes_on = match &cause {
            Cause::Provider(Run::Signal {
                signal: Signal::Ready { continues, .. },
                ..
            }) if dead.is_none() => {
                let (asked, _) = self.goes_on(&[]);
                Some((asked, asked && *continues))
            }
            _ => None,
        };
        let limit = match &cause {
            Cause::Provider(Run::Signal {
                signal: Signal::Limit { resets_at, .. },
                ..
            }) if dead.is_none() => Some(*resets_at),
            _ => None,
        };
        // RIG-CMD-003: nobody waits for one that was refused, so the log says nothing.
        if let Cause::Provider(Run::Signal {
            signal: Signal::InterruptDelayed { dispatch },
            ..
        }) = &cause
        {
            let turns = self.state().turns.iter();
            let mut attempts = turns
                .filter(|turn| turn.outcome.is_none())
                .flat_map(|turn| &turn.interrupts);
            let is_refused = attempts.any(|attempt| {
                let of_it = attempt.dispatch.as_ref().filter(|d| d.id == *dispatch);
                !attempt.delayed && of_it.is_some_and(|d| d.status == DispatchStatus::Refused)
            });
            if is_refused && dead.is_none() {
                let what = "interrupt refused before its time was over";
                NOTES.with_borrow_mut(|notes| notes.seen.push(what));
            }
        }
        let Decision {
            events,
            effects,
            reply,
        } = Logic::decide(&self.session, cause, ids);
        if let (Some(run), false) = (dead, events.is_empty() && effects.is_empty()) {
            let what = format!("run {run} has ended, and what it says has an effect: {events:?}");
            NOTES.with_borrow_mut(|notes| notes.wrong.push(what));
        }
        let logged = events.iter().find_map(|event| match event {
            EventBody::RunStarting(e) => Some(Start {
                label: e.label.clone(),
                directory: e.directory.clone(),
                mode: e.mode.clone(),
                continues: e.continues,
            }),
            _ => None,
        });
        if logged != start {
            let what = format!("started as {start:?}, logged as {logged:?}");
            NOTES.with_borrow_mut(|notes| notes.wrong.push(what));
        }
        let logged = events.iter().find_map(|event| match event {
            EventBody::ItemAdded(e) if e.kind == ItemKind::Limit => Some(e.resets_at),
            _ => None,
        });
        if logged != limit {
            let what = format!("a limit until {limit:?}, logged as {logged:?}");
            NOTES.with_borrow_mut(|notes| notes.wrong.push(what));
        }
        let logged = self.goes_on(&events);
        if let Some(expected) = goes_on.filter(|expected| *expected != logged) {
            let what = format!("asked to go on, and confirmed: {expected:?}, logged as {logged:?}");
            NOTES.with_borrow_mut(|notes| notes.wrong.push(what));
        }
        NOTES.with_borrow_mut(|notes| {
            for event in &events {
                match event {
                    EventBody::RequestOpened(e) => {
                        notes.shown.push((e.request.clone(), e.revision));
                    }
                    EventBody::TurnStarted(e) => notes.turns.push(e.turn.clone()),
                    EventBody::ItemEnded(e) => notes.ends.push((e.item.clone(), Ending::of(e))),
                    // The provider has no name for a remark or a message.
                    EventBody::ItemAdded(e)
                        if !is_remark(&e.kind) && e.kind != ItemKind::UserMessage =>
                    {
                        notes.items.push(e.item.clone());
                    }
                    _ => {}
                }
            }
        });
        let effects = effects.into_iter().map(|task| match task {
            Task::StartRun { run, .. } => Effect::Start(run),
            Task::Dispatch {
                run,
                dispatch,
                call,
            } => Effect::Call(run, dispatch, call),
            other => Effect::Tell(other),
        });
        Decision {
            events,
            effects: effects.collect(),
            reply,
        }
    }
}

// ---- what the protocol says ----

struct Running {
    id: u64,
    live: bool,
    ready: bool,
    /// What it says about interrupts. Only a clear no rules one out, and only a clear
    /// yes promises that one works.
    interrupts: Option<Support>,
    approvals: bool,
    sandbox: Option<Sandbox>,
    directory: Option<String>,
    mode: Option<RunMode>,
    /// Whether the provider has confirmed that it goes on with its session, if it was
    /// asked to.
    goes_on: Option<bool>,
}

struct Turned {
    active: bool,
    /// Its run ended before it did.
    lost: bool,
    interrupts: Vec<DispatchId>,
    used: Option<Usage>,
}

struct Asking {
    revision: u64,
    digest: String,
    ask: Ask,
    turn: Option<TurnId>,
    item: Option<ItemId>,
    status: RequestStatus,
}

struct Given {
    status: DispatchStatus,
    target: Target,
    turn: Option<TurnId>,
    /// The host has said that the turn goes on.
    late: bool,
}

impl Given {
    /// Nothing more can come of it, as far as the provider has said.
    fn failed(&self) -> bool {
        use DispatchStatus::{Refused, Unresolved};
        matches!(self.status, Refused | Unresolved)
    }
}

#[derive(Default)]
pub(super) struct Model {
    run: Option<Running>,
    turns: BTreeMap<TurnId, Turned>,
    requests: BTreeMap<RequestId, Asking>,
    dispatches: BTreeMap<DispatchId, Given>,
    /// Which version of the provider's request each revision is.
    versions: BTreeSet<(u64, Name, u64)>,
    turn_names: Names<TurnId>,
    item_names: Names<ItemId>,
    /// The provider's own session, as a number that goes up with each new one.
    own: u64,
    /// The conversation: each entry and request, with the session and the run it came in.
    said: BTreeMap<String, (u64, u64)>,
    /// There is a notice, which is no part of it.
    noticed: bool,
    /// There is a limit, which is no part of it either.
    limited: bool,
    /// Some of the log is gone.
    history_lost: bool,
    /// The provider's own, and how each ended.
    items: BTreeMap<ItemId, Option<Ending>>,
    /// Situations that occurred.
    pub seen: Vec<&'static str>,
}

/// How an item ended.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Ending {
    pub outcome: ItemOutcome,
    pub stopped_by: Option<StoppedBy>,
    pub exit_code: Option<i64>,
}

impl Ending {
    fn of(e: &ItemEnded) -> Self {
        Self {
            outcome: e.outcome.clone(),
            stopped_by: e.stopped_by.clone(),
            exit_code: e.exit_code,
        }
    }

    fn name(&self) -> &'static str {
        match (&self.outcome, &self.stopped_by) {
            (ItemOutcome::Completed, _) => "item completed",
            (ItemOutcome::Failed, _) => "item failed",
            (ItemOutcome::Cancelled, None) => "item cancelled",
            (ItemOutcome::Cancelled, Some(StoppedBy::Person)) => "item cancelled by a person",
            (ItemOutcome::Cancelled, Some(StoppedBy::TimeLimit)) => {
                "item cancelled by a time limit"
            }
            (ItemOutcome::Cancelled, Some(_)) => "item cancelled by something unknown",
            (ItemOutcome::NotRun, None) => "item not run",
            (ItemOutcome::NotRun, Some(_)) => "item cancelled before it started",
            (ItemOutcome::Ended, _) => "item ended somehow",
            (ItemOutcome::Unresolved, _) => "item unresolved",
            (ItemOutcome::Other(_), _) => "item ended in a new way",
        }
    }
}

/// What the provider asked, as it said it. `start` tells one process from another.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Offer {
    pub start: u64,
    pub run: u64,
    pub asked: Asked,
    pub ask: Ask,
    pub turn: Option<Name>,
    pub item: Option<Name>,
}

impl Offer {
    pub fn of(start: u64, run: u64, signal: &Signal) -> Option<Self> {
        let Signal::RequestOpened {
            request,
            turn,
            item,
            ask,
        } = signal
        else {
            return None;
        };
        Some(Self {
            start,
            run,
            asked: *request,
            ask: ask.clone(),
            turn: *turn,
            item: *item,
        })
    }
}

/// IDs in the log and what the provider calls them. Each has exactly one of the other.
struct Names<K>(BTreeMap<K, (u64, Name)>, BTreeMap<(u64, Name), K>);

impl<K> Default for Names<K> {
    fn default() -> Self {
        Self(BTreeMap::new(), BTreeMap::new())
    }
}

impl<K: Ord + Clone + std::fmt::Display> Names<K> {
    fn bind(&mut self, id: &K, name: (u64, Name)) -> Result<(), String> {
        let known = *self.0.entry(id.clone()).or_insert(name);
        let back = self.1.entry(name).or_insert_with(|| id.clone());
        check(known == name && back == id, || {
            format!("{id} stands for {known:?}, and {name:?} is shown as {back}")
        })
    }

    /// What a request is about, if anything.
    fn same(&mut self, start: u64, id: Option<&K>, name: Option<Name>) -> Result<(), String> {
        match (id, name) {
            (None, None) => Ok(()),
            (Some(id), Some(name)) => self.bind(id, (start, name)),
            (id, name) => {
                let id = id.map(ToString::to_string);
                Err(format!("{id:?} is shown for {name:?}"))
            }
        }
    }
}

/// What the clients sent and the provider said.
pub(super) struct Outside<'a> {
    pub made: &'a BTreeMap<CommandId, (ActorId, Command)>,
    pub heard: &'a BTreeMap<DispatchId, Vec<DispatchStatus>>,
    /// Interrupts that took longer than the host allows.
    pub late: &'a BTreeSet<DispatchId>,
    pub shown: &'a BTreeMap<(RequestId, u64), Offer>,
    pub turns: &'a BTreeMap<TurnId, (u64, Name)>,
    pub items: &'a BTreeMap<ItemId, (u64, Name)>,
    /// What the provider said that each turn had used, one after the other.
    pub used: &'a BTreeMap<(u64, Name), Vec<Usage>>,
    pub ends: &'a BTreeMap<ItemId, Ending>,
}

/// What is said about the session at a place in it, and to nobody. No provider has it in
/// its conversation.
fn is_remark(kind: &ItemKind) -> bool {
    matches!(kind, ItemKind::Notice | ItemKind::Limit)
}

/// How the contract has it in the log. No reader takes a larger number than the largest,
/// so that one stands for more.
pub(super) fn written(said: Usage) -> Usage {
    let numbers = [
        said.input_tokens,
        said.cached_input_tokens,
        said.output_tokens,
        said.estimated_cost_usd_micros,
    ];
    let too_large = numbers.iter().any(|n| n.is_some_and(|n| n > MAX_INTEGER));
    let [input, cached, output, cost] = numbers.map(|n| n.map(|n| n.min(MAX_INTEGER)));
    Usage {
        input_tokens: input,
        cached_input_tokens: cached,
        output_tokens: output,
        estimated_cost_usd_micros: cost,
        partial: said.partial || too_large,
    }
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
        for attempt in state.turns.iter().flat_map(|t| &t.interrupts) {
            let id = attempt.dispatch.as_ref().map(|d| &d.id);
            let given = id.and_then(|id| self.dispatches.get(id));
            check(given.map(|d| d.late) == Some(attempt.delayed), || {
                format!("{attempt:?} is not shown as the host said")
            })?;
        }
        for (id, ending) in &self.items {
            let shown = state.items.iter().find(|item| item.id == *id);
            let shown = shown.map(|item| {
                item.outcome.clone().map(|outcome| Ending {
                    outcome,
                    stopped_by: item.stopped_by.clone(),
                    exit_code: item.exit_code,
                })
            });
            check(shown.as_ref() == Some(ending), || {
                format!("{id} ended as {ending:?} and is shown as {shown:?}")
            })?;
        }
        let shown = state.run.as_ref();
        let shown = shown.and_then(|run| run.capabilities.get("interrupt"));
        let said = self.run.as_ref().and_then(|run| run.interrupts.as_ref());
        check(shown == said, || {
            format!("interrupts are {said:?}, and are shown as {shown:?}")
        })?;
        for request in &state.requests {
            let known = self.requests.get(&request.id);
            let status = known.map(|r| r.status);
            check(status == Some(request.status), || {
                format!("{} is {status:?}, shown {:?}", request.id, request.status)
            })?;
            let same = known.is_some_and(|known| {
                (known.revision, &known.digest) == (request.revision, &request.digest)
                    && known.ask == request.ask
                    && (&known.turn, &known.item) == (&request.turn, &request.item)
            });
            check(same, || format!("{} is shown as {request:?}", request.id))?;
        }
        self.used(state)?;
        self.known(state)
    }

    /// RIG-COST-001: each turn shows what was said last about what it has used, and the sum
    /// over all turns says for each number whether anything can be missing.
    fn used(&mut self, state: &State) -> Result<(), String> {
        for turn in &state.turns {
            let used = self.turns.get(&turn.id).and_then(|known| known.used);
            check(used == turn.usage, || {
                format!("{} has used {used:?}, shown {:?}", turn.id, turn.usage)
            })?;
        }
        let (lost, at) = (self.history_lost, state.history_lost);
        check(lost == at.is_some(), || {
            format!("history was lost: {lost}, shown at {at:?}")
        })?;
        let turns: Vec<_> = self.turns.values().collect();
        let sum = |number: fn(&Usage) -> Option<u64>| {
            let numbers = turns.iter().filter_map(|t| number(&t.used?));
            let sum = numbers.map(u128::from).reduce(|a, b| a + b)?;
            let is_missing = |t: &&Turned| {
                let used = t.used.unwrap_or_default();
                t.lost || used.partial || (!t.active && number(&used).is_none())
            };
            let too_large = sum > u128::from(MAX_INTEGER);
            Some(Sum {
                value: if too_large { MAX_INTEGER } else { sum as u64 },
                whole: !lost && !too_large && !turns.iter().any(is_missing),
            })
        };
        // Nobody can tell before a turn has ended.
        let expected = turns.iter().any(|t| !t.active).then(|| {
            [
                sum(|used| used.input_tokens),
                sum(|used| used.cached_input_tokens),
                sum(|used| used.output_tokens),
                sum(|used| used.estimated_cost_usd_micros),
            ]
        });
        let shown = total_usage(state).map(|total| {
            [
                total.input_tokens,
                total.cached_input_tokens,
                total.output_tokens,
                total.estimated_cost_usd_micros,
            ]
        });
        check(shown == expected, || {
            format!("all turns have used {expected:?}, shown as {shown:?}")
        })?;
        for sum in expected.into_iter().flatten().flatten() {
            self.seen.push(match sum.whole {
                true => "sum of what the turns used is whole",
                false => "sum of what the turns used is not whole",
            });
        }
        Ok(())
    }

    /// RIG-SES-003, RIG-REN-001: from the places that the state names, a view can tell for
    /// each part of the conversation whether the provider knows it. RIG-AUTH-003: the mode
    /// is the one that the run began with, and so is the folder.
    fn known(&self, state: &State) -> Result<(), String> {
        let shown = state.run.as_ref().map(|run| (&run.directory, &run.mode));
        let began = self.run.as_ref().map(|run| (&run.directory, &run.mode));
        check(shown == began, || {
            format!("the run began with {began:?}, shown as {shown:?}")
        })?;
        let shown = state.run.as_ref().and_then(|run| run.continues);
        let (now, goes_on) = self
            .run
            .as_ref()
            .map_or((0, None), |run| (run.id, run.goes_on));
        check(shown.map(|c| c.confirmed) == goes_on, || {
            format!("run {now} goes on: {goes_on:?}, shown as {shown:?}")
        })?;
        let items = state.items.iter().filter(|i| !is_remark(&i.kind));
        let items = items.map(|i| (i.id.to_string(), i.sequence));
        let requests = state.requests.iter();
        let requests = requests.map(|r| (r.id.to_string(), r.sequence));
        for (id, sequence) in items.chain(requests) {
            let (own, run) = self.said.get(&id).ok_or("an entry from nowhere")?;
            let is_known = state.fresh_start.is_none_or(|at| at < sequence);
            check(is_known == (*own == self.own), || {
                let at = state.fresh_start;
                format!(
                    "{id} at {sequence} is from session {own} of {}: {at:?}",
                    self.own
                )
            })?;
            let is_new = shown.is_none_or(|c| c.since < sequence);
            check(shown.is_none() || is_new == (*run == now), || {
                format!("{id} at {sequence} is from run {run} of {now}: {shown:?}")
            })?;
        }
        let anew = self.said.values().any(|(own, _)| *own != self.own);
        check(state.fresh_start.is_some() == anew, || {
            format!(
                "a new start at {:?}, with nothing above it",
                state.fresh_start
            )
        })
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
                if expected == WithdrawReason::NotAnswerable {
                    if request.is_some_and(|r| repeats(&r.ask)) {
                        self.seen.push("request with a repeated option withdrawn");
                    }
                    if request.is_some_and(|r| repeats_a_grant(&r.ask)) {
                        self.seen
                            .push("request with two grants of one ID withdrawn");
                    }
                }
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
            (Outcome::Accepted, _) if self.unchecked() => "interrupt accepted, though unchecked",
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

    /// Nobody has seen an interrupt work in this run.
    fn unchecked(&self) -> bool {
        let run = self.run.as_ref();
        run.is_none_or(|run| run.interrupts != Some(Support::Supported))
    }

    /// The table "Order of the checks".
    fn outcome(&self, body: &CommandBody) -> Outcome {
        let ready = self.run.as_ref().is_some_and(|run| run.live && run.ready);
        let interrupts = self.run.as_ref().and_then(|run| run.interrupts.as_ref());
        let reason = match body {
            CommandBody::Submit(_) => {
                // Only a message can hold up the next one.
                let waits = |d: &Given| {
                    matches!(d.target, Target::Item(_)) && d.status == DispatchStatus::Pending
                };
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
                _ if interrupts == Some(&Support::Unsupported) => Some(Reason::Unsupported),
                Some(turn) => {
                    let mut earlier = turn.interrupts.iter().map(|id| &self.dispatches[id]);
                    let again = earlier.all(|given| given.late || given.failed());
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
        if repeats(&request.ask) {
            return Some(Reason::NotAnswerable);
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
                    interrupts: None,
                    approvals: true,
                    sandbox: None,
                    directory: e.directory.clone(),
                    mode: e.mode.clone(),
                    goes_on: e.continues.then_some(false),
                });
                if !e.continues {
                    self.own += 1;
                    if !self.said.is_empty() {
                        self.seen.push("run started anew below a conversation");
                    } else if self.noticed && !self.limited {
                        self.seen
                            .push("run started anew below nothing but a notice");
                    } else if self.limited && !self.noticed {
                        self.seen.push("run started anew below nothing but a limit");
                    }
                }
            }
            EventBody::RunReady(e) => {
                let run = self.run.as_mut().filter(|run| run.live && run.id == e.run);
                let run = run.ok_or("a run is ready that is not live")?;
                let support = |name: &str| e.capabilities.get(name);
                run.ready = true;
                run.interrupts = support("interrupt").cloned();
                run.approvals = support("command_approval") != Some(&Support::Unsupported);
                run.sandbox = e.sandbox.clone();
                check(run.goes_on.is_some() || !e.continues, || {
                    format!("run {} confirms what nobody asked it for", e.run)
                })?;
                run.goes_on = run.goes_on.map(|_| e.continues);
                if e.continues {
                    self.seen.push("run goes on with its session");
                }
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
                for turn in self.turns.values_mut() {
                    turn.lost |= std::mem::take(&mut turn.active);
                }
                for ending in self.items.values_mut().filter(|it| it.is_none()) {
                    *ending = Some(Ending {
                        outcome: ItemOutcome::Unresolved,
                        stopped_by: None,
                        exit_code: None,
                    });
                    self.seen.push("item still open at the end of its run");
                }
                self.withdraw(|_| true);
            }
            EventBody::TurnStarted(e) => {
                let run = self.run.as_ref().filter(|run| run.live && run.id == e.run);
                check(run.is_some(), || format!("{} in a dead run", e.turn))?;
                let turn = Turned {
                    active: true,
                    lost: false,
                    interrupts: vec![],
                    used: None,
                };
                let name = by.turns.get(&e.turn).ok_or("a turn that nobody began")?;
                self.turn_names.bind(&e.turn, *name)?;
                let twice = self.turns.insert(e.turn.clone(), turn).is_some();
                check(!twice, || format!("{} starts twice", e.turn))?;
            }
            EventBody::TurnEnded(e) => {
                let turn = self.turns.get_mut(&e.turn).filter(|turn| turn.active);
                let turn = turn.ok_or("a turn ends that is not active")?;
                turn.active = false;
                turn.lost = e.outcome == TurnOutcome::Lost;
                self.withdraw(|request| request.turn.as_ref() == Some(&e.turn));
            }
            EventBody::UsageReported(e) => {
                let turn = self.turns.get_mut(&e.turn);
                let turn = turn.ok_or("an unknown turn has used something")?;
                let said = by.turns.get(&e.turn).and_then(|name| by.used.get(name));
                check(said.is_some_and(|said| said.contains(&e.usage)), || {
                    format!("nobody said that {} has used {:?}", e.turn, e.usage)
                })?;
                check(turn.used != Some(e.usage), || {
                    format!("{} has used the same as before", e.turn)
                })?;
                turn.used = Some(e.usage);
                if !turn.active {
                    self.seen.push("usage reported after the end of its turn");
                }
            }
            EventBody::HistoryLost(_) => self.history_lost = true,
            EventBody::InterruptRequested(e) => {
                let turn = self.turns.get(&e.turn).ok_or("an unknown turn")?;
                let mut earlier = turn.interrupts.iter().map(|id| &self.dispatches[id]);
                if earlier.any(|given| given.late && !given.failed()) {
                    self.seen.push("interrupt accepted while the turn goes on");
                }
                self.withdraw(|request| request.turn.as_ref() == Some(&e.turn));
            }
            EventBody::InterruptDelayed(e) => {
                let id = &e.dispatch;
                check(by.late.contains(id), || format!("{id} did not take long"))?;
                check(self.turns.get(&e.turn).is_some_and(|t| t.active), || {
                    format!("{id} takes long, and {} has ended", e.turn)
                })?;
                let given = self.dispatches.get_mut(id).ok_or("news about nothing")?;
                check(given.target == Target::Turn(e.turn.clone()), || {
                    format!("{id} is for {:?}, not {}", given.target, e.turn)
                })?;
                check(given.status != DispatchStatus::Refused, || {
                    format!("{id} was refused, and people wait for it")
                })?;
                let once = !std::mem::replace(&mut given.late, true);
                check(once, || format!("{id} takes long twice"))?;
                self.seen.push(match given.status {
                    DispatchStatus::Acknowledged => "turn goes on after a confirmed interrupt",
                    _ => "turn goes on after an interrupt",
                });
            }
            EventBody::ItemAdded(e) => {
                match e.kind {
                    ItemKind::Notice => self.noticed = true,
                    ItemKind::Limit => self.limited = true,
                    _ => self.say(e.item.to_string()),
                }
                if e.kind == ItemKind::Limit {
                    self.seen.push("provider reached a limit");
                }
                if let Some(name) = by.items.get(&e.item) {
                    self.item_names.bind(&e.item, *name)?;
                    self.items.insert(e.item.clone(), None);
                }
            }
            EventBody::ItemEnded(e) => {
                let item = self.items.get_mut(&e.item);
                let item = item.ok_or("an item ends that nobody began")?;
                check(item.is_none(), || format!("{} ends twice", e.item))?;
                let (ending, said) = (Ending::of(e), by.ends.get(&e.item));
                check(said == Some(&ending), || {
                    format!("{} ends as {ending:?}, and said was {said:?}", e.item)
                })?;
                self.seen.push(ending.name());
                *item = Some(ending);
            }
            EventBody::RequestOpened(e) => {
                let what =
                    |what: String| format!("revision {} of {}: {what}", e.revision, e.request);
                let offer = by.shown.get(&(e.request.clone(), e.revision));
                let offer = offer.ok_or_else(|| what("nobody asked".into()))?;
                let version = (offer.start, offer.asked.name, offer.asked.version);
                check(self.versions.insert(version), || {
                    what(format!("{:?} is shown twice", offer.asked))
                })?;
                check(e.ask == offer.ask, || {
                    what(format!("{:?}, but asked was {:?}", e.ask, offer.ask))
                })?;
                let (turn, item) = (e.turn.as_ref(), e.item.as_ref());
                let turn = self.turn_names.same(offer.start, turn, offer.turn);
                let item = self.item_names.same(offer.start, item, offer.item);
                turn.and(item).map_err(what)?;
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
                    item: e.item.clone(),
                    status: RequestStatus::Pending,
                };
                self.requests.insert(e.request.clone(), request);
                self.say(e.request.to_string());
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
                    target: e.target.clone(),
                    turn,
                    late: false,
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
                check(given.target == e.target, || {
                    format!("{id} is for {:?}, not {:?}", given.target, e.target)
                })?;
                check(may, || format!("{id} goes from {from:?} to {to:?}"))?;
                // `Closed` is said of the request that this dispatch answered.
                let heard = by.heard.get(id);
                let said = heard.is_some_and(|said| said.contains(&to));
                check(said, || format!("nobody said that {id} is {to:?}"))?;
                if to == Closed {
                    self.seen.push("request closed after its answer");
                }
                given.status = to;
                if e.turn.is_some() {
                    given.turn.clone_from(&e.turn);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// It becomes part of the conversation, unless it is that already.
    fn say(&mut self, id: String) {
        let run = self.run.as_ref().map_or(0, |run| run.id);
        self.said.entry(id).or_insert((self.own, run));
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

/// Whether two options have the same ID. An answer could then mean either.
fn repeats(ask: &Ask) -> bool {
    let Ask::Approval { options, .. } = ask else {
        return false;
    };
    options.iter().any(|o| shared(options, &o.id))
}

/// Whether grants, and no denial, share an ID. The person could give more than they chose.
fn repeats_a_grant(ask: &Ask) -> bool {
    let Ask::Approval { options, .. } = ask else {
        return false;
    };
    let grants = |id: &OptionId| {
        let mut same = options.iter().filter(|o| o.id == *id);
        same.all(|o| o.effect == zrig_core::proto::Effect::Allow)
    };
    options
        .iter()
        .any(|o| shared(options, &o.id) && grants(&o.id))
}

fn shared(options: &[ApprovalOption], id: &OptionId) -> bool {
    options.iter().filter(|o| o.id == *id).count() > 1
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

/// Whether the provider is asked for what the person sent. `turn` is what the provider
/// calls a turn. Which version an answer is for is compared elsewhere.
pub(super) fn carries(
    call: &Call,
    body: &CommandBody,
    turn: impl Fn(&TurnId) -> Option<Name>,
) -> bool {
    match (call, body) {
        (Call::Submit { text }, CommandBody::Submit(sent)) => *text == sent.text,
        (Call::Answer { answer, .. }, CommandBody::Decide(sent)) => *answer == sent.answer,
        (Call::Interrupt { turn: name }, CommandBody::Interrupt(sent)) => {
            turn(&sent.turn) == Some(*name)
        }
        _ => false,
    }
}

/// Whether the host may end a request like this, for the reason in the log. `option`
/// is the denial that it chose. Without one it cancels the request. A denial whose ID
/// another option has too could be taken for that one, even for a grant.
pub(super) fn refuses(ask: &Ask, reason: &WithdrawReason, option: Option<&OptionId>) -> bool {
    use zrig_core::proto::Effect::Deny;
    let options = match ask {
        Ask::Approval { options, .. } => options.as_slice(),
        _ => &[],
    };
    let mut denials = options
        .iter()
        .filter(|o| o.effect == Deny && o.scope == Scope::Once);
    match (reason, option) {
        // The turn goes on, so the provider gets a denial if it offers one.
        (WithdrawReason::ExpandsAccess, None) => denials.next().is_none(),
        // The contract leaves open how this one is ended.
        (WithdrawReason::NotAnswerable, None) => true,
        (WithdrawReason::ExpandsAccess | WithdrawReason::NotAnswerable, Some(option)) => {
            denials.any(|o| o.id == *option) && !shared(options, option)
        }
        (WithdrawReason::Interrupted | WithdrawReason::TurnEnded, option) => option.is_none(),
        _ => false,
    }
}

/// Each test takes a run that keeps the contract and changes one thing in it.
#[cfg(test)]
mod tests {
    use super::*;

    fn played(seed: u64) -> World<Scripted> {
        let mut world = real_world(seed);
        for _ in 0..400 {
            world.step();
        }
        assert!(world.breaches.is_empty(), "{:?}", world.breaches);
        judged(&world, &world.truth.events, &world.shown).expect("nothing was changed");
        world
    }

    type Shown = BTreeMap<(RequestId, u64), Offer>;

    /// As if this were the log, and every view showed it.
    fn judged(world: &World<Scripted>, log: &[Event], shown: &Shown) -> Result<(), String> {
        let mut state = State::default();
        log.iter().for_each(|event| apply(&mut state, event));
        let by = Outside {
            shown,
            ..world.outside()
        };
        Model::default().judge(log, &state, &by)
    }

    fn with(event: &Event, body: impl Into<EventBody>) -> Event {
        let (session, cursor) = (event.session.clone(), event.cursor.clone());
        let (id, body) = (event.id.clone(), body.into());
        Event::new(session, cursor, id, event.at, &body, event.ends_commit)
    }

    fn requests(log: &[Event]) -> Vec<(usize, RequestOpened)> {
        let opened = log.iter().enumerate();
        let opened = opened.filter_map(|(at, event)| match event.decode() {
            Ok(EventBody::RequestOpened(e)) => Some((at, e)),
            _ => None,
        });
        opened.collect()
    }

    /// RIG-AUTH-003, RIG-CMD-006: people see what the provider asked in this version.
    #[test]
    fn a_request_that_is_shown_otherwise_is_noticed() {
        let mut cases: BTreeMap<&str, u64> = BTreeMap::new();
        for seed in (0..60).step_by(3) {
            let world = played(seed);
            let log = &world.truth.events;
            let opened = requests(log);
            let mut change = |what, at: usize, body: RequestOpened| {
                let mut log = log.clone();
                log[at] = with(&log[at], body);
                let found = judged(&world, &log, &world.shown);
                assert!(found.is_err(), "seed {seed}, event {}: {what}", at + 1);
                *cases.entry(what).or_default() += 1;
            };
            for (at, request) in &opened {
                let mut other = request.clone();
                if let Ask::Approval { operation, .. } = &mut other.ask {
                    *operation = Operation::Command {
                        command: "another".into(),
                        directory: None,
                    };
                }
                other.digest = zrig_core::digest(&other.ask);
                change("operation", *at, other);
                if request.item.is_some() {
                    let item = None;
                    change(
                        "no item",
                        *at,
                        RequestOpened {
                            item,
                            ..request.clone()
                        },
                    );
                }
                if request.turn.is_some() {
                    let turn = None;
                    change(
                        "no turn",
                        *at,
                        RequestOpened {
                            turn,
                            ..request.clone()
                        },
                    );
                }
                // The version is new, and what is shown with it is not.
                let before = opened.iter().rev().find(|(_, old)| {
                    (&old.request, old.revision + 1) == (&request.request, request.revision)
                });
                let Some((_, old)) = before else { continue };
                if old.item.is_some() && request.item.is_some() && old.item != request.item {
                    let item = old.item.clone();
                    change(
                        "old item",
                        *at,
                        RequestOpened {
                            item,
                            ..request.clone()
                        },
                    );
                }
                if old.turn.is_some() && request.turn.is_some() && old.turn != request.turn {
                    let turn = old.turn.clone();
                    change(
                        "old turn",
                        *at,
                        RequestOpened {
                            turn,
                            ..request.clone()
                        },
                    );
                }
            }
            for pair in opened.windows(2) {
                let [(_, one), (_, two)] = pair else { continue };
                let key = |e: &RequestOpened| (e.request.clone(), e.revision);
                let mut shown = world.shown.clone();
                shown.remove(&key(two));
                assert!(judged(&world, log, &shown).is_err(), "nobody asked");
                shown.insert(key(two), world.shown[&key(one)].clone());
                assert!(judged(&world, log, &shown).is_err(), "one shown twice");
                *cases.entry("two requests").or_default() += 1;
            }
        }
        let reached: Vec<_> = cases.keys().copied().collect();
        let all = [
            "no item",
            "no turn",
            "old item",
            "old turn",
            "operation",
            "two requests",
        ];
        assert_eq!(reached, all, "{cases:?}");
    }

    /// RIG-COST-001: a view shows what the provider said last about each turn, and the log
    /// has nothing that it did not say.
    #[test]
    fn a_wrong_number_is_noticed() {
        let mut cases: BTreeMap<&str, u64> = BTreeMap::new();
        for seed in (0..60).step_by(3) {
            let world = played(seed);
            let log = &world.truth.events;
            let mut state = State::default();
            log.iter().for_each(|event| apply(&mut state, event));
            let mut change = |what, says: &str, change: &dyn Fn(&mut State)| {
                let mut state = state.clone();
                change(&mut state);
                let found = Model::default().judge(log, &state, &world.outside());
                let found = found.expect_err(what);
                assert!(found.contains(says), "seed {seed}, {what}: {found}");
                *cases.entry(what).or_default() += 1;
            };
            for (at, turn) in state.turns.iter().enumerate() {
                let Some(mut usage) = turn.usage else {
                    change("made up", "has used None", &|state| {
                        state.turns[at].usage = Some(Usage::default())
                    });
                    continue;
                };
                change("left out", "shown None", &|state| {
                    state.turns[at].usage = None
                });
                usage.partial ^= true;
                change("the opposite", "has used Some", &|state| {
                    state.turns[at].usage = Some(usage)
                });
            }
            let lost = state.history_lost.xor(Some(1));
            change("another history", "history was lost: ", &|state| {
                state.history_lost = lost
            });

            let reports = log.iter().enumerate();
            let reports = reports.filter_map(|(at, event)| match event.decode() {
                Ok(EventBody::UsageReported(e)) => Some((at, e)),
                _ => None,
            });
            for (at, mut report) in reports {
                report.usage.input_tokens = Some(77);
                let mut log = log.clone();
                log[at] = with(&log[at], report);
                let found = judged(&world, &log, &world.shown).expect_err("made up");
                assert!(found.contains("nobody said"), "seed {seed}: {found}");
                *cases.entry("in the log").or_default() += 1;
            }
        }
        let reached: Vec<_> = cases.keys().copied().collect();
        let all = [
            "another history",
            "in the log",
            "left out",
            "made up",
            "the opposite",
        ];
        assert_eq!(reached, all, "{cases:?}");
    }

    /// RIG-SES-003, RIG-REN-001: each place in the state has a meaning, so any other place
    /// is wrong, and the model says which one it is.
    #[test]
    fn a_wrong_place_for_a_new_start_is_noticed() {
        let mut cases: BTreeMap<&str, u64> = BTreeMap::new();
        for seed in (0..60).step_by(3) {
            let world = played(seed);
            let log = &world.truth.events;
            let mut state = State::default();
            log.iter().for_each(|event| apply(&mut state, event));
            let items = state.items.iter().filter(|i| !is_remark(&i.kind));
            let mut said: Vec<_> = items.map(|i| i.sequence).collect();
            said.extend(state.requests.iter().map(|r| r.sequence));
            let mut change = |what, says: &str, change: &dyn Fn(&mut State)| {
                let mut state = state.clone();
                change(&mut state);
                let found = Model::default().judge(log, &state, &world.outside());
                let found = found.expect_err(what);
                assert!(found.contains(says), "seed {seed}, {what}: {found}");
                *cases.entry(what).or_default() += 1;
            };
            let below = |at| said.iter().copied().filter(|s| *s > at).min();
            let above = |at| said.iter().copied().filter(|s| *s < at).max();
            match state.fresh_start {
                Some(at) => {
                    change("no place", "is from session", &|state| {
                        state.fresh_start = None
                    });
                    if let Some(last) = above(at) {
                        change("too high", "is from session", &|state| {
                            state.fresh_start = Some(last - 1)
                        });
                    }
                    if let Some(first) = below(at) {
                        change("too low", "is from session", &|state| {
                            state.fresh_start = Some(first)
                        });
                    }
                }
                None => change("for nothing", "a new start at", &|state| {
                    state.fresh_start = Some(1)
                }),
            }
            let Some(shown) = &state.run else { continue };
            // Most of all when it is not known.
            let sandbox = Some(RunMode::Sandbox);
            if shown.mode != sandbox {
                change("another mode", "the run began with", &|state| {
                    state.run.as_mut().expect("it is there").mode = sandbox.clone();
                });
            }
            let Some(continues) = shown.continues else {
                continue;
            };
            let run = |state: &mut State, continues| {
                state.run.as_mut().expect("it is there").continues = continues;
            };
            change("not asked", "goes on: ", &|state| run(state, None));
            let confirmed = !continues.confirmed;
            change("the opposite", "goes on: ", &|state| {
                run(
                    state,
                    Some(Continues {
                        confirmed,
                        ..continues
                    }),
                );
            });
            if let Some(since) = below(continues.since) {
                change("since later", "is from run", &|state| {
                    run(state, Some(Continues { since, ..continues }));
                });
            }
        }
        let reached: Vec<_> = cases.keys().copied().collect();
        let all = [
            "another mode",
            "for nothing",
            "no place",
            "not asked",
            "since later",
            "the opposite",
            "too high",
            "too low",
        ];
        assert_eq!(reached, all, "{cases:?}");
    }

    /// RIG-CMD-003: people see how the provider said that an item ended.
    #[test]
    fn an_item_that_ends_otherwise_is_noticed() {
        let mut cases = BTreeMap::new();
        for seed in (0..60).step_by(3) {
            let world = played(seed);
            let log = &world.truth.events;
            for (at, event) in log.iter().enumerate() {
                let Ok(EventBody::ItemEnded(ended)) = event.decode() else {
                    continue;
                };
                let mut change = |case, to: ItemEnded| {
                    let mut log = log.clone();
                    log[at] = with(event, to);
                    let found = judged(&world, &log, &world.shown);
                    let found = found.expect_err(case);
                    assert!(
                        found.contains("and said was"),
                        "seed {seed}, {case}: {found}"
                    );
                    *cases.entry(case).or_insert(0) += 1;
                };
                let same = || ended.clone();
                if ended.outcome != ItemOutcome::Completed {
                    let outcome = ItemOutcome::Completed;
                    change("done", ItemEnded { outcome, ..same() });
                }
                if ended.stopped_by.is_some() {
                    let stopped_by = None;
                    change(
                        "no cause",
                        ItemEnded {
                            stopped_by,
                            ..same()
                        },
                    );
                } else {
                    let stopped_by = Some(StoppedBy::Person);
                    change(
                        "a person",
                        ItemEnded {
                            stopped_by,
                            ..same()
                        },
                    );
                }
                if ended.exit_code.is_some() {
                    let exit_code = None;
                    change(
                        "no exit code",
                        ItemEnded {
                            exit_code,
                            ..same()
                        },
                    );
                }

                // A view that shows something else than the log says.
                let mut state = State::default();
                log.iter().for_each(|event| apply(&mut state, event));
                let mut items = state.items.iter_mut();
                let item = items.find(|item| item.id == ended.item).unwrap();
                item.outcome = None;
                let found = Model::default().judge(log, &state, &world.outside());
                let found = found.expect_err("it is shown as running");
                assert!(found.contains("is shown as"), "seed {seed}: {found}");
            }
        }
        let reached: Vec<_> = cases.keys().copied().collect();
        let all = ["a person", "done", "no cause", "no exit code"];
        assert_eq!(reached, all, "{cases:?}");
    }

    /// RIG-CMD-004: only the provider can say that it closed the request, and only of
    /// the answer that it was given.
    #[test]
    fn a_dispatch_is_closed_only_by_the_provider() {
        let (mut messages, mut answers) = (0, 0);
        for seed in (0..60).step_by(3) {
            let world = played(seed);
            let log = &world.truth.events;
            for (at, event) in log.iter().enumerate() {
                let Ok(EventBody::DispatchIntended(intent)) = event.decode() else {
                    continue;
                };
                let heard = world.heard.get(&intent.dispatch);
                if heard.is_some_and(|heard| heard.contains(&DispatchStatus::Closed)) {
                    continue;
                }
                // Right after its commit, when anything may still become of it.
                let end = log[at..].iter().position(|event| event.ends_commit);
                let end = at + end.expect("every commit ends");
                let mut model = Model::default();
                for commit in log[..=end].split_inclusive(|event| event.ends_commit) {
                    model
                        .commit(commit, &world.outside())
                        .expect("it is as it was");
                }
                let closed = DispatchUpdated {
                    dispatch: intent.dispatch,
                    target: intent.target.clone(),
                    status: DispatchStatus::Closed,
                    detail: None,
                    turn: None,
                };
                let found = model.apply(&closed.into(), &world.outside());
                let found = found.expect_err("nobody closed it");
                assert!(found.starts_with("nobody said"), "seed {seed}: {found}");
                match intent.target {
                    Target::Item(_) => messages += 1,
                    Target::Request(_) => answers += 1,
                    Target::Turn(_) => {}
                }
            }
        }
        assert!(messages > 0 && answers > 0, "{messages}, {answers}");
    }

    /// RIG-AUTH-003, RIG-CMD-006: the provider is told what the contract says, for the
    /// reason that people see.
    #[test]
    fn a_request_is_refused_only_in_the_way_of_the_contract() {
        use zrig_core::proto::Effect::{Allow, Deny};
        let option = |id: &str, effect, scope| ApprovalOption {
            id: make!(OptionId, "{id}"),
            label: id.into(),
            effect,
            scope,
            ends_turn: false,
        };
        let ask = |options| Ask::Approval {
            operation: Operation::Command {
                command: "make".into(),
                directory: None,
            },
            reason: None,
            access: Some(Access::Expands),
            options,
        };
        let allow = option("allow", Allow, Scope::Once);
        let never = option("never", Deny, Scope::Session);
        let deny = option("deny", Deny, Scope::Once);
        let (with, without) = (
            ask(vec![allow.clone(), never.clone(), deny.clone()]),
            ask(vec![allow.clone(), never]),
        );
        let expands = WithdrawReason::ExpandsAccess;
        let id = |id: &str| make!(OptionId, "{id}");
        assert!(refuses(&with, &expands, Some(&id("deny"))));
        assert!(refuses(&without, &expands, None));
        assert!(!refuses(&with, &expands, None));
        for wrong in ["allow", "never", "unknown"] {
            assert!(!refuses(&with, &expands, Some(&id(wrong))), "{wrong}");
            assert!(!refuses(&without, &expands, Some(&id(wrong))), "{wrong}");
        }
        for over in [WithdrawReason::Interrupted, WithdrawReason::TurnEnded] {
            assert!(refuses(&with, &over, None));
            assert!(!refuses(&with, &over, Some(&id("deny"))));
        }
        // A denial that the provider could take for a grant, or for another denial.
        for id_of_two in ["allow", "deny"] {
            let mut options = vec![allow.clone(), deny.clone()];
            options.push(option(id_of_two, Deny, Scope::Once));
            let twice = ask(options);
            assert!(repeats(&twice) && !repeats(&with));
            let unclear = WithdrawReason::NotAnswerable;
            assert!(refuses(&twice, &unclear, None));
            assert!(!refuses(&twice, &unclear, Some(&id(id_of_two))));
        }
        // The provider closed it, so there is nothing to tell.
        assert!(!refuses(&with, &WithdrawReason::Provider, None));
    }

    /// RIG-CMD-003: that a turn goes on after an interrupt is said once, only when the
    /// driver says so, and every view shows it.
    #[test]
    fn a_turn_that_goes_on_is_said_once_and_only_then() {
        let (mut said, mut hidden, mut made_up) = (0, 0, 0);
        for seed in (0..150).step_by(3) {
            // Few seeds have one, and these are enough.
            if said > 1 && hidden > 0 && made_up > 0 {
                break;
            }
            let world = played(seed);
            let log = &world.truth.events;
            let never = BTreeSet::new();
            let silent = || Outside {
                late: &never,
                ..world.outside()
            };
            for (at, event) in log.iter().enumerate() {
                let Ok(EventBody::InterruptDelayed(delayed)) = event.decode() else {
                    continue;
                };
                said += 1;
                let end = log[at..].iter().position(|event| event.ends_commit);
                let end = at + end.expect("every commit ends");
                // The model with everything before it, and one that has it too.
                let model = |to: usize| {
                    let mut model = Model::default();
                    for commit in log[..to].split_inclusive(|event| event.ends_commit) {
                        model
                            .commit(commit, &world.outside())
                            .expect("it is as it was");
                    }
                    model
                };
                let body = EventBody::from(delayed.clone());
                let found = |mut model: Model, by: Outside| {
                    let found = model.apply(&body, &by);
                    found.expect_err("it is not as the contract says")
                };
                let twice = found(model(end + 1), world.outside());
                assert!(twice.ends_with("takes long twice"), "seed {seed}: {twice}");
                let early = found(model(at), silent());
                assert!(early.ends_with("did not take long"), "seed {seed}: {early}");
                let mut refused = model(at);
                let given = refused.dispatches.get_mut(&delayed.dispatch);
                given.expect("it was sent").status = DispatchStatus::Refused;
                let refused = found(refused, world.outside());
                assert!(refused.contains("was refused"), "seed {seed}: {refused}");
                let mut over = model(at);
                let turn = over.turns.get_mut(&delayed.turn);
                turn.expect("it started").active = false;
                let over = found(over, world.outside());
                assert!(over.contains("has ended"), "seed {seed}: {over}");
            }
            let mut state = State::default();
            log.iter().for_each(|event| apply(&mut state, event));
            let attempts = state.turns.iter_mut().flat_map(|turn| &mut turn.interrupts);
            let Some(attempt) = attempts.into_iter().next() else {
                continue;
            };
            // The host said it and no view shows it, or the other way round.
            hidden += u64::from(attempt.delayed);
            made_up += u64::from(!attempt.delayed);
            attempt.delayed = !attempt.delayed;
            let found = Model::default().judge(log, &state, &world.outside());
            let found = found.expect_err("a view shows something else");
            assert!(found.contains("not shown as the host said"), "{found}");
        }
        let cases = (said, hidden, made_up);
        assert!(said > 1 && hidden > 0 && made_up > 0, "{cases:?}");
    }

    /// RIG-CMD-004: an interrupt goes to the turn that the person saw.
    #[test]
    fn an_interrupt_goes_to_its_own_turn() {
        let id = make!(TurnId, "seen");
        let body = CommandBody::Interrupt(Interrupt { turn: id.clone() });
        let names = |turn: &TurnId| (*turn == id).then_some(Name(1));
        let call = |turn| Call::Interrupt { turn: Name(turn) };
        assert!(carries(&call(1), &body, names));
        assert!(!carries(&call(2), &body, names));
        assert!(!carries(&call(1), &body, |_| None));
    }
}
