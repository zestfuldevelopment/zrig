//! The canonical projection and the rules for available actions.

use zrig_proto::*;

/// The event refers to something the state does not have, or that has ended.
struct Inapplicable;

type Applied = Result<(), Inapplicable>;

/// Apply the next event. An event that cannot be decoded or applied changes
/// nothing except `unsupported`.
pub fn apply(state: &mut State, event: &Event) {
    apply_decoded(state, event, event.decode().ok());
}

pub(crate) fn apply_decoded(state: &mut State, event: &Event, body: Option<EventBody>) {
    let applied = body
        .ok_or(Inapplicable)
        .and_then(|body| apply_body(state, event.cursor.sequence, body));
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
fn apply_body(state: &mut State, sequence: u64, body: EventBody) -> Applied {
    match body {
        EventBody::SessionCreated(e) => {
            ensure(sequence == 1)?;
            state.title = e.title;
        }
        EventBody::SessionRestarted(_) | EventBody::CommandRecorded(_) => {}
        EventBody::HistoryLost(_) => state.actors.clear(),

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
            }),
        },
        EventBody::ActorRevoked(e) => {
            actor_mut(state, &e.actor).ok_or(Inapplicable)?.revoked = true;
        }

        EventBody::RunStarting(e) => {
            ensure(match &state.run {
                Some(run) => run.status == RunStatus::Ended && e.run > run.id,
                None => true,
            })?;
            state.run = Some(Run {
                id: e.run,
                label: e.label,
                status: RunStatus::Starting,
                capabilities: Default::default(),
                reason: None,
                exit_code: None,
                detail: None,
            });
        }
        EventBody::RunReady(e) => {
            let run = live_run_mut(state, e.run)?;
            run.status = RunStatus::Ready;
            run.capabilities = e.capabilities;
        }
        EventBody::RunEnded(e) => {
            let run = live_run_mut(state, e.run)?;
            run.status = RunStatus::Ended;
            run.reason = Some(e.reason);
            run.exit_code = e.exit_code;
            run.detail = e.detail;
        }

        EventBody::TurnStarted(e) => {
            ensure(turn_mut(state, &e.turn).is_none())?;
            state.turns.push(Turn {
                id: e.turn,
                run: e.run,
                outcome: None,
                detail: None,
                interrupt: None,
            });
        }
        EventBody::TurnEnded(e) => {
            let turn = active_turn_mut(state, &e.turn)?;
            turn.outcome = Some(e.outcome);
            turn.detail = e.detail;
        }
        EventBody::InterruptRequested(e) => {
            active_turn_mut(state, &e.turn)?.interrupt = Some(InterruptState {
                by: e.by,
                command: e.command,
                dispatch: None,
            });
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
                exit_code: None,
                by: e.by,
                command: e.command,
                dispatch: None,
            });
        }
        EventBody::ItemDelta(e) => open_item_mut(state, &e.item)?.text.push_str(&e.text),
        EventBody::ItemEnded(e) => {
            let item = open_item_mut(state, &e.item)?;
            item.outcome = Some(e.outcome);
            item.exit_code = e.exit_code;
            if let Some(text) = e.text {
                item.text = text;
            }
        }

        EventBody::RequestOpened(e) => {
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
            let request = pending_request_mut(state, &e.request, e.revision)?;
            request.status = RequestStatus::Decided;
            request.decision = Some(Decision {
                answer: e.answer,
                by: e.by,
                command: e.command,
                dispatch: None,
            });
        }
        EventBody::RequestWithdrawn(e) => {
            let request = pending_request_mut(state, &e.request, e.revision)?;
            request.status = RequestStatus::Withdrawn;
            request.reason = Some(e.reason);
        }

        EventBody::DispatchIntended(e) => {
            let slot = dispatch_mut(state, &e.target)?;
            // A later attempt may only replace one whose outcome is known.
            ensure(match slot {
                None => true,
                Some(dispatch) => dispatch.status == DispatchStatus::Refused,
            })?;
            *slot = Some(Dispatch {
                id: e.dispatch,
                status: DispatchStatus::Pending,
                detail: None,
            });
        }
        EventBody::DispatchUpdated(e) => {
            ensure(has_turn(state, e.turn.as_ref()))?;
            let slot = dispatch_mut(state, &e.target)?;
            let dispatch = slot.as_mut().ok_or(Inapplicable)?;
            ensure(dispatch.id == e.dispatch)?;
            ensure(match dispatch.status {
                DispatchStatus::Pending => e.status != DispatchStatus::Pending,
                // An uncertain dispatch can still be reconciled.
                DispatchStatus::Sent | DispatchStatus::Unresolved => matches!(
                    e.status,
                    DispatchStatus::Acknowledged | DispatchStatus::Refused
                ),
                DispatchStatus::Acknowledged | DispatchStatus::Refused => false,
            })?;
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

fn live_run_mut(state: &mut State, id: u64) -> Result<&mut Run, Inapplicable> {
    state
        .run
        .as_mut()
        .filter(|run| run.id == id && run.status != RunStatus::Ended)
        .ok_or(Inapplicable)
}

fn active_turn_mut<'a>(state: &'a mut State, id: &TurnId) -> Result<&'a mut Turn, Inapplicable> {
    turn_mut(state, id)
        .filter(|turn| turn.outcome.is_none())
        .ok_or(Inapplicable)
}

fn open_item_mut<'a>(state: &'a mut State, id: &ItemId) -> Result<&'a mut Item, Inapplicable> {
    item_mut(state, id)
        .filter(|item| item.outcome.is_none())
        .ok_or(Inapplicable)
}

fn pending_request_mut<'a>(
    state: &'a mut State,
    id: &RequestId,
    revision: u64,
) -> Result<&'a mut Request, Inapplicable> {
    request_mut(state, id)
        .filter(|r| r.status == RequestStatus::Pending && r.revision == revision)
        .ok_or(Inapplicable)
}

fn dispatch_mut<'a>(
    state: &'a mut State,
    target: &Target,
) -> Result<&'a mut Option<Dispatch>, Inapplicable> {
    match target {
        Target::Item(id) => item_mut(state, id).map(|item| &mut item.dispatch),
        Target::Request(id) => request_mut(state, id)
            .and_then(|request| request.decision.as_mut())
            .map(|decision| &mut decision.dispatch),
        Target::Turn(id) => turn_mut(state, id)
            .and_then(|turn| turn.interrupt.as_mut())
            .map(|interrupt| &mut interrupt.dispatch),
    }
    .ok_or(Inapplicable)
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

/// These come first and the host refuses a command that fails them. Anything
/// later is evaluated and recorded.
pub(crate) fn check_actor(
    state: &State,
    actor: &ActorId,
    kind: &CommandKind,
) -> Result<(), Reason> {
    let actor = state
        .actors
        .iter()
        .find(|known| known.id == *actor && !known.revoked)
        .ok_or(Reason::NotAdmitted)?;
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
    if run.capabilities.get("interrupt") != Some(&Support::Supported) {
        return Err(Reason::Unsupported);
    }
    match &turn.interrupt {
        None => Ok(()),
        // Only a failed interrupt can be asked for again.
        Some(InterruptState {
            dispatch: Some(dispatch),
            ..
        }) if matches!(
            dispatch.status,
            DispatchStatus::Refused | DispatchStatus::Unresolved
        ) =>
        {
            Ok(())
        }
        Some(_) => Err(Reason::AlreadyRequested),
    }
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
    check_run(state, None)?;
    check_ask(&request.ask)
}

/// Whether work may still be approved for this turn. It does not depend on the
/// host having closed the turn's requests.
pub(crate) fn check_turn(state: &State, turn: &TurnId) -> Result<(), Reason> {
    let turn = state
        .turns
        .iter()
        .rfind(|known| known.id == *turn)
        .ok_or(Reason::UnknownTurn)?;
    let interrupted = turn.interrupt.as_ref().is_some_and(|interrupt| {
        // A refused interrupt left the turn as it was.
        let status = interrupt.dispatch.as_ref().map(|dispatch| dispatch.status);
        status != Some(DispatchStatus::Refused)
    });
    if interrupted {
        Err(Reason::Interrupted)
    } else if turn.outcome.is_some() {
        Err(Reason::TurnEnded)
    } else {
        Ok(())
    }
}

/// Whether a person can answer this at all. The host closes a request that
/// fails, so that the provider is not left waiting.
pub(crate) fn check_ask(ask: &Ask) -> Result<(), Reason> {
    let answerable = match ask {
        Ask::Approval { expands_access, .. } => {
            if *expands_access != Some(false) {
                return Err(Reason::ExpandsAccess);
            }
            let mut offered = offered(ask).into_iter();
            offered.any(|option| option.effect == Effect::Allow)
        }
        Ask::Question { questions } => {
            !questions.is_empty() && questions.iter().all(|question| !question.secret)
        }
    };
    if answerable {
        Ok(())
    } else {
        Err(Reason::NotAnswerable)
    }
}

/// The answer the host gives when it refuses a request itself: a denial that holds
/// once, and one that lets the turn go on if there is a choice.
pub(crate) fn denial(ask: &Ask) -> Option<&ApprovalOption> {
    let Ask::Approval { options, .. } = ask else {
        return None;
    };
    options
        .iter()
        .filter(|option| option.effect == Effect::Deny && option.scope == Scope::Once)
        .min_by_key(|option| option.ends_turn)
}

/// The approval options a person may choose, in the provider's order. Views and
/// the host both use this, so they cannot disagree.
///
/// Nothing that gives the provider more access, or might, can be allowed. Nor
/// can a grant that outlives the session.
pub fn offered(ask: &Ask) -> Vec<&ApprovalOption> {
    let Ask::Approval {
        expands_access,
        options,
        ..
    } = ask
    else {
        return Vec::new();
    };
    let may_allow = *expands_access == Some(false);
    options
        .iter()
        .filter(|option| match option.effect {
            Effect::Deny => true,
            Effect::Allow => may_allow && option.scope != Scope::Persistent,
        })
        .collect()
}
