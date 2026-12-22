//! RIG-REN-001 and RIG-PLAT-001: rendered state and offered actions at each
//! checkpoint. Regenerate with `ZRIG_UPDATE_GOLDEN=1` and review the diff.

mod common;

use std::path::PathBuf;
use std::time::Instant;

use common::*;
use zrig_terminal::{App, Plain};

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

#[test]
fn rig_ren_001_screen_and_actions_at_each_checkpoint() {
    for (name, view) in checkpoints() {
        let mut app = App::new(view, (64, 24), ids());
        let screen = app.frame(Instant::now());
        let actions = describe(&app.actions());
        check(
            &format!("{name}.txt"),
            format!("{}--- actions ---\n{actions}\n", screen_text(&screen)),
        );
    }
}

#[test]
fn rig_ren_001_plain_output_over_the_whole_turn() {
    let mut printer = Plain::new(64, ids());
    let mut log = String::new();
    for (name, view) in checkpoints() {
        let (rows, sent) = printer.update(view, Instant::now());
        assert!(sent.is_empty());
        log.push_str(&format!("=== {name}\n"));
        for row in rows {
            log.push_str(row.trim_end());
            log.push('\n');
        }
    }
    check("plain.txt", log);
}
