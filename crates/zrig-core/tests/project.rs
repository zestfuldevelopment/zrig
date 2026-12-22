//! What a host folds and a client never receives as an event.

use zrig_core::proto::*;
use zrig_core::{apply, check_fence, controls};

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
