//! The permission server, driven with the messages the CLI was observed to send.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use zrig_provider_claude::approval::{
    ApprovalEvent, Broker, CloseReason, Decision, NotPending, Request,
};
use zrig_provider_claude::http::Server;

const WAIT: Duration = Duration::from_secs(10);

fn broker(expiry: Duration) -> (Broker, Receiver<ApprovalEvent>) {
    let (send, receive) = mpsc::channel();
    let broker = Broker::new(expiry, move |event| {
        let _ = send.send(event);
    });
    (broker, receive)
}

fn call(rpc_id: u64, tool_use_id: &str, tool_name: &str, input: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": rpc_id, "method": "tools/call", "params": {
        "name": "approve",
        "arguments": {"tool_name": tool_name, "input": input, "tool_use_id": tool_use_id},
    }})
}

fn ask(broker: &Broker, message: Value) -> thread::JoinHandle<Value> {
    let broker = broker.clone();
    thread::spawn(move || {
        let reply = broker.handle(message).expect("a reply");
        serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    })
}

fn requested(events: &Receiver<ApprovalEvent>) -> Request {
    match events.recv_timeout(WAIT).unwrap() {
        ApprovalEvent::Requested(request) => request,
        other => panic!("expected a request, got {other:?}"),
    }
}

fn closed(events: &Receiver<ApprovalEvent>) -> CloseReason {
    match events.recv_timeout(WAIT).unwrap() {
        ApprovalEvent::Closed { reason, .. } => reason,
        other => panic!("expected a close, got {other:?}"),
    }
}

const ALLOW: Decision = Decision::Allow {
    updated_input: None,
};

#[test]
fn rig_cmd_002_opposite_answers_commit_once() {
    for _ in 0..200 {
        let (broker, events) = broker(WAIT);
        let reply = ask(&broker, call(2, "toolu_1", "Bash", json!({})));
        requested(&events);
        let deny = Decision::Deny {
            message: "no".into(),
        };
        let racers: Vec<_> = [ALLOW, deny]
            .into_iter()
            .map(|decision| {
                let broker = broker.clone();
                thread::spawn(move || broker.respond("toolu_1", decision).map(|()| true))
            })
            .collect();
        let results: Vec<_> = racers.into_iter().map(|r| r.join().unwrap()).collect();
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        let behavior = reply.join().unwrap()["behavior"].clone();
        assert_eq!(behavior, if results[0].is_ok() { "allow" } else { "deny" });
    }
}

#[test]
fn rig_prv_001_a_cancelled_request_cannot_be_allowed_later() {
    let trace: Vec<Value> = include_str!("fixtures/permission-mcp.jsonl")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let (broker, events) = broker(WAIT);
    assert_eq!(
        broker.handle(trace[0].clone()).unwrap()["error"]["code"],
        -32601
    );
    assert_eq!(
        broker.handle(trace[1].clone()).unwrap()["result"]["protocolVersion"],
        "2025-11-25"
    );
    assert_eq!(broker.handle(trace[2].clone()), None);
    assert_eq!(
        broker.handle(trace[3].clone()).unwrap()["result"]["tools"][0]["name"],
        "approve"
    );
    let reply = ask(&broker, trace[4].clone());
    assert_eq!(requested(&events).tool_use_id, "toolu_synthetic_01");
    assert_eq!(broker.handle(trace[5].clone()), None);
    assert_eq!(closed(&events), CloseReason::ProviderCancelled);
    assert_eq!(broker.respond("toolu_synthetic_01", ALLOW), Err(NotPending));
    assert_eq!(reply.join().unwrap()["behavior"], "deny");
}

#[test]
fn rig_prv_001_expiry_and_session_end_fail_closed() {
    let (short, events) = broker(Duration::from_millis(20));
    let reply = ask(&short, call(2, "toolu_1", "Bash", json!({})));
    requested(&events);
    assert_eq!(reply.join().unwrap()["behavior"], "deny");
    assert_eq!(closed(&events), CloseReason::Expired);
    assert_eq!(short.respond("toolu_1", ALLOW), Err(NotPending));

    let (ending, events) = broker(WAIT);
    let reply = ask(&ending, call(2, "toolu_1", "Bash", json!({})));
    requested(&events);
    ending.end();
    assert_eq!(reply.join().unwrap()["behavior"], "deny");
    assert_eq!(closed(&events), CloseReason::SessionEnded);
    // Nothing new is accepted afterwards.
    let late = ask(&ending, call(3, "toolu_2", "Bash", json!({})));
    assert_eq!(late.join().unwrap()["behavior"], "deny");
    assert!(events.try_recv().is_err());
}

#[test]
fn rig_prv_001_questions_are_answered_through_the_input() {
    let (broker, events) = broker(WAIT);
    let input = json!({"questions": [{
        "question": "Which colour?", "header": "Colour", "multiSelect": true,
        "options": [{"label": "Red", "description": "r"}, {"label": "Blue", "description": "b"}],
    }]});
    let reply = ask(
        &broker,
        call(2, "toolu_1", "AskUserQuestion", input.clone()),
    );
    let request = requested(&events);
    assert_eq!(request.questions.len(), 1);
    assert!(request.questions[0].multi_select);
    broker
        .answer_questions("toolu_1", &[("Which colour?", &["Red", "Blue"])])
        .unwrap();
    let reply = reply.join().unwrap();
    assert_eq!(
        reply["updatedInput"]["answers"]["Which colour?"],
        "Red, Blue"
    );
    assert_eq!(reply["updatedInput"]["questions"], input["questions"]);
}

fn post(server: &Server, authorization: &str, body: &str) -> (String, String) {
    let mut stream = TcpStream::connect(server.address()).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    write!(
        stream,
        "POST /mcp HTTP/1.1\r\nAuthorization: {authorization}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut reader = BufReader::new(stream);
    let (mut status, mut length, mut line) = (String::new(), 0, String::new());
    reader.read_line(&mut status).unwrap();
    while reader.read_line(&mut line).unwrap() > 2 {
        if let Some(value) = line.strip_prefix("Content-Length: ") {
            length = value.trim().parse().unwrap();
        }
        line.clear();
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    (status.trim().into(), String::from_utf8(body).unwrap())
}

#[test]
fn the_permission_server_needs_the_token() {
    let (broker, _events) = broker(WAIT);
    let server = Server::start("secret".into(), Arc::new(move |m| broker.handle(m))).unwrap();
    assert!(server.address().ip().is_loopback());
    let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    for wrong in ["", "Bearer wrong", "secret"] {
        assert_eq!(post(&server, wrong, list).0, "HTTP/1.1 401 Unauthorized");
    }
    let (status, body) = post(&server, "Bearer secret", list);
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(body.contains("\"approve\""));
}
