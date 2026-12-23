//! The raw-text fixtures shared with the Swift client, and what only the host
//! reads. RIG-EVT-002, RIG-EVT-003.

use serde_json::{Value, json};
use zrig_proto::*;

/// The groups of frames in one file, without comments.
fn frames(file: &str) -> Vec<Vec<String>> {
    let directory = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/protocol/v0/wire"
    );
    let text = std::fs::read_to_string(format!("{directory}/{file}")).unwrap();
    let groups: Vec<Vec<String>> = text
        .replace("\r\n", "\n")
        .split("\n\n")
        .map(|group| {
            let lines = group.lines().filter(|line| !line.starts_with('#'));
            lines.map(str::to_owned).collect()
        })
        .filter(|group: &Vec<String>| !group.is_empty())
        .collect();
    assert!(!groups.is_empty(), "{file} is empty");
    groups
}

fn read(text: &str) -> HostFrame {
    serde_json::from_str(text).unwrap_or_else(|error| panic!("{error}: {text}"))
}

#[test]
fn every_reader_refuses_the_same_frames() {
    for text in frames("refused.txt").concat() {
        let frame = serde_json::from_str::<HostFrame>(&text);
        assert!(frame.is_err(), "took {text}");
    }
}

#[test]
fn an_accepted_event_is_written_again_with_the_same_values() {
    let mut events = 0;
    for text in frames("accepted.txt").concat() {
        let HostFrame::Event(event) = read(&text) else {
            continue;
        };
        let mut value: Value = serde_json::from_str(&text).unwrap();
        for mark in ["skippable", "ends_commit"] {
            let members = value["body"].as_object_mut().unwrap();
            members.entry(mark).or_insert(json!(false));
        }
        assert_eq!(serde_json::to_value(event).unwrap(), value["body"]);
        events += 1;
    }
    assert!(events > 0);
}

#[test]
fn events_are_compared_by_value() {
    for group in frames("same.txt") {
        assert!(group.len() > 1);
        for text in &group {
            assert_eq!(read(text), read(&group[0]));
        }
    }
    for group in frames("different.txt") {
        assert!(group.len() > 1);
        for (index, text) in group.iter().enumerate() {
            for other in &group[..index] {
                assert_ne!(read(text), read(other));
            }
        }
    }
}

/// The host is as strict with a client, and with a log that it reads back.
#[test]
fn commands_and_stored_events_follow_the_same_rules() {
    let command = r#"{"schema":0,"session":"ses_1","incarnation":"inc_1","fence":"e2","id":"cmd_1","kind":"submit","body":{"text":"Go"}}"#;
    let event = r#"{"schema":0,"session":"ses_1","cursor":{"incarnation":"inc_1","sequence":1},"id":"e1","at":1,"kind":"session.created","body":{}}"#;
    let frame = |command: &str| format!(r#"{{"kind":"command","body":{command}}}"#);

    let array = |levels: usize| "[".repeat(levels) + &"]".repeat(levels);
    for (more, fits) in [
        ("0".to_owned(), true),
        // A frame adds one level to each of these.
        (array(62), true),
        (array(63), false),
        ("null".to_owned(), false),
        ("0.5".to_owned(), false),
        (r#"{"a":1,"a":1}"#.to_owned(), false),
    ] {
        let add = |text: &str| text.replacen('{', &format!(r#"{{"more":{more},"#), 1);
        let command = add(command);
        assert_eq!(serde_json::from_str::<Command>(&command).is_ok(), fits);
        let frame = serde_json::from_str::<ClientFrame>(&frame(&command));
        assert_eq!(frame.is_ok(), fits, "{more}");
        assert_eq!(serde_json::from_str::<Event>(&add(event)).is_ok(), fits);
    }
}

#[test]
fn a_blank_message_is_refused() {
    for (text, fits) in [
        ("Go", true),
        (" Go\n", true),
        ("", false),
        (" \u{a0}\n", false),
    ] {
        let body = serde_json::json!({"kind": "submit", "body": {"text": text}});
        let read = serde_json::from_str::<CommandBody>(&body.to_string());
        assert_eq!(read.is_ok(), fits, "{text:?}");
    }
}

/// An array in place of an object is refused at every level that the host reads. An
/// event with such a body is kept, but it cannot be used.
#[test]
fn an_array_is_not_an_object() {
    let command = |kind: &str, body: &str| {
        let text = format!(
            r#"{{"schema":0,"session":"ses_1","incarnation":"inc_1","fence":"e2","id":"cmd_1","kind":"{kind}","body":{body}}}"#
        );
        serde_json::from_str::<Command>(&text).is_ok()
    };
    assert!(command("submit", r#"{"text":"Go"}"#));
    assert!(!command("submit", r#"["Go"]"#));
    assert!(!command("interrupt", r#"["trn_1"]"#));
    let decide = |answer: &str| {
        let body = format!(r#"{{"request":"req_1","revision":1,"digest":"d","answer":{answer}}}"#);
        command("decide", &body)
    };
    assert!(decide(r#"{"kind":"option","option":"yes"}"#));
    assert!(!decide(r#"["option","yes"]"#));

    let hello = |body: &str| {
        let text = format!(r#"{{"kind":"hello","body":{body}}}"#);
        serde_json::from_str::<ClientFrame>(&text).is_ok()
    };
    assert!(hello(r#"{"schemas":[0],"client":"test"}"#));
    assert!(!hello(r#"[[0],"test"]"#));

    let event = |body: &str| {
        let text = format!(
            r#"{{"schema":0,"session":"ses_1","cursor":{{"incarnation":"inc_1","sequence":3}},"id":"e3","at":1,"kind":"run.starting","body":{body}}}"#
        );
        serde_json::from_str::<Event>(&text).unwrap().decode()
    };
    assert!(event(r#"{"run":1,"label":"Fake provider"}"#).is_ok());
    let body = event(r#"[1,"Fake provider"]"#);
    assert!(matches!(body, Err(Undecodable::Body(_))), "{body:?}");
}

/// A client that still sends a credential does not get it into a log.
#[test]
fn a_credential_in_hello_is_never_shown() {
    let hello = r#"{"kind":"hello","body":{"schemas":[0],"client":"old","credential":"hunter2"}}"#;
    let hello: ClientFrame = serde_json::from_str(hello).unwrap();
    assert!(matches!(hello, ClientFrame::Hello(_)));
    assert!(!format!("{hello:?}").contains("hunter2"));
    assert!(!serde_json::to_string(&hello).unwrap().contains("hunter2"));
}
