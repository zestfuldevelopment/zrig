//! RIG-SES-003 and RIG-REN-001: after the provider was started anew, the conversation
//! still shows what it has never heard of. A view says from where on it knows.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{Plain, Screen};

const BEGAN: &str = "‹Fake provider› was started again here. It doesn't know anything above \
                     this line.";
const FORGOTTEN: &str = "! This turn was lost, and zrig doesn't know what it did last. Check your \
                         files. ‹Fake provider› doesn't remember this conversation";
const AGAIN: &str = ", so say again what you need.";
const LOST: &str = "! The turn was lost: what it did last is unknown.";

/// The turn was lost in the first run. A second one has taken its place.
fn started_anew() -> State {
    let mut state = waiting();
    state.requests.clear();
    state.turns[0].outcome = Some(TurnOutcome::Lost);
    state.fresh_start = Some(20);
    if let Some(run) = &mut state.run {
        run.id = 2;
    }
    state
}

fn with_a_newer_message(mut state: State) -> State {
    let mut newer = item("m3", 25, ItemKind::UserMessage, "And now?");
    newer.by = Some(id("me"));
    newer.turn = None;
    state.items.push(newer);
    state
}

/// The words on a screen or in a printout, with the wrapping taken out.
fn words(rows: &[String]) -> String {
    let words = rows.iter().flat_map(|row| row.split_whitespace());
    words.collect::<Vec<_>>().join(" ")
}

fn shown(state: State) -> String {
    let screen: Screen = app(state, (80, 40)).frame();
    let rows: Vec<String> = screen.rows.into_iter().map(|row| row.text).collect();
    words(&rows)
}

#[test]
fn rig_ses_003_the_line_stands_where_the_provider_began() {
    let said = shown(with_a_newer_message(started_anew()));
    let at = |words: &str| {
        said.find(words)
            .unwrap_or_else(|| panic!("{words}: {said}"))
    };
    assert!(at("I will remove it.") < at(BEGAN), "{said}");
    assert!(at(BEGAN) < at("And now?"), "{said}");
    assert_eq!(said.matches(BEGAN).count(), 1, "{said}");
    // With nothing since, it ends the conversation.
    let said = shown(started_anew());
    assert!(said.find("I will remove it.") < said.find(BEGAN), "{said}");
    // A session whose provider has heard everything says nothing of it.
    let said = shown(waiting());
    assert!(!said.contains("started again"), "{said}");
}

#[test]
fn rig_life_001_a_lost_turn_that_the_provider_has_forgotten_says_so() {
    let said = shown(started_anew());
    assert!(said.contains(&format!("{FORGOTTEN}{AGAIN}")), "{said}");
    assert!(!said.contains(LOST), "{said}");

    // While the new run starts, no message is asked for.
    let mut starting = started_anew();
    if let Some(run) = &mut starting.run {
        run.status = RunStatus::Starting;
    }
    let said = shown(starting);
    assert!(said.contains(&format!("{FORGOTTEN}.")), "{said}");
    assert!(!said.contains("say again"), "{said}");

    // In the run that lost it, and in one that goes on with its session, the provider
    // has not forgotten.
    let mut same_run = started_anew();
    same_run.turns[0].run = 2;
    let mut goes_on = started_anew();
    if let Some(run) = &mut goes_on.run {
        run.continues = Some(Continues {
            since: 20,
            confirmed: true,
        });
    }
    goes_on.fresh_start = None;
    for state in [same_run, goes_on] {
        let said = shown(state);
        assert!(said.contains(LOST), "{said}");
        assert!(!said.contains("doesn't remember"), "{said}");
    }
}

#[test]
fn rig_ren_001_plain_mode_says_each_new_start_once() {
    let now = Instant::now();
    let mut printer = Plain::new(client(), 80);
    let mut rows = Vec::new();
    for frame in join(with_a_newer_message(started_anew())) {
        rows.extend(print(&mut printer, frame, now).0);
    }
    let said = words(&rows);
    assert_eq!(said.matches(BEGAN).count(), 1, "{said}");
    assert!(said.find("I will remove it.") < said.find(BEGAN), "{said}");
    assert!(said.find(BEGAN) < said.find("And now?"), "{said}");

    // More of the same session does not say it again.
    let more = with_a_newer_message(started_anew());
    rows.extend(print(&mut printer, snapshot(21, more.clone()), now).0);
    assert_eq!(words(&rows).matches(BEGAN).count(), 1);

    // Another new start does.
    let mut third = more;
    third.fresh_start = Some(30);
    rows.extend(print(&mut printer, snapshot(31, third), now).0);
    assert_eq!(words(&rows).matches(BEGAN).count(), 2);
}
