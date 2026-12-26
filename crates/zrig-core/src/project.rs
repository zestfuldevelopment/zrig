//! The canonical projection and the rules for available actions.

use serde::Serialize;
use std::collections::BTreeSet;
use zrig_proto::*;

use crate::digest::digest;

/// The event refers to something the state does not have, or that has ended.
struct Inapplicable;

type Applied = Result<(), Inapplicable>;

/// Apply the next event. An event that cannot be decoded or applied changes
/// nothing except `unsupported`.
pub fn apply(state: &mut State, event: &Event) {
    apply_decoded(state, event, event.decode().ok());
}

/// `body` is what the event decodes to, if it does.
pub(crate) fn apply_decoded(state: &mut State, event: &Event, body: Option<EventBody>) {
    let applied = body
        .ok_or(Inapplicable)
        .and_then(|body| apply_body(state, event, body));
    if applied.is_err() {
        record_unsupported(state, event);
    }
}

fn record_unsupported(state: &mut State, event: &Event) {
    let sequence = event.cursor.sequence;
    let same = |u: &&mut Unsupported| u.kind == event.kind && u.skippable == event.skippable;
    if let Some(known) = state.unsupported.iter_mut().find(same) {
        known.count += 1;
        known.last = sequence;
    } else {
        state.unsupported.push(Unsupported {
            kind: event.kind.clone(),
            skippable: event.skippable,
            count: 1,
            first: sequence,
            last: sequence,
        });
    }
}

/// Checks everything before it changes anything, so a failure leaves no trace.
fn apply_body(state: &mut State, event: &Event, body: EventBody) -> Applied {
    let sequence = event.cursor.sequence;
    match body {
        EventBody::SessionCreated(e) => {
            ensure(sequence == 1)?;
            state.title = e.title;
        }
        EventBody::SessionRestarted(_) => {}
        EventBody::HistoryLost(_) => {
            state.actors.clear();
            state.history_lost = Some(sequence);
        }
        EventBody::CommandRecorded(e) => {
            let cause = cause(state, &e.command);
            ensure(match e.outcome {
                Outcome::Accepted => cause == Some(&e.actor),
                Outcome::Rejected { .. } => cause.is_none(),
                Outcome::Refused { .. } => false,
            })?;
        }

        EventBody::ActorAdmitted(e) => match actor_mut(state, &e.actor) {
            Some(actor) => {
                ensure(!actor.revoked)?;
                actor.label = e.label;
                actor.can = e.can;
            }
            None => state.actors.push(Actor {
                id: e.actor,
                label: e.label,
                can: e.can,
                revoked: false,
                fence: event.id.clone(),
            }),
        },
        EventBody::ActorRevoked(e) => {
            actor_mut(state, &e.actor).ok_or(Inapplicable)?.revoked = true;
        }
        EventBody::ActorFenced(e) => {
            actor_mut(state, &e.actor).ok_or(Inapplicable)?.fence = event.id.clone();
        }

        EventBody::RunStarting(e) => {
            ensure(match &state.run {
                Some(run) => run.status == RunStatus::Ended && e.run > run.id,
                None => true,
            })?;
            let since = event.cursor.sequence;
            // These are no part of the conversation that a provider keeps.
            let aside = [ItemKind::Notice, ItemKind::Limit];
            let said = state.items.iter().any(|i| !aside.contains(&i.kind));
            if !e.continues && (said || !state.requests.is_empty()) {
                state.fresh_start = Some(since);
            }
            state.run = Some(Run {
                id: e.run,
                label: e.label,
                status: RunStatus::Starting,
                directory: e.directory,
                mode: e.mode,
                continues: e.continues.then_some(Continues {
                    since,
                    confirmed: false,
                }),
                delayed: false,
                capabilities: Default::default(),
                sandbox: None,
                approver: None,
                provider: None,
                reason: None,
                exit_code: None,
                detail: None,
            });
        }
        EventBody::RunDelayed(e) => {
            let run = live_run_mut(state, e.run)?;
            ensure(run.status == RunStatus::Starting)?;
            run.delayed = true;
        }
        EventBody::RunReady(e) => {
            let run = live_run_mut(state, e.run)?;
            ensure(run.continues.is_some() || !e.continues)?;
            if let Some(continues) = &mut run.continues {
                continues.confirmed = e.continues;
            }
            run.status = RunStatus::Ready;
            run.delayed = false;
            run.capabilities = e.capabilities;
            run.sandbox = e.sandbox;
            run.approver = e.approver;
            run.provider = e.provider;
        }
        EventBody::RunEnded(e) => {
            let run = live_run_mut(state, e.run)?;
            run.status = RunStatus::Ended;
            run.delayed = false;
            run.reason = Some(e.reason);
            run.exit_code = e.exit_code;
            run.detail = e.detail;
            close_run(state);
        }

        EventBody::TurnStarted(e) => {
            live_run_mut(state, e.run)?;
            ensure(turn_mut(state, &e.turn).is_none())?;
            state.turns.push(Turn {
                id: e.turn,
                run: e.run,
                outcome: None,
                detail: None,
                interrupts: Vec::new(),
                usage: None,
            });
        }
        EventBody::TurnEnded(e) => {
            let turn = turn_mut(state, &e.turn).ok_or(Inapplicable)?;
            if let Some(outcome) = turn.outcome {
                return ensure(outcome == e.outcome);
            }
            turn.outcome = Some(e.outcome);
            turn.detail = e.detail;
            withdraw_requests(state, &e.turn, &WithdrawReason::TurnEnded);
        }
        EventBody::UsageReported(e) => {
            turn_mut(state, &e.turn).ok_or(Inapplicable)?.usage = Some(e.usage);
        }
        EventBody::InterruptRequested(e) => {
            let turn = turn_mut(state, &e.turn).filter(|turn| turn.outcome.is_none());
            turn.ok_or(Inapplicable)?.interrupts.push(InterruptState {
                by: e.by,
                command: e.command,
                dispatch: None,
                delayed: false,
            });
            withdraw_requests(state, &e.turn, &WithdrawReason::Interrupted);
        }
        EventBody::InterruptDelayed(e) => {
            let turn = turn_mut(state, &e.turn).filter(|turn| turn.outcome.is_none());
            let mut attempts = turn.ok_or(Inapplicable)?.interrupts.iter_mut();
            // The first with that dispatch, as for all news about one.
            let is_it = |d: &Dispatch| d.id == e.dispatch;
            let attempt = attempts.find(|attempt| attempt.dispatch.as_ref().is_some_and(is_it));
            let attempt = attempt.filter(|attempt| may_end_it(attempt, &e.dispatch));
            attempt.ok_or(Inapplicable)?.delayed = true;
        }

        EventBody::ItemAdded(e) => {
            ensure(item_mut(state, &e.item).is_none())?;
            ensure(has_turn(state, e.turn.as_ref()))?;
            state.items.push(Item {
                id: e.item,
                sequence,
                turn: e.turn,
                kind: e.kind,
                text: e.text,
                operation: e.operation,
                outcome: e.outcome,
                stopped_by: None,
                exit_code: None,
                resets_at: e.resets_at,
                by: e.by,
                command: e.command,
                dispatch: None,
            });
        }
        EventBody::ItemDelta(e) => open_item_mut(state, &e.item)?.text.push_str(&e.text),
        EventBody::ItemEnded(e) => {
            let item = item_mut(state, &e.item).ok_or(Inapplicable)?;
            if let Some(outcome) = &item.outcome {
                return ensure(*outcome == e.outcome);
            }
            item.outcome = Some(e.outcome);
            item.stopped_by = e.stopped_by;
            item.exit_code = e.exit_code;
            if let Some(text) = e.text {
                item.text = text;
            }
        }

        EventBody::RequestOpened(e) => {
            // The end of a run withdraws every request, so a pending one always
            // belongs to the live run and never to an earlier one.
            ensure(live_run(state).is_some())?;
            ensure(has_turn(state, e.turn.as_ref()))?;
            match request_mut(state, &e.request) {
                Some(request) => {
                    ensure(request.status == RequestStatus::Pending)?;
                    ensure(e.revision == request.revision + 1)?;
                    request.revision = e.revision;
                    request.turn = e.turn;
                    request.item = e.item;
                    request.ask = e.ask;
                    request.digest = e.digest;
                }
                None => {
                    ensure(e.revision == 1)?;
                    state.requests.push(Request {
                        id: e.request,
                        revision: e.revision,
                        sequence,
                        turn: e.turn,
                        item: e.item,
                        ask: e.ask,
                        digest: e.digest,
                        status: RequestStatus::Pending,
                        decision: None,
                        reason: None,
                    });
                }
            }
        }
        EventBody::RequestDecided(e) => {
            let request = request_mut(state, &e.request)
                .filter(|r| r.status == RequestStatus::Pending && r.revision == e.revision)
                .ok_or(Inapplicable)?;
            request.status = RequestStatus::Decided;
            request.decision = Some(Decision {
                answer: e.answer,
                by: e.by,
                command: e.command,
                dispatch: None,
            });
        }
        EventBody::RequestWithdrawn(e) => {
            let request = request_mut(state, &e.request)
                .filter(|r| r.status != RequestStatus::Decided && r.revision == e.revision)
                .ok_or(Inapplicable)?;
            withdraw(request, &e.reason);
        }

        EventBody::DispatchIntended(e) => {
            live_run_mut(state, e.run)?;
            let slot = effect_mut(state, &e.target, &e.command).ok_or(Inapplicable)?;
            ensure(slot.is_none())?;
            *slot = Some(Dispatch {
                id: e.dispatch,
                status: DispatchStatus::Pending,
                detail: None,
            });
        }
        EventBody::DispatchUpdated(e) => {
            ensure(has_turn(state, e.turn.as_ref()))?;
            let dispatch = dispatch_mut(state, &e.target, &e.dispatch).ok_or(Inapplicable)?;
            if dispatch.status == e.status {
                return Ok(());
            }
            ensure(can_become(dispatch.status, e.status))?;
            dispatch.status = e.status;
            dispatch.detail = e.detail;
            if let (Target::Item(item), Some(turn)) = (&e.target, e.turn)
                && let Some(item) = item_mut(state, item)
            {
                item.turn = Some(turn);
            }
        }
    }
    Ok(())
}

fn ensure(holds: bool) -> Applied {
    if holds { Ok(()) } else { Err(Inapplicable) }
}

/// What news about a dispatch may do to it.
pub(crate) fn can_become(from: DispatchStatus, to: DispatchStatus) -> bool {
    use DispatchStatus::*;
    match from {
        Pending => to != Pending,
        Sent => matches!(to, Closed | Acknowledged | Refused | Unresolved),
        Unresolved => matches!(to, Closed | Acknowledged | Refused),
        Closed => matches!(to, Acknowledged | Refused),
        Acknowledged | Refused => false,
    }
}

/// Does nothing to a request that has ended. The first reason stays.
fn withdraw(request: &mut Request, reason: &WithdrawReason) {
    if request.status == RequestStatus::Pending {
        request.status = RequestStatus::Withdrawn;
        request.reason = Some(reason.clone());
    }
}

fn withdraw_requests(state: &mut State, turn: &TurnId, reason: &WithdrawReason) {
    for request in &mut state.requests {
        if request.turn.as_ref() == Some(turn) {
            withdraw(request, reason);
        }
    }
}

/// Close what the run left open. Nothing can report on it any more.
fn close_run(state: &mut State) {
    let mut active = BTreeSet::new();
    for turn in &mut state.turns {
        if turn.outcome.is_none() {
            turn.outcome = Some(TurnOutcome::Lost);
            active.insert(turn.id.clone());
        }
        for interrupt in &mut turn.interrupts {
            lose(&mut interrupt.dispatch, Some(&turn.id), &active);
        }
    }
    for item in &mut state.items {
        item.outcome.get_or_insert(ItemOutcome::Unresolved);
        lose(&mut item.dispatch, item.turn.as_ref(), &active);
    }
    for request in &mut state.requests {
        withdraw(request, &WithdrawReason::RunEnded);
        if let Some(decision) = &mut request.decision {
            lose(&mut decision.dispatch, request.turn.as_ref(), &active);
        }
    }
}

/// `active` has the turns that the end of the run cut off. What was sent for a turn
/// that ended before then is no longer in doubt.
fn lose(dispatch: &mut Option<Dispatch>, turn: Option<&TurnId>, active: &BTreeSet<TurnId>) {
    let Some(dispatch) = dispatch else { return };
    let in_doubt = turn.is_none_or(|turn| active.contains(turn));
    if dispatch.status == DispatchStatus::Pending
        || (dispatch.status == DispatchStatus::Sent && in_doubt)
    {
        dispatch.status = DispatchStatus::Unresolved;
    }
}

/// Who gave the command that led to a message, a decision or an interrupt. `None`
/// when it led to nothing.
fn cause<'a>(state: &'a State, command: &CommandId) -> Option<&'a ActorId> {
    let mut messages = state.items.iter().rev();
    let mut decisions = state.requests.iter().rev().flat_map(|r| &r.decision);
    let mut interrupts = state.turns.iter().rev().flat_map(|t| &t.interrupts);
    messages
        .find(|item| item.command.as_ref() == Some(command))
        .and_then(|item| item.by.as_ref())
        .or_else(|| Some(&decisions.find(|d| d.command == *command)?.by))
        .or_else(|| Some(&interrupts.find(|i| i.command == *command)?.by))
}

// Lookups search from the end, because events nearly always concern the latest
// entries.

fn actor_mut<'a>(state: &'a mut State, id: &ActorId) -> Option<&'a mut Actor> {
    state.actors.iter_mut().find(|a| a.id == *id)
}

fn turn_mut<'a>(state: &'a mut State, id: &TurnId) -> Option<&'a mut Turn> {
    state.turns.iter_mut().rfind(|t| t.id == *id)
}

fn item_mut<'a>(state: &'a mut State, id: &ItemId) -> Option<&'a mut Item> {
    state.items.iter_mut().rfind(|i| i.id == *id)
}

fn request_mut<'a>(state: &'a mut State, id: &RequestId) -> Option<&'a mut Request> {
    state.requests.iter_mut().rfind(|r| r.id == *id)
}

fn has_turn(state: &State, id: Option<&TurnId>) -> bool {
    id.is_none_or(|id| state.turns.iter().rev().any(|t| t.id == *id))
}

pub(crate) fn live_run(state: &State) -> Option<&Run> {
    let run = state.run.as_ref();
    run.filter(|run| run.status != RunStatus::Ended)
}

fn live_run_mut(state: &mut State, id: u64) -> Result<&mut Run, Inapplicable> {
    state
        .run
        .as_mut()
        .filter(|run| run.id == id && run.status != RunStatus::Ended)
        .ok_or(Inapplicable)
}

fn open_item_mut<'a>(state: &'a mut State, id: &ItemId) -> Result<&'a mut Item, Inapplicable> {
    item_mut(state, id)
        .filter(|item| item.outcome.is_none())
        .ok_or(Inapplicable)
}

/// The place for the dispatch of what `command` did to `target`.
fn effect_mut<'a>(
    state: &'a mut State,
    target: &Target,
    command: &CommandId,
) -> Option<&'a mut Option<Dispatch>> {
    match target {
        Target::Item(id) => {
            let item = item_mut(state, id)?;
            (item.command.as_ref() == Some(command)).then_some(&mut item.dispatch)
        }
        Target::Request(id) => {
            let decision = request_mut(state, id)?.decision.as_mut()?;
            (decision.command == *command).then_some(&mut decision.dispatch)
        }
        Target::Turn(id) => {
            let mut interrupts = turn_mut(state, id)?.interrupts.iter_mut();
            let interrupt = interrupts.rfind(|i| i.command == *command)?;
            Some(&mut interrupt.dispatch)
        }
    }
}

fn dispatch_mut<'a>(
    state: &'a mut State,
    target: &Target,
    id: &DispatchId,
) -> Option<&'a mut Dispatch> {
    match target {
        Target::Item(item) => item_mut(state, item)?.dispatch.as_mut(),
        Target::Request(request) => {
            let decision = request_mut(state, request)?.decision.as_mut()?;
            decision.dispatch.as_mut()
        }
        Target::Turn(turn) => {
            let interrupts = turn_mut(state, turn)?.interrupts.iter_mut();
            let mut dispatches = interrupts.filter_map(|i| i.dispatch.as_mut());
            return dispatches.find(|dispatch| dispatch.id == *id);
        }
    }
    .filter(|dispatch| dispatch.id == *id)
}

/// What `actor` can do in this state. The host accepts exactly the actions this
/// offers, so a view never has to guess.
pub fn controls(state: &State, actor: &ActorId) -> Controls {
    list(state, |action| match action {
        Action::Submit => check_submit(state, actor),
        Action::Interrupt { turn } => check_interrupt(state, actor, turn),
        Action::Decide { request, revision } => check_decide(state, actor, request, *revision),
    })
}

/// Every action that could apply, sorted by whether `check` allows it.
pub(crate) fn list(state: &State, check: impl Fn(&Action) -> Result<(), Reason>) -> Controls {
    let turns = state.turns.iter().filter(|turn| turn.outcome.is_none());
    let requests = state
        .requests
        .iter()
        .filter(|request| request.status == RequestStatus::Pending);

    let mut controls = Controls::default();
    for action in std::iter::once(Action::Submit)
        .chain(turns.map(|turn| Action::Interrupt {
            turn: turn.id.clone(),
        }))
        .chain(requests.map(|request| Action::Decide {
            request: request.id.clone(),
            revision: request.revision,
        }))
    {
        match check(&action) {
            Ok(()) => controls.actions.push(action),
            Err(reason) => controls.blocked.push(BlockedAction { action, reason }),
        }
    }
    controls
}

pub(crate) fn admitted<'a>(state: &'a State, actor: &ActorId) -> Result<&'a Actor, Reason> {
    let mut actors = state.actors.iter();
    actors
        .find(|known| known.id == *actor && !known.revoked)
        .ok_or(Reason::NotAdmitted)
}

/// Whether the host may look at a command of `actor` that names `fence`. It asks
/// this before it looks for a receipt.
pub fn check_fence(state: &State, actor: &ActorId, fence: &EventId) -> Result<(), Reason> {
    if admitted(state, actor)?.fence == *fence {
        Ok(())
    } else {
        Err(Reason::Fenced)
    }
}

/// These come first and the host refuses a command that fails them. Anything
/// later is evaluated and recorded.
pub(crate) fn check_actor(
    state: &State,
    actor: &ActorId,
    kind: &CommandKind,
) -> Result<(), Reason> {
    let actor = admitted(state, actor)?;
    if !actor.can.contains(kind) {
        return Err(Reason::NotPermitted);
    }
    if is_frozen(state) {
        return Err(Reason::UnsupportedEvent);
    }
    Ok(())
}

/// What an unknown required event changed cannot be known, so nothing is safe to
/// offer.
pub(crate) fn is_frozen(state: &State) -> bool {
    state.unsupported.iter().any(|event| !event.skippable)
}

fn check_run(state: &State, id: Option<u64>) -> Result<&Run, Reason> {
    state
        .run
        .as_ref()
        .filter(|run| run.status == RunStatus::Ready && id.is_none_or(|id| run.id == id))
        .ok_or(Reason::NotReady)
}

pub fn check_submit(state: &State, actor: &ActorId) -> Result<(), Reason> {
    check_actor(state, actor, &CommandKind::Submit)?;
    check_run(state, None)?;
    let active_turn = state.turns.iter().any(|turn| turn.outcome.is_none());
    let undelivered = state.items.iter().any(|item| {
        item.dispatch
            .as_ref()
            .is_some_and(|dispatch| dispatch.status == DispatchStatus::Pending)
    });
    if active_turn || undelivered {
        return Err(Reason::Busy);
    }
    Ok(())
}

pub fn check_interrupt(state: &State, actor: &ActorId, turn: &TurnId) -> Result<(), Reason> {
    check_actor(state, actor, &CommandKind::Interrupt)?;
    let turn = state
        .turns
        .iter()
        .rfind(|known| known.id == *turn)
        .ok_or(Reason::UnknownTurn)?;
    if turn.outcome.is_some() {
        return Err(Reason::TurnEnded);
    }
    let run = check_run(state, Some(turn.run))?;
    // This takes a clear no. Without an interrupt a person could only watch the turn go
    // on or end the session. If nobody has checked that it works, views say so.
    if run.capabilities.get("interrupt") == Some(&Support::Unsupported) {
        return Err(Reason::Unsupported);
    }
    // Only if every earlier attempt failed or takes long is there a reason for another.
    let failed = [DispatchStatus::Refused, DispatchStatus::Unresolved];
    let mut attempts = turn.interrupts.iter();
    if attempts.any(|i| {
        !i.delayed
            && !i
                .dispatch
                .as_ref()
                .is_some_and(|d| failed.contains(&d.status))
    }) {
        return Err(Reason::AlreadyRequested);
    }
    Ok(())
}

/// Whether this is the attempt with that dispatch, and the provider has not refused it.
pub(crate) fn may_end_it(attempt: &InterruptState, dispatch: &DispatchId) -> bool {
    let known = attempt.dispatch.as_ref();
    known.is_some_and(|d| d.id == *dispatch && d.status != DispatchStatus::Refused)
}

pub fn check_decide(
    state: &State,
    actor: &ActorId,
    request: &RequestId,
    revision: u64,
) -> Result<(), Reason> {
    check_actor(state, actor, &CommandKind::Decide)?;
    let request = state
        .requests
        .iter()
        .rfind(|known| known.id == *request)
        .ok_or(Reason::UnknownRequest)?;
    match request.status {
        RequestStatus::Decided => return Err(Reason::AlreadyDecided),
        RequestStatus::Withdrawn => return Err(Reason::Withdrawn),
        RequestStatus::Pending => {}
    }
    if request.revision != revision {
        return Err(Reason::StaleRevision);
    }
    if let Some(turn) = &request.turn {
        check_turn(state, turn)?;
    }
    let run = check_run(state, None)?;
    // First, because what was not read in full cannot be judged either.
    if !is_understood(request) {
        return Err(Reason::UnsupportedRequest);
    }
    check_ask(run, &request.ask)
}

/// Whether this version knows all that is asked. A newer host may ask with members that
/// were dropped here. Its digest covers them, so it is not the digest of what is left.
pub fn is_understood(request: &Request) -> bool {
    digest(&request.ask) == request.digest
}

/// Whether work may still be approved for this turn. A request that was opened
/// after the interrupt, or after the end of the turn, is pending until the host
/// withdraws it.
pub(crate) fn check_turn(state: &State, turn: &TurnId) -> Result<(), Reason> {
    let turn = state
        .turns
        .iter()
        .rfind(|known| known.id == *turn)
        .ok_or(Reason::UnknownTurn)?;
    // A refused interrupt left the turn as it was.
    let refused = |i: &InterruptState| {
        let status = i.dispatch.as_ref().map(|dispatch| dispatch.status);
        status == Some(DispatchStatus::Refused)
    };
    if !turn.interrupts.iter().all(refused) {
        Err(Reason::Interrupted)
    } else if turn.outcome.is_some() {
        Err(Reason::TurnEnded)
    } else {
        Ok(())
    }
}

/// Whether the host leaves this to a person. It closes every other request, so that the
/// provider is not left waiting.
pub(crate) fn check_waits(run: &Run, ask: &Ask) -> Result<(), Reason> {
    check_ask(run, ask)?;
    // Only a host that knows the value can tell what it would be waiting for.
    if has_new_access(ask) {
        return Err(Reason::ExpandsAccess);
    }
    Ok(())
}

/// Whether a newer host says about the access what this version cannot judge.
fn has_new_access(ask: &Ask) -> bool {
    let Ask::Approval { access, .. } = ask else {
        return false;
    };
    matches!(access, Some(Access::Other(_)))
}

/// Whether a person can answer this at all.
fn check_ask(run: &Run, ask: &Ask) -> Result<(), Reason> {
    let capability = match ask {
        Ask::Question { .. } => Some("question"),
        Ask::Approval { operation, .. } => match operation {
            Operation::Command { .. } => Some("command_approval"),
            Operation::FileChange { .. } => Some("file_change_approval"),
            Operation::Tool { .. } => None,
        },
    };
    // The request itself shows that the provider can ask, so this takes a clear no.
    let support = capability.and_then(|name| run.capabilities.get(name));
    if support == Some(&Support::Unsupported) {
        return Err(Reason::Unsupported);
    }
    let answerable = match ask {
        Ask::Approval { access, .. } => {
            let mut offered = offered(ask).into_iter();
            // A newer host leaves this open because it knows what the value means. Nobody
            // can allow it here, but a no gives the provider nothing.
            let can_decline = has_new_access(ask) && offered.len() > 0;
            if !can_decline && !stays_within(run, access.as_ref()) {
                return Err(Reason::ExpandsAccess);
            }
            can_decline || offered.any(|option| option.effect == Effect::Allow)
        }
        Ask::Question { questions } => {
            let answerable = |q: &Question| !q.secret && (q.free_text || !q.options.is_empty());
            !questions.is_empty() && questions.iter().all(answerable)
        }
    };
    if answerable {
        Ok(())
    } else {
        Err(Reason::NotAnswerable)
    }
}

/// Whether allowing this gives the provider no more access than the run leaves it.
/// A basis that does not fit the run's sandbox proves nothing. The sandbox may
/// have changed since the request was opened.
fn stays_within(run: &Run, access: Option<&Access>) -> bool {
    let sandbox = run.sandbox.as_ref();
    access.is_some_and(|access| match access {
        Access::NoSandbox => sandbox == Some(&Sandbox::Inactive),
        Access::NoMarker => sandbox != Some(&Sandbox::Inactive),
        Access::ProbedCase => sandbox == Some(&Sandbox::Active),
        other => other.is_within(),
    })
}

/// The approval options a person may choose while `decide` is available, in the
/// provider's order. Views and the host both use this, so they cannot disagree.
///
/// Nothing that gives the provider more access, or might, can be allowed. Nor
/// can a grant that outlives the session.
pub fn offered(ask: &Ask) -> Vec<&ApprovalOption> {
    let Ask::Approval {
        access, options, ..
    } = ask
    else {
        return Vec::new();
    };
    let may_allow = access.as_ref().is_some_and(Access::is_within);
    options
        .iter()
        .filter(|option| match option.effect {
            Effect::Deny => true,
            Effect::Allow => may_allow && option.scope != Scope::Persistent,
        })
        .collect()
}

/// What all turns of a session have used together. `None` for a number means that no turn
/// has reported it. A view says so, and never 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TotalUsage {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<Sum>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<Sum>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<Sum>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_cost_usd_micros: Option<Sum>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Sum {
    pub value: u64,
    /// Otherwise something is or may be missing, and it is at least this much.
    pub whole: bool,
}

/// Adds up the turns. `None` before one has ended, because what it lacks may still come:
/// a view then says that the usage is not known yet.
///
/// The sum is no part of the state, so it cannot contradict the turns.
pub fn total_usage(state: &State) -> Option<TotalUsage> {
    if state.turns.iter().all(|turn| turn.outcome.is_none()) {
        return None;
    }
    let sum = |number: fn(&Usage) -> Option<u64>| {
        let mut sum = None;
        let mut whole = state.history_lost.is_none();
        for turn in &state.turns {
            let usage = turn.usage.unwrap_or_default();
            if let Some(number) = number(&usage) {
                let value = number.saturating_add(sum.unwrap_or(0));
                whole &= value <= MAX_INTEGER;
                sum = Some(value.min(MAX_INTEGER));
            } else if turn.outcome.is_some() {
                whole = false;
            }
            whole &= !usage.partial && turn.outcome != Some(TurnOutcome::Lost);
        }
        sum.map(|value| Sum { value, whole })
    };
    Some(TotalUsage {
        input_tokens: sum(|usage| usage.input_tokens),
        cached_input_tokens: sum(|usage| usage.cached_input_tokens),
        output_tokens: sum(|usage| usage.output_tokens),
        estimated_cost_usd_micros: sum(|usage| usage.estimated_cost_usd_micros),
    })
}

/// Whether a tool of this turn may still be running: one has not ended, or nobody knows
/// whether it has. An interrupt ends a turn and not its tools, so a view says so then.
pub fn tools_may_run(state: &State, turn: &TurnId) -> bool {
    state.items.iter().any(|item| {
        item.kind == ItemKind::Tool
            && item.turn.as_ref() == Some(turn)
            && item.outcome.as_ref().is_none_or(ItemOutcome::may_still_run)
    })
}
