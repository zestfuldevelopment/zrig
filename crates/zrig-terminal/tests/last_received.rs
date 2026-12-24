//! RIG-REN-001: without a live connection, nothing is said to be going on.
//! What was last received is told in the past tense, on screen and in
//! redirected output.

mod common;

use std::time::{Duration, Instant};

use common::*;
use zrig_terminal::zrig_core::Sync;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key, Plain};

/// What is said while the connection is live, and in its place when it is not.
const WORDS: &[(&str, &str)] = &[
    ("· waiting for an answer ·", "· was waiting for an answer ·"),
    ("[running]", "[was running]"),
    ("[waiting for approval]", "[was waiting for approval]"),
    ("[waiting for an answer]", "[was waiting for an answer]"),
    (
        "[still running, turn ended]",
        "[was still running, turn ended]",
    ),
    ("(streaming)", "(was streaming)"),
    ("approval needed", "approval request"),
    (
        "the provider has not confirmed this message",
        "the provider had not confirmed this message",
    ),
];

fn tool(name: &str, sequence: u64, line: &str) -> Item {
    let mut tool = item(name, sequence, ItemKind::Tool, "");
    tool.operation = Some(command(line));
    tool.outcome = None;
    tool
}

/// Something of every kind that is going on.
fn busy() -> State {
    let mut state = ready();
    let mut before = turn();
    before.id = id("turn-0");
    before.outcome = Some(TurnOutcome::Completed);
    state.turns = vec![before, turn()];

    let mut left = tool("t0", 1, "sleep 100");
    left.turn = Some(id("turn-0"));
    let mut said = said("m1", 5, "I will");
    said.outcome = None;
    let mut queued = item("m2", 6, ItemKind::UserMessage, "And the cache.");
    queued.dispatch = Some(Dispatch {
        id: id("d-9"),
        status: DispatchStatus::Pending,
        detail: None,
    });
    state.items = vec![
        left,
        tool("t1", 2, "cargo build"),
        tool("t2", 3, "rm -r build"),
        tool("t3", 4, "git push"),
        said,
        queued,
    ];

    let mut approval = approval();
    approval.item = Some(id("t2"));
    let mut questions = questions();
    questions.item = Some(id("t3"));
    state.requests = vec![approval, questions];
    state
}

fn every_way_of_closing() -> Vec<CloseReason> {
    vec![
        CloseReason::Disconnected,
        CloseReason::Revoked,
        CloseReason::Unauthorized,
        CloseReason::UnsupportedSchema,
        CloseReason::TooSlow,
        CloseReason::HostStopping,
        CloseReason::ProtocolError,
        CloseReason::Other("elsewhere".into()),
    ]
}

fn closed(reason: CloseReason) -> HostFrame {
    HostFrame::Closed(Closed { reason })
}

/// The whole screen, as one line so that wrapped words are found.
fn told(app: &mut App) -> String {
    let screen = draw(app, Instant::now());
    assert!(!screen.too_small);
    screen_text(&screen)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn assert_live(screen: &str) {
    for (now, then) in WORDS {
        assert!(screen.contains(now), "no {now:?} in {screen}");
        assert!(!screen.contains(then), "{then:?} in {screen}");
    }
}

fn assert_last_received(screen: &str) {
    for (now, then) in WORDS {
        assert!(!screen.contains(now), "{now:?} in {screen}");
        assert!(screen.contains(then), "no {then:?} in {screen}");
    }
}

#[test]
fn rig_ren_001_nothing_is_going_on_after_any_way_of_closing() {
    for reason in every_way_of_closing() {
        let mut app = app(busy(), (80, 200));
        assert_live(&told(&mut app));
        app.receive(closed(reason.clone()));
        assert!(matches!(app.client().sync(), Sync::Closed { .. }));
        let screen = told(&mut app);
        assert_last_received(&screen);
        assert!(
            screen
                .to_lowercase()
                .contains("this is the last state received"),
            "{reason:?}: {screen}"
        );
    }
}

/// The connection that only dropped, and the states in which what is shown is
/// behind the session.
#[test]
fn rig_ren_001_nothing_is_going_on_while_the_screen_is_behind() {
    let mut dropped = app(busy(), (80, 200));
    dropped.disconnected();
    assert_last_received(&told(&mut dropped));

    let mut gap = app(busy(), (80, 200));
    gap.receive(event(24));
    assert!(matches!(gap.client().sync(), Sync::Gap { .. }));
    assert_last_received(&told(&mut gap));

    let mut behind = app(busy(), (80, 200));
    behind.receive(event(24));
    behind.recover();
    behind.receive(on(2, attached(30, Next::Events)));
    assert!(matches!(behind.client().sync(), Sync::CatchingUp { .. }));
    assert_last_received(&told(&mut behind));
}

#[test]
fn rig_ren_001_the_present_tense_returns_with_the_connection() {
    let mut app = app(busy(), (80, 200));
    app.disconnected();
    assert_last_received(&told(&mut app));
    for frame in [
        welcome(),
        on(2, attached(20, Next::Snapshot)),
        on(2, snapshot(20, busy())),
    ] {
        app.receive(frame);
    }
    assert_live(&told(&mut app));
}

/// What the run and the latest turn are doing, each as it stands and as it
/// stood.
#[test]
fn rig_ren_001_the_run_and_the_turn_are_told_as_they_stood() {
    let starting = {
        let mut state = ready();
        state.run.as_mut().unwrap().status = RunStatus::Starting;
        state
    };
    let lost = {
        let mut state = ready();
        let run = state.run.as_mut().unwrap();
        run.status = RunStatus::Ended;
        run.reason = Some(RunEnd::Lost);
        state
    };
    let asked = InterruptState {
        by: id("me"),
        command: id("cmd-9"),
        dispatch: None,
        delayed: false,
    };
    let interrupting = {
        let mut state = ready();
        let mut turn = turn();
        turn.interrupts = vec![asked.clone()];
        state.turns = vec![turn];
        state
    };
    let interrupted = {
        let mut state = interrupting.clone();
        state.turns[0].outcome = Some(TurnOutcome::Interrupted);
        state.items = vec![tool("t1", 2, "cargo build")];
        state
    };
    // The turn goes on after an interrupt with this status.
    let asked_once = interrupting.clone();
    let going_on = |status| {
        let mut state = asked_once.clone();
        let attempt = &mut state.turns[0].interrupts[0];
        attempt.delayed = true;
        attempt.dispatch = Some(Dispatch {
            id: id("dsp-9"),
            status,
            detail: None,
        });
        state
    };
    let slow = {
        let mut state = starting.clone();
        state.run.as_mut().unwrap().delayed = true;
        state
    };
    let undelivered = |status| decided(waiting(), "once", "phone", status);
    let cases = [
        (
            starting,
            "The provider is starting.",
            "The provider was starting.",
        ),
        // Advice on what to do is only good for what goes on now.
        (
            slow,
            "you can start over",
            "The provider had not finished starting.",
        ),
        (
            lost,
            "it may still be running",
            "it might still have been running",
        ),
        (
            interrupting,
            "the turn has not ended",
            "the turn had not ended",
        ),
        (
            going_on(DispatchStatus::Acknowledged),
            "but has not ended the turn",
            "but had not ended the turn",
        ),
        (
            going_on(DispatchStatus::Sent),
            "has not acknowledged the interrupt",
            "had not acknowledged the interrupt",
        ),
        (
            going_on(DispatchStatus::Unresolved),
            "Ctrl-C tries again",
            "The turn was still running",
        ),
        (
            going_on(DispatchStatus::Refused),
            "you can end it",
            "the turn had not ended",
        ),
        (
            interrupted,
            "tools may still be running",
            "tools might still have been running",
        ),
        (
            undelivered(DispatchStatus::Pending),
            "the provider has not confirmed it",
            "the provider had not confirmed it",
        ),
        (
            {
                let mut state = undelivered(DispatchStatus::Pending);
                state.requests[0].decision.as_mut().unwrap().dispatch = None;
                state
            },
            "not yet handed to the provider",
            "had not been handed to the provider",
        ),
        (ready(), "· idle ·", "· was idle ·"),
        (
            {
                let mut state = ready();
                state.turns = vec![turn()];
                state
            },
            "· working ·",
            "· was working ·",
        ),
    ];
    for (state, now, then) in cases {
        let mut app = app(state, (80, 200));
        let screen = told(&mut app);
        assert!(screen.contains(now), "no {now:?} in {screen}");
        app.receive(closed(CloseReason::Revoked));
        let screen = told(&mut app);
        assert!(!screen.contains(now), "{now:?} in {screen}");
        assert!(screen.contains(then), "no {then:?} in {screen}");
    }
}

#[test]
fn rig_ren_001_an_answer_on_its_way_is_not_said_to_be_awaited() {
    let mut app = app(waiting(), (80, 200));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);
    person.now += Duration::from_secs(1);
    assert_eq!(person.press(&mut app, &[Key::Enter]).len(), 1);
    assert!(told(&mut app).contains("waiting for the host"));
    app.disconnected();
    let screen = told(&mut app);
    assert!(!screen.contains("waiting for the host"), "{screen}");
    assert!(
        screen.contains("Answer sent; the host had not replied."),
        "{screen}"
    );
}

/// Before anything has arrived there is nothing that was last received.
#[test]
fn rig_ren_001_a_close_before_anything_arrived_claims_nothing() {
    for reason in every_way_of_closing() {
        let mut app = App::new(client(), (80, 24));
        let mut printer = Plain::new(client(), 80);
        // A connection that drops is noticed here, not told by the host.
        let rows = if reason == CloseReason::Disconnected {
            app.disconnected();
            printer.disconnected()
        } else {
            app.receive(closed(reason.clone()));
            print(&mut printer, closed(reason.clone()), Instant::now()).0
        };
        assert!(matches!(app.client().sync(), Sync::Closed { .. }));
        let banner = match reason {
            CloseReason::Unauthorized => "! REFUSED: the host does not know this device.",
            CloseReason::Disconnected => "! DISCONNECTED: nothing can be sent.",
            _ => "! ",
        };
        let screen = told(&mut app);
        assert!(screen.contains("zrig ·"), "{reason:?}: {screen}");
        for text in [screen, rows.join(" ")] {
            assert!(text.contains(banner), "{reason:?}: {text}");
            assert!(
                !text.to_lowercase().contains("last state received"),
                "{reason:?}: {text}"
            );
            assert!(!text.contains("idle"), "{reason:?}: {text}");
        }
    }
}

#[test]
fn rig_ren_001_redirected_output_says_what_stood_when_the_connection_closed() {
    let mut state = busy();
    state.run.as_mut().unwrap().status = RunStatus::Starting;
    for reason in every_way_of_closing() {
        let now = Instant::now();
        let mut printer = Plain::new(client(), 80);
        for frame in join(state.clone()) {
            print(&mut printer, frame, now);
        }
        let text = print(&mut printer, closed(reason.clone()), now).0.join(" ");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains("The provider was starting."), "{text}");
        assert!(!text.contains("The provider is starting."), "{text}");
        assert!(
            text.to_lowercase()
                .contains("this is the last state received"),
            "{reason:?}: {text}"
        );
        let rows = printer.leaving().join(" ");
        assert!(
            rows.contains("a request that was still waiting"),
            "{reason:?}: {rows}"
        );
    }
}
