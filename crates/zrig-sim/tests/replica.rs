//! The client replica in zrig-core, under faults (RIG-EVT-002, RIG-REN-001).

use zrig_core::proto::{
    Attached, Cursor, Event, EventId, HostFrame, IncarnationId, Next, SCHEMA, SessionCreated,
    SessionId, SessionRestarted, Snapshot, State,
};
use zrig_core::{Replica, Sync};
use zrig_sim::replica::{self, Counts, Link};

/// What must occur on each kind of link.
const SITUATIONS: [&str; 13] = [
    "an answer is possible",
    "an answer is possible, and the client does not know the sandbox state",
    "catching up",
    "events are missing",
    "it expands access, or might",
    "its turn or run is over or interrupted",
    "live",
    "only a no is possible",
    "the client does not know all of it",
    "the connection is gone",
    "the request cannot be answered here",
    "the state cannot be continued",
    "the viewer cannot act at all",
];

/// No seed breaks a rule, and together they reach every situation.
fn holds(link: Link) {
    let mut found = std::collections::BTreeMap::new();
    let mut counts = Counts::new();
    for seed in 0..1_000 {
        let (breaches, seen) = replica::run(seed, link);
        for (rule, detail) in breaches {
            found.entry(rule).or_insert((seed, detail));
        }
        for (what, count) in seen {
            *counts.entry(what).or_default() += count;
        }
    }
    for (rule, (seed, detail)) in &found {
        eprintln!("{rule:?}, seed {seed}: {detail}\n");
    }
    assert!(found.is_empty(), "{link:?}: see the breaches above");
    let missing = SITUATIONS.iter();
    let missing = missing.filter(|what| !counts.contains_key(**what));
    assert_eq!(missing.collect::<Vec<_>>(), Vec::<&&str>::new(), "{link:?}");
}

#[test]
fn every_rule_holds_on_an_ordered_stream() {
    holds(Link::Ordered);
}

#[test]
fn every_rule_holds_on_a_faulty_link() {
    holds(Link::Faulty);
}

/// Found by the host simulation. After stored data was lost, the host answers
/// `diverged` and its history is shorter than the client's.
#[test]
fn a_client_becomes_live_on_a_shorter_history() {
    let session = SessionId::new("s").unwrap();
    let cursor = |incarnation: &str, sequence| Cursor {
        incarnation: IncarnationId::new(incarnation).unwrap(),
        sequence,
    };
    let attached = |attach, incarnation: &str, head, next| {
        HostFrame::Attached(Attached {
            attach,
            session: session.clone(),
            incarnation: IncarnationId::new(incarnation).unwrap(),
            head,
            next,
        })
    };
    let mut client = Replica::new(session.clone());
    let attach = client.attach().attach;
    client.receive(attached(attach, "old", 3, Next::Events));
    for sequence in 1..=3 {
        let body = match sequence {
            1 => SessionCreated { title: None }.into(),
            _ => SessionRestarted {}.into(),
        };
        let id = EventId::new(format!("old-{sequence}")).unwrap();
        let at = cursor("old", sequence);
        let event = Event::new(session.clone(), at, id, 0, &body, true);
        client.receive(HostFrame::Event(event));
    }
    assert_eq!(client.sync(), &Sync::Live);

    client.disconnected();
    let attach = client.attach().attach;
    client.receive(attached(attach, "new", 2, Next::Diverged));
    client.receive(HostFrame::Snapshot(Snapshot {
        attach,
        schema: SCHEMA,
        session: session.clone(),
        cursor: cursor("new", 2),
        event: EventId::new("new-2").unwrap(),
        state: State::default(),
    }));
    assert_eq!(client.sync(), &Sync::Live);
}
