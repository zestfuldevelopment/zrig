//! The client replica, in cases that are too large or too many for a fixture.
//! RIG-EVT-002.

use zrig_core::proto::*;
use zrig_core::{Delivery, Replica, ResyncReason, Sync, apply};

const INCARNATION: &str = "inc_1";

fn session() -> SessionId {
    SessionId::new("ses_1").unwrap()
}

/// A log of appended text, so that an event applied twice or out of order shows.
/// `ends` says which sequences end a commit.
fn log(length: u64, ends: impl Fn(u64) -> bool) -> Vec<Event> {
    let item = ItemId::new("itm_1").unwrap();
    let body = |sequence| -> EventBody {
        match sequence {
            1 => SessionCreated { title: None }.into(),
            2 => ItemAdded {
                item: item.clone(),
                turn: None,
                kind: ItemKind::AgentMessage,
                text: String::new(),
                operation: None,
                outcome: None,
                by: None,
                command: None,
            }
            .into(),
            _ => ItemDelta {
                item: item.clone(),
                text: format!("{sequence} "),
            }
            .into(),
        }
    };
    let event = |sequence| {
        let cursor = Cursor {
            incarnation: IncarnationId::new(INCARNATION).unwrap(),
            sequence,
        };
        let id = EventId::new(format!("e{sequence}")).unwrap();
        let mut event = Event::new(session(), cursor, id, 0, &body(sequence));
        event.ends_commit = ends(sequence);
        event
    };
    (1..=length).map(event).collect()
}

fn replay(log: &[Event]) -> State {
    let mut state = State::default();
    for event in log {
        apply(&mut state, event);
    }
    state
}

/// A replica whose attach was just answered with every event since sequence 1.
fn attached(head: u64) -> Replica {
    let mut replica = Replica::new(session());
    answer(&mut replica, head);
    replica
}

fn answer(replica: &mut Replica, head: u64) -> u64 {
    let attach = replica.attach();
    replica.receive(HostFrame::Attached(Attached {
        session: session(),
        attach: attach.attach,
        incarnation: IncarnationId::new(INCARNATION).unwrap(),
        head,
        next: Next::Events,
    }));
    attach.after.map_or(0, |after| after.cursor.sequence)
}

fn deliver(replica: &mut Replica, event: &Event) -> Delivery {
    replica.receive(HostFrame::Event(event.clone()))
}

fn applied(replica: &Replica) -> u64 {
    replica.cursor().unwrap().sequence
}

/// Every order of a short log, with every event repeated once, ends in the state
/// of an ordered replay and never shows part of a commit.
#[test]
fn any_order_of_delivery_ends_in_the_same_state() {
    fn orders(items: &[usize]) -> Vec<Vec<usize>> {
        if items.is_empty() {
            return vec![vec![]];
        }
        let mut all = Vec::new();
        for (index, first) in items.iter().enumerate() {
            let mut rest = items.to_vec();
            rest.remove(index);
            for mut order in orders(&rest) {
                order.insert(0, *first);
                all.push(order);
            }
        }
        all
    }

    let log = log(6, |sequence| [2, 5, 6].contains(&sequence));
    let ends = [0, 2, 5, 6];
    let orders = orders(&[0, 1, 2, 3, 4, 5]);
    assert_eq!(orders.len(), 720);
    for order in orders {
        let mut replica = attached(6);
        for index in &order {
            deliver(&mut replica, &log[*index]);
            assert_eq!(deliver(&mut replica, &log[*index]), Delivery::Duplicate);
            let applied = applied(&replica);
            assert!(ends.contains(&applied), "{order:?} shows {applied}");
            assert_eq!(*replica.state(), replay(&log[..applied as usize]));
        }
        assert_eq!(*replica.sync(), Sync::Live, "{order:?}");
        assert_eq!(applied(&replica), 6);
    }
}

#[test]
fn a_commit_has_at_most_256_events() {
    let longest = log(256, |sequence| sequence == 256);
    let mut replica = attached(256);
    for event in &longest[..255] {
        assert_eq!(deliver(&mut replica, event), Delivery::Held);
    }
    assert_eq!(applied(&replica), 0);
    assert_eq!(
        deliver(&mut replica, &longest[255]),
        Delivery::Applied(MAX_COMMIT)
    );
    assert_eq!(*replica.sync(), Sync::Live);

    let endless = log(257, |sequence| sequence == 257);
    let mut replica = attached(257);
    for event in &endless[..255] {
        assert_eq!(deliver(&mut replica, event), Delivery::Held);
    }
    assert_eq!(deliver(&mut replica, &endless[255]), Delivery::Stopped);
    let reason = ResyncReason::Invalid;
    assert_eq!(*replica.sync(), Sync::Resync { reason });
}

/// Beyond 1,024 held events the rest is dropped. The status says so once the
/// missing event has arrived, and the client recovers by doing what it says.
#[test]
fn events_that_did_not_fit_are_asked_for_again() {
    let log = log(3000, |_| true);
    let mut replica = attached(3000);
    for event in &log[1..] {
        deliver(&mut replica, event);
    }
    assert_eq!(*replica.sync(), Sync::Gap { missing: 1 });
    assert_eq!(deliver(&mut replica, &log[0]), Delivery::Applied(1025));
    assert_eq!(*replica.sync(), Sync::Gap { missing: 1026 });

    let after = answer(&mut replica, 3000);
    assert_eq!(after, 1025);
    assert_eq!(*replica.sync(), Sync::CatchingUp { head: 3000 });
    for event in &log[after as usize..] {
        assert_eq!(deliver(&mut replica, event), Delivery::Applied(1));
    }
    assert_eq!(*replica.sync(), Sync::Live);
    assert_eq!(*replica.state(), replay(&log));
}

/// The missing event itself is never dropped, however much is waiting for it.
#[test]
fn a_full_buffer_still_takes_the_missing_event() {
    let log = log(1026, |sequence| sequence != 1);
    let mut replica = attached(1026);
    for event in &log[2..] {
        assert_eq!(deliver(&mut replica, event), Delivery::Held);
    }
    deliver(&mut replica, &log[0]);
    assert_eq!(deliver(&mut replica, &log[1]), Delivery::Applied(1026));
}

/// A repeat is compared with what was applied. One that is too old for that
/// changes nothing.
#[test]
fn the_last_256_events_are_compared() {
    let log = log(300, |_| true);
    let mut replica = attached(300);
    for event in &log {
        deliver(&mut replica, event);
    }
    let changed = |sequence: usize| {
        let mut event = log[sequence - 1].clone();
        event.at = 99;
        event
    };
    assert_eq!(deliver(&mut replica, &changed(44)), Delivery::Duplicate);
    assert_eq!(*replica.state(), replay(&log));
    assert_eq!(deliver(&mut replica, &changed(45)), Delivery::Stopped);
}

/// The unreadable frame may have been an event, so nothing after it counts and
/// the old position is not used again.
#[test]
fn an_unreadable_frame_needs_a_new_start() {
    let log = log(4, |_| true);
    let mut replica = attached(4);
    assert_eq!(deliver(&mut replica, &log[0]), Delivery::Applied(1));
    assert_eq!(replica.unreadable(), Delivery::Stopped);
    let reason = ResyncReason::Invalid;
    assert_eq!(*replica.sync(), Sync::Resync { reason });
    assert_eq!(deliver(&mut replica, &log[1]), Delivery::Ignored);
    assert_eq!(answer(&mut replica, 4), 0);
    for event in &log {
        deliver(&mut replica, event);
    }
    assert_eq!(*replica.sync(), Sync::Live);

    // There is nothing to give up without a connection.
    replica.disconnected();
    assert_eq!(replica.unreadable(), Delivery::Ignored);
    assert!(replica.attach().after.is_some());
}

/// The same event written in another way is the same event.
#[test]
fn a_repeat_is_compared_by_value() {
    let one = r#"{"schema":0,"session":"ses_1","cursor":{"incarnation":"inc_1","sequence":1},"id":"e1","at":1,"kind":"session.created","skippable":false,"ends_commit":true,"body":{"title":"caf\u00e9","more":[1,{"a":1,"b":2}]}}"#;
    let same = r#" { "body" : {"more":[1, {"\u0062":2,"a":1}],"title":"café"}, "ends_commit":true,
        "kind":"session.created","at":1,"id":"e1","session":"ses_1","schema":0,
        "cursor":{"sequence":1,"incarnation":"inc_1"} } "#;
    let read = |text: &str| -> Event { serde_json::from_str(text).unwrap() };
    let mut replica = attached(1);
    assert_eq!(deliver(&mut replica, &read(one)), Delivery::Applied(1));
    assert_eq!(deliver(&mut replica, &read(same)), Delivery::Duplicate);

    for other in [
        // The last letter as `e` and a combining accent. It looks the same.
        same.replace("café", "cafe\u{301}"),
        same.replace("[1, {", "[2, {"),
        same.replace("[1, {\"\\u0062\":2,\"a\":1}]", "[{\"a\":1,\"b\":2},1]"),
        same.replace("\"sequence\":1", "\"sequence\":1,\"shard\":1"),
        same.replace("\"schema\":0", "\"schema\":0,\"trace\":1"),
        same.replace("\"at\":1", "\"at\":1,\"skippable\":true"),
        same.replace("\"ends_commit\":true,", ""),
    ] {
        let mut replica = replica.clone();
        assert_eq!(
            deliver(&mut replica, &read(&other)),
            Delivery::Stopped,
            "{other}"
        );
    }
}
