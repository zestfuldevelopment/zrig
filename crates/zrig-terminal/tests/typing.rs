//! RIG-REN-001: what a person types or pastes arrives as they meant it, and they see what
//! becomes of it.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key};

/// The text of the message that `Enter` sends.
fn sent_text(app: &mut App) -> String {
    let effect = app.key(Key::Enter, Instant::now());
    match &sent(&effect.send[0]).body {
        CommandBody::Submit(submit) => submit.text.clone(),
        other => panic!("not a message: {other:?}"),
    }
}

fn shown(app: &mut App) -> String {
    screen_text(&app.frame())
}

/// A conversation that is longer than the screen.
fn long() -> State {
    let mut state = ready();
    let item = |n: u64| {
        let text = format!("entry {n}.");
        item(&format!("m{n}"), n, ItemKind::Notice, &text)
    };
    state.items = (10..70).map(item).collect();
    state
}

#[test]
fn rig_ren_001_pasted_line_ends_are_sent_as_line_ends() {
    let mut app = app(ready(), (80, 24));
    app.paste("one\r\ntwo\rthree\nfour");
    assert_eq!(sent_text(&mut app), "one\ntwo\nthree\nfour");
}

#[test]
fn rig_ren_001_sending_returns_the_view_to_the_newest() {
    let mut app = app(long(), (80, 24));
    assert!(shown(&mut app).contains("entry 69."));
    app.key(Key::PageUp, Instant::now());
    assert!(!shown(&mut app).contains("entry 69."));
    app.paste("and now?");
    assert_eq!(sent_text(&mut app), "and now?");
    assert!(shown(&mut app).contains("entry 69."), "{}", shown(&mut app));
}

/// A view that is scrolled back has no other sign that the conversation goes on.
#[test]
fn rig_ren_001_a_view_scrolled_back_says_that_there_is_more_below() {
    const MORE: &str = "* More below: PageDown, or End for the newest.";
    let mut app = app(long(), (80, 24));
    assert!(!shown(&mut app).contains("More below"));
    app.key(Key::PageUp, Instant::now());
    assert!(shown(&mut app).contains(MORE), "{}", shown(&mut app));
    app.key(Key::End, Instant::now());
    let said = shown(&mut app);
    assert!(said.contains("entry 69."), "{said}");
    assert!(!said.contains("More below"), "{said}");
}

/// A request that does not fit is shown from its first row. `End` still goes to the end.
#[test]
fn rig_ren_001_end_goes_past_the_start_of_a_waiting_request() {
    let lines: Vec<String> = (1..60).map(|n| format!("echo step {n}.")).collect();
    let mut state = waiting();
    state.requests[0].ask = approval_of(command(&lines.join("\n")));
    let mut app = app(state, (80, 24));
    app.key(Key::Tab, Instant::now());
    let said = shown(&mut app);
    assert!(said.contains("* More below: PageDown."), "{said}");
    assert!(!said.contains("echo step 59."), "{said}");
    app.key(Key::End, Instant::now());
    let said = shown(&mut app);
    assert!(said.contains("echo step 59."), "{said}");
    assert!(!said.contains("More below"), "{said}");
}
