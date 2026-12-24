//! What a host folds and a client never receives as an event.

use std::collections::BTreeMap;
use zrig_core::proto::*;
use zrig_core::{Sum, apply, check_fence, controls, total_usage};

fn actor(id: &str) -> ActorId {
    ActorId::new(id).unwrap()
}

fn event(incarnation: &str, sequence: u64, body: &EventBody) -> Event {
    let session = SessionId::new("ses_1").unwrap();
    let cursor = Cursor {
        incarnation: IncarnationId::new(incarnation).unwrap(),
        sequence,
    };
    let id = EventId::new(format!("e{sequence}")).unwrap();
    Event::new(session, cursor, id, 0, body, true)
}

/// RIG-REC-002, RIG-AUTH-002: a revocation may be among the lost events, so nobody
/// keeps access. The host admits its devices again. Everything else stays.
#[test]
fn lost_history_takes_access_from_everyone() {
    let phone = actor("act_phone");
    let admitted = || ActorAdmitted {
        actor: phone.clone(),
        label: "Phone".to_owned(),
        can: vec![CommandKind::Submit],
    };
    let bodies: [EventBody; 6] = [
        SessionCreated { title: None }.into(),
        admitted().into(),
        ActorRevoked {
            actor: phone.clone(),
        }
        .into(),
        RunStarting {
            run: 1,
            label: "Fake provider".to_owned(),
            directory: None,
            mode: None,
            continues: false,
        }
        .into(),
        HistoryLost {}.into(),
        admitted().into(),
    ];
    let mut state = State::default();
    let mut access = Vec::new();
    for (sequence, body) in (1..).zip(&bodies) {
        let incarnation = if sequence < 5 { "inc_1" } else { "inc_2" };
        apply(&mut state, &event(incarnation, sequence, body));
        access.push(controls(&state, &phone).blocked[0].reason.clone());
    }
    let (out, not_ready) = (Reason::NotAdmitted, Reason::NotReady);
    assert_eq!(
        access,
        [&out, &not_ready, &out, &out, &out, &not_ready].map(Reason::clone)
    );
    assert_eq!(state.unsupported, []);
    assert_eq!(state.run.unwrap().status, RunStatus::Starting);
}

/// RIG-COST-001, RIG-EVT-005: whole turns can be among the lost events. So no sum over the
/// session is whole after that, whatever the later turns report.
#[test]
fn a_lost_history_leaves_no_sum_whole() {
    let turn = |number: u64| TurnId::new(format!("trn_{number}")).unwrap();
    let started = |number| TurnStarted {
        turn: turn(number),
        run: 1,
    };
    let reported = |number, input| UsageReported {
        turn: turn(number),
        usage: Usage {
            input_tokens: Some(input),
            ..Usage::default()
        },
    };
    let ended = |number| TurnEnded {
        turn: turn(number),
        outcome: TurnOutcome::Completed,
        detail: None,
    };
    let bodies: [EventBody; 10] = [
        SessionCreated { title: None }.into(),
        RunStarting {
            run: 1,
            label: "Fake provider".to_owned(),
            directory: None,
            mode: None,
            continues: false,
        }
        .into(),
        started(1).into(),
        reported(1, 10).into(),
        ended(1).into(),
        HistoryLost {}.into(),
        started(2).into(),
        reported(2, 5).into(),
        ended(2).into(),
        HistoryLost {}.into(),
    ];
    let mut state = State::default();
    let mut shown = Vec::new();
    for (sequence, body) in (1..).zip(&bodies) {
        apply(&mut state, &event("inc_1", sequence, body));
        let sum = total_usage(&state).map(|total| total.input_tokens.unwrap());
        shown.push((state.history_lost, sum));
    }
    let sum = |value, whole| Some(Sum { value, whole });
    let lost = [Some(6), Some(6), Some(6), Some(6), Some(10)];
    let sums = [10, 10, 15, 15, 15].map(|value| sum(value, false));
    assert_eq!(shown[..4], [(None, None); 4]);
    assert_eq!(shown[4], (None, sum(10, true)));
    assert!(shown[5..].iter().copied().eq(lost.into_iter().zip(sums)));
    assert_eq!(state.unsupported, []);
}

/// RIG-SES-003, RIG-EVT-003: a log in which a provider goes on with a session that nobody
/// asked for contradicts itself. The rest of such an event does not count either.
#[test]
fn a_confirmation_that_nobody_asked_for_is_unusable() {
    let ready = |run, continues| RunReady {
        run,
        capabilities: BTreeMap::new(),
        sandbox: Some(Sandbox::Active),
        approver: None,
        provider: None,
        continues,
    };
    let starting = |run, continues| RunStarting {
        run,
        label: "Fake provider".to_owned(),
        directory: None,
        mode: None,
        continues,
    };
    let ended = RunEnded {
        run: 1,
        reason: RunEnd::Exited,
        exit_code: None,
        detail: None,
    };
    let bodies: [EventBody; 7] = [
        SessionCreated { title: None }.into(),
        starting(1, false).into(),
        ready(1, true).into(),
        ended.into(),
        starting(2, true).into(),
        ready(2, true).into(),
        // Each report replaces all of the one before, this too.
        ready(2, false).into(),
    ];
    let mut state = State::default();
    let mut shown = Vec::new();
    for (sequence, body) in (1..).zip(&bodies) {
        apply(&mut state, &event("inc_1", sequence, body));
        if let Some(run) = &state.run {
            let confirmed = run.continues.map(|c| (c.since, c.confirmed));
            shown.push((run.status, confirmed));
        }
    }
    let (starting, ready) = (RunStatus::Starting, RunStatus::Ready);
    assert_eq!(
        shown,
        [
            (starting, None),
            (starting, None),
            (RunStatus::Ended, None),
            (starting, Some((5, false))),
            (ready, Some((5, true))),
            (ready, Some((5, false))),
        ]
    );
    let unsupported: Vec<_> = state
        .unsupported
        .iter()
        .map(|u| (u.first, u.count))
        .collect();
    assert_eq!(unsupported, [(3, 1)]);
}

/// RIG-EVT-005, RIG-CMD-001: a fence refuses what its actor did before it, and what
/// another actor does stays valid. New rights are no new fence.
#[test]
fn a_fence_refuses_what_its_actor_did_before() {
    let (phone, tablet) = (actor("act_phone"), actor("act_tablet"));
    let admitted = |actor: &ActorId, can: &[CommandKind]| ActorAdmitted {
        actor: actor.clone(),
        label: "Device".to_owned(),
        can: can.to_vec(),
    };
    let bodies: [EventBody; 8] = [
        SessionCreated { title: None }.into(),
        admitted(&phone, &[CommandKind::Submit]).into(),
        admitted(&tablet, &[]).into(),
        admitted(&phone, &[]).into(),
        ActorFenced {
            actor: phone.clone(),
        }
        .into(),
        admitted(&phone, &[CommandKind::Submit]).into(),
        ActorRevoked {
            actor: phone.clone(),
        }
        .into(),
        ActorFenced {
            actor: actor("act_nobody"),
        }
        .into(),
    ];
    let fence = |sequence: u64| EventId::new(format!("e{sequence}")).unwrap();
    let mut state = State::default();
    let mut valid = Vec::new();
    for (sequence, body) in (1..).zip(&bodies) {
        apply(&mut state, &event("inc_1", sequence, body));
        // Which of all events is the phone's fence now?
        let current = (1..=8).filter(|at| check_fence(&state, &phone, &fence(*at)).is_ok());
        valid.push(current.collect::<Vec<_>>());
        let tablet = check_fence(&state, &tablet, &fence(3));
        assert_eq!(tablet.is_ok(), sequence >= 3);
    }
    let none = vec![];
    assert_eq!(
        valid,
        [
            &none,
            &vec![2],
            &vec![2],
            &vec![2],
            &vec![5],
            &vec![5],
            &none,
            &none
        ]
        .map(Vec::clone)
    );
    let old = |actor| check_fence(&state, actor, &fence(2));
    assert_eq!(old(&tablet), Err(Reason::Fenced));
    assert_eq!(old(&phone), Err(Reason::NotAdmitted));
    assert_eq!(old(&actor("act_nobody")), Err(Reason::NotAdmitted));
    // Nobody can be fenced who was never admitted.
    let unsupported: Vec<_> = state.unsupported.iter().map(|u| u.first).collect();
    assert_eq!(unsupported, [8]);
}
