//! RIG-REN-001 and RIG-PLAT-001: what is drawn and offered at each checkpoint,
//! over the shared protocol fixtures and over the unhappy states. Regenerate
//! with `ZRIG_UPDATE_GOLDEN=1` and review the diff.

mod common;

use std::path::PathBuf;
use std::time::Instant;

use common::*;
use serde_json::{Value, json};
use zrig_terminal::zrig_core::Sync;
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
    let screen = app.frame();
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

/// The sessions and viewers a fixture checks, in the order it first does.
fn viewers(steps: &[Value]) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for step in steps {
        for kind in ["expect", "status", "controls"] {
            if let Some(check) = step.get(kind) {
                let one = (text(&check["session"]), text(&check["viewer"]));
                if !all.contains(&one) {
                    all.push(one);
                }
            }
        }
    }
    all
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_string()
}

fn attaches(frames: Vec<ClientFrame>) -> Vec<Value> {
    frames
        .into_iter()
        .filter_map(|frame| match frame {
            ClientFrame::Attach(attach) => Some(serde_json::to_value(attach).unwrap()),
            _ => None,
        })
        .collect()
}

/// Runs a fixture as one client of `session` would, checking each step that is
/// about it. Returns what was drawn at each full expectation, by step number.
fn run(fixture: &Value, session: &str, viewer: &str) -> Vec<(usize, String)> {
    let name = text(&fixture["name"]);
    let events = fixture["events"].as_array().unwrap();
    let mut app = App::new(Client::new(id(session), ids()), (72, 32)).here(started());
    let welcome = || {
        HostFrame::Welcome(Welcome {
            schema: SCHEMA,
            actor: id(viewer),
        })
    };
    let receive = |app: &mut App, frame: Value| {
        app.receive(serde_json::from_value(frame).unwrap());
    };
    let mut connected = false;
    let mut drawings = Vec::new();
    for (index, step) in fixture["steps"].as_array().unwrap().iter().enumerate() {
        let (kind, body) = step.as_object().unwrap().iter().next().unwrap();
        let at = format!("{name} step {} as {viewer} of {session}", index + 1);
        match kind.as_str() {
            "attach" if body["session"] == session => {
                // Either the client asks again, or this is a new connection.
                let mut sent = if connected {
                    attaches(app.recover().send)
                } else {
                    Vec::new()
                };
                if sent.is_empty() {
                    sent = attaches(app.receive(welcome()).send);
                    connected = true;
                }
                assert_eq!(sent, std::slice::from_ref(body), "{at}");
            }
            "frame" => {
                connected &= body["kind"] != "closed";
                receive(&mut app, body.clone());
            }
            "deliver" => {
                for wanted in body.as_array().unwrap() {
                    let event = events.iter().find(|e| e["id"] == *wanted).unwrap();
                    receive(&mut app, json!({"kind": "event", "body": event}));
                }
            }
            "disconnect" if body == session => {
                app.disconnected();
                connected = false;
            }
            "unreadable" if body == session => app.unreadable(),
            "resend" if body["session"] == session => {
                assert_eq!(app.client().may_resend(), body["allowed"], "{at}");
            }
            // The transport reconnects, unless core calls the reason final.
            "reconnect" if body["session"] == session => {
                let allowed = match app.client().sync() {
                    Sync::Closed { reason } => !reason.is_final(),
                    other => panic!("{at}: not closed: {other:?}"),
                };
                assert_eq!(allowed, body["allowed"], "{at}");
            }
            "expect" | "status" | "controls"
                if body["session"] == session && body["viewer"] == viewer =>
            {
                let client = app.client();
                let controls = client.controls();
                let offered = serde_json::to_value(client.offered()).unwrap();
                assert_eq!(offered, body["actions"], "{at}");
                if kind != "status" {
                    let blocked = serde_json::to_value(controls.blocked).unwrap();
                    assert_eq!(blocked, body["blocked"], "{at}");
                }
                if kind != "controls" {
                    let sync = serde_json::to_value(client.sync()).unwrap();
                    assert_eq!(sync, body["sync"], "{at}");
                    let cursor = serde_json::to_value(client.cursor()).unwrap();
                    assert_eq!(cursor, body["cursor"], "{at}");
                }
                if kind == "expect" {
                    let state = serde_json::to_value(client.state()).unwrap();
                    assert_eq!(state, body["state"], "{at}");
                    drawings.push((index + 1, drawn(&mut app)));
                }
            }
            "attach" | "disconnect" | "unreadable" | "resend" | "reconnect" | "expect"
            | "status" | "controls" => {}
            // Which options core offers, how it builds a command, what became of it,
            // whether a tool may still be running and what all turns have used are
            // checked in core. The client takes all of them from there.
            "offered" | "command" | "settled" | "sends_again" | "tools_may_run" | "total_usage" => {
            }
            other => panic!("{at}: unknown step {other}"),
        }
    }
    drawings
}

/// The terminal holds and offers exactly what each fixture says, and draws the
/// same thing each time.
#[test]
fn rig_ren_001_shared_fixtures() {
    let fixtures = fixtures();
    assert!(!fixtures.is_empty());
    for fixture in fixtures {
        let name = text(&fixture["name"]);
        let viewers = viewers(fixture["steps"].as_array().unwrap());
        assert!(!viewers.is_empty(), "{name}");
        let mut drawings: Vec<(usize, String)> = viewers
            .iter()
            .flat_map(|(session, viewer)| run(&fixture, session, viewer))
            .collect();
        drawings.sort();
        for (step, drawing) in drawings {
            check(&format!("{name}-step{step}.txt"), drawing);
        }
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
    out.push((
        "05-catching-up",
        vec![on(2, attached(30, Next::Events))],
        false,
    ));
    out.push(("06-disconnected", vec![], true));

    let mut state = decided(waiting(), "once", "phone", DispatchStatus::Pending);
    let mut tool = item("t1", 9, ItemKind::Tool, "running 3 tests\n");
    tool.operation = Some(command("cargo test --workspace"));
    tool.outcome = None;
    state.items.push(tool);
    // The new connection's attach is the third.
    let back = vec![
        welcome(),
        on(3, attached(33, Next::Snapshot)),
        on(3, snapshot(33, state.clone())),
    ];
    out.push(("07-decided", back, false));

    let interrupt = |status: Option<DispatchStatus>| InterruptState {
        by: id("me"),
        command: id("cmd-9"),
        dispatch: status.map(|status| Dispatch {
            id: id("d-2"),
            status,
            detail: None,
        }),
        delayed: false,
    };
    state.turns[0].interrupts = vec![interrupt(None)];
    out.push((
        "08-interrupt-requested",
        vec![on(3, snapshot(34, state.clone()))],
        false,
    ));
    state.turns[0].interrupts = vec![interrupt(Some(DispatchStatus::Acknowledged))];
    out.push((
        "09-interrupt-acknowledged",
        vec![on(3, snapshot(35, state.clone()))],
        false,
    ));

    state.turns[0].interrupts = vec![interrupt(Some(DispatchStatus::Unresolved))];
    let state_unresolved = decided(state.clone(), "once", "phone", DispatchStatus::Unresolved);
    out.push((
        "10-unresolved",
        vec![on(3, snapshot(36, state_unresolved))],
        false,
    ));

    state.turns[0].outcome = Some(TurnOutcome::Lost);
    let run = state.run.as_mut().unwrap();
    run.status = RunStatus::Ended;
    run.reason = Some(RunEnd::Lost);
    state.items[2].outcome = Some(ItemOutcome::Unresolved);
    out.push((
        "11-provider-lost",
        vec![on(3, snapshot(37, state.clone()))],
        false,
    ));

    let mut state = ready();
    state.unsupported = vec![Unsupported {
        kind: "example.new-event".into(),
        skippable: false,
        count: 3,
        first: 4,
        last: 9,
    }];
    out.push(("12-unsupported", vec![on(3, snapshot(38, state))], false));

    let mut state = ready();
    state.turns = vec![turn()];
    state.requests = vec![questions()];
    out.push(("13-questions", vec![on(3, snapshot(39, state))], false));

    let mut state = ready();
    state.turns = vec![turn()];
    let mut ask = approval();
    ask.id = id("req-3");
    ask.digest = "digest-req-3-1".into();
    if let Ask::Approval { access, .. } = &mut ask.ask {
        *access = None;
    }
    state.requests = vec![ask];
    out.push(("14-grant-withheld", vec![on(3, snapshot(40, state))], false));

    let mut state = waiting();
    let run = state.run.as_mut().unwrap();
    run.sandbox = Some(Sandbox::Inactive);
    run.provider = Some(RunProvider {
        version: Some("9.9.9".into()),
        host: "linux-aarch64".into(),
        tested: Vec::new(),
    });
    let moved = Operation::FileChange {
        changes: vec![FileChange {
            path: "notes/old.txt".into(),
            moved_to: Some("notes/new.txt".into()),
            change: "update".into(),
            diff: "-a\n+b".into(),
        }],
    };
    let mut ask = approval_of(moved);
    if let Ask::Approval { access, .. } = &mut ask {
        *access = Some(Access::NoSandbox);
    }
    state.requests = vec![request("req-4", 7, ask)];
    out.push(("15-no-sandbox", vec![on(3, snapshot(41, state))], false));

    let mut state = decided(waiting(), "once", "phone", DispatchStatus::Closed);
    state.turns[0].interrupts = vec![
        interrupt(Some(DispatchStatus::Refused)),
        interrupt(Some(DispatchStatus::Sent)),
    ];
    out.push((
        "16-closed-and-tried-again",
        vec![on(3, snapshot(42, state))],
        false,
    ));

    out.push((
        "17-revoked",
        vec![HostFrame::Closed(Closed {
            reason: CloseReason::Revoked,
        })],
        false,
    ));
    out
}

#[test]
fn rig_ren_001_unhappy_states() {
    let mut app = App::new(client(), (64, 24)).here(started());
    let mut printer = Plain::new(client(), 64).here(started());
    let mut log = String::new();
    for (name, frames, dropped) in checkpoints() {
        let now = Instant::now();
        log.push_str(&format!("=== {name}\n"));
        let mut rows = Vec::new();
        // The view asks again after showing what was wrong.
        if name == "05-catching-up" {
            app.recover();
            printer.recover();
        }
        for frame in frames {
            app.receive(frame.clone());
            rows.extend(print(&mut printer, frame, now).0);
        }
        if dropped {
            app.disconnected();
            rows.extend(printer.disconnected());
        }
        check(&format!("{name}.txt"), drawn(&mut app));
        for row in rows {
            log.push_str(row.trim_end());
            log.push('\n');
        }
    }
    check("plain.txt", log);
}
