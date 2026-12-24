//! RIG-COST-001: where the line with what a session has used stands.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key, Plain};

const LINE: &str = "Used so far: 1,200 tokens in (1,000 of them from the cache), 300 out. \
    Cost: about $0.04, estimated by Fake provider, not a bill.";

/// One turn that has ended and reported.
fn used() -> State {
    let mut state = ready();
    let mut turn = turn();
    turn.outcome = Some(TurnOutcome::Completed);
    turn.usage = Some(Usage {
        input_tokens: Some(1200),
        cached_input_tokens: Some(1000),
        output_tokens: Some(300),
        estimated_cost_usd_micros: Some(41_000),
        partial: false,
    });
    state.turns = vec![turn];
    state.items = vec![said("m1", 6, "Done.")];
    state
}

/// The rows as one string, without the breaks that the width made.
fn unwrapped(rows: &str) -> String {
    rows.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn drawn(app: &mut App) -> String {
    unwrapped(&screen_text(&draw(app, Instant::now())))
}

fn plain(state: State) -> Plain {
    let mut printer = Plain::new(client(), 80);
    for frame in join(state) {
        print(&mut printer, frame, Instant::now());
    }
    printer
}

#[test]
fn rig_cost_001_the_line_is_among_the_details_and_nowhere_else() {
    let mut app = app(used(), (80, 24));
    assert!(!drawn(&mut app).contains("Used so far"));
    app.key(Key::Details, Instant::now());
    let screen = drawn(&mut app);
    // Below the conversation, and once.
    assert_eq!(screen.matches("Used so far").count(), 1, "{screen}");
    assert!(screen.contains(&format!("Done. {LINE}")), "{screen}");
    app.key(Key::Details, Instant::now());
    assert!(!drawn(&mut app).contains("Used so far"));

    // Before anything is heard there is nothing to say it of.
    let mut new = App::new(client(), (80, 24));
    new.key(Key::Details, Instant::now());
    assert!(!drawn(&mut new).contains("Used so far"));
    assert!(new.leaving().is_empty());
}

#[test]
fn rig_cost_001_leaving_says_it_once() {
    let full = app(used(), (80, 24)).leaving().join(" ");
    assert_eq!(unwrapped(&full), LINE);

    let mut printer = plain(used());
    let left = printer.leaving().join(" ");
    assert_eq!(unwrapped(&left), LINE);

    // Nothing has run, so there is nothing to say about it.
    assert!(app(ready(), (80, 24)).leaving().is_empty());
    assert!(plain(ready()).leaving().is_empty());
    assert!(Plain::new(client(), 80).leaving().is_empty());

    // A turn that has not ended yet may still report anything.
    let mut running = used();
    running.turns[0].outcome = None;
    let left = app(running, (80, 24)).leaving().join(" ");
    assert_eq!(left, "Used so far: not known yet.");
}

/// What this view has not heard may have added to it.
#[test]
fn rig_cost_001_a_view_that_is_behind_says_at_least() {
    let behind = "Used so far: at least 1,200 tokens in (at least 1,000 of them from the cache), \
        at least 300 out. Cost: at least $0.04, estimated by Fake provider, not a bill.";
    let mut full = app(used(), (80, 24));
    full.disconnected();
    assert_eq!(unwrapped(&full.leaving().join(" ")), behind);
    full.key(Key::Details, Instant::now());
    let screen = drawn(&mut full);
    assert!(screen.contains(behind), "{screen}");

    let mut printer = plain(used());
    printer.disconnected();
    assert!(unwrapped(&printer.leaving().join(" ")).contains(behind));
}

/// The label comes from outside (RIG-REN-001).
#[test]
fn rig_cost_001_the_name_of_the_provider_is_drawn_as_outside_text() {
    let mut state = used();
    state.run.as_mut().unwrap().label = "Bad\u{1b}[2J\nname\u{202e}".into();
    let left = unwrapped(&app(state.clone(), (80, 24)).leaving().join(" "));
    assert!(!left.contains(['\u{1b}', '\u{202e}']), "{left:?}");
    assert!(left.contains("estimated by Bad"), "{left}");
    assert!(left.contains("<U+202E>, not a bill."), "{left}");

    state.run.as_mut().unwrap().label = "n".repeat(200);
    let left = app(state.clone(), (80, 24)).leaving().join("");
    assert!(left.matches('n').count() < 60, "{left}");

    state.run.as_mut().unwrap().label = " ".into();
    let left = unwrapped(&app(state, (80, 24)).leaving().join(" "));
    assert!(
        left.contains("estimated by the provider, not a bill."),
        "{left}"
    );
}
