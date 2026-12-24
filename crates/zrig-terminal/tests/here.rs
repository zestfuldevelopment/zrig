//! RIG-REN-001: what the program that opens a view knows about where it is: the
//! folder on the top line, and the commands that start over.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Here, Plain};

fn here(folder: &str) -> Here {
    Here {
        folder: Some(folder.into()),
        start_over: None,
    }
}

/// The screen of a session that waits for an answer, in that folder.
fn screen(folder: &str, size: (u16, u16)) -> Vec<String> {
    let mut app = app(waiting(), size).here(here(folder));
    let screen = app.frame();
    assert_eq!(screen.rows.len(), usize::from(size.1));
    screen.rows.iter().map(|r| r.text.clone()).collect()
}

#[test]
fn rig_ren_001_the_folder_is_on_the_top_line() {
    let rows = screen("~/src/app", (80, 24));
    assert!(
        rows[0].ends_with("· ‹Fake provider› · ‹~/src/app›"),
        "{}",
        rows[0]
    );
    // Without one, the line is as it was.
    let mut plain = app(waiting(), (80, 24));
    let top = &plain.frame().rows[0].text;
    assert!(top.ends_with("‹Fake provider›"), "{top}");
}

#[test]
fn rig_ren_001_a_long_folder_is_cut_at_the_front() {
    let long = "~/clients/a-very-long-company-name/services/billing";
    let rows = screen(long, (100, 24));
    assert!(rows[0].ends_with("services/billing›"), "{}", rows[0]);
    assert!(rows[0].contains("‹…"), "{}", rows[0]);
    assert!(rows[0].chars().count() <= 100, "{}", rows[0]);
}

#[test]
fn rig_ren_001_on_a_narrow_screen_the_folder_has_a_row_of_its_own() {
    let long = "~/clients/a-very-long-company-name/services/billing-api";
    let rows = screen(long, (48, 24));
    assert!(!rows[0].contains("billing"), "{}", rows[0]);
    assert!(rows[1].starts_with("  in ‹…"), "{}", rows[1]);
    assert!(rows[1].ends_with("services/billing-api›"), "{}", rows[1]);
    // A short one still fits where it belongs.
    let rows = screen("~/a", (80, 24));
    assert!(rows[0].ends_with("‹~/a›"), "{}", rows[0]);
}

#[test]
fn rig_ren_001_a_folder_name_cannot_act_on_the_screen() {
    let rows = screen("~/a\u{1b}[2J›\u{202E}b", (100, 24));
    assert!(
        rows[0].ends_with("‹~/a<U+001B>[2J<U+203A><U+202E>b›"),
        "{}",
        rows[0]
    );
}

#[test]
fn rig_ren_001_plain_mode_says_the_folder_first() {
    let printer = Plain::new(client(), 80).here(here("~/src/app"));
    let greeting = printer.greeting().join("\n");
    assert!(greeting.contains("\n  in ‹~/src/app›\n"), "{greeting}");
}

fn slow() -> State {
    let mut state = ready();
    if let Some(run) = &mut state.run {
        run.status = RunStatus::Starting;
        run.delayed = true;
    }
    state
}

/// RIG-LIFE-001: only the commands the caller vouches for are named.
#[test]
fn rig_life_001_starting_over_names_the_commands_that_were_given() {
    let words = |start_over| {
        let here = Here {
            folder: None,
            start_over,
        };
        let mut app: App = app(slow(), (80, 24)).here(here);
        let text = screen_text(&app.frame());
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let demo = words(Some(("zrig demo stop".into(), "zrig demo".into())));
    assert!(
        demo.contains("leave, run `zrig demo stop`, then `zrig demo`."),
        "{demo}"
    );
    let unknown = words(None);
    assert!(unknown.contains("It may still do so."), "{unknown}");
    assert!(!unknown.contains("start over"), "{unknown}");
    let hostile = words(Some(("a\u{202E}".into(), "b".into())));
    assert!(hostile.contains("`a<U+202E>`"), "{hostile}");

    let mut printer = Plain::new(client(), 80);
    let mut out = String::new();
    for frame in join(slow()) {
        out += &print(&mut printer, frame, Instant::now()).0.join("\n");
    }
    assert!(!out.contains("start over"), "{out}");
}
