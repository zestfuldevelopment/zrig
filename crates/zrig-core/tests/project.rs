//! What a host folds and a client never receives as an event.

use zrig_core::proto::*;
use zrig_core::{apply, controls};

/// RIG-REC-002, RIG-AUTH-002: a revocation may be among the lost events, so nobody
/// keeps access. The host admits its devices again. Everything else stays.
#[test]
fn lost_history_takes_access_from_everyone() {
    let phone = ActorId::new("act_phone").unwrap();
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
        let cursor = Cursor {
            incarnation: IncarnationId::new(incarnation).unwrap(),
            sequence,
        };
        let (session, id) = (
            SessionId::new("ses_1"),
            EventId::new(format!("e{sequence}")),
        );
        let event = Event::new(session.unwrap(), cursor, id.unwrap(), 0, body);
        apply(&mut state, &event);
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
