//! RIG-REN-001 and RIG-PLAT-001: what is drawn and offered at each checkpoint,
//! over the shared protocol fixtures and over the unhappy states. Regenerate
//! with `ZRIG_UPDATE_GOLDEN=1` and review the diff.

mod common;

use std::path::PathBuf;
use std::time::Instant;

use common::*;
use serde_json::{Value, json};
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Client, Plain};

fn check(name: &str, actual: String) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    if std::env::var_os("ZRIG_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .replace("\r\n", "\n");
    assert_eq!(actual, expected, "{name}");
}

fn drawn(app: &mut App) -> String {
    let screen = app.frame(Instant::now());
    let controls = app.client().controls();
    let mut out = screen_text(&screen);
    out.push_str("--- offered ---\n");
    for action in app.client().offered() {
        out.push_str(&format!("{}\n", serde_json::to_string(&action).unwrap()));
    }
    out.push_str("--- blocked ---\n");
    for blocked in controls.blocked {
        out.push_str(&format!("{}\n", serde_json::to_string(&blocked).unwrap()));
    }
    out
}

fn fixtures() -> Vec<Value> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol/v0");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap())
        .collect()
}

/// The terminal offers exactly what the fixture says, and draws the same thing
/// each time.
#[test]
fn rig_ren_001_shared_fixtures() {
    let fixtures = fixtures();
    assert!(!fixtures.is_empty());
    for fixture in fixtures {
        let name = fixture["name"].as_str().unwrap();
        let events = fixture["events"].as_array().unwrap();
        let steps = fixture["steps"].as_array().unwrap();
        let session: SessionId = id(events[0]["session"].as_str().unwrap());
        let mut app = App::new(Client::new(session.clone(), ids()), (72, 32));
        let mut checkpoint = 0;
        let receive = |app: &mut App, frame: Value| {
            app.receive(serde_json::from_value(frame).unwrap());
        };
        for step in steps {
            if let Some(frame) = step.get("frame") {
                receive(&mut app, frame.clone());
            } else if let Some(deliver) = step.get("deliver") {
                for wanted in deliver.as_array().unwrap() {
                    let event = events.iter().find(|e| e["id"] == *wanted).unwrap();
                    receive(&mut app, json!({"kind": "event", "body": event}));
                }
            } else if let Some(other) = step.get("disconnect") {
                if other == session.as_str() {
                    app.disconnected();
                }
            } else if let Some(expect) = step.get("expect") {
                if expect["session"] != session.as_str() {
                    continue;
                }
                receive(
                    &mut app,
                    json!({"kind": "welcome", "body": {"schema": 0, "actor": expect["viewer"]}}),
                );
                checkpoint += 1;
                let at = format!("{name} checkpoint {checkpoint}");
                let offered = serde_json::to_value(app.client().offered()).unwrap();
                assert_eq!(offered, expect["actions"], "{at}");
                let blocked = serde_json::to_value(app.client().controls().blocked).unwrap();
                assert_eq!(blocked, expect["blocked"], "{at}");
                check(&format!("{name}-{checkpoint}.txt"), drawn(&mut app));
            }
        }
        assert!(checkpoint > 0, "{name}");
    }
}

/// Named checkpoints of the states a person must not mistake for normal. Each
/// is the frames that follow the one before it.
fn checkpoints() -> Vec<(&'static str, Vec<HostFrame>, bool)> {
    let mut out = vec![("01-empty", join(ready()), false)];

    let mut state = waiting();
    state.requests.clear();
    state.items[1] = said("m2", 6, "I will remo");
    state.items[1].outcome = None;
    out.push(("02-streaming", vec![snapshot(21, state)], false));

    out.push(("03-approval", vec![snapshot(22, waiting())], false));
    out.push(("04-gap", vec![event(24)], false));
    out.push(("05-catching-up", vec![attached(30, Next::Events)], false));
    out.push(("06-disconnected", vec![], true));

    let mut state = decided(waiting(), "once", "phone", DispatchStatus::Pending);
    let mut tool = item("t1", 9, ItemKind::Tool, "running 3 tests\n");
    tool.operation = Some(command("cargo test --workspace"));
    tool.outcome = None;
    state.items.push(tool);
    let back = vec![
        welcome(),
        attached(23, Next::Snapshot),
        snapshot(23, state.clone()),
    ];
    out.push(("07-decided", back, false));

    let interrupt = |status: Option<DispatchStatus>| {
        Some(InterruptState {
            by: id("me"),
            command: id("cmd-9"),
            dispatch: status.map(|status| Dispatch {
                id: id("d-2"),
                status,
                detail: None,
            }),
        })
    };
    state.turns[0].interrupt = interrupt(None);
    out.push((
        "08-interrupt-requested",
        vec![snapshot(24, state.clone())],
        false,
    ));
    state.turns[0].interrupt = interrupt(Some(DispatchStatus::Acknowledged));
    out.push((
        "09-interrupt-acknowledged",
        vec![snapshot(25, state.clone())],
        false,
    ));

    state.turns[0].interrupt = interrupt(Some(DispatchStatus::Unresolved));
    let state_unresolved = decided(state.clone(), "once", "phone", DispatchStatus::Unresolved);
    out.push(("10-unresolved", vec![snapshot(26, state_unresolved)], false));

    state.turns[0].outcome = Some(TurnOutcome::Lost);
    let run = state.run.as_mut().unwrap();
    run.status = RunStatus::Ended;
    run.reason = Some(RunEnd::Lost);
    state.items[2].outcome = Some(ItemOutcome::Unresolved);
    out.push(("11-provider-lost", vec![snapshot(27, state.clone())], false));

    let mut state = ready();
    state.unsupported = vec![Unsupported {
        kind: "example.new-event".into(),
        skippable: false,
        count: 3,
        first: 4,
        last: 9,
    }];
    out.push(("12-unsupported", vec![snapshot(28, state)], false));

    let mut state = ready();
    state.turns = vec![turn()];
    state.requests = vec![questions()];
    out.push(("13-questions", vec![snapshot(29, state)], false));

    let mut state = ready();
    state.turns = vec![turn()];
    let mut ask = approval();
    ask.id = id("req-3");
    ask.digest = "digest-req-3-1".into();
    if let Ask::Approval { expands_access, .. } = &mut ask.ask {
        *expands_access = None;
    }
    state.requests = vec![ask];
    out.push(("14-grant-withheld", vec![snapshot(30, state)], false));

    out.push((
        "15-revoked",
        vec![HostFrame::Closed(Closed {
            reason: CloseReason::Revoked,
        })],
        false,
    ));
    out
}

#[test]
fn rig_ren_001_unhappy_states() {
    let mut app = App::new(client(), (64, 24));
    let mut printer = Plain::new(client(), 64);
    let mut log = String::new();
    for (name, frames, dropped) in checkpoints() {
        let now = Instant::now();
        log.push_str(&format!("=== {name}\n"));
        let mut rows = Vec::new();
        for frame in frames {
            app.receive(frame.clone());
            rows.extend(printer.receive(frame, now).0);
        }
        if dropped {
            app.disconnected();
            rows.extend(printer.disconnected(now));
        }
        check(&format!("{name}.txt"), drawn(&mut app));
        for row in rows {
            log.push_str(row.trim_end());
            log.push('\n');
        }
    }
    check("plain.txt", log);
}
