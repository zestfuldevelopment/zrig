//! Runs the golden fixtures shared with the Swift client.

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use zrig_core::proto::{ActorId, Event, EventBody, HostFrame, SessionId, State};
use zrig_core::{Replica, Sync, apply, digest};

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

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Frame(Value),
    Deliver(Vec<String>),
    Disconnect(SessionId),
    Expect(Value),
}

fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol/v0")
}

fn load() -> Vec<Fixture> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(directory())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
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

/// RIG-REN-001, RIG-EVT-001, RIG-EVT-002, RIG-EVT-003
#[test]
fn every_checkpoint_matches() {
    let fixtures = load();
    assert!(!fixtures.is_empty());
    for fixture in fixtures {
        let log: BTreeMap<&str, &Value> = fixture
            .events
            .iter()
            .map(|event| (event["id"].as_str().unwrap(), event))
            .collect();
        assert_eq!(
            log.len(),
            fixture.events.len(),
            "{}: event IDs",
            fixture.name
        );
        let mut replicas: BTreeMap<SessionId, Replica> = BTreeMap::new();
        let mut checks = 0;

        for (index, step) in fixture.steps.into_iter().enumerate() {
            let at = format!("{} step {}", fixture.name, index + 1);
            match step {
                Step::Frame(frame) => receive(&mut replicas, frame, &at),
                Step::Deliver(ids) => {
                    for id in ids {
                        let event = log.get(id.as_str()).unwrap_or_else(|| panic!("{at}: {id}"));
                        receive(&mut replicas, json!({"kind": "event", "body": event}), &at);
                    }
                }
                Step::Disconnect(session) => replicas.get_mut(&session).unwrap().disconnected(),
                Step::Expect(mut expected) => {
                    let members = expected.as_object_mut().unwrap();
                    let session: SessionId =
                        serde_json::from_value(members.remove("session").unwrap()).unwrap();
                    let viewer: ActorId =
                        serde_json::from_value(members.remove("viewer").unwrap()).unwrap();
                    let actual =
                        serde_json::to_value(replicas[&session].checkpoint(&viewer)).unwrap();
                    assert!(
                        actual == expected,
                        "{at}\nexpected {expected:#}\nactual {actual:#}"
                    );
                    checks += 1;
                }
            }
        }
        assert!(checks > 0, "{} checks nothing", fixture.name);
    }
}

fn receive(replicas: &mut BTreeMap<SessionId, Replica>, frame: Value, at: &str) {
    let frame: HostFrame =
        serde_json::from_value(frame).unwrap_or_else(|error| panic!("{at}: {error}"));
    assert!(!matches!(frame, HostFrame::Other(_)), "{at}: unknown frame");
    let session = match &frame {
        HostFrame::Attached(body) => &body.session,
        HostFrame::Snapshot(body) => &body.session,
        HostFrame::Event(body) => &body.session,
        HostFrame::Result(body) => &body.session,
        HostFrame::Welcome(_) | HostFrame::Closed(_) | HostFrame::Other(_) => {
            for replica in replicas.values_mut() {
                replica.receive(frame.clone());
            }
            return;
        }
    }
    .clone();
    replicas
        .entry(session.clone())
        .or_insert_with(|| Replica::new(session))
        .receive(frame);
}

/// RIG-EVT-002: whatever the delivery, a live replica equals an ordered replay.
#[test]
fn live_replicas_equal_an_ordered_replay() {
    for fixture in load() {
        let mut log: BTreeMap<SessionId, BTreeMap<u64, Event>> = BTreeMap::new();
        for value in &fixture.events {
            let event = event(value);
            log.entry(event.session.clone())
                .or_default()
                .insert(event.cursor.sequence, event);
        }
        for step in &fixture.steps {
            let Step::Expect(expected) = step else {
                continue;
            };
            if expected["sync"] != serde_json::to_value(Sync::Live).unwrap() {
                continue;
            }
            let session: SessionId = serde_json::from_value(expected["session"].clone()).unwrap();
            let sequence = expected["cursor"]["sequence"].as_u64().unwrap();
            let mut state = State::default();
            for (_, event) in log[&session].range(..=sequence) {
                apply(&mut state, event);
            }
            assert_eq!(
                serde_json::to_value(state).unwrap(),
                expected["state"],
                "{} at {sequence}",
                fixture.name
            );
        }
    }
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

/// RIG-AUTH-003: a fixture never shows a digest that its request does not have.
#[test]
fn every_request_has_its_own_digest() {
    let mut checks = 0;
    for fixture in load() {
        for value in &fixture.events {
            if let Ok(EventBody::RequestOpened(opened)) = event(value).decode() {
                assert_eq!(opened.digest, digest(&opened.ask), "{}", fixture.name);
                checks += 1;
            }
        }
    }
    assert!(checks > 0);
}
