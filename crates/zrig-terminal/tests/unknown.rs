//! RIG-REN-001: what zrig could not take in from the provider is said once, and kept.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{Key, Plain};

const SAID: &str = "‹Fake provider› sent something";
const ONCE: &str = "Fake provider sent something that zrig doesn't know. Details: Ctrl-O";

fn notices() -> State {
    let notice = |name: &str, sequence, text: &str| item(name, sequence, ItemKind::Notice, text);
    let mut state = ready();
    state.items = vec![
        notice(
            "n1",
            10,
            "The provider sent something that zrig does not know: choice not offered: alpha",
        ),
        said("m1", 11, "Between."),
        notice(
            "n2",
            12,
            "The provider sent something that zrig cannot read: duplicate beta",
        ),
        // Any other notice is shown as it is.
        notice("n3", 13, "The provider reports gamma."),
    ];
    state
}

#[test]
fn rig_ren_001_one_line_stands_for_them_and_the_details_have_them_all() {
    let mut app = app(notices(), (120, 40));
    let screen = screen_text(&app.frame());
    assert_eq!(screen.matches(ONCE).count(), 1, "{screen}");
    assert!(!screen.contains(SAID), "{screen}");
    for gone in ["alpha", "beta"] {
        assert!(!screen.contains(gone), "{screen}");
    }
    assert!(screen.contains("Between."), "{screen}");
    assert!(screen.contains("The provider reports gamma."), "{screen}");
    // Where the first of them was.
    let at = |words: &str| screen.find(words).unwrap();
    assert!(at(ONCE) < at("Between."), "{screen}");

    app.key(Key::Details, Instant::now());
    let screen = screen_text(&app.frame());
    for kept in ["not offered: alpha", "duplicate beta", "reports gamma"] {
        assert!(screen.contains(kept), "{screen}");
    }
    assert!(!screen.contains(ONCE), "{screen}");
}

#[test]
fn rig_ren_001_plain_mode_prints_each() {
    let mut printer = Plain::new(client(), 120);
    let mut rows = Vec::new();
    for frame in join(notices()) {
        rows.extend(print(&mut printer, frame, Instant::now()).0);
    }
    let printed = rows.join("\n");
    for kept in ["not offered: alpha", "duplicate beta", "reports gamma"] {
        assert!(printed.contains(kept), "{printed}");
    }
}
