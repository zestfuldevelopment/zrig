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
                resets_at: None,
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
        Event::new(session(), cursor, id, 0, &body(sequence), ends(sequence))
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

/// Every order of a short log, with every event repeated once, ends in the state
/// of an ordered replay and never shows part of a commit.
#[test]
fn any_order_of_delivery_ends_in_the_same_state() {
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

/// A result names the end of a commit. If the event there does not end one, no order
/// of delivery hides it. A correct log and the same result never stop the replica.
#[test]
fn a_result_inside_a_commit_is_found_in_any_order() {
    let result = |sequence| {
        HostFrame::Result(CommandResult {
            session: session(),
            command: CommandId::new("cmd_1").unwrap(),
            outcome: Outcome::Accepted,
            sequence: Some(sequence),
        })
    };
    let good = log(4, |sequence| [1, 4].contains(&sequence));
    let mut bad = good.clone();
    bad[3].ends_commit = false;
    for (log, named, fits) in [(&good, 4, true), (&bad, 4, false), (&good, 3, false)] {
        for order in orders(&[0, 1, 2, 3, 4]) {
            let mut replica = attached(1);
            for index in &order {
                match log.get(*index) {
                    Some(event) => deliver(&mut replica, event),
                    None => replica.receive(result(named)),
                };
            }
            let reason = ResyncReason::Invalid;
            let expected = if fits {
                Sync::Live
            } else {
                Sync::Resync { reason }
            };
            assert_eq!(*replica.sync(), expected, "{order:?}, a result at {named}");
        }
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

/// RIG-AUTH-002: a command is made only from a current view, and only by an actor
/// that has access in it.
#[test]
fn only_a_live_view_makes_a_command() {
    let phone = ActorId::new("act_phone").unwrap();
    let admitted = ActorAdmitted {
        actor: phone.clone(),
        label: "Phone".to_owned(),
        can: vec![CommandKind::Submit],
    };
    let revoked = ActorRevoked {
        actor: phone.clone(),
    };
    let bodies: [EventBody; 3] = [
        SessionCreated { title: None }.into(),
        admitted.into(),
        revoked.into(),
    ];
    let mut log = log(3, |_| true);
    for (event, body) in log.iter_mut().zip(&bodies) {
        let (cursor, id) = (event.cursor.clone(), event.id.clone());
        *event = Event::new(session(), cursor, id, 0, body, true);
    }
    let made = |replica: &Replica, actor: &ActorId| {
        let submit = Submit {
            text: "Go".to_owned(),
        };
        let id = CommandId::new("cmd_1").unwrap();
        let mut replica = replica.clone();
        replica.command(actor, id, CommandBody::Submit(submit))
    };

    let mut replica = attached(2);
    assert_eq!(made(&replica, &phone), None);
    deliver(&mut replica, &log[0]);
    assert_eq!(made(&replica, &phone), None);
    deliver(&mut replica, &log[1]);
    let command = made(&replica, &phone).unwrap();
    assert_eq!(command.fence, log[1].id);
    assert_eq!(made(&replica, &ActorId::new("act_other").unwrap()), None);
    let mut away = replica.clone();
    away.disconnected();
    assert_eq!(made(&away, &phone), None);
    deliver(&mut replica, &log[2]);
    assert_eq!(*replica.sync(), Sync::Live);
    assert_eq!(made(&replica, &phone), None);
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

/// What the host does next, or what it does when the client attaches.
#[derive(Clone)]
enum Step {
    Event(Event),
    /// It ends at this sequence, where the event has this ID.
    Snapshot(u64, &'static str),
    /// It names this sequence as the end of a commit.
    Result(u64),
    /// The client attaches and gets this answer with this head.
    Attach(Next, u64),
    /// The same, after the connection was lost.
    Reconnect(Next, u64),
}

impl Step {
    /// What it says about one sequence: the ID of the event there, the event, and
    /// whether a commit ends there.
    fn says(&self) -> (u64, Option<&str>, Option<&Event>, bool) {
        match self {
            Self::Event(e) => (
                e.cursor.sequence,
                Some(e.id.as_str()),
                Some(e),
                e.ends_commit,
            ),
            Self::Snapshot(sequence, id) => (*sequence, Some(id), None, true),
            Self::Result(sequence) | Self::Attach(_, sequence) | Self::Reconnect(_, sequence) => {
                (*sequence, None, None, true)
            }
        }
    }

    fn contradicts(&self, other: &Self) -> bool {
        fn both<T>(one: Option<T>, other: Option<T>, wrong: impl Fn(T, T) -> bool) -> bool {
            one.zip(other).is_some_and(|(one, other)| wrong(one, other))
        }
        let (one, other) = (self.says(), other.says());
        let same = one.0 == other.0;
        both(one.1, other.1, |one, other| (one == other) != same)
            || same && both(one.2, other.2, |one, other| one != other)
            || same && one.3 != other.3
    }
}

/// RIG-EVT-002: whatever the host says is compared with everything it said before
/// in the same history, whichever frame said it, in every order, and whether the
/// replica used it or not. The replica stops at the first contradiction and never
/// without one. It names a position only if its state comes from that history, and
/// it is live only with everything that the host mentioned.
#[test]
fn every_contradiction_is_found_and_nothing_else() {
    let log = log(2, |sequence| sequence == 1);
    let but = |index: usize, change: &dyn Fn(&mut Event)| {
        let mut event = log[index].clone();
        change(&mut event);
        Step::Event(event)
    };
    let steps = [
        ("e1", but(0, &|_| ())),
        ("e2", but(1, &|_| ())),
        ("e1 at another time", but(0, &|e| e.at = 99)),
        ("e2 at another time", but(1, &|e| e.at = 99)),
        ("e1 without an end", but(0, &|e| e.ends_commit = false)),
        ("e2 with an end", but(1, &|e| e.ends_commit = true)),
        (
            "another event at 1",
            but(0, &|e| e.id = EventId::new("x").unwrap()),
        ),
        (
            "the ID of e1 at 2",
            but(1, &|e| e.id = EventId::new("e1").unwrap()),
        ),
        (
            "an event at 0",
            but(0, &|e| {
                e.id = EventId::new("e0").unwrap();
                e.cursor.sequence = 0;
            }),
        ),
        ("snapshot at 1", Step::Snapshot(1, "e1")),
        ("snapshot at 2", Step::Snapshot(2, "e2")),
        ("snapshot at 2 with the ID of e1", Step::Snapshot(2, "e1")),
        ("result at 0", Step::Result(0)),
        ("result at 1", Step::Result(1)),
        ("result at 2", Step::Result(2)),
        ("attach, events, head 1", Step::Attach(Next::Events, 1)),
        (
            "reconnect, events, head 2",
            Step::Reconnect(Next::Events, 2),
        ),
        (
            "reconnect, snapshot, head 1",
            Step::Reconnect(Next::Snapshot, 1),
        ),
        ("attach, snapshot, head 2", Step::Attach(Next::Snapshot, 2)),
        ("attach, diverged, head 1", Step::Attach(Next::Diverged, 1)),
        (
            "reconnect, diverged, head 2",
            Step::Reconnect(Next::Diverged, 2),
        ),
    ];
    let contradicts: Vec<Vec<bool>> = steps
        .iter()
        .map(|(_, one)| {
            steps
                .iter()
                .map(|(_, other)| one.contradicts(other))
                .collect()
        })
        .collect();
    let attaches = |step: &Step| matches!(step, Step::Attach(..) | Step::Reconnect(..));
    let incarnation = IncarnationId::new(INCARNATION).unwrap();

    // Each path is a list of steps. What was said in the history that the replica
    // follows starts at `since`. Its state comes from there once it is `based`.
    let mut open = vec![(Replica::new(session()), Vec::<usize>::new(), 0, false)];
    let mut wrong_answers = Vec::new();
    while let Some((before, path, before_since, before_based)) = open.pop() {
        for (index, (_, step)) in steps.iter().enumerate() {
            // Nothing counts until an attach is answered.
            if path.is_empty() && !attaches(step) {
                continue;
            }
            let (mut replica, mut path) = (before.clone(), path.clone());
            let (mut since, mut based) = (before_since, before_based);
            let mut named_wrongly = false;
            let attach = path.iter().filter(|at| attaches(&steps[**at].1)).count() as u64;
            let frame = match step {
                Step::Event(event) => HostFrame::Event(event.clone()),
                Step::Snapshot(sequence, id) => HostFrame::Snapshot(Snapshot {
                    schema: SCHEMA,
                    session: session(),
                    attach,
                    cursor: Cursor {
                        incarnation: incarnation.clone(),
                        sequence: *sequence,
                    },
                    event: EventId::new(*id).unwrap(),
                    state: State::default(),
                }),
                Step::Result(sequence) => HostFrame::Result(CommandResult {
                    session: session(),
                    command: CommandId::new("cmd_1").unwrap(),
                    outcome: Outcome::Accepted,
                    sequence: Some(*sequence),
                }),
                Step::Attach(next, head) | Step::Reconnect(next, head) => {
                    if matches!(step, Step::Reconnect(..)) {
                        replica.disconnected();
                    }
                    let attach = replica.attach();
                    named_wrongly = attach.after.is_some() && !based;
                    if attach.after.is_none() || *next == Next::Diverged {
                        since = path.len();
                        based = *next == Next::Events;
                    }
                    HostFrame::Attached(Attached {
                        session: session(),
                        attach: attach.attach,
                        incarnation: incarnation.clone(),
                        head: *head,
                        next: *next,
                    })
                }
            };
            replica.receive(frame);

            let said = &path[since..];
            let head = said.iter().map(|at| steps[*at].1.says().0).max();
            let older = (attaches(step) || matches!(step, Step::Snapshot(..)))
                && head.is_some_and(|head| step.says().0 < head);
            // The first event has sequence 1.
            let nowhere = step.says().0 == 0;
            let expected = older || nowhere || said.iter().any(|at| contradicts[index][*at]);
            let stopped = matches!(replica.sync(), Sync::Resync { .. });
            let here = replica.cursor().map(|cursor| cursor.sequence);
            let behind = here < head.max(Some(step.says().0));
            path.push(index);
            based |= matches!(step, Step::Snapshot(..));
            if stopped != expected || named_wrongly || *replica.sync() == Sync::Live && behind {
                let path: Vec<&str> = path.iter().map(|at| steps[*at].0).collect();
                wrong_answers.push(format!("{path:?}: {:?}", replica.sync()));
            } else if !stopped && path.len() < 5 {
                open.push((replica, path, since, based));
            }
        }
    }
    wrong_answers.sort_by_key(String::len);
    let count = wrong_answers.len();
    wrong_answers.truncate(20);
    assert_eq!(count, 0, "{wrong_answers:#?}");
}
