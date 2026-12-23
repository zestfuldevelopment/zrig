//! One provider run, with a provider and a bridge that do what the test says.

#[path = "support/plain.rs"]
mod plain;

use std::cell::RefCell;
use std::rc::Rc;

use plain::*;
use zrig_core::{Call, Name, Signal, Task};
use zrig_host::run::{Act, Patience, Run, Seen};
use zrig_proto::{DispatchId, DispatchStatus};
use zrig_provider::*;

const PATIENCE: Patience = Patience {
    news: 100,
    exit: 50,
};

fn news(dispatch: &DispatchId, status: DispatchStatus) -> Signal {
    Signal::Dispatch {
        dispatch: dispatch.clone(),
        status,
        detail: None,
        turn: None,
    }
}

fn id(text: &str) -> DispatchId {
    DispatchId::new(text).unwrap()
}

fn say(text: &str) -> Task {
    Task::Dispatch {
        run: 1,
        dispatch: id(text),
        call: Call::Submit { text: text.into() },
    }
}

fn write(text: &str) -> Act {
    Act::Write(format!("{text} {text}\n").into_bytes())
}

fn read() -> Seen {
    Seen::Input(Input::Stdout(b"x".to_vec()))
}

fn exited(code: Option<i32>) -> Seen {
    Seen::Input(Input::Exited(Exit { code }))
}

type Script = Rc<RefCell<Vec<Output>>>;

fn start() -> (Run<Words>, Script) {
    let script = Script::default();
    let connection = Silent {
        next: script.clone(),
        ..Silent::default()
    };
    let mut run = Run::start(Box::new(connection), Words, PATIENCE, 0);
    let started = acts(&mut run);
    assert!(matches!(started[0], Act::Report(Signal::Ready { .. })));
    assert_eq!(started[1..], [Act::Report(notice("started"))]);
    (run, script)
}

fn acts(run: &mut Run<Words>) -> Vec<Act> {
    std::iter::from_fn(|| run.next_act()).collect()
}

/// RIG-CMD-004: a message counts as sent once it was written, not before.
#[test]
fn sent_is_reported_after_the_write_and_other_news_does_not_wait() {
    let (mut run, script) = start();
    run.task(0, say("a"));
    run.task(0, say("b"));
    assert_eq!(acts(&mut run), [write("a"), write("b")]);
    // The provider goes on talking while a write is stuck.
    let message = "still here".to_owned();
    let level = Level::Info;
    script
        .borrow_mut()
        .push(event(Body::Notice { level, message }));
    run.seen(1, read());
    assert_eq!(acts(&mut run), [Act::Report(notice("still here"))]);
    for name in ["a", "b"] {
        run.seen(2, Seen::Written);
        let sent = news(&id(name), DispatchStatus::Sent);
        assert_eq!(acts(&mut run), [Act::Report(sent)]);
    }
    assert_eq!(run.wake(), None);
}

/// RIG-CMD-004: whether it arrived is not known, so the end of the run leaves it
/// unresolved.
#[test]
fn a_failed_write_is_never_reported_as_sent() {
    let (mut run, _) = start();
    run.task(0, say("a"));
    run.task(0, say("b"));
    acts(&mut run);
    run.seen(10, Seen::Written);
    assert_eq!(
        acts(&mut run),
        [Act::Report(news(&id("a"), DispatchStatus::Sent))]
    );
    run.seen(10, Seen::WriteFailed);
    run.task(10, say("c"));
    assert_eq!(acts(&mut run), []);
    // It takes no input any more, so it has to go.
    assert_eq!(run.wake(), Some(60));
    run.tick(59);
    assert_eq!(acts(&mut run), []);
    run.tick(60);
    assert_eq!(acts(&mut run), [Act::Kill]);
    run.seen(61, exited(None));
    assert_eq!(acts(&mut run), [Act::Report(ended(None))]);
    assert!(run.has_ended());
    assert_eq!(run.wake(), None);
}

/// A long tool call looks the same from outside, so the provider goes on.
/// RIG-CMD-004.
#[test]
fn a_silent_provider_leaves_a_dispatch_unresolved_until_it_speaks() {
    let (mut run, script) = start();
    run.task(5, say("a"));
    assert_eq!(acts(&mut run), [write("a")]);
    assert_eq!(run.wake(), Some(105));
    run.tick(104);
    assert_eq!(acts(&mut run), []);
    run.tick(105);
    let [
        Act::Report(Signal::Dispatch {
            dispatch, status, ..
        }),
    ] = &acts(&mut run)[..]
    else {
        panic!("one report");
    };
    assert_eq!((dispatch, *status), (&id("a"), DispatchStatus::Unresolved));
    // Once, and without a kill.
    run.tick(1_000);
    assert_eq!(acts(&mut run), []);
    assert_eq!(run.wake(), None);
    let (op, turn) = ("a".into(), None);
    script
        .borrow_mut()
        .push(event(Body::OpAcknowledged { op, turn }));
    run.seen(1_001, read());
    let taken = news(&id("a"), DispatchStatus::Acknowledged);
    assert_eq!(acts(&mut run), [Act::Report(taken)]);
}

#[test]
fn a_provider_that_does_not_exit_when_asked_is_killed() {
    for exits in [true, false] {
        let (mut run, _) = start();
        run.stop(10);
        run.stop(40);
        assert_eq!(acts(&mut run), [Act::CloseInput]);
        assert_eq!(run.wake(), Some(60), "asking again gives no more time");
        if !exits {
            run.tick(60);
            assert_eq!(acts(&mut run), [Act::Kill]);
        }
        run.seen(61, exited(Some(0)));
        assert_eq!(acts(&mut run), [Act::Report(ended(Some(0)))]);
        run.tick(1_000);
        assert_eq!(acts(&mut run), []);
    }
}

#[test]
fn a_provider_that_ignores_the_end_of_its_input_is_killed() {
    let (mut run, script) = start();
    // The adapter gives up by itself, for example after a resume was refused.
    script.borrow_mut().push(Output::CloseInput);
    run.seen(7, read());
    assert_eq!(acts(&mut run), [Act::CloseInput]);
    run.tick(57);
    assert_eq!(acts(&mut run), [Act::Kill]);
}

/// The session has settled everything with the end of the run.
#[test]
fn nothing_follows_the_end_of_a_run() {
    let (mut run, script) = start();
    run.task(0, say("a"));
    acts(&mut run);
    run.seen(1, exited(Some(3)));
    assert_eq!(acts(&mut run), [Act::Report(ended(Some(3)))]);
    let message = "late".to_owned();
    let level = Level::Info;
    script
        .borrow_mut()
        .push(event(Body::Notice { level, message }));
    run.seen(2, Seen::Written);
    run.seen(2, read());
    run.seen(2, exited(Some(4)));
    run.task(2, say("b"));
    run.stop(2);
    run.tick(1_000);
    assert_eq!(acts(&mut run), []);
}

#[test]
fn what_cannot_be_handed_over_is_reported_at_once() {
    let (mut run, _) = start();
    run.task(
        0,
        Task::Dispatch {
            run: 1,
            dispatch: id("a"),
            call: Call::Interrupt { turn: Name(1) },
        },
    );
    let refused = news(&id("a"), DispatchStatus::Refused);
    assert_eq!(acts(&mut run), [Act::Report(refused)]);
    assert_eq!(run.wake(), None);
}
