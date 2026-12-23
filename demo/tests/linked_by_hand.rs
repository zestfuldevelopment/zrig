//! `linked` with the two clients of a test in the people's places: what it tells
//! from the log at the end is what they did.

use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use zrig_client::auth::Key;
use zrig_client::connect::Target;
use zrig_core::proto::{
    ActorId, Answer, Ask, CommandBody, Decide, Interrupt, QuestionAnswer, Request, RequestStatus,
    SessionId, Submit,
};
use zrig_core::{Replica, Sync};
use zrig_demo::view::View;

fn pending(replica: &Replica) -> Option<&Request> {
    let mut requests = replica.state().requests.iter();
    requests.find(|request| request.status == RequestStatus::Pending)
}

fn idle(replica: &Replica) -> bool {
    let turns = &replica.state().turns;
    *replica.sync() == Sync::Live && turns.iter().all(|turn| turn.outcome.is_some())
}

fn answer(request: &Request, answer: Answer) -> CommandBody {
    CommandBody::Decide(Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer,
    })
}

fn message() -> CommandBody {
    CommandBody::Submit(Submit {
        text: "Please.".into(),
    })
}

/// Ends the program if the test fails before it has.
struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn rig_ses_001_rig_cmd_002_rig_auth_002_linked_tells_from_the_log_what_was_done() {
    let mut program = Running(
        Command::new(env!("CARGO_BIN_EXE_zrig-demo"))
            .args(["linked", "--json"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the program runs"),
    );
    let mut input = program.0.stdin.take().expect("piped");
    let mut out = BufReader::new(program.0.stdout.take().expect("piped"));
    let mut said = String::new();
    while !said.contains("to revoke the phone.") {
        assert!(out.read_line(&mut said).expect("text") > 0, "{said}");
    }
    let place: Value = serde_json::from_str(said.lines().next().expect("a line")).expect("JSON");
    let file = place["phone_line"].as_str().expect("the line's file");
    let line: Value =
        serde_json::from_slice(&std::fs::read(file).expect("the line")).expect("JSON");
    let id = |member: &str| line[member].as_str().expect("text").to_owned();
    let session = SessionId::new(id("session")).expect("a session");
    let phone_id = ActorId::new(id("device_id")).expect("a device");
    let key: Key = serde_json::from_value(line["key"].clone()).expect("a key");
    let port = line["port"].as_u64().expect("a port");
    let to_phone = Target::Loopback {
        port: u16::try_from(port).expect("a port"),
        device: phone_id.clone(),
        key,
    };
    let directory = place["session_folder"].as_str().expect("a folder");
    let mut phone = View::attach(to_phone, phone_id, session.clone()).expect("the phone");
    let local = ActorId::new(zrig_host::listen::LOCAL_DEVICE).expect("a device");
    let local_target = Target::local(directory.as_ref()).expect("a target");
    let mut terminal = View::attach(local_target, local, session).expect("the terminal");

    // The first message gets an approval, which both answer.
    terminal.until("a session", idle).expect("a session");
    terminal.send(message()).expect("sent");
    let asked = |replica: &Replica| pending(replica).is_some();
    terminal.until("an approval", asked).expect("asked");
    phone.until("an approval", asked).expect("asked");
    let request = pending(phone.had_replica()).expect("open").clone();
    let Ask::Approval { options, .. } = &request.ask else {
        panic!("not an approval");
    };
    let option = |n: usize| Answer::Option {
        option: options[n].id.clone(),
    };
    let allowed = format!("answered {:?} by the phone", options[0].label);
    let first = phone.prepare(answer(&request, option(0))).expect("made");
    let second = terminal.prepare(answer(&request, option(1))).expect("made");
    phone.deliver(&first).expect("sent");
    phone.answered(&first).expect("answered");
    terminal.deliver(&second).expect("sent");
    terminal.answered(&second).expect("answered");

    // The second gets a question.
    terminal.until("the turn to end", idle).expect("ended");
    terminal.send(message()).expect("sent");
    terminal.until("a question", asked).expect("asked");
    let request = pending(terminal.had_replica()).expect("open").clone();
    let Ask::Question { questions } = &request.ask else {
        panic!("not a question");
    };
    let port = Answer::Answers {
        answers: vec![QuestionAnswer {
            question: questions[0].id.clone(),
            values: vec!["8080".into()],
        }],
    };
    terminal.send(answer(&request, port)).expect("sent");

    // The third is interrupted.
    terminal.until("the turn to end", idle).expect("ended");
    terminal.send(message()).expect("sent");
    let running = |replica: &Replica| replica.state().turns.len() == 3;
    phone.until("the third turn", running).expect("running");
    let turn = phone.state().turns[2].id.clone();
    phone
        .send(CommandBody::Interrupt(Interrupt { turn }))
        .expect("sent");
    // Not only what it knew of before: the third turn, ended.
    let third = |replica: &Replica| idle(replica) && replica.state().turns.len() == 3;
    terminal
        .until("the third turn to end", third)
        .expect("ended");

    input.write_all(b"\n").expect("a line");
    while !said.contains("to stop the host.") {
        assert!(out.read_line(&mut said).expect("text") > 0, "{said}");
    }
    input.write_all(b"\n").expect("a line");
    out.read_to_string(&mut said).expect("text");
    let status = program.0.wait().expect("it ends");
    // It judges nothing, so it does not exit 0.
    assert_eq!(status.code(), Some(2), "{said}");
    for words in [
        allowed.as_str(),
        "a command of the terminal turned down, already_decided",
        "answered \"8080\" by the terminal",
        "interrupted by the phone (Some(Acknowledged))",
        "the phone revoked",
        "counts 1 start(s) and 6 ",
    ] {
        assert!(said.contains(words), "no {words:?} in {said}");
    }
    assert!(!said.contains(&id("key")), "the key is on screen");
    assert!(
        !std::path::Path::new(file).exists(),
        "the key is left behind"
    );
}
