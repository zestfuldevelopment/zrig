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

#[test]
fn rig_ren_001_pasted_line_ends_are_sent_as_line_ends() {
    let mut app = app(ready(), (80, 24));
    app.paste("one\r\ntwo\rthree\nfour");
    assert_eq!(sent_text(&mut app), "one\ntwo\nthree\nfour");
}

#[test]
fn rig_ren_001_sending_returns_the_view_to_the_newest() {
    let mut state = ready();
    let item = |n: u64| {
        item(
            &format!("m{n}"),
            n,
            ItemKind::Notice,
            &format!("entry {n}."),
        )
    };
    state.items = (10..70).map(item).collect();
    let mut app = app(state, (80, 24));
    assert!(shown(&mut app).contains("entry 69."));
    app.key(Key::PageUp, Instant::now());
    assert!(!shown(&mut app).contains("entry 69."));
    app.paste("and now?");
    assert_eq!(sent_text(&mut app), "and now?");
    assert!(shown(&mut app).contains("entry 69."), "{}", shown(&mut app));
}
