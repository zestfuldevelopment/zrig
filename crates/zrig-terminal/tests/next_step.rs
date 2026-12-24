//! RIG-LIFE-001 and RIG-REN-001: with no provider running, the view names a step
//! that helps, and asks for no message that it would refuse.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Here, Plain};

const STEP: &str = "If `zrig` started this host, you can start over: leave, then run \
                    `zrig` again. The new start doesn't know this conversation.";
const AGAIN: &str = "send your message again";
const LOST: &str = "The turn was lost: what it did last is unknown. Check what it changed";

/// The words of a screen or of output, whatever rows they were wrapped into.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn said(app: &mut App) -> String {
    words(&screen_text(&app.frame()))
}

/// The ways a run ends.
fn endings() -> [(RunEnd, Option<i64>, &'static str); 4] {
    [
        (RunEnd::Exited, Some(1), "exited with code 1."),
        (RunEnd::Exited, None, "exited."),
        (RunEnd::NotStarted, None, "could not be started."),
        (RunEnd::Lost, None, "was lost; it may still be running."),
    ]
}

fn ended(reason: RunEnd, exit_code: Option<i64>, lost_turn: bool) -> State {
    let mut state = ready();
    if let Some(run) = &mut state.run {
        run.status = RunStatus::Ended;
        run.reason = Some(reason);
        run.exit_code = exit_code;
    }
    if lost_turn {
        let mut turn = turn();
        turn.outcome = Some(TurnOutcome::Lost);
        state.turns = vec![turn];
    }
    state
}

fn lost_turn_and_ready() -> State {
    let mut state = ready();
    let mut turn = turn();
    turn.outcome = Some(TurnOutcome::Lost);
    state.turns = vec![turn];
    state
}

#[test]
fn rig_life_001_every_ending_names_the_step_and_asks_for_no_message() {
    for (reason, code, how) in endings() {
        for lost_turn in [false, true] {
            let said = said(&mut app(ended(reason.clone(), code, lost_turn), (72, 32)));
            assert!(said.contains(&format!("! The provider {how}")), "{said}");
            assert!(said.contains(STEP), "{said}");
            assert_eq!(said.contains(LOST), lost_turn, "{said}");
            assert!(!said.contains(AGAIN), "{said}");
        }
    }
}

#[test]
fn rig_life_001_redirected_output_says_the_same() {
    let mut printer = Plain::new(client(), 72).here(started());
    let mut rows = Vec::new();
    for frame in join(ended(RunEnd::Exited, None, true)) {
        rows.extend(print(&mut printer, frame, Instant::now()).0);
    }
    let said = words(&rows.join(" "));
    assert!(said.contains(STEP) && said.contains(LOST), "{said}");
    assert!(!said.contains(AGAIN), "{said}");
}

#[test]
fn rig_life_001_the_message_is_asked_for_once_it_can_be_sent() {
    let said = said(&mut app(lost_turn_and_ready(), (72, 32)));
    assert!(said.contains(&format!("{LOST}, then {AGAIN}.")), "{said}");
    assert!(!said.contains(STEP), "{said}");
}

/// The provider that follows a lost turn may not have opened yet.
#[test]
fn rig_life_001_no_message_is_asked_for_while_the_new_run_starts() {
    let mut state = lost_turn_and_ready();
    if let Some(run) = &mut state.run {
        run.status = RunStatus::Starting;
    }
    let said = said(&mut app(state, (72, 32)));
    assert!(said.contains(LOST) && !said.contains(AGAIN), "{said}");
}

/// What a dropped view last heard may be over, so it names no step either.
#[test]
fn rig_ren_001_a_view_that_is_not_current_asks_for_nothing() {
    for state in [ended(RunEnd::Exited, None, true), lost_turn_and_ready()] {
        let mut app = app(state, (72, 32));
        app.disconnected();
        let said = said(&mut app);
        assert!(said.contains(LOST), "{said}");
        assert!(!said.contains(AGAIN) && !said.contains(STEP), "{said}");
    }
}

/// The view names the commands it was handed, and none where it was handed none.
#[test]
fn rig_life_001_the_commands_are_the_ones_the_view_was_handed() {
    let told = |stop: &str, start: &str| Here {
        start_over: Some((stop.into(), start.into())),
    };
    // Once the run has ended, and while it hangs.
    let cases = [
        (
            told("zrig stop", "zrig"),
            Some([
                "leave, then run `zrig` again.",
                "leave, run `zrig stop`, then `zrig`.",
            ]),
        ),
        (
            told("zrig demo stop", "zrig demo"),
            Some([
                "leave, then run `zrig demo` again.",
                "leave, run `zrig demo stop`, then `zrig demo`.",
            ]),
        ),
        (Here::default(), None),
    ];
    let mut slow = ready();
    if let Some(run) = &mut slow.run {
        (run.status, run.delayed) = (RunStatus::Starting, true);
    }
    let states = [
        (ended(RunEnd::Exited, None, false), "The provider exited."),
        (slow, "It may still do so."),
    ];
    for (here, named) in cases {
        for (nth, (state, what)) in states.iter().enumerate() {
            let mut app = App::new(client(), (72, 32)).here(here.clone());
            let mut printer = Plain::new(client(), 72).here(here.clone());
            let mut rows = Vec::new();
            for frame in join(state.clone()) {
                app.receive(frame.clone());
                rows.extend(print(&mut printer, frame, Instant::now()).0);
            }
            for said in [said(&mut app), words(&rows.join(" "))] {
                assert!(said.contains(what), "{said}");
                match named {
                    Some(named) => assert!(said.contains(named[nth]), "{said}"),
                    None => {
                        assert!(!said.contains("start over"), "{said}");
                        assert!(!said.contains("run `zrig"), "{said}");
                    }
                }
            }
        }
    }
}
