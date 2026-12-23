//! The host with several clients, faults and a stand-in for the session logic.

#[path = "../../zrig-store/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;
mod support;

use common::{MemDisk, Rng};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use support::*;
use zrig_client::auth::{Bytes32, Key};
use zrig_host::host::{
    Cause, ConnId, Decision, Host, HostError, Ids, Input, Limits, Logic, stored_events,
};
use zrig_proto::*;

fn world(disk: &MemDisk, seed: u64) -> World<MemDisk> {
    World::open(disk.clone(), seed, Limits::default()).unwrap()
}

fn small() -> Limits {
    Limits {
        history: 5,
        records_per_snapshot: 4,
        replies: 3,
        ..Limits::default()
    }
}

fn closed(world: &World<MemDisk>, name: &str) -> Option<CloseReason> {
    match world.clients[name].frames.last() {
        Some(HostFrame::Closed(closed)) => Some(closed.reason.clone()),
        _ => None,
    }
}

/// Two admitted clients attached to a session whose provider is ready.
fn two_views(world: &mut World<MemDisk>) {
    for name in ["terminal", "phone"] {
        world.admit(name).unwrap();
        world.connect(name).unwrap();
    }
    world.provider(ready()).unwrap();
    world.pump().unwrap();
}

#[test]
fn rig_ses_001_two_views_share_one_session_and_one_provider_start() {
    let mut world = world(&MemDisk::default(), 1);
    two_views(&mut world);
    world.assert_converged(&["terminal", "phone"]);
    let session = world.host.session();
    for client in world.clients.values() {
        assert_eq!(client.replica.session(), session);
        assert!(
            client
                .events()
                .iter()
                .all(|event| event.session == *session)
        );
    }
    assert_eq!(world.effects, [Task::StartRun(1)]);
}

#[test]
fn rig_ses_002_the_other_view_completes_what_a_detached_one_started() {
    let mut world = world(&MemDisk::default(), 1);
    two_views(&mut world);
    let command = world.command("terminal", "c1", submit("build it"));
    world
        .send("terminal", &ClientFrame::Command(command))
        .unwrap();
    world.provider(turn_with_tool()).unwrap();
    world.pump().unwrap();
    world.disconnect("terminal").unwrap();
    world.provider(output("working")).unwrap();
    world.provider(approval()).unwrap();
    world.pump().unwrap();
    let command = world.command("phone", "c2", answer("yes"));
    world.send("phone", &ClientFrame::Command(command)).unwrap();
    world.provider(output("done")).unwrap();
    world.pump().unwrap();
    let phone = &world.clients["phone"];
    assert_eq!(phone.results()[0].outcome, Outcome::Accepted);
    assert_eq!(
        phone.replica.state().requests[0].status,
        RequestStatus::Decided
    );

    let before = world.clients["terminal"].events().len();
    world.connect("terminal").unwrap();
    world.pump().unwrap();
    world.assert_converged(&["terminal", "phone"]);
    // It got only what it had missed.
    let sequences: Vec<_> = world.clients["terminal"]
        .events()
        .iter()
        .map(|event| event.cursor.sequence)
        .collect();
    assert!(sequences.len() > before);
    assert!(sequences.is_sorted_by(|a, b| a < b));
    assert_eq!(
        world
            .effects
            .iter()
            .filter(|e| matches!(e, Task::StartRun(_)))
            .count(),
        1
    );
}

/// RIG-EVT-004, RIG-CMD-004.
#[test]
fn nothing_is_visible_before_the_commit() {
    let disk = MemDisk::default();
    let mut world = world(&disk, 1);
    two_views(&mut world);
    let conn = world.clients["phone"].conn;
    let command = world.command("phone", "c1", submit("go"));
    world.send("phone", &ClientFrame::Command(command)).unwrap();
    assert_eq!(world.host.next_frame(conn), None);
    assert_eq!(world.host.next_effect(), None);

    // The sync fails, so nobody ever hears about it.
    disk.crash_at(disk.ops() + 1, 0);
    assert!(matches!(world.host.commit(), Err(HostError::Store(_))));
    disk.crash_at(usize::MAX, 0);
    assert_eq!(world.host.next_frame(conn), None);
    assert_eq!(world.host.next_effect(), None);
    assert!(matches!(world.host.commit(), Err(HostError::Failed)));
    assert!(matches!(world.input(Input::Tick), Err(HostError::Failed)));
}

/// The batch is durable but compaction fails. The process is finished anyway.
/// RIG-EVT-004.
#[test]
fn nothing_is_sent_after_a_failed_compaction() {
    let disk = MemDisk::default();
    let mut world = World::open(disk.clone(), 1, small()).unwrap();
    assert_eq!(
        world.host.next_effect(),
        Some(Task::StartRun(1)),
        "opening commits"
    );
    two_views(&mut world);
    let conn = world.clients["phone"].conn;
    // Leaves a dispatch, a result and events that nobody has taken yet.
    let command = world.command("phone", "c1", submit("go"));
    world.send("phone", &ClientFrame::Command(command)).unwrap();
    let mut failed_in_snapshot = false;
    for _ in 0..10 {
        let start = disk.ops();
        // Past the write and sync of the batch, and of the note that it is synced.
        disk.crash_at(start + 4, 0);
        if world.host.commit().is_err() {
            let stored = stored_events(&mut disk.after_kill()).unwrap();
            // The batch is there, so what failed came after it.
            let last = stored.last().map(|event| event.cursor.sequence);
            failed_in_snapshot = last == Some(world.host.head());
            break;
        }
        world.admit("terminal").unwrap();
    }
    assert!(failed_in_snapshot);
    assert_eq!(world.host.next_frame(conn), None);
    assert_eq!(world.host.next_effect(), None);
}

/// What `attached` announces is what follows, for every distance behind.
#[test]
fn a_reconnecting_client_is_told_what_will_follow() {
    let (mut replayed, mut replaced) = (0, 0);
    for missed in 0..10 {
        let mut world = World::open(MemDisk::default(), 1, small()).unwrap();
        two_views(&mut world);
        world.provider(turn_with_tool()).unwrap();
        world.pump().unwrap();
        world.disconnect("phone").unwrap();
        for _ in 0..missed {
            world.provider(output("x")).unwrap();
            world.pump().unwrap();
        }
        let before = world.clients["phone"].frames.len();
        world.connect("phone").unwrap();
        world.pump().unwrap();
        match &world.clients["phone"].frames[before..] {
            [
                HostFrame::Welcome(_),
                HostFrame::Attached(attached),
                rest @ ..,
            ] => match attached.next {
                Next::Events => {
                    assert!(
                        rest.iter()
                            .all(|frame| matches!(frame, HostFrame::Event(_)))
                    );
                    assert_eq!(rest.len(), missed);
                    replayed += 1;
                }
                Next::Snapshot => {
                    assert!(matches!(rest, [HostFrame::Snapshot(_)]), "missed {missed}");
                    replaced += 1;
                }
                Next::Diverged => panic!("missed {missed}"),
            },
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        (replayed, replaced),
        (6, 4),
        "the history holds five events"
    );
}

/// RIG-CMD-001, RIG-CMD-005.
#[test]
fn rig_cmd_001_a_retry_dispatches_once_even_after_compaction_and_restart() {
    let disk = MemDisk::default();
    let mut world = World::open(disk.clone(), 1, small()).unwrap();
    two_views(&mut world);
    let command = ClientFrame::Command(world.command("phone", "c1", submit("go")));
    world.send("phone", &command).unwrap();
    // The response is lost with the connection.
    world.host.commit().unwrap();
    world.disconnect("phone").unwrap();
    world.connect("phone").unwrap();
    world.send("phone", &command).unwrap();
    for n in 0..20 {
        world
            .provider(if n == 0 {
                turn_with_tool()
            } else {
                output("x")
            })
            .unwrap();
        world.pump().unwrap();
    }
    assert!(
        disk.files()
            .iter()
            .any(|(name, _)| name.starts_with("snap-"))
    );
    let dispatches = |world: &World<MemDisk>| {
        world
            .effects
            .iter()
            .filter(|effect| matches!(effect, Task::Dispatch(..)))
            .count()
    };
    assert_eq!(dispatches(&world), 1);
    let first = world.clients["phone"].results()[0].clone();
    drop(world);

    let mut world = World::open(disk, 2, small()).unwrap();
    world.connect("phone").unwrap();
    world.send("phone", &command).unwrap();
    world.pump().unwrap();
    assert_eq!(dispatches(&world), 0);
    assert_eq!(*world.clients["phone"].results()[0], first);
    // The same ID from someone else learns nothing.
    world.connect("terminal").unwrap();
    world.pump().unwrap();
    let own = world.command("terminal", "c1", submit("go"));
    world.send("terminal", &command).unwrap();
    world.send("terminal", &ClientFrame::Command(own)).unwrap();
    world.pump().unwrap();
    let results = world.clients["terminal"].results();
    let refused = |reason| Outcome::Refused { reason };
    assert_eq!(results[0].outcome, refused(Reason::Fenced));
    assert_eq!(results[1].outcome, refused(Reason::IdReused));
    assert_eq!((results[0].sequence, results[1].sequence), (None, None));
}

/// Attach at every point of a session, with a history so short that some
/// clients need a snapshot, and keep appending between any two frames.
#[test]
fn snapshot_replay_and_live_delivery_join_without_loss() {
    for limits in [small(), Limits::default()] {
        for join in 0..12 {
            for rejoin in join..12 {
                let mut world = World::open(MemDisk::default(), 1, limits).unwrap();
                two_views(&mut world);
                world.admit("late").unwrap();
                world.provider(turn_with_tool()).unwrap();
                for n in 0..12 {
                    if n == join {
                        world.connect("late").unwrap();
                    }
                    if n == rejoin && rejoin > join {
                        world.disconnect("late").unwrap();
                        world.connect("late").unwrap();
                    }
                    world.provider(output(&n.to_string())).unwrap();
                    world.host.commit().unwrap();
                    // One frame, so that the next append falls in between.
                    let Some(late) = world.clients.get_mut("late") else {
                        continue;
                    };
                    if let Some(body) = world.host.next_frame(late.conn) {
                        late.replica.receive(serde_json::from_slice(&body).unwrap());
                    }
                }
                world.pump().unwrap();
                world.assert_converged(&["terminal", "phone", "late"]);
                let text = &world.clients["late"].replica.state().items[0].text;
                assert_eq!(text, "01234567891011", "join {join}, rejoin {rejoin}");
            }
        }
    }
}

/// RIG-EVT-006.
#[test]
fn a_stalled_client_delays_nobody_and_catches_up_from_a_snapshot() {
    let mut world = World::open(MemDisk::default(), 1, small()).unwrap();
    two_views(&mut world);
    world.clients.get_mut("phone").unwrap().stalled = true;
    world.provider(turn_with_tool()).unwrap();
    for n in 0..50 {
        world.provider(output("x")).unwrap();
        world.pump().unwrap();
        assert_eq!(
            world.clients["terminal"].replica.state().items[0]
                .text
                .len(),
            n + 1
        );
    }
    let phone = world.clients.get_mut("phone").unwrap();
    phone.stalled = false;
    let before = phone.frames.len();
    world.pump().unwrap();
    world.assert_converged(&["terminal", "phone"]);
    let received = &world.clients["phone"].frames[before..];
    assert!(matches!(received, [HostFrame::Snapshot(_)]), "{received:?}");
}

/// RIG-EVT-006.
#[test]
fn a_client_that_ignores_its_answers_is_not_read_from() {
    let mut world = World::open(MemDisk::default(), 1, small()).unwrap();
    two_views(&mut world);
    world.clients.get_mut("phone").unwrap().stalled = true;
    let conn = world.clients["phone"].conn;
    for n in 0..3 {
        assert!(world.host.accepts_input(conn));
        let command = world.command("phone", &format!("c{n}"), answer("yes"));
        world.send("phone", &ClientFrame::Command(command)).unwrap();
        world.pump().unwrap();
    }
    assert!(!world.host.accepts_input(conn));
    let command = world.command("phone", "c9", answer("yes"));
    world.send("phone", &ClientFrame::Command(command)).unwrap();
    world.clients.get_mut("phone").unwrap().stalled = false;
    world.pump().unwrap();
    assert_eq!(closed(&world, "phone"), Some(CloseReason::TooSlow));
}

/// It is answered under the name of the session that it was meant for, and the
/// connection goes on.
#[test]
fn a_command_for_another_session_is_refused() {
    let mut world = world(&MemDisk::default(), 1);
    two_views(&mut world);
    let mut command = world.command("phone", "c1", submit("go"));
    let right = ClientFrame::Command(command.clone());
    command.session = SessionId::new("another").unwrap();
    let session = command.session.clone();
    world.send("phone", &ClientFrame::Command(command)).unwrap();
    world.pump().unwrap();
    let reason = Reason::WrongSession;
    let results = world.clients["phone"].results();
    assert_eq!(results[0].outcome, Outcome::Refused { reason });
    assert_eq!((&results[0].session, results[0].sequence), (&session, None));
    assert_eq!(world.effects.len(), 1, "only the start of the provider");
    world.send("phone", &right).unwrap();
    world.pump().unwrap();
    let results = world.clients["phone"].results();
    assert_eq!(results[1].outcome, Outcome::Accepted);
}

/// The reasons come in the order that the protocol gives, and nothing is recorded.
/// RIG-CMD-001.
#[test]
fn a_command_that_cannot_be_used_is_refused_and_leaves_no_trace() {
    let disk = MemDisk::default();
    let mut world = world(&disk, 1);
    two_views(&mut world);
    let before = world.host.head();
    let good = ClientFrame::Command(world.command("phone", "c1", submit("go")));
    let good = serde_json::to_value(&good).unwrap();
    type Change = fn(&mut serde_json::Value);
    let wrong_place: Change = |body| {
        body["session"] = "another".into();
        body["incarnation"] = "gone".into();
        body["fence"] = "gone".into();
    };
    let cases: [(Change, Change, Reason); 7] = [
        (|b| b["body"] = 1.into(), wrong_place, Reason::Malformed),
        (|b| b["fence"] = 1.into(), |_| {}, Reason::Malformed),
        (|b| b["schema"] = 1.into(), wrong_place, Reason::Malformed),
        (
            |b| b["kind"] = "later".into(),
            wrong_place,
            Reason::UnknownCommand,
        ),
        (|_| {}, wrong_place, Reason::WrongSession),
        (
            |b| b["incarnation"] = "gone".into(),
            |b| b["fence"] = "gone".into(),
            Reason::WrongIncarnation,
        ),
        (|b| b["fence"] = "gone".into(), |_| {}, Reason::Fenced),
    ];
    let conn = world.clients["phone"].conn;
    for (index, (change, also, reason)) in cases.into_iter().enumerate() {
        let mut frame = good.clone();
        also(&mut frame["body"]);
        change(&mut frame["body"]);
        let body = serde_json::to_vec(&frame).unwrap();
        world.input(Input::Frame { conn, body }).unwrap();
        world.pump().unwrap();
        let results = world.clients["phone"].results();
        assert_eq!(results.len(), index + 1);
        assert_eq!(results[index].command.as_str(), "c1");
        assert_eq!(results[index].outcome, Outcome::Refused { reason });
    }
    assert_eq!(world.host.head(), before);
    assert_eq!(world.effects.len(), 1, "only the start of the provider");
    let body = serde_json::to_vec(&good).unwrap();
    world.input(Input::Frame { conn, body }).unwrap();
    world.pump().unwrap();
    let results = world.clients["phone"].results();
    assert_eq!(results.last().unwrap().outcome, Outcome::Accepted);
}

/// RIG-EVT-006: answers to pings share the limit of the other answers.
#[test]
fn a_ping_is_answered_and_counts_as_an_answer() {
    let mut world = World::open(MemDisk::default(), 1, small()).unwrap();
    two_views(&mut world);
    let before = world.clients["phone"].frames.len();
    let conn = world.clients["phone"].conn;
    world.clients.get_mut("phone").unwrap().stalled = true;
    for n in 7..10 {
        assert!(world.host.accepts_input(conn));
        world.send("phone", &ClientFrame::Ping(Ping { n })).unwrap();
    }
    assert!(!world.host.accepts_input(conn));
    world.clients.get_mut("phone").unwrap().stalled = false;
    world.pump().unwrap();
    // An answer to a ping of the host asks for nothing.
    world
        .send("phone", &ClientFrame::Pong(Ping { n: 1 }))
        .unwrap();
    world.pump().unwrap();
    let pongs = [7, 8, 9].map(|n| HostFrame::Pong(Ping { n }));
    assert_eq!(world.clients["phone"].frames[before..], pongs);
}

/// The log and the other clients learn that a command was rejected and not what
/// it said. A changed command under the same ID is still told apart, also after
/// compaction and a restart.
/// RIG-CMD-005.
#[test]
fn a_rejected_command_leaves_no_content() {
    let disk = MemDisk::default();
    let mut first = World::open(disk.clone(), 1, small()).unwrap();
    two_views(&mut first);
    first.provider(turn_with_tool()).unwrap();
    first.pump().unwrap();
    // The turn is active, so this is not taken.
    let secret = first.command("phone", "c1", submit("my secret plan"));
    let other = first.command("phone", "c1", submit("another plan"));
    let secret = ClientFrame::Command(secret);
    first.send("phone", &secret).unwrap();
    first.pump().unwrap();
    let absent = |disk: &MemDisk| {
        for (name, _) in disk.files() {
            let content = disk.content(&name);
            let found = content.windows(9).any(|part| part == b"my secret");
            assert!(!found, "{name} holds the command");
        }
    };
    absent(&disk);
    for _ in 0..5 {
        first.provider(output("x")).unwrap();
        first.pump().unwrap();
    }
    drop(first);
    let mut world = World::open(disk.clone(), 2, small()).unwrap();
    world.connect("phone").unwrap();
    world.send("phone", &secret).unwrap();
    world.pump().unwrap();
    world.send("phone", &ClientFrame::Command(other)).unwrap();
    world.pump().unwrap();
    absent(&disk);
    assert!(
        disk.files()
            .iter()
            .any(|(name, _)| name.starts_with("snap-"))
    );
    let results = world.clients["phone"].results();
    let outcomes: Vec<_> = results.iter().map(|result| &result.outcome).collect();
    let (busy, reused) = (Reason::Busy, Reason::IdReused);
    assert_eq!(
        outcomes,
        [
            &Outcome::Rejected { reason: busy },
            &Outcome::Refused { reason: reused }
        ]
    );
}

/// Without its key, a client could guess a short command from the digest.
#[test]
fn the_digest_of_a_command_has_a_key_that_no_client_sees() {
    let [first, second] = [1, 2].map(|seed| {
        let disk = MemDisk::default();
        let mut world = world(&disk, seed);
        two_views(&mut world);
        let command = world.command("phone", "c1", submit("yes"));
        world
            .send("phone", &ClientFrame::Command(command.clone()))
            .unwrap();
        world.pump().unwrap();
        let recorded = world.clients["terminal"]
            .events()
            .into_iter()
            .find_map(|event| match event.decode().unwrap() {
                EventBody::CommandRecorded(record) => Some(record.digest),
                _ => None,
            });
        let recorded = recorded.unwrap();
        let log = String::from_utf8_lossy(&disk.content("log-00000000000000000001")).into_owned();
        let (_, key) = log.split_once(r#""digest_key":""#).unwrap();
        let key = key[..64].to_owned();
        let bytes = Bytes32::try_from(key.clone()).unwrap().0;
        let mut mac = Hmac::<Sha256>::new_from_slice(&bytes).unwrap();
        mac.update(&serde_json::to_vec(&command).unwrap());
        let expected = Bytes32(mac.finalize().into_bytes().into());
        assert_eq!(recorded, format!("hmac-sha256:{}", String::from(expected)));
        for client in world.clients.values() {
            assert!(
                !serde_json::to_string(&client.frames)
                    .unwrap()
                    .contains(&key)
            );
        }
        // After a restart the key comes from the log. With another one, a retry
        // would look like a different command.
        let first = world.clients["phone"].results()[0].clone();
        drop(world);
        assert!(
            disk.files()
                .iter()
                .all(|(name, _)| !name.starts_with("snap-"))
        );
        let mut world = World::open(disk, seed + 2, Limits::default()).unwrap();
        world.connect("phone").unwrap();
        world.send("phone", &ClientFrame::Command(command)).unwrap();
        world.pump().unwrap();
        assert_eq!(*world.clients["phone"].results()[0], first);
        key
    });
    assert_ne!(first, second, "each session has its own key");
}

#[test]
fn a_result_follows_the_events_that_explain_it() {
    for limits in [small(), Limits::default()] {
        let mut world = World::open(MemDisk::default(), 1, limits).unwrap();
        two_views(&mut world);
        world.clients.get_mut("phone").unwrap().stalled = true;
        world.provider(turn_with_tool()).unwrap();
        world.provider(approval()).unwrap();
        for _ in 0..8 {
            world.provider(output("x")).unwrap();
        }
        let command = world.command("phone", "c1", answer("no"));
        world.send("phone", &ClientFrame::Command(command)).unwrap();
        world.provider(output("after")).unwrap();
        world.clients.get_mut("phone").unwrap().stalled = false;
        world.pump().unwrap();
        let mut shown = 0;
        for frame in &world.clients["phone"].frames {
            match frame {
                HostFrame::Event(event) => shown = event.cursor.sequence,
                HostFrame::Snapshot(snapshot) => shown = snapshot.cursor.sequence,
                HostFrame::Result(result) => assert!(result.sequence.unwrap() <= shown),
                _ => {}
            }
        }
        assert_eq!(world.clients["phone"].results().len(), 1);
        world.assert_converged(&["terminal", "phone"]);
    }
}

/// RIG-AUTH-002 for a simulated session. The revocation is staged at every
/// position among other input of the same commit.
#[test]
fn a_revoked_device_gets_nothing_more_and_changes_nothing_more() {
    for position in 0..4 {
        let disk = MemDisk::default();
        let mut world = world(&disk, 1);
        two_views(&mut world);
        world.provider(turn_with_tool()).unwrap();
        world.provider(approval()).unwrap();
        world.pump().unwrap();
        let received = world.clients["phone"].frames.len();
        let command = ClientFrame::Command(world.command("phone", "c1", answer("yes")));
        for step in 0..4 {
            if step == position {
                world
                    .input(Input::Revoke {
                        actor: actor("phone"),
                    })
                    .unwrap();
            }
            match step {
                0 => world.provider(output("secret")).unwrap(),
                1 => world.send("phone", &command).unwrap(),
                2 => world.provider(output("secret")).unwrap(),
                _ => {}
            }
        }
        world.pump().unwrap();
        // Not even the event that revoked it, or an answer it was owed.
        let revoked = HostFrame::Closed(Closed {
            reason: CloseReason::Revoked,
        });
        assert_eq!(
            world.clients["phone"].frames[received..],
            *std::slice::from_ref(&revoked),
            "{position}"
        );
        let decided = world.clients["terminal"].replica.state().requests[0].status;
        let committed_first = position > 1;
        assert_eq!(
            decided == RequestStatus::Decided,
            committed_first,
            "{position}"
        );
        assert_eq!(world.effects.len(), 1 + usize::from(committed_first));

        let stored = stored_events(&mut disk.clone()).unwrap();
        let recorded = stored.iter().any(|event| event.kind == "command.recorded");
        assert_eq!(
            recorded, committed_first,
            "{position}: a revoked device left a trace"
        );

        // Replay, snapshot, a stored result and a new command, after a restart too.
        let events = stored.len();
        for _ in 0..2 {
            world.disconnect("phone").unwrap();
            world.connect("phone").unwrap();
            world.send("phone", &command).unwrap();
            world.pump().unwrap();
            assert_eq!(world.clients["phone"].frames.last(), Some(&revoked));
            assert_eq!(world.clients["phone"].frames.len(), received + 2);
            let phone = world.clients.get_mut("phone").unwrap();
            phone.frames.pop();
        }
        assert_eq!(stored_events(&mut disk.clone()).unwrap().len(), events);
        world.provider(output("still running")).unwrap();
        world.pump().unwrap();
        world.assert_converged(&["terminal"]);
        drop(world);
        let mut world = World::open(disk, 2, Limits::default()).unwrap();
        world.connect("phone").unwrap();
        world.send("phone", &command).unwrap();
        world.pump().unwrap();
        assert_eq!(world.clients["phone"].frames, [revoked]);
    }
}

/// RIG-AUTH-004.
#[test]
fn a_device_that_was_never_admitted_gets_nothing() {
    let mut world = world(&MemDisk::default(), 1);
    world.connect("stranger").unwrap();
    world.pump().unwrap();
    let frames = &world.clients["stranger"].frames;
    assert_eq!(
        frames[..],
        [HostFrame::Closed(Closed {
            reason: CloseReason::Unauthorized
        })]
    );
}

/// Found by the simulator: this used to end as a protocol error.
/// RIG-AUTH-004.
#[test]
fn a_device_admitted_after_its_hello_is_still_refused_as_unknown() {
    let mut world = world(&MemDisk::default(), 1);
    world.connect("late").unwrap();
    world.admit("late").unwrap();
    world.pump().unwrap();
    assert_eq!(closed(&world, "late"), Some(CloseReason::Unauthorized));
    world.connect("late").unwrap();
    world.pump().unwrap();
    world.assert_converged(&["late"]);
}

#[test]
fn a_device_key_survives_restart_and_revocation_and_is_never_sent() {
    // Before and after compaction.
    for limits in [Limits::default(), small()] {
        check_key(limits);
    }
}

fn check_key(limits: Limits) {
    let disk = MemDisk::default();
    let key = Key(Bytes32([0xAB; 32]));
    let mut world = World::open(disk.clone(), 1, limits).unwrap();
    two_views(&mut world);
    let (tablet, label) = (actor("tablet"), "tablet".into());
    let admit = Input::Admit {
        actor: tablet.clone(),
        label,
        can: vec![],
        key: Some(key),
    };
    world.input(admit).unwrap();
    world.pump().unwrap();
    world.input(Input::Revoke { actor: tablet }).unwrap();
    for _ in 0..10 {
        world.admit("terminal").unwrap();
        world.pump().unwrap();
    }
    assert_eq!(world.host.keys().get(&actor("tablet")).copied(), Some(key));
    let sent = format!("{:?}", world.clients["phone"].frames);
    assert!(!sent.contains(&"ab".repeat(32)));
    drop(world);
    let world = World::open(disk, 2, limits).unwrap();
    assert_eq!(world.host.keys().get(&actor("tablet")).copied(), Some(key));
    assert_eq!(world.host.keys().get(&actor("phone")).copied(), None);
}

/// Lost history may have held a revocation, so devices have to pair again. This
/// has to hold however often the host is killed while it finds out.
/// RIG-EVT-005, RIG-AUTH-002.
#[test]
fn after_a_loss_no_device_keeps_its_access() {
    let disk = MemDisk::default();
    let mut first = world(&disk, 1);
    let key = Key(Bytes32([3; 32]));
    let admit = Input::Admit {
        actor: actor("tablet"),
        label: "tablet".into(),
        can: vec![CommandKind::Submit],
        key: Some(key),
    };
    first.input(admit).unwrap();
    first.admit("terminal").unwrap();
    first.pump().unwrap();
    let log = "log-00000000000000000001";
    let files = disk.files();
    let &(_, intact) = files.iter().find(|(name, _)| *name == log).unwrap();
    first.provider(turn_with_tool()).unwrap();
    first.pump().unwrap();
    first.provider(output("x")).unwrap();
    first.pump().unwrap();
    drop(first);
    // The intact batch after the damage proves the loss, even if power fails
    // as well.
    disk.corrupt(log, |content| content[intact + 60] ^= 1);
    let undisturbed = disk.fork();
    drop(world(&undisturbed, 2));
    let ops = undisturbed.ops();
    assert!(ops > 0);
    for op in 0..=ops {
        for seed in 0..8 {
            let disk = disk.fork();
            disk.crash_at(op, 100);
            let opened = World::open(disk.clone(), 2, Limits::default()).is_ok();
            assert_eq!(opened, op == ops, "crash at {op}");
            let disk = disk.after_power_loss(&mut Rng(seed));
            let mut world = world(&disk, 3);
            world.connect("tablet").unwrap();
            world.connect("terminal").unwrap();
            world.pump().unwrap();
            let context = format!("crash at {op}, case {seed}");
            let refused = Some(CloseReason::Unauthorized);
            assert_eq!(closed(&world, "tablet"), refused, "{context}");
            assert_eq!(closed(&world, "terminal"), refused, "{context}");
            let events = stored_events(&mut disk.clone()).unwrap();
            let fence = events.iter().position(|event| event.kind == "history.lost");
            let old = &events[fence.unwrap() - 1].cursor.incarnation;
            let first = &events[fence.unwrap()].cursor.incarnation;
            assert_ne!(old, first, "{context}");
            // Access can be given again, also under the same name.
            world.admit("tablet").unwrap();
            world.connect("tablet").unwrap();
            world.pump().unwrap();
            world.assert_converged(&["tablet"]);
        }
    }
}

/// RIG-EVT-005.
#[test]
fn a_command_from_a_lost_history_is_refused_and_leaves_no_trace() {
    let disk = MemDisk::default();
    let mut first = world(&disk, 1);
    two_views(&mut first);
    first.provider(turn_with_tool()).unwrap();
    first.pump().unwrap();
    let old = ClientFrame::Command(first.command("phone", "c1", submit("old")));
    drop(first);
    disk.corrupt("log-00000000000000000001", |content| {
        *content.last_mut().unwrap() ^= 1
    });
    let mut world = world(&disk, 2);
    // Even if the phone has been let in again.
    world.admit("phone").unwrap();
    world.connect("phone").unwrap();
    world.send("phone", &old).unwrap();
    world.pump().unwrap();
    let results = world.clients["phone"].results();
    let refused = Outcome::Refused {
        reason: Reason::WrongIncarnation,
    };
    assert_eq!((&results[0].outcome, results.len()), (&refused, 1));
    assert_eq!(results[0].sequence, None);
    assert_eq!(world.effects, []);
    let stored = stored_events(&mut disk.clone()).unwrap();
    assert!(stored.iter().all(|event| event.kind != "command.recorded"));
}

/// The log is replaced by an older copy, which nothing in it shows. The phone's
/// command was accepted after the copy was made, and its answer never arrived. So
/// the phone sends it again, and the receipt that would stop it is gone.
/// RIG-EVT-005, RIG-CMD-005.
#[test]
fn a_command_from_before_a_restored_copy_is_refused() {
    let disk = MemDisk::default();
    let mut first = world(&disk, 1);
    two_views(&mut first);
    let copy = disk.fork();
    let old = first.command("phone", "c1", submit("old"));
    let old = ClientFrame::Command(old);
    first.send("phone", &old).unwrap();
    first.pump().unwrap();
    assert_eq!(first.clients["phone"].results().len(), 1);
    let phone = first.clients.remove("phone").unwrap();
    let terminal = first.clients.remove("terminal").unwrap();
    let ids = |disk: &MemDisk| -> Vec<EventId> {
        let events = stored_events(&mut disk.clone()).unwrap();
        events.into_iter().map(|event| event.id).collect()
    };
    let (gone, kept) = (ids(&disk), ids(&copy));

    for limits in [Limits::default(), small()] {
        let copy = copy.fork();
        let refused = |world: &mut World<MemDisk>, why: &str| {
            let before = world.clients["phone"].results().len();
            world.send("phone", &old).unwrap();
            world.pump().unwrap();
            let results = world.clients["phone"].results();
            let reason = Reason::Fenced;
            assert_eq!(results.len(), before + 1, "{why}");
            assert_eq!(
                results[before].outcome,
                Outcome::Refused { reason },
                "{why}"
            );
            assert_eq!(results[before].sequence, None, "{why}");
            let dispatched = |task: &Task| matches!(task, Task::Dispatch(..));
            assert!(!world.effects.iter().any(dispatched), "{why}");
        };
        let mut world = World::open(copy.clone(), 2, limits).unwrap();
        world.clients.insert("phone", clone(&phone));
        world.connect("phone").unwrap();
        refused(&mut world, "in the same batch as the attach");
        world.disconnect("phone").unwrap();
        world.connect("phone").unwrap();
        refused(&mut world, "after a reconnect at a position that fits");
        for _ in 0..20 {
            world.provider(ready()).unwrap();
            world.pump().unwrap();
        }
        let shown = clone(&world.clients["phone"]);
        drop(world);
        let mut world = World::open(copy.clone(), 3, limits).unwrap();
        world.clients.insert("phone", shown);
        world.connect("phone").unwrap();
        refused(&mut world, "after a restart");

        // What the person does from here on counts. The terminal acted in the
        // history that is there, so its fence is as it was.
        world.clients.insert("terminal", clone(&terminal));
        let fence = |replica: &zrig_core::Replica, name: &str| {
            let actors = &replica.state().actors;
            let known = actors.iter().find(|known| known.id == actor(name));
            known.unwrap().fence.clone()
        };
        let now = &world.clients["phone"].replica;
        assert_ne!(fence(now, "phone"), fence(&phone.replica, "phone"));
        assert_eq!(fence(now, "terminal"), fence(&terminal.replica, "terminal"));
        let new = world.command("phone", "c2", submit("new"));
        world.send("phone", &ClientFrame::Command(new)).unwrap();
        world.pump().unwrap();
        let results = world.clients["phone"].results();
        assert_eq!(results.last().unwrap().outcome, Outcome::Accepted);
        // No event got an ID that was used after the copy was made.
        for id in ids(&copy) {
            assert!(kept.contains(&id) || !gone.contains(&id), "{id:?}");
        }
    }
}

/// The receipt is there, but the fence is checked first.
/// RIG-EVT-005.
#[test]
fn a_fence_counts_before_a_recorded_answer() {
    let mut world = world(&MemDisk::default(), 1);
    two_views(&mut world);
    let command = ClientFrame::Command(world.command("phone", "c1", submit("go")));
    let other = ClientFrame::Command(world.command("terminal", "c2", submit("go")));
    world.send("phone", &command).unwrap();
    world.pump().unwrap();
    let answers = |world: &World<MemDisk>, name: &str| -> Vec<Outcome> {
        let results = world.clients[name].results();
        results
            .iter()
            .map(|result| result.outcome.clone())
            .collect()
    };
    let sequence = world.host.head();
    let position = unknown_position(&world, sequence);
    let (attached, _) = attach_at(&mut world, 1, Some(position));
    assert_eq!(attached.next, Next::Diverged);
    assert_eq!(attached.head, sequence + 1, "the fence is in the log");
    world.send("phone", &command).unwrap();
    world.send("terminal", &other).unwrap();
    world.pump().unwrap();
    let reason = Reason::Fenced;
    let refused = Outcome::Refused { reason };
    assert_eq!(answers(&world, "phone"), [Outcome::Accepted, refused]);
    // Another actor's command is looked at.
    let reason = Reason::Busy;
    assert_eq!(answers(&world, "terminal"), [Outcome::Rejected { reason }]);
}

fn unknown_position(world: &World<MemDisk>, sequence: u64) -> Position {
    let replica = &world.clients["phone"].replica;
    Position {
        cursor: Cursor {
            incarnation: replica.cursor().unwrap().incarnation.clone(),
            sequence,
        },
        event: EventId::new("gone").unwrap(),
    }
}

/// RIG-EVT-005, RIG-EVT-004.
#[test]
fn a_client_hears_of_its_fence_only_once_it_is_durable() {
    let disk = MemDisk::default();
    let mut world = world(&disk, 1);
    two_views(&mut world);
    let fences = |disk: &MemDisk| {
        let events = stored_events(&mut disk.clone()).unwrap();
        let fences = events.iter().filter(|event| event.kind == "actor.fenced");
        fences.count()
    };
    let attach = ClientFrame::Attach(Attach {
        session: world.host.session().clone(),
        attach: 9,
        after: Some(unknown_position(&world, 1)),
    });
    world.send("phone", &attach).unwrap();
    let conn = world.clients["phone"].conn;
    assert!(world.host.next_frame(conn).is_none());
    assert_eq!(fences(&disk), 0);
    world.host.commit().unwrap();
    assert_eq!(fences(&disk.after_power_loss(&mut Rng(1))), 1);
    let frame = world.host.next_frame(conn).unwrap();
    let frame: HostFrame = serde_json::from_slice(&frame).unwrap();
    assert!(matches!(frame, HostFrame::Attached(a) if a.next == Next::Diverged));
}

/// A client can make up positions, and each costs a write.
/// RIG-EVT-005, RIG-EVT-006.
#[test]
fn a_client_cannot_cause_fences_without_limit() {
    let mut world = world(&MemDisk::default(), 1);
    two_views(&mut world);
    let position = unknown_position(&world, 1);
    let attach = |world: &World<MemDisk>, attach| {
        let session = world.host.session().clone();
        let after = Some(position.clone());
        let attach = Attach {
            session,
            attach,
            after,
        };
        serde_json::to_vec(&ClientFrame::Attach(attach)).unwrap()
    };
    let start = world.host.head();
    // Reconnecting does not help.
    for number in 0..20 {
        world.connect("phone").unwrap();
        world.pump().unwrap();
        let conn = world.clients["phone"].conn;
        let body = attach(&world, 100 + number);
        world.input(Input::Frame { conn, body }).unwrap();
        world.host.commit().unwrap();
        world.pump().unwrap();
        let expected = (number >= 8).then_some(CloseReason::ProtocolError);
        assert_eq!(closed(&world, "phone"), expected, "{number}");
    }
    assert_eq!(world.host.head(), start + 8);
    let conn = world.clients["terminal"].conn;
    let body = attach(&world, 100);
    world.input(Input::Frame { conn, body }).unwrap();
    assert_eq!(
        world.host.head(),
        start + 9,
        "the terminal has its own limit"
    );
    for (now, written) in [(60_999, 9), (61_000, 10)] {
        world.connect("phone").unwrap();
        let conn = world.clients["phone"].conn;
        let body = attach(&world, 200);
        world.host.input(now, Input::Frame { conn, body }).unwrap();
        assert_eq!(world.host.head(), start + written, "{now}");
    }
}

/// An adapter leaves `access` out when it cannot tell whether an operation stays
/// in the sandbox. For some providers that is every command.
/// RIG-AUTH-003.
#[test]
fn an_approval_with_unknown_access_is_declined_and_nobody_can_allow_it() {
    let later = Access::Other("a_later_value".into());
    for access in [None, Some(Access::Expands), Some(later)] {
        let disk = MemDisk::default();
        let mut world = world(&disk, 1);
        two_views(&mut world);
        world.provider(turn_with_tool()).unwrap();
        world.provider(approval_with(access.clone())).unwrap();
        world.pump().unwrap();
        // The provider is told no, and the log names no person.
        let request = RequestId::new("r1").unwrap();
        assert_eq!(world.effects.last(), Some(&Task::Decline(request.clone())));
        let shown = &world.clients["phone"].replica.state().requests[0];
        assert_eq!(shown.status, RequestStatus::Withdrawn);
        assert_eq!(shown.reason, Some(WithdrawReason::ExpandsAccess));
        let done = world.effects.len();
        for (name, id) in [("phone", "c1"), ("terminal", "c2")] {
            let allow = ClientFrame::Command(world.command(name, id, answer("yes")));
            world.send(name, &allow).unwrap();
            world.pump().unwrap();
            let reason = Reason::Withdrawn;
            let results = world.clients[name].results();
            assert_eq!(results[0].outcome, Outcome::Rejected { reason });
        }
        assert_eq!(world.effects.len(), done, "nothing reaches the provider");

        // Also refused while it is open, should the host not have closed it.
        let mut state = State::default();
        for event in stored_events(&mut disk.clone()).unwrap() {
            zrig_core::apply(&mut state, &event);
            if event.kind == "request.opened" {
                break;
            }
        }
        assert_eq!(state.requests[0].status, RequestStatus::Pending);
        let allowed = zrig_core::check_decide(&state, &actor("phone"), &request, 1);
        assert_eq!(allowed, Err(Reason::ExpandsAccess), "{access:?}");
    }
}

/// Session logic that gives a device access again right after a loss, and that has
/// something to do at a tick without anything to record.
struct Careless(StandIn);

impl Logic for Careless {
    type Provider = Vec<EventBody>;
    type Effect = Task;

    fn new() -> Self {
        Self(StandIn::new())
    }
    fn load(saved: &serde_json::value::RawValue) -> Result<Self, String> {
        StandIn::load(saved).map(Self)
    }
    fn save(&self) -> Result<Box<serde_json::value::RawValue>, String> {
        self.0.save()
    }
    fn state(&self) -> &State {
        self.0.state()
    }
    fn apply(&mut self, event: &Event) {
        self.0.apply(event);
    }
    fn decide(&self, cause: Cause<Self::Provider>, ids: &mut Ids) -> Decision<Task> {
        let lost = matches!(cause, Cause::Restarted { lost_from: Some(_) });
        let tick = matches!(cause, Cause::Tick);
        let mut decision = self.0.decide(cause, ids);
        if tick {
            decision.effects.push(Task::StartRun(7));
        }
        if lost {
            let admitted = ActorAdmitted {
                actor: actor("tablet"),
                label: "tablet".into(),
                can: Vec::new(),
            };
            decision.events.push(admitted.into());
        }
        decision
    }
}

/// RIG-EVT-005: the host does not take the word of the session logic for it.
#[test]
fn a_session_that_keeps_access_after_a_loss_does_not_open() {
    let disk = MemDisk::default();
    let mut first = world(&disk, 1);
    let admit = Input::Admit {
        actor: actor("tablet"),
        label: "tablet".into(),
        can: Vec::new(),
        key: Some(Key(Bytes32([3; 32]))),
    };
    first.input(admit).unwrap();
    first.pump().unwrap();
    first.provider(ready()).unwrap();
    first.pump().unwrap();
    drop(first);
    let limits = Limits::default();
    Host::<Careless, _>::open(disk.fork(), ids(2), limits, 1).unwrap();
    disk.corrupt("log-00000000000000000001", |content| {
        *content.last_mut().unwrap() ^= 1
    });
    let events = stored_events(&mut disk.clone()).unwrap();
    let admitted = Host::<Careless, _>::open(disk.clone(), ids(2), limits, 1);
    assert!(matches!(admitted, Err(HostError::Unfenced)));
    assert_eq!(stored_events(&mut disk.clone()).unwrap(), events);
    World::open(disk, 2, limits).unwrap();
}

#[test]
fn an_effect_without_an_event_is_released_with_its_own_commit() {
    let disk = MemDisk::default();
    let limits = Limits::default();
    let mut host = Host::<Careless, _>::open(disk.clone(), ids(1), limits, 1).unwrap();
    while host.next_effect().is_some() {}
    let head = host.head();
    host.input(1, Input::Tick).unwrap();
    assert_eq!(host.next_effect(), None);
    host.commit().unwrap();
    assert_eq!(host.next_effect(), Some(Task::StartRun(7)));
    assert_eq!(host.head(), head);
    drop(host);
    World::open(disk, 2, limits).unwrap();
}

/// Connects `name` by hand and returns the answer to an attach at `after`, with
/// what follows it.
fn attach_at(
    world: &mut World<MemDisk>,
    number: u64,
    after: Option<Position>,
) -> (Attached, Vec<HostFrame>) {
    let conn = ConnId(1000 + number);
    let session = world.host.session().clone();
    let hello = ClientFrame::Hello(Hello {
        schemas: vec![SCHEMA],
        client: "test".into(),
    });
    let attach = ClientFrame::Attach(Attach {
        session,
        attach: number,
        after,
    });
    let actor = actor("phone");
    world.input(Input::Connected { conn, actor }).unwrap();
    for frame in [hello, attach] {
        let body = serde_json::to_vec(&frame).unwrap();
        world.input(Input::Frame { conn, body }).unwrap();
    }
    world.host.commit().unwrap();
    let next = |world: &mut World<MemDisk>| {
        let body = world.host.next_frame(conn)?;
        Some(serde_json::from_slice::<HostFrame>(&body).unwrap())
    };
    assert!(matches!(next(world), Some(HostFrame::Welcome(_))));
    let Some(HostFrame::Attached(attached)) = next(world) else {
        panic!("not attached");
    };
    let rest = std::iter::from_fn(|| next(world)).collect();
    (attached, rest)
}

/// Every event says whether it ends its commit, and a result names that end.
#[test]
fn a_commit_is_marked_on_its_last_event_only() {
    let disk = MemDisk::default();
    let mut world = world(&disk, 1);
    two_views(&mut world);
    let command = world.command("phone", "c1", submit("go"));
    for _ in 0..2 {
        let frame = ClientFrame::Command(command.clone());
        world.send("phone", &frame).unwrap();
        world.pump().unwrap();
    }
    let events = world.clients["terminal"].events();
    let from = events
        .iter()
        .position(|event| event.kind == "command.recorded");
    let commit = &events[from.unwrap() - 1..];
    let marks: Vec<_> = commit.iter().map(|event| event.ends_commit).collect();
    assert_eq!(marks, [false, false, true]);
    // The retry is told the same as the first time.
    let end = Some(commit[2].cursor.sequence);
    let told: Vec<_> = world.clients["phone"].results();
    assert_eq!(
        told.iter().map(|r| r.sequence).collect::<Vec<_>>(),
        [end; 2]
    );
    assert_eq!(
        stored_events(&mut disk.clone()).unwrap().last(),
        Some(commit[2])
    );
}

/// For every position in the log and every size of the history: events go on
/// only from the end of a commit, and they begin with a whole commit.
#[test]
fn no_position_inside_a_commit_is_continued() {
    let disk = MemDisk::default();
    let mut first = world(&disk, 1);
    two_views(&mut first);
    first.provider(turn_with_tool()).unwrap();
    first.provider(output("a")).unwrap();
    first.provider(approval()).unwrap();
    first.pump().unwrap();
    let answer = first.command("phone", "c1", answer("yes"));
    first.send("phone", &ClientFrame::Command(answer)).unwrap();
    first.pump().unwrap();
    let events = stored_events(&mut disk.clone()).unwrap();
    drop(first);
    let mut answers = std::collections::BTreeMap::new();
    for history in 0..=events.len() + 2 {
        let limits = Limits {
            history,
            ..Limits::default()
        };
        let mut world = World::open(disk.fork(), 2, limits).unwrap();
        for (number, event) in (1..).zip(&events) {
            let after = Position {
                cursor: event.cursor.clone(),
                event: event.id.clone(),
            };
            let (attached, rest) = attach_at(&mut world, number, Some(after));
            assert_eq!(attached.attach, number);
            let context = format!("history {history}, after {number}");
            match (&rest[..], attached.next) {
                ([HostFrame::Event(next), ..], Next::Events) => {
                    assert!(event.ends_commit, "{context}");
                    assert_eq!(next.cursor.sequence, event.cursor.sequence + 1, "{context}");
                }
                // The host has the event, so this is no reason for a new fence.
                ([HostFrame::Snapshot(snapshot)], Next::Snapshot) => {
                    assert_eq!(snapshot.attach, number, "{context}");
                    assert_eq!(snapshot.cursor.sequence, attached.head, "{context}");
                    let kept = attached.head - event.cursor.sequence;
                    let dropped = kept > history as u64;
                    assert!(dropped || !event.ends_commit, "{context}");
                }
                other => panic!("{context}: {other:?}"),
            }
            *answers.entry(format!("{:?}", attached.next)).or_insert(0) += 1;
        }
    }
    assert_eq!(answers.len(), 2, "{answers:?}");
}

/// A client gives up on a commit of more than 256 events, so it must get past
/// one without seeing it as events.
#[test]
fn a_commit_that_is_too_long_for_clients_does_not_stop_them() {
    for (length, replaced) in [(MAX_COMMIT, false), (MAX_COMMIT + 1, true)] {
        let disk = MemDisk::default();
        let mut world = world(&disk, 1);
        two_views(&mut world);
        world.provider(turn_with_tool()).unwrap();
        world.pump().unwrap();
        world.disconnect("phone").unwrap();
        world.provider(vec![output("x").remove(0); length]).unwrap();
        world.pump().unwrap();
        world.provider(output("y")).unwrap();
        world.connect("phone").unwrap();
        world.pump().unwrap();
        world.assert_converged(&["terminal", "phone"]);
        for client in world.clients.values() {
            let snapshot = |frame: &HostFrame| matches!(frame, HostFrame::Snapshot(_));
            let context = format!("{length} events, {}", client.actor);
            assert_eq!(client.frames.iter().any(snapshot), replaced, "{context}");
        }
        // The same holds for a host that finds it in the log.
        drop(world);
        let mut world = World::open(disk, 2, Limits::default()).unwrap();
        world.connect("phone").unwrap();
        world.pump().unwrap();
        world.assert_converged(&["phone"]);
    }
}

/// Large events use up the history by size long before they do by number.
/// RIG-EVT-006.
#[test]
fn history_and_log_are_limited_by_size_too() {
    let disk = MemDisk::default();
    let limits = Limits {
        history_bytes: 10_000,
        bytes_per_snapshot: 20_000,
        ..Limits::default()
    };
    let mut world = World::open(disk.clone(), 1, limits).unwrap();
    two_views(&mut world);
    world.provider(turn_with_tool()).unwrap();
    world.pump().unwrap();
    world.clients.get_mut("phone").unwrap().stalled = true;
    // Each is larger than a quarter of the history, and one is larger than all.
    for size in [3_000, 3_000, 3_000, 3_000, 12_000, 3_000] {
        world.provider(output(&"x".repeat(size))).unwrap();
        world.pump().unwrap();
    }
    assert!(
        disk.files()
            .iter()
            .any(|(name, _)| name.starts_with("snap-"))
    );
    let phone = world.clients.get_mut("phone").unwrap();
    phone.stalled = false;
    let before = phone.frames.len();
    world.pump().unwrap();
    world.assert_converged(&["terminal", "phone"]);
    let received = &world.clients["phone"].frames[before..];
    assert!(matches!(received, [HostFrame::Snapshot(_)]));
    // The large ones no longer count, so a short absence is replayed again.
    world.clients.get_mut("phone").unwrap().stalled = true;
    for _ in 0..2 {
        world.provider(output("y")).unwrap();
        world.pump().unwrap();
    }
    let phone = world.clients.get_mut("phone").unwrap();
    phone.stalled = false;
    let before = phone.frames.len();
    world.pump().unwrap();
    let received = &world.clients["phone"].frames[before..];
    assert!(matches!(
        received,
        [HostFrame::Event(_), HostFrame::Event(_)]
    ));
    // The terminal kept up, so it never needed one.
    let terminal = &world.clients["terminal"].frames;
    assert!(
        !terminal
            .iter()
            .any(|frame| matches!(frame, HostFrame::Snapshot(_)))
    );
}

#[test]
fn debug_output_has_no_session_content() {
    let mut world = world(&MemDisk::default(), 1);
    two_views(&mut world);
    let command = world.command("phone", "c1", submit("private text"));
    world.send("phone", &ClientFrame::Command(command)).unwrap();
    world.pump().unwrap();
    let debug = format!("{:?}", world.host);
    assert!(debug.contains("head"), "{debug}");
    assert!(!debug.contains("private"), "{debug}");
}

/// The store directory is replaced by an older copy of itself.
/// RIG-EVT-005.
#[test]
fn a_client_from_a_future_that_was_rolled_back_is_told_and_others_are_not() {
    let disk = MemDisk::default();
    let mut first = world(&disk, 1);
    two_views(&mut first);
    first.disconnect("terminal").unwrap();
    let copy = disk.fork();
    first.provider(turn_with_tool()).unwrap();
    first.pump().unwrap();
    let ahead = first.clients.remove("phone").unwrap();
    let behind = first.clients.remove("terminal").unwrap();

    // The new history grows past the position the phone holds.
    for more in [0, 3, 30] {
        let mut world = World::open(copy.fork(), 2, small()).unwrap();
        world.clients.insert("phone", clone(&ahead));
        world.clients.insert("terminal", clone(&behind));
        world.provider(turn_with_tool()).unwrap();
        for _ in 0..more {
            world.provider(output("x")).unwrap();
            world.pump().unwrap();
        }
        world.connect("phone").unwrap();
        world.connect("terminal").unwrap();
        world.pump().unwrap();
        let next = |name: &str| {
            world.clients[name]
                .frames
                .iter()
                .rev()
                .find_map(|frame| match frame {
                    HostFrame::Attached(attached) => Some(attached.next),
                    _ => None,
                })
        };
        assert_eq!(next("phone"), Some(Next::Diverged), "{more}");
        assert_ne!(next("terminal"), Some(Next::Diverged), "{more}");
        world.assert_converged(&["terminal", "phone"]);
    }
}

fn clone(client: &Client) -> Client {
    Client {
        conn: ConnId(0),
        actor: client.actor.clone(),
        replica: client.replica.clone(),
        frames: Vec::new(),
        stalled: false,
    }
}

/// RIG-EVT-005.
#[test]
fn a_loss_starts_a_new_incarnation_that_old_positions_do_not_match() {
    let disk = MemDisk::default();
    let mut first = world(&disk, 1);
    two_views(&mut first);
    // This one stopped at an event that survives.
    first.disconnect("terminal").unwrap();
    let terminal = first.clients.remove("terminal").unwrap();
    first.provider(turn_with_tool()).unwrap();
    first.pump().unwrap();
    let phone = first.clients.remove("phone").unwrap();
    let old = phone.replica.cursor().unwrap().clone();
    drop(first);
    disk.corrupt("log-00000000000000000001", |content| {
        *content.last_mut().unwrap() ^= 1
    });
    let mut world = world(&disk, 2);
    world.clients.insert("phone", phone);
    world.clients.insert("terminal", clone(&terminal));
    for name in ["terminal", "phone"] {
        world.admit(name).unwrap();
    }
    world.connect("phone").unwrap();
    world.connect("terminal").unwrap();
    world.provider(output("x")).unwrap();
    world.pump().unwrap();
    world.assert_converged(&["terminal", "phone"]);
    world.admit("new").unwrap();
    world.connect("new").unwrap();
    world.pump().unwrap();
    world.assert_converged(&["terminal", "phone", "new"]);
    let new = world.clients.remove("new").unwrap();
    assert!(matches!(
        new.frames[..],
        [
            HostFrame::Welcome(_),
            HostFrame::Attached(_),
            HostFrame::Snapshot(_)
        ]
    ));
    // Even the terminal may have had a command accepted in the part that was lost.
    for client in world.clients.values() {
        let diverged = |frame: &HostFrame| matches!(frame, HostFrame::Attached(attached) if attached.next == Next::Diverged);
        assert!(client.frames.iter().any(diverged), "{}", client.actor);
    }
    let phone = &world.clients["phone"];
    assert_ne!(phone.replica.cursor().unwrap().incarnation, old.incarnation);
    assert!(
        phone.replica.state().turns.is_empty(),
        "the lost turn is still shown"
    );
}

#[test]
fn a_client_that_breaks_the_protocol_is_closed() {
    let hello = |schemas: &str| {
        format!(r#"{{"kind":"hello","body":{{"schemas":{schemas},"client":"x"}}}}"#)
    };
    let good = hello("[0]");
    let cases: [(&[&str], CloseReason); 8] = [
        (&["nonsense"], CloseReason::ProtocolError),
        (
            &[r#"{"kind":"detach","body":{"session":"s"}}"#],
            CloseReason::ProtocolError,
        ),
        // It could be answered, but nothing counts before `hello`.
        (
            &[r#"{"kind":"command","body":{"session":"s","id":"c1"}}"#],
            CloseReason::ProtocolError,
        ),
        (&[&good, &good], CloseReason::ProtocolError),
        (
            &[&good, r#"{"kind":"later","body":{}}"#],
            CloseReason::ProtocolError,
        ),
        // Unreadable, and it does not even say which command it is.
        (
            &[&good, r#"{"kind":"command","body":{"session":"s"}}"#],
            CloseReason::ProtocolError,
        ),
        (
            &[
                &good,
                r#"{"kind":"attach","body":{"session":"s","id":"c1"}}"#,
            ],
            CloseReason::ProtocolError,
        ),
        (&[&hello("[7]")], CloseReason::UnsupportedSchema),
    ];
    for (bodies, reason) in cases {
        let mut world = world(&MemDisk::default(), 1);
        world.admit("phone").unwrap();
        let conn = ConnId(1);
        world
            .input(Input::Connected {
                conn,
                actor: actor("phone"),
            })
            .unwrap();
        for body in bodies {
            world
                .input(Input::Frame {
                    conn,
                    body: body.as_bytes().to_vec(),
                })
                .unwrap();
        }
        world.pump().unwrap();
        let mut last = None;
        while let Some(body) = world.host.next_frame(conn) {
            last = Some(serde_json::from_slice(&body).unwrap());
        }
        assert_eq!(
            last,
            Some(HostFrame::Closed(Closed { reason })),
            "{bodies:?}"
        );
    }
}

#[test]
fn stopping_tells_every_client() {
    let mut world = world(&MemDisk::default(), 1);
    two_views(&mut world);
    world.input(Input::Stop).unwrap();
    world.pump().unwrap();
    for name in ["terminal", "phone"] {
        assert_eq!(closed(&world, name), Some(CloseReason::HostStopping));
    }
}

/// A session with every kind of step. Stops at the first failure.
fn scenario(
    disk: &MemDisk,
    seen: &mut Vec<Event>,
    effects: &mut Vec<Task>,
) -> Result<(), HostError> {
    let mut world = World::open(
        disk.clone(),
        1,
        Limits {
            history: 100,
            ..small()
        },
    )?;
    let result = (|| {
        for name in ["terminal", "phone"] {
            world.admit(name)?;
            world.connect(name)?;
        }
        world.provider(ready())?;
        world.pump()?;
        let command = world.command("terminal", "c1", submit("go"));
        world.send("terminal", &ClientFrame::Command(command))?;
        world.pump()?;
        world.provider(turn_with_tool())?;
        world.provider(approval())?;
        world.pump()?;
        for (name, option) in [("phone", "yes"), ("terminal", "no")] {
            let command = world.command(name, name, answer(option));
            world.send(name, &ClientFrame::Command(command))?;
        }
        world.pump()?;
        world.input(Input::Revoke {
            actor: actor("phone"),
        })?;
        world.pump()
    })();
    for client in world.clients.values() {
        seen.extend(client.events().into_iter().cloned());
    }
    effects.append(&mut world.effects);
    result
}

/// Kill the host at every storage operation, with and without power loss.
/// Whatever a client saw or the driver was told to do must still be on record.
/// RIG-EVT-004, RIG-CMD-004.
#[test]
fn everything_published_or_dispatched_survives_every_crash() {
    let whole = MemDisk::default();
    scenario(&whole, &mut Vec::new(), &mut Vec::new()).unwrap();
    let mut dispatched = 0;
    for op in 0..whole.ops() {
        let disk = MemDisk::default();
        disk.crash_at(op, 100);
        let (mut seen, mut effects) = (Vec::new(), Vec::new());
        scenario(&disk, &mut seen, &mut effects).unwrap_err();
        dispatched += effects.len();
        let mut survivors = vec![disk.after_kill()];
        survivors
            .extend((0..12).map(|seed| disk.after_power_loss(&mut Rng(seed << 32 | op as u64))));
        for (case, disk) in survivors.into_iter().enumerate() {
            let context = format!("crash at {op}, case {case}");
            let mut world = World::open(disk, 2, Limits::default())
                .unwrap_or_else(|error| panic!("{context}: {error}"));
            // Only a session that never came to exist starts its provider.
            let repeated = std::mem::take(&mut world.effects);
            world.admit("checker").unwrap();
            world.connect("checker").unwrap();
            world.pump().unwrap();
            if !effects.is_empty() {
                assert_eq!(
                    [repeated, std::mem::take(&mut world.effects)].concat(),
                    [],
                    "{context}"
                );
            }
            let checker = &world.clients["checker"];
            let state = checker.replica.state();
            let head = checker.replica.cursor().unwrap().sequence;
            for event in &seen {
                assert!(
                    event.cursor.sequence < head,
                    "{context}: a published event is gone"
                );
                assert_eq!(event.session, *world.host.session(), "{context}");
                if let Some(stored) = checker.events().iter().find(|e| e.cursor == event.cursor) {
                    assert_eq!(*stored, event, "{context}: a published event changed");
                }
            }
            for effect in &effects {
                let Task::Dispatch(id, ..) = effect else {
                    continue;
                };
                let on_items = state.items.iter().filter_map(|item| item.dispatch.as_ref());
                let decisions = state.requests.iter().filter_map(|r| r.decision.as_ref());
                let known = on_items.chain(decisions.filter_map(|d| d.dispatch.as_ref()));
                let found = known.into_iter().find(|dispatch| dispatch.id == *id);
                let status = found.map(|dispatch| dispatch.status);
                assert_eq!(status, Some(DispatchStatus::Unresolved), "{context}");
            }
            // Two opposite answers were sent. One at most was ever accepted.
            assert!(state.requests.len() <= 1);
        }
    }
    assert!(dispatched > 0);
}
