//! RIG-CMD-003 and RIG-REN-001: while a turn runs, `Ctrl-C` never leaves the
//! view. It says what it could not do, and `Ctrl-Q` leaves.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key, Line, Plain};

const STILL: &str = "* The turn is still running. Ctrl-Q leaves while it goes on.";
const NONE_OFFERED: &str = "* Nothing was sent: no interrupt is offered. The turn is still \
                            running, and Ctrl-Q leaves while it goes on.";
const LOADING: &str = "* The session is still loading, so it is not known whether a turn \
                       is running. Ctrl-Q leaves; a running turn goes on.";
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

/// A turn runs, and the provider says this about an interrupt.
fn running_with(support: Option<Support>) -> State {
    let mut state = running();
    let support = support.map(|support| ("interrupt".to_string(), support));
    state.run.as_mut().unwrap().capabilities = support.into_iter().collect();
    state
}

/// The provider is known not to have one, so none is offered.
fn no_interrupt() -> State {
    running_with(Some(Support::Unsupported))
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

/// RIG-PRV-004: a person can try it where nobody has seen this provider version stop, and
/// reads that before they do.
#[test]
fn rig_cmd_003_an_unchecked_interrupt_is_offered_as_one() {
    for (support, checked) in [
        (Some(Support::Supported), true),
        (Some(Support::Unknown), false),
        (Some(Support::from("maybe")), false),
        (None, false),
    ] {
        let state = running_with(support.clone());
        let mut app = app(state.clone(), (80, 24));
        let said = words(&mut app);
        let key = if checked {
            "Ctrl-C interrupt · Ctrl-Q leave"
        } else {
            "Ctrl-C interrupt (unchecked) · Ctrl-Q leave"
        };
        assert!(said.contains(key), "{support:?}: {said}");
        let effect = app.key(Key::Interrupt, Instant::now());
        assert!(!effect.detach && effect.send.len() == 1, "{support:?}");

        let mut printer = Plain::new(client(), 80);
        let mut said = vec![];
        for frame in join(state) {
            said.extend(print(&mut printer, frame, Instant::now()).0);
        }
        let offer = if checked {
            "> you can now: interrupt"
        } else {
            "> you can now: interrupt (unchecked)"
        };
        assert!(said.iter().any(|row| row == offer), "{support:?}: {said:?}");
        let line = printer.line("interrupt", Instant::now());
        assert!(matches!(line, Line::Send(_)), "{support:?}");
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

/// `Ctrl-C` stays and says why, `Ctrl-Q` leaves, and the hint offers no more.
fn stays_while_loading(app: &mut App, case: &str) {
    assert!(!press(app), "{case}");
    let said = words(app);
    assert!(said.contains(LOADING), "{case}: {said}");
    assert!(said.contains("Ctrl-Q leave"), "{case}: {said}");
    assert!(!said.contains("Ctrl-C"), "{case}: {said}");
    assert!(app.key(Key::Detach, Instant::now()).detach, "{case}");
}

fn load_again(app: &mut App, next: Next) {
    app.unreadable();
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(20, next)));
}

/// What was shown before need not be true of what is loading, either way. No
/// Stop goes out for a turn of it (RIG-EVT-005).
#[test]
fn rig_cmd_003_while_the_session_loads_again_the_key_stays_and_stops_nothing() {
    for (before, next) in [
        (ready(), Next::Diverged),
        (running(), Next::Diverged),
        (running(), Next::Events),
    ] {
        let case = format!("{} turns before, {next:?}", before.turns.len());
        let mut app = app(before, (72, 24));
        load_again(&mut app, next);
        stays_while_loading(&mut app, &case);
        if next != Next::Events {
            app.receive(on(2, snapshot(20, running())));
            let said = words(&mut app);
            assert!(!said.contains("still loading"), "{case}: {said}");
            // Current again, it interrupts as ever.
            let effect = app.key(Key::Interrupt, Instant::now());
            assert!(!effect.detach && effect.send.len() == 1, "{case}");
        }
    }
}

#[test]
fn rig_cmd_003_while_the_session_first_loads_the_key_stays() {
    for next in [Next::Events, Next::Snapshot] {
        let case = format!("{next:?}");
        let mut app = App::new(client(), (72, 24));
        app.receive(welcome());
        app.receive(attached(20, next));
        stays_while_loading(&mut app, &case);
    }
    // The words go with the load, and do not come back with the next.
    let mut app = App::new(client(), (72, 24));
    app.receive(welcome());
    app.receive(attached(20, Next::Snapshot));
    press(&mut app);
    app.receive(snapshot(20, ready()));
    load_again(&mut app, Next::Diverged);
    let said = words(&mut app);
    assert!(!said.contains(LOADING), "{said}");
}

/// With the connection gone nothing is loading, and the last state heard counts.
#[test]
fn rig_cmd_003_a_load_cut_off_leaves_the_key_as_it_was() {
    let mut app = app(ready(), (72, 24));
    load_again(&mut app, Next::Diverged);
    press(&mut app);
    app.disconnected();
    let said = words(&mut app);
    assert!(!said.contains(LOADING), "{said}");
    assert!(said.contains("Ctrl-C/Ctrl-Q leave"), "{said}");
    assert!(press(&mut app));
}

/// A reconnect that the host confirms keeps what was shown, but more has
/// happened than that, so a turn may run by now.
#[test]
fn rig_cmd_003_while_the_view_catches_up_the_key_stays() {
    for (before, said_then) in [(ready(), LOADING), (running(), LAST_HEARD)] {
        let turns = before.turns.len();
        let mut app = app(before, (72, 24));
        app.disconnected();
        app.receive(welcome());
        app.receive(on(2, attached(22, Next::Events)));
        assert!(!press(&mut app), "{turns}");
        let said = words(&mut app);
        assert!(said.contains(said_then), "{turns}: {said}");
        assert!(said.contains("Ctrl-Q leave"), "{turns}: {said}");
        assert!(!said.contains("Ctrl-C"), "{turns}: {said}");
        app.receive(event(21));
        // Still behind, so what was said still holds.
        let said = words(&mut app);
        assert!(said.contains(said_then), "{turns}: {said}");
        app.receive(event(22));
        let said = words(&mut app);
        assert!(!said.contains(LOADING), "{turns}: {said}");
        if turns == 0 {
            assert!(said.contains("Ctrl-C/Ctrl-Q leave"), "{said}");
            assert!(press(&mut app));
        }
    }
}

/// RIG-REN-001: in a narrow window the keys take a second row. None of them is cut off.
#[test]
fn rig_ren_001_no_key_is_cut_off_in_a_narrow_window() {
    let keys = [
        "Ctrl-C interrupt (unchecked)",
        "Ctrl-Q leave",
        "Tab answer",
        "Ctrl-O details",
    ];
    for columns in [80, 72, 40, 30] {
        let mut state = waiting();
        state.run.as_mut().unwrap().capabilities.clear();
        let mut app = app(state, (columns, 40));
        let screen = screen_text(&app.frame());
        for key in keys {
            let rows = screen.lines().filter(|row| row.contains(key)).count();
            assert_eq!(rows, 1, "{key:?} at {columns}:\n{screen}");
        }
    }
}
