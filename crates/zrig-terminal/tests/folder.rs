//! RIG-REN-001 and RIG-SES-003: a view says where the run works, so that two sessions
//! are not taken for each other.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Plain};

fn working_in(folder: &str) -> State {
    let mut state = waiting();
    if let Some(run) = &mut state.run {
        run.directory = Some(folder.into());
    }
    state
}

/// The rows of the screen of a session that works in `folder`.
fn rows(folder: &str, width: u16) -> Vec<String> {
    let screen = app(working_in(folder), (width, 24)).frame();
    assert_eq!(screen.rows.len(), 24);
    screen
        .rows
        .iter()
        .map(|r| r.text.trim_end().to_string())
        .collect()
}

#[test]
fn rig_ses_003_the_top_line_ends_with_the_folder() {
    let top = &rows("~/src/app", 80)[0];
    assert!(top.ends_with("· ‹Fake provider› · ‹~/src/app›"), "{top}");
    // Without one, and with an empty one, the line is as it was.
    let top = &rows("", 80)[0];
    assert!(top.ends_with("· ‹Fake provider›"), "{top}");
    let top = &app(waiting(), (80, 24)).frame().rows[0].text;
    assert!(top.ends_with("· ‹Fake provider›"), "{top}");
}

#[test]
fn rig_ses_003_a_long_folder_is_cut_at_the_front() {
    let long = "~/clients/a-very-long-company-name/services/billing";
    let top = &rows(long, 100)[0];
    assert!(top.contains("· ‹…"), "{top}");
    assert!(top.ends_with("services/billing›"), "{top}");
    assert!(top.chars().count() <= 100, "{top}");
    // With too little left on the top line, it has the next row.
    let rows = rows(long, 48);
    assert!(!rows[0].contains("billing"), "{}", rows[0]);
    assert!(rows[1].starts_with("  in ‹…"), "{}", rows[1]);
    assert!(rows[1].ends_with("services/billing›"), "{}", rows[1]);
    assert!(rows[1].chars().count() <= 48, "{}", rows[1]);
}

#[test]
fn rig_ren_001_a_folder_name_cannot_act_on_the_screen() {
    let top = &rows("~/a\u{1b}[2J›\u{202E}\nb", 130)[0];
    assert!(
        top.ends_with("‹~/a<U+001B>[2J<U+203A><U+202E><U+000A>b›"),
        "{top}"
    );
}

#[test]
fn rig_ses_003_plain_mode_says_the_folder_once_and_again_when_it_changes() {
    let mut printer = Plain::new(client(), 80);
    let mut said = |frame| {
        let rows = print(&mut printer, frame, Instant::now()).0;
        rows.join("\n").matches("* Folder: ").count()
    };
    let mut first = 0;
    for frame in join(working_in("~/src/app")) {
        first += said(frame);
    }
    assert_eq!(first, 1);
    assert_eq!(said(snapshot(21, working_in("~/src/app"))), 0);
    assert_eq!(said(snapshot(22, working_in("~/src/moved"))), 1);

    let mut printer = Plain::new(client(), 80);
    let mut out = Vec::new();
    for frame in join(working_in("~/src/app")) {
        out.extend(print(&mut printer, frame, Instant::now()).0);
    }
    assert!(
        out.contains(&"* Folder: ‹~/src/app›".to_string()),
        "{out:?}"
    );
}

/// Nothing has arrived yet, so there is nothing to say of a folder.
#[test]
fn rig_ren_001_a_view_that_has_heard_nothing_names_no_folder() {
    let screen = screen_text(&App::new(client(), (80, 24)).frame());
    assert!(!screen.contains('‹'), "{screen}");
}
