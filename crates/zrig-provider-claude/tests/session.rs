//! Runs a whole session against a stand-in for the CLI: this test binary,
//! started again with `ZRIG_FAKE_CLI` set.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zrig_provider_claude::approval::{ApprovalEvent, CloseReason, Decision, NotPending};
use zrig_provider_claude::event::Event;
use zrig_provider_claude::launch::{LaunchOptions, base_environment};
use zrig_provider_claude::session::{Interrupt, Session, SessionEvent};

const WAIT: Duration = Duration::from_secs(20);
const FAKE: &str = "ZRIG_FAKE_CLI";

fn main() {
    if std::env::var_os(FAKE).is_some() {
        return fake_cli();
    }
    for (name, test) in [
        (
            "rig_prv_001_approval_round_trip_and_clean_close",
            round_trip as fn(),
        ),
        (
            "rig_prv_001_close_denies_what_is_pending",
            close_while_pending,
        ),
        (
            "rig_cmd_003_interrupt_cancels_what_is_pending",
            interrupt_while_pending,
        ),
        ("rig_plat_002_environment_is_explicit", environment),
    ] {
        test();
        println!("test {name} ... ok");
    }
}

fn options() -> LaunchOptions {
    let mut env = base_environment(std::env::vars_os());
    env.insert(FAKE.into(), "1".into());
    LaunchOptions::new(std::env::current_exe().unwrap(), std::env::temp_dir(), env)
}

fn until(session: &Session, wanted: impl Fn(&SessionEvent) -> bool) -> Vec<SessionEvent> {
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    loop {
        let event = session
            .next_event(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or_else(|e| panic!("{e}: {seen:?} {}", session.stderr_tail()));
        let done = wanted(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

fn pending(session: &mut Session) {
    session.send_user("run").unwrap();
    until(session, |e| {
        matches!(e, SessionEvent::Approval(ApprovalEvent::Requested(_)))
    });
}

fn tool_result(events: &[SessionEvent]) -> Option<String> {
    events.iter().find_map(|e| match e {
        SessionEvent::Provider(Event::ToolResult { content, .. }) => {
            content.as_str().map(str::to_owned)
        }
        _ => None,
    })
}

fn turn_end(e: &SessionEvent) -> bool {
    matches!(e, SessionEvent::Provider(Event::TurnEnd(_)))
}

fn round_trip() {
    let mut session = Session::start(&options()).unwrap();
    pending(&mut session);
    let allow = Decision::Allow {
        updated_input: None,
    };
    session.respond("toolu_fake", allow.clone()).unwrap();
    assert_eq!(session.respond("toolu_fake", allow), Err(NotPending));
    let events = until(&session, turn_end);
    assert_eq!(tool_result(&events).as_deref(), Some("allow"));
    assert!(session.close(WAIT).unwrap().success());
}

/// The fake answers after its input has closed, as the CLI does.
fn close_while_pending() {
    let mut options = options();
    options.env.insert(FAKE.into(), "exit-with-decision".into());
    let mut session = Session::start(&options).unwrap();
    pending(&mut session);
    // `close` consumes the session, so the decision the fake saw comes back
    // through its exit code: 0 for deny, 3 for allow.
    assert_eq!(session.close(WAIT).unwrap().code(), Some(0));
}

fn interrupt_while_pending() {
    let mut session = Session::start(&options()).unwrap();
    pending(&mut session);
    session.interrupt(Interrupt::ControlMessage).unwrap();
    let allow = Decision::Allow {
        updated_input: None,
    };
    assert_eq!(session.respond("toolu_fake", allow), Err(NotPending));
    let events = until(&session, turn_end);
    assert!(events.iter().any(|e| matches!(
        e,
        SessionEvent::Approval(ApprovalEvent::Closed {
            reason: CloseReason::Interrupted,
            ..
        })
    )));
    assert_eq!(tool_result(&events).as_deref(), Some("deny"));
    session.close(WAIT).unwrap();
}

fn environment() {
    let parent = [
        ("PATH", "p"),
        ("CLAUDECODE", "1"),
        ("CLAUDE_CODE_MESSAGING_TOKEN", "t"),
        ("UNRELATED_MARKER", "m"),
    ];
    let kept = base_environment(parent.map(|(k, v)| (k.into(), v.into())));
    assert_eq!(kept.keys().collect::<Vec<_>>(), ["PATH"]);

    let mut options = options();
    options.env.clear();
    options.env.insert(FAKE.into(), "1".into());
    options.env.insert("ONLY_THIS".into(), "1".into());
    let session = Session::start(&options).unwrap();
    let events = until(
        &session,
        |e| matches!(e, SessionEvent::Provider(Event::Unknown { kind, .. }) if kind == "fake_env"),
    );
    let Some(SessionEvent::Provider(Event::Unknown { raw, .. })) = events.last() else {
        unreachable!()
    };
    let names: Vec<&str> = raw["names"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        // Windows adds hidden per-drive variables.
        .filter(|n| !n.starts_with('='))
        .collect();
    assert!(names.contains(&"ONLY_THIS"));
    assert!(!names.contains(&"PATH"), "{names:?}");
    session.close(WAIT).unwrap();
}

fn emit(value: Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{value}").unwrap();
    out.flush().unwrap();
}

fn fake_cli() {
    let names: Vec<String> = std::env::vars_os()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    emit(json!({"type": "fake_env", "names": names}));
    let args: Vec<String> = std::env::args().collect();
    let config = &args[args.iter().position(|a| a == "--mcp-config").unwrap() + 1];
    let config: Value = serde_json::from_slice(&std::fs::read(config).unwrap()).unwrap();
    let server = config["mcpServers"]["zrig"].clone();

    let mut call = None;
    for line in std::io::stdin().lock().lines() {
        let message: Value = serde_json::from_str(&line.unwrap()).unwrap();
        match message["type"].as_str() {
            Some("user") => {
                let server = server.clone();
                call = Some(std::thread::spawn(move || ask(&server)));
            }
            Some("control_request") => emit(json!({"type": "control_response", "response": {
                "subtype": "success", "request_id": message["request_id"],
            }})),
            _ => {}
        }
    }
    let decision = call.map(|c| c.join().unwrap());
    if std::env::var(FAKE).as_deref() == Ok("exit-with-decision") {
        std::process::exit(match decision.as_deref() {
            Some("deny") => 0,
            _ => 3,
        });
    }
}

/// Calls the permission tool and reports the decision as a tool result.
fn ask(server: &Value) -> String {
    let url = server["url"].as_str().unwrap();
    let address = url.trim_start_matches("http://").trim_end_matches("/mcp");
    let token = server["headers"]["Authorization"].as_str().unwrap();
    let body = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
        "name": "approve",
        "arguments": {"tool_name": "Bash", "input": {}, "tool_use_id": "toolu_fake"},
    }})
    .to_string();
    let mut stream = TcpStream::connect(address).unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nAuthorization: {token}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut reader = BufReader::new(stream);
    let (mut length, mut line) = (0, String::new());
    while reader.read_line(&mut line).unwrap() > 2 {
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = value.trim().parse().unwrap();
        }
        line.clear();
    }
    let mut reply = vec![0; length];
    reader.read_exact(&mut reply).unwrap();
    let reply: Value = serde_json::from_slice(&reply).unwrap();
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    let behavior = serde_json::from_str::<Value>(text).unwrap()["behavior"]
        .as_str()
        .unwrap()
        .to_owned();
    emit(json!({"type": "user", "message": {"content": [
        {"type": "tool_result", "tool_use_id": "toolu_fake", "content": behavior},
    ]}}));
    emit(json!({"type": "result", "subtype": "success", "session_id": "fake"}));
    behavior
}
