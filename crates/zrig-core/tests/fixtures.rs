//! Runs the golden fixtures shared with the Swift client.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use zrig_core::proto::*;
use zrig_core::{
    Delivery, Replica, Sync, apply, check_decide, check_interrupt, digest, offered, tools_may_run,
    total_usage,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    name: String,
    requirements: Vec<String>,
    #[serde(rename = "about")]
    _about: String,
    events: Vec<Value>,
    steps: Vec<Step>,
}

/// See fixtures/protocol/v0/README.md.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Attach(Value),
    Frame(Value),
    Deliver(Vec<String>),
    Disconnect(SessionId),
    Unreadable(SessionId),
    Status(Value),
    Controls(Value),
    Offered(Value),
    Command(Value),
    Resend(Value),
    SendsAgain(Value),
    Settled(Value),
    Reconnect(Value),
    ToolsMayRun(Value),
    TotalUsage(Value),
    Expect(Value),
}

fn load() -> Vec<Fixture> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol/v0");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    paths
        .iter()
        .map(|path| {
            let fixture: Fixture = serde_json::from_str(&std::fs::read_to_string(path).unwrap())
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            assert_eq!(
                Some(fixture.name.as_str()),
                path.file_stem().unwrap().to_str()
            );
            assert!(!fixture.requirements.is_empty(), "{}", fixture.name);
            fixture
        })
        .collect()
}

fn event(value: &Value) -> Event {
    serde_json::from_value(value.clone()).unwrap()
}

fn session(value: &Value) -> SessionId {
    serde_json::from_value(value.clone()).unwrap()
}

/// RIG-REN-001, RIG-EVT-001, RIG-EVT-002, RIG-EVT-003
#[test]
fn every_checkpoint_matches() {
    for fixture in load() {
        let log: BTreeMap<&str, &Value> = fixture
            .events
            .iter()
            .map(|event| (event["id"].as_str().unwrap(), event))
            .collect();
        assert_eq!(log.len(), fixture.events.len(), "{}: IDs", fixture.name);
        let mut replicas: BTreeMap<SessionId, Replica> = BTreeMap::new();
        // Whether the client may send its unanswered commands again.
        let mut resend: BTreeMap<SessionId, bool> = BTreeMap::new();
        let mut checks = 0;

        for (index, step) in fixture.steps.into_iter().enumerate() {
            let at = format!("{} step {}", fixture.name, index + 1);
            let (expected, actual) = match step {
                Step::Attach(expected) => {
                    let replica = replica(&mut replicas, session(&expected["session"]));
                    let actual = serde_json::to_value(replica.attach()).unwrap();
                    (expected, actual)
                }
                Step::Frame(frame) => {
                    match receive(&mut replicas, frame, &at) {
                        Some((session, Delivery::Attached { confirmed })) => {
                            resend.insert(session, confirmed);
                        }
                        Some((session, Delivery::Stopped)) => {
                            resend.insert(session, false);
                        }
                        _ => {}
                    }
                    continue;
                }
                Step::Deliver(ids) => {
                    for id in ids {
                        let event = log.get(id.as_str()).unwrap_or_else(|| panic!("{at}: {id}"));
                        receive(&mut replicas, json!({"kind": "event", "body": event}), &at);
                    }
                    continue;
                }
                Step::Disconnect(session) => {
                    replicas.get_mut(&session).unwrap().disconnected();
                    continue;
                }
                Step::Unreadable(session) => {
                    replicas.get_mut(&session).unwrap().unreadable();
                    continue;
                }
                Step::Status(expected) => {
                    let actual = checkpoint(&replicas, &expected, &["state", "blocked"]);
                    (expected, actual)
                }
                Step::Controls(expected) => {
                    let actual = checkpoint(&replicas, &expected, &["cursor", "sync", "state"]);
                    (expected, actual)
                }
                Step::Offered(mut expected) => {
                    let requests = &replicas[&session(&expected["session"])].state().requests;
                    let request = requests
                        .iter()
                        .find(|r| expected["request"] == r.id.as_str());
                    let options = offered(&request.unwrap().ask);
                    let ids: Vec<&str> = options.iter().map(|option| option.id.as_str()).collect();
                    (expected["options"].take(), json!(ids))
                }
                Step::Command(mut expected) => {
                    let viewer = serde_json::from_value(expected["viewer"].take()).unwrap();
                    let expected = expected["command"].take();
                    let id = serde_json::from_value(expected["id"].clone()).unwrap();
                    let body = json!({"kind": expected["kind"], "body": expected["body"]});
                    let body = serde_json::from_value(body).unwrap();
                    let session = session(&expected["session"]);
                    let replica = replicas.get_mut(&session).unwrap();
                    let actual = serde_json::to_value(replica.command(&viewer, id, body)).unwrap();
                    (expected, actual)
                }
                Step::Resend(mut expected) => {
                    let actual = resend[&session(&expected["session"])];
                    (expected["allowed"].take(), json!(actual))
                }
                Step::SendsAgain(mut expected) => {
                    let session = session(&expected["session"]);
                    let commands = replicas.get_mut(&session).unwrap().resend();
                    let ids: Vec<_> = commands.iter().map(|command| &command.id).collect();
                    (expected["commands"].take(), json!(ids))
                }
                Step::Settled(mut expected) => {
                    let session = session(&expected["session"]);
                    let settled = replicas.get_mut(&session).unwrap().settled();
                    let settled = settled.iter().map(|settled| {
                        let mut value = match &settled.outcome {
                            Some(outcome) => serde_json::to_value(outcome).unwrap(),
                            None => json!({"status": "unknown"}),
                        };
                        value["command"] = json!(settled.command.id);
                        value
                    });
                    (expected["commands"].take(), settled.collect())
                }
                Step::Reconnect(mut expected) => {
                    let replica = &replicas[&session(&expected["session"])];
                    let Sync::Closed { reason } = replica.sync() else {
                        panic!("{at}: still connected");
                    };
                    (expected["allowed"].take(), json!(!reason.is_final()))
                }
                Step::ToolsMayRun(mut expected) => {
                    let state = replicas[&session(&expected["session"])].state();
                    let turns = state.turns.iter().map(|turn| &turn.id);
                    let turns: Vec<_> = turns.filter(|turn| tools_may_run(state, turn)).collect();
                    (expected["turns"].take(), json!(turns))
                }
                Step::TotalUsage(mut expected) => {
                    let state = replicas[&session(&expected["session"])].state();
                    (expected["total"].take(), json!(total_usage(state)))
                }
                Step::Expect(expected) => {
                    let actual = checkpoint(&replicas, &expected, &[]);
                    (expected, actual)
                }
            };
            assert!(
                actual == expected,
                "{at}\nexpected {expected:#}\nactual {actual:#}"
            );
            checks += 1;
        }
        assert!(checks > 0, "{} checks nothing", fixture.name);
    }
}

fn replica(replicas: &mut BTreeMap<SessionId, Replica>, session: SessionId) -> &mut Replica {
    replicas
        .entry(session.clone())
        .or_insert_with(|| Replica::new(session))
}

/// The replica an expectation names, as its viewer sees it, with both names and
/// without the members in `leave_out`.
fn checkpoint(
    replicas: &BTreeMap<SessionId, Replica>,
    expected: &Value,
    leave_out: &[&str],
) -> Value {
    let viewer: ActorId = serde_json::from_value(expected["viewer"].clone()).unwrap();
    let replica = &replicas[&session(&expected["session"])];
    let mut actual = serde_json::to_value(replica.checkpoint(&viewer)).unwrap();
    for name in ["session", "viewer"] {
        actual[name] = expected[name].clone();
    }
    for name in leave_out {
        actual.as_object_mut().unwrap().remove(*name);
    }
    actual
}

/// What happened to the frame, if it was for one session.
fn receive(
    replicas: &mut BTreeMap<SessionId, Replica>,
    frame: Value,
    at: &str,
) -> Option<(SessionId, Delivery)> {
    let frame: HostFrame =
        serde_json::from_value(frame).unwrap_or_else(|error| panic!("{at}: {error}"));
    let session = match &frame {
        HostFrame::Attached(body) => &body.session,
        HostFrame::Snapshot(body) => &body.session,
        HostFrame::Event(body) => &body.session,
        HostFrame::Result(body) => &body.session,
        HostFrame::Other(kind) => panic!("{at}: unknown frame {kind}"),
        HostFrame::Welcome(_) | HostFrame::Ping(_) | HostFrame::Pong(_) | HostFrame::Closed(_) => {
            for replica in replicas.values_mut() {
                replica.receive(frame.clone());
            }
            return None;
        }
    }
    .clone();
    let delivery = replica(replicas, session.clone()).receive(frame);
    Some((session, delivery))
}

type Log = BTreeMap<u64, Event>;

/// The committed events of each session and incarnation, by sequence.
fn logs(fixture: &Fixture) -> BTreeMap<(SessionId, IncarnationId), Log> {
    let mut logs: BTreeMap<_, Log> = BTreeMap::new();
    for value in &fixture.events {
        let event = event(value);
        let (session, cursor) = (event.session.clone(), event.cursor.clone());
        let log = logs.entry((session, cursor.incarnation)).or_default();
        let other = log.insert(cursor.sequence, event);
        assert_eq!(other, None, "{}: two events at one place", fixture.name);
    }
    // An incarnation that starts from a snapshot cannot be replayed.
    logs.retain(|_, log| log.contains_key(&1));
    logs
}

fn replay(log: &Log, upto: u64) -> State {
    let mut state = State::default();
    for sequence in 1..=upto {
        apply(&mut state, &log[&sequence]);
    }
    state
}

/// RIG-EVT-002: whatever the delivery, a live replica equals an ordered replay.
#[test]
fn live_replicas_equal_an_ordered_replay() {
    let mut checks = 0;
    for fixture in load() {
        let logs = logs(&fixture);
        for step in &fixture.steps {
            let Step::Expect(expected) = step else {
                continue;
            };
            if expected["sync"] != serde_json::to_value(Sync::Live).unwrap() {
                continue;
            }
            let cursor: Cursor = serde_json::from_value(expected["cursor"].clone()).unwrap();
            let key = (session(&expected["session"]), cursor.incarnation);
            let Some(log) = logs.get(&key) else { continue };
            let state = serde_json::to_value(replay(log, cursor.sequence)).unwrap();
            let (name, sequence) = (&fixture.name, cursor.sequence);
            assert_eq!(state, expected["state"], "{name} at {sequence}");
            checks += 1;
        }
    }
    assert!(checks > 0);
}

/// RIG-REC-001: a client that starts from a snapshot after any commit, and gets the
/// events after it, ends like one that got every event.
#[test]
fn a_snapshot_and_the_rest_equal_the_whole_log() {
    let mut checks = 0;
    for fixture in load() {
        for ((session, incarnation), log) in logs(&fixture) {
            let head = *log.keys().last().unwrap();
            let whole = replay(&log, head);
            for (&sequence, last) in log.iter().filter(|(_, event)| event.ends_commit) {
                let mut replica = Replica::new(session.clone());
                let attach = replica.attach().attach;
                replica.receive(HostFrame::Attached(Attached {
                    session: session.clone(),
                    attach,
                    incarnation: incarnation.clone(),
                    head: sequence,
                    next: Next::Snapshot,
                }));
                let snapshot = HostFrame::Snapshot(Snapshot {
                    schema: SCHEMA,
                    session: session.clone(),
                    attach,
                    cursor: last.cursor.clone(),
                    event: last.id.clone(),
                    state: replay(&log, sequence),
                });
                let text = serde_json::to_string(&snapshot).unwrap();
                let snapshot = serde_json::from_str(&text).unwrap();
                assert_eq!(replica.receive(snapshot), Delivery::Applied(0));
                for event in log.range(sequence + 1..).map(|(_, event)| event) {
                    replica.receive(HostFrame::Event(event.clone()));
                }
                assert_eq!(*replica.sync(), Sync::Live);
                let name = &fixture.name;
                assert_eq!(*replica.state(), whole, "{name} from {sequence}");
                checks += 1;
            }
        }
    }
    assert!(checks > 0);
}

/// RIG-EVT-003: reading and writing an event keeps every member.
#[test]
fn every_event_survives_a_rewrite() {
    for fixture in load() {
        for value in &fixture.events {
            let text = serde_json::to_string(&event(value)).unwrap();
            assert_eq!(&serde_json::from_str::<Value>(&text).unwrap(), value);
        }
    }
}

/// RIG-CMD-001, RIG-CMD-002: a view lists only what is still open. A command that
/// comes too late is told why, and the first reason that applies counts.
#[test]
fn a_late_command_is_told_why() {
    let phone = ActorId::new("act_phone").unwrap();
    let state = |name: &str, upto| {
        let fixture = load().into_iter().find(|fixture| fixture.name == name);
        let logs = logs(&fixture.unwrap());
        replay(logs.first_key_value().unwrap().1, upto)
    };
    let interrupt = |state: &State, turn: &str| {
        let turn = TurnId::new(turn).unwrap();
        check_interrupt(state, &phone, &turn).unwrap_err()
    };
    let decide = |state: &State, request: &str, revision| {
        let request = RequestId::new(request).unwrap();
        check_decide(state, &phone, &request, revision).unwrap_err()
    };

    let over = state("interrupt", 34);
    assert_eq!(interrupt(&over, "trn_9"), Reason::UnknownTurn);
    assert_eq!(interrupt(&over, "trn_1"), Reason::TurnEnded);
    assert_eq!(decide(&over, "req_99", 1), Reason::UnknownRequest);
    assert_eq!(decide(&over, "req_1", 2), Reason::Withdrawn);
    assert_eq!(decide(&over, "req_9", 2), Reason::StaleRevision);
    assert_eq!(decide(&over, "req_9", 1), Reason::Interrupted);

    assert_eq!(
        decide(&state("question", 9), "req_1", 1),
        Reason::StaleRevision
    );
    assert_eq!(
        decide(&state("question", 10), "req_1", 1),
        Reason::AlreadyDecided
    );
}

/// RIG-EVT-003: this crate writes every kind as the fixtures show it, with the same
/// `skippable`. A wrong one would let an older reader act on what it cannot judge.
#[test]
fn new_events_are_written_like_the_shared_ones() {
    let mut kinds = BTreeSet::new();
    for fixture in load() {
        // These have members that no version writes yet.
        if ["unknown-events", "newer-host"].contains(&fixture.name.as_str()) {
            continue;
        }
        for read in fixture.events.iter().map(event) {
            let body = read.decode().unwrap();
            let (session, cursor, id) = (&read.session, &read.cursor, &read.id);
            let (session, cursor, id) = (session.clone(), cursor.clone(), id.clone());
            let new = Event::new(session, cursor, id, read.at, &body, read.ends_commit);
            assert_eq!(new, read, "{}", fixture.name);
            kinds.insert(new.kind);
        }
    }
    let all = EventBody::KINDS.iter().map(|(kind, _)| (*kind).to_owned());
    assert_eq!(kinds, all.collect());
}

/// RIG-AUTH-003: each name has the word that the example shows, and a word without a name is
/// none of them. The Swift client compares its own names with the same example.
#[test]
fn each_mode_has_the_word_of_the_example() {
    use RunMode::{Edits, ReadsAndEdits, Sandbox};
    let examples = load();
    let example = examples.iter().find(|one| one.name == "fresh-start");
    let starts = example.unwrap().events.iter().filter(|event| {
        let (session, kind) = (&event["session"], &event["kind"]);
        session == "ses_1" && kind == "run.starting"
    });
    let modes = starts.filter_map(|event| event["body"].get("mode"));
    let modes: Vec<RunMode> = modes
        .map(|word| serde_json::from_value(word.clone()).unwrap())
        .collect();
    let unknown = RunMode::Other("something new".into());
    assert_eq!(modes, [Edits, ReadsAndEdits, Sandbox, unknown]);
}

/// RIG-AUTH-003: a fixture never shows a digest that its request does not have. A reader
/// gets the same one exactly when it knows all that is asked.
#[test]
fn every_request_has_its_own_digest() {
    let (mut whole, mut in_part) = (0, 0);
    for fixture in load() {
        for value in &fixture.events {
            if let Ok(EventBody::RequestOpened(opened)) = event(value).decode() {
                let known = json!(opened.ask) == value["body"]["ask"];
                let same = opened.digest == digest(&opened.ask);
                assert_eq!(same, known, "{}: {}", fixture.name, value["id"]);
                *(if known { &mut whole } else { &mut in_part }) += 1;
            }
        }
    }
    assert!(whole > 0 && in_part > 0);
}

/// RIG-AUTH-003: every reader works out the same digest from what it has read. Otherwise
/// a view would offer no answer to a request that it knows in full.
#[test]
fn every_reader_works_out_the_same_digest() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/protocol/v0/wire/digests.txt"
    );
    let text = std::fs::read_to_string(file).unwrap();
    let mut checks = 0;
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (expected, ask) = line.split_once(' ').unwrap();
        let ask: Ask = serde_json::from_str(ask).unwrap();
        assert_eq!(digest(&ask), expected, "{line}");
        checks += 1;
    }
    assert!(checks > 0);
}

/// RIG-AUTH-003: a decision repeats the digest, so it has to change with anything
/// the person agreed to.
#[test]
fn the_digest_covers_access_scope_and_options() {
    let ask = |more: Value| -> Ask {
        let mut ask = json!({
            "kind": "approval",
            "operation": {"kind": "command", "command": "make install"},
            "access": "no_marker",
            "options": [{"id": "yes", "label": "Yes", "effect": "allow", "scope": "once", "ends_turn": false}],
        });
        for (name, value) in more.as_object().unwrap() {
            ask[name] = value.clone();
        }
        serde_json::from_value(ask).unwrap()
    };
    let option = |id: &str, scope: &str| json!({"id": id, "label": "Yes", "effect": "allow", "scope": scope, "ends_turn": false});
    let operation = json!({"kind": "command", "command": "make install", "directory": "/"});
    let digests = [
        digest(&ask(json!({}))),
        digest(&ask(json!({"access": "expands"}))),
        digest(&ask(json!({"access": "never_sandboxed"}))),
        digest(&ask(json!({"access": "seemed_fine"}))),
        digest(&ask(json!({"operation": operation}))),
        digest(&ask(json!({"options": [option("yes", "session")]}))),
        digest(&ask(json!({"options": [option("ja", "once")]}))),
        digest(&ask(json!({"options": []}))),
    ];
    for (index, one) in digests.iter().enumerate() {
        assert!(!digests[..index].contains(one), "{index}");
    }
}
