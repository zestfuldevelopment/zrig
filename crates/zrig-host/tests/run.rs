//! One provider run, with a provider and a bridge that do what the test says.

#[path = "support/plain.rs"]
mod plain;

use std::cell::RefCell;
use std::rc::Rc;

use plain::*;
use zrig_core::{Call, Name, Signal, Task};
use zrig_host::run::{Act, Limits, Run, Seen};
use zrig_proto::{DispatchId, DispatchStatus};
use zrig_provider::*;

const LIMITS: Limits = Limits {
    news: 100,
    exit: 50,
    item: 20,
    run: 2_000,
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

fn start_run() -> (Run<Words>, Script) {
    start_with(Silent::default(), LIMITS)
}

fn start_with(connection: Silent, limits: Limits) -> (Run<Words>, Script) {
    let script = connection.next.clone();
    let mut run = Run::start(Box::new(connection), Words, limits, 0);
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
    let (mut run, script) = start_run();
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
    let (mut run, _) = start_run();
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
    // Asking it to exit gives it no more time. Nor does a driver that is wrong about
    // its writes make anything count as sent.
    run.stop(40);
    run.seen(41, Seen::Written);
    run.seen(41, Seen::Written);
    assert_eq!(acts(&mut run), [Act::CloseInput]);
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
    let (mut run, script) = start_run();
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
        let (mut run, _) = start_run();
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
    let (mut run, script) = start_run();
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
    let (mut run, script) = start_run();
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
    let (mut run, _) = start_run();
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

/// What the item says, as the session would put it together.
fn shown(acts: Vec<Act>) -> String {
    let texts = acts.into_iter().map(|act| match act {
        Act::Report(Signal::ItemStarted { text, .. } | Signal::ItemOutput { text, .. }) => text,
        act => panic!("{act:?}"),
    });
    texts.collect()
}

#[test]
fn an_item_that_says_too_much_is_cut_and_says_so() {
    let rest = "\n[The rest was left out because it is too long.]";
    // Each case is what the item starts with, and then its output. Limit 20.
    let exact = "x".repeat(20);
    let cases: [(&str, &[&str], String); 5] = [
        ("", &[&exact], exact.clone()),
        ("ab", &["cd", "ef"], "abcdef".into()),
        ("", &[&exact, "y", "z"], format!("{exact}{rest}")),
        (
            "0123456789",
            &["0123456789abc", "d"],
            format!("01234567890123456789{rest}"),
        ),
        // Never in the middle of a character.
        (
            "0123456789012345678",
            &["\u{e9}\u{e9}"],
            format!("0123456789012345678{rest}"),
        ),
    ];
    for (start, output, expected) in cases {
        let (mut run, script) = start_run();
        let item = "i".to_owned();
        script.borrow_mut().push(event(Body::ItemStarted {
            turn: "t".into(),
            item: item.as_str().into(),
            kind: ItemKind::OtherTool {
                name: start.to_owned(),
                input: String::new(),
            },
        }));
        for text in output {
            let (item, text) = (item.as_str().into(), (*text).to_owned());
            script
                .borrow_mut()
                .push(event(Body::ItemOutput { item, text }));
        }
        run.seen(1, read());
        assert_eq!(shown(acts(&mut run)), expected);
        // The final text replaces all of it, so it has the same limit.
        let text = Some("z".repeat(21));
        script.borrow_mut().push(event(Body::ItemEnded {
            item: "i".into(),
            end: ItemEnd::Completed,
            exit_code: None,
            text,
        }));
        run.seen(1, read());
        let [Act::Report(Signal::ItemEnded { text, .. })] = &acts(&mut run)[..] else {
            panic!("one end");
        };
        assert_eq!(*text, Some(format!("{}{rest}", "z".repeat(20))));
    }
}

/// Otherwise the session would become too large to attach to.
#[test]
fn a_run_that_says_too_much_is_stopped() {
    // A control character takes six bytes in JSON.
    for text in ["", "short", "\u{1}\u{1}\u{1}\u{1}\u{1}\u{1}\u{1}\u{1}"] {
        let (mut run, script) = start_run();
        run.task(0, say("a"));
        acts(&mut run);
        let mut size = 0;
        let last = loop {
            let level = Level::Info;
            let message = text.to_owned();
            script
                .borrow_mut()
                .push(event(Body::Notice { level, message }));
            run.seen(1, read());
            let done = acts(&mut run);
            if done != [Act::Report(notice(text))] {
                break done;
            }
            size += serde_json::to_vec(text).unwrap().len();
            assert!(size < LIMITS.run);
        };
        let why = notice("The provider sent too much, so it was stopped.");
        assert_eq!(last, [Act::Report(why), Act::Kill], "{text:?}");
        // What was on its way is left out. What became of a dispatch is not.
        let level = Level::Info;
        let message = "more".to_owned();
        script
            .borrow_mut()
            .push(event(Body::Notice { level, message }));
        run.seen(2, read());
        assert_eq!(acts(&mut run), []);
        run.seen(2, Seen::Written);
        let sent = news(&id("a"), DispatchStatus::Sent);
        assert_eq!(acts(&mut run), [Act::Report(sent)]);
        run.seen(3, exited(None));
        assert_eq!(acts(&mut run), [Act::Report(ended(None))]);
    }
}

/// Text is counted as it is stored. A control character takes six bytes there.
#[test]
fn the_limit_of_a_run_counts_text_as_it_is_stored() {
    let limits = Limits {
        item: 1_000,
        run: 10_000,
        ..LIMITS
    };
    let message = "\u{1}".repeat(1_000);
    let item = || "i".into();
    let says: [fn(String, ItemId) -> Body; 2] = [
        |message, _| Body::Notice {
            level: Level::Info,
            message,
        },
        |text, item| Body::ItemOutput { item, text },
    ];
    for say in says {
        let (mut run, script) = start_with(Silent::default(), limits);
        let mut stored = 0;
        loop {
            let said = event(say(message.clone(), item()));
            script.borrow_mut().push(said);
            run.seen(1, read());
            let acts = acts(&mut run);
            if acts.contains(&Act::Kill) {
                break;
            }
            stored += 6_000;
            assert!(stored <= limits.run, "{stored}");
            // The next one is about another item, so only the run has a limit.
            let ended = event(Body::ItemEnded {
                item: item(),
                end: ItemEnd::Completed,
                exit_code: None,
                text: None,
            });
            script.borrow_mut().push(ended);
            run.seen(1, read());
            assert!(!self::acts(&mut run).contains(&Act::Kill));
        }
        assert!(stored > 0);
    }
}

#[test]
fn an_exit_that_the_adapter_does_not_report_ends_the_run_too() {
    let adapter = Silent {
        forgets_the_exit: true,
        ..Silent::default()
    };
    let (mut run, _) = start_with(adapter, LIMITS);
    run.seen(1, exited(Some(3)));
    assert_eq!(acts(&mut run), [Act::Report(ended(Some(3)))]);
    assert!(run.has_ended());
}
