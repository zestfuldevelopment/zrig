//! RIG-CMD-002 and RIG-AUTH-003: the choices stand in one order, whatever the provider's,
//! and an answer names the one that was read.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key, Plain, REQUEST_DWELL};

/// The choices in an order that is nobody's: the one that ends the turn first.
fn mixed() -> State {
    let mut stop = option("stop", "Deny and stop the turn", Effect::Deny, Scope::Once);
    stop.ends_turn = true;
    let mut odd = option("odd", "Run it and leave", Effect::Allow, Scope::Once);
    odd.ends_turn = true;
    let mut state = waiting();
    let Ask::Approval { options, .. } = &mut state.requests[0].ask else {
        panic!("not an approval");
    };
    *options = vec![
        odd,
        stop,
        option("session", "For this session", Effect::Allow, Scope::Session),
        option("no", "Deny", Effect::Deny, Scope::Once),
        option("once", "allow once", Effect::Allow, Scope::Once),
    ];
    state
}

const IN_ORDER: [&str; 5] = ["once", "session", "no", "stop", "odd"];

fn chosen(frame: &ClientFrame) -> String {
    let answer = match &sent(frame).body {
        CommandBody::Decide(decide) => &decide.answer,
        other => panic!("not a decision: {other:?}"),
    };
    let Answer::Option { option } = answer else {
        panic!("not a choice: {answer:?}");
    };
    option.as_str().to_string()
}

#[test]
fn rig_auth_003_the_choices_stand_in_one_order_and_say_it_once() {
    let mut app = app(mixed(), (80, 40));
    app.key(Key::Tab, Instant::now());
    let said = screen_text(&app.frame());
    let rows: Vec<&str> = said
        .lines()
        .filter_map(|line| line.trim().strip_prefix('['))
        .collect();
    assert_eq!(
        rows,
        [
            "1] (allow once)",
            "2] (allow for the SESSION) ‹For this session›",
            "3] (deny)",
            "4] (deny, ends the turn) ‹Deny and stop the turn›",
            "5] (allow once, ends the turn) ‹Run it and leave›",
        ],
        "{said}"
    );
    // Nothing is marked, so `Enter` sends nothing.
    assert!(!said.contains("> ["), "{said}");
    assert!(app.key(Key::Enter, Instant::now()).send.is_empty());
}

/// The answer to what stands at `number`, chosen with time to read.
fn answered(state: State, number: char) -> String {
    let now = Instant::now();
    let mut app: App = app(state, (80, 40));
    app.key(Key::Tab, now);
    app.frame();
    app.painted(now);
    let later = now + REQUEST_DWELL;
    app.key(Key::Char(number), later);
    app.frame();
    app.painted(later);
    let out = app.key(Key::Enter, later + REQUEST_DWELL);
    chosen(&out.send[0])
}

#[test]
fn rig_cmd_002_a_number_sends_the_choice_that_stands_beside_it() {
    for (number, id) in ('1'..).zip(IN_ORDER) {
        assert_eq!(answered(mixed(), number), id);
    }
}

#[test]
fn rig_cmd_002_plain_mode_numbers_them_the_same() {
    for (number, id) in (1..).zip(IN_ORDER) {
        let now = Instant::now();
        let mut printer = Plain::new(client(), 100);
        let mut rows = Vec::new();
        for frame in join(mixed()) {
            rows.extend(print(&mut printer, frame, now).0);
        }
        let said = rows.join("\n");
        assert!(said.contains("[1] (allow once)\n"), "{said}");
        let line = format!("answer 1 {number}");
        match printer.line(&line, now + REQUEST_DWELL) {
            zrig_terminal::Line::Send(frame) => assert_eq!(chosen(&frame), id),
            other => panic!("{line}: {other:?}"),
        }
    }
}
