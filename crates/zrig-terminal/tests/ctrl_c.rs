//! RIG-CMD-003 and RIG-REN-001: while a turn runs, `Ctrl-C` never leaves the
//! view. It says what it could not do, and `Ctrl-Q` leaves.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key};

const STILL: &str = "* The turn is still running. Ctrl-Q leaves while it goes on.";
const NONE_OFFERED: &str = "* Nothing was sent: no interrupt is offered. The turn is still \
                            running, and Ctrl-Q leaves while it goes on.";
const LAST_HEARD: &str = "* Nothing was sent. The turn was running when last heard. Ctrl-Q \
                          leaves this view.";

/// The words of the screen, whatever rows they were wrapped into.
fn words(app: &mut App) -> String {
    let text = screen_text(&app.frame());
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn running() -> State {
    let mut state = ready();
    state.turns = vec![turn()];
    state
}

/// A turn runs on a provider that offers no interrupt.
fn no_interrupt() -> State {
    let mut state = running();
    if let Some(run) = &mut state.run {
        run.capabilities = Default::default();
    }
    state
}

fn press(app: &mut App) -> bool {
    let effect = app.key(Key::Interrupt, Instant::now());
    assert!(effect.send.is_empty(), "{:?}", effect.send);
    effect.detach
}

#[test]
fn rig_cmd_003_a_second_press_says_that_the_turn_still_runs() {
    let mut app = app(running(), (72, 24));
    let first = app.key(Key::Interrupt, Instant::now());
    assert!(!first.detach && first.send.len() == 1);
    for _ in 0..3 {
        assert!(!press(&mut app));
        let said = words(&mut app);
        assert!(said.contains(STILL), "{said}");
    }
}

#[test]
fn rig_cmd_003_with_no_interrupt_to_offer_the_first_press_stays() {
    let mut app = app(no_interrupt(), (72, 24));
    let said = words(&mut app);
    // The key is not offered as a way out either.
    assert!(said.contains("Ctrl-Q leave"), "{said}");
    assert!(!said.contains("Ctrl-C"), "{said}");
    assert!(!press(&mut app));
    let said = words(&mut app);
    assert!(said.contains(NONE_OFFERED), "{said}");
    assert!(app.key(Key::Detach, Instant::now()).detach);
}

#[test]
fn rig_ren_001_a_view_that_is_not_current_stays_and_claims_no_present() {
    for drop_it in [
        App::disconnected as fn(&mut App),
        |app| {
            app.receive(event(25));
        },
        |app| {
            app.receive(HostFrame::Closed(Closed {
                reason: CloseReason::HostStopping,
            }));
        },
    ] {
        let mut app = app(running(), (72, 24));
        drop_it(&mut app);
        assert!(!press(&mut app));
        let said = words(&mut app);
        assert!(said.contains(LAST_HEARD), "{said}");
        assert!(!said.contains("still running"), "{said}");
    }
}

/// Nothing more is coming, so leaving is all there is to do.
#[test]
fn rig_cmd_003_once_the_host_has_closed_for_good_the_key_leaves() {
    for reason in [CloseReason::Revoked, CloseReason::Unauthorized] {
        let mut app = app(running(), (72, 24));
        app.receive(HostFrame::Closed(Closed { reason }));
        assert!(press(&mut app));
    }
}

#[test]
fn rig_cmd_003_with_no_turn_running_the_key_leaves() {
    let mut over = running();
    over.turns[0].outcome = Some(TurnOutcome::Completed);
    for state in [ready(), over] {
        let mut app = app(state, (72, 24));
        let said = words(&mut app);
        assert!(said.contains("Ctrl-C/Ctrl-Q leave"), "{said}");
        assert!(press(&mut app));
    }
    // Nor while nothing has arrived yet.
    assert!(press(&mut App::new(client(), (72, 24))));
}

/// The words are about one turn, and go when it has ended. They do not come back
/// for the next.
#[test]
fn rig_ren_001_the_words_go_with_their_turn() {
    let mut app = app(no_interrupt(), (72, 24));
    press(&mut app);
    let mut over = no_interrupt();
    over.turns[0].outcome = Some(TurnOutcome::Completed);
    app.receive(snapshot(21, over.clone()));
    let said = words(&mut app);
    assert!(!said.contains("Ctrl-Q leaves"), "{said}");
    let mut next = turn();
    next.id = id("turn-2");
    over.turns.push(next);
    app.receive(snapshot(22, over));
    let said = words(&mut app);
    assert!(!said.contains("Ctrl-Q leaves"), "{said}");
}
