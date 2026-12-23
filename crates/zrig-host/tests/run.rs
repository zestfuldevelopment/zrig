//! One provider run, with a provider and a bridge that do what the test says.

use std::cell::RefCell;
use std::rc::Rc;

use zrig_core::{Call, Name, Signal, Task};
use zrig_host::run::{Act, Bridge, Patience, Run, Seen};
use zrig_proto::{DispatchId, DispatchStatus, RunEnd};
use zrig_provider::*;

const PATIENCE: Patience = Patience {
    news: 100,
    exit: 50,
};

/// Writes what it is told and confirms nothing, like a provider without receipts.
struct Silent {
    record: CapabilityRecord,
    /// What it does with its next input.
    next: Rc<RefCell<Vec<Output>>>,
}

impl Connection for Silent {
    fn run(&self) -> RunId {
        RunId(1)
    }
    fn capabilities(&self) -> &CapabilityRecord {
        &self.record
    }
    fn start(&mut self, _: &mut Vec<Output>) {}
    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>) {
        if operation == Operation::Shutdown {
            out.push(Output::CloseInput);
            return;
        }
        out.push(Output::Write(op.0.clone().into_bytes()));
        out.push(event(Body::OpSent { op }));
    }
    fn receive(&mut self, input: Input, out: &mut Vec<Output>) {
        out.append(&mut self.next.borrow_mut());
        if let Input::Exited(exit) = input {
            out.push(event(Body::RunEnded {
                exit,
                resumable: None,
            }));
        }
    }
}

fn event(body: Body) -> Output {
    let run = RunId(1);
    Output::Event(Event { run, body })
}

/// Knows only what these tests need.
struct Words;

impl Bridge for Words {
    fn started(&mut self) -> Vec<Signal> {
        vec![notice("started")]
    }
    fn event(&mut self, event: Event) -> Vec<Signal> {
        let dispatch = |op: OpId, status| {
            vec![Signal::Dispatch {
                dispatch: DispatchId::new(op.0).unwrap(),
                status,
                detail: None,
                turn: None,
            }]
        };
        match event.body {
            Body::OpSent { op } => dispatch(op, DispatchStatus::Sent),
            Body::OpAcknowledged { op, .. } => dispatch(op, DispatchStatus::Acknowledged),
            Body::Notice { message, .. } => vec![notice(&message)],
            Body::RunEnded { exit, .. } => vec![ended(exit.code.map(i64::from))],
            body => panic!("{body:?}"),
        }
    }
    fn task(&mut self, task: Task) -> (Option<(OpId, Operation)>, Vec<Signal>) {
        match task {
            Task::Dispatch {
                dispatch,
                call: Call::Submit { text },
                ..
            } => {
                let op = OpId(dispatch.as_str().to_owned());
                (Some((op, Operation::Submit { text })), vec![])
            }
            // Something that can no longer be handed over.
            Task::Dispatch { dispatch, .. } => {
                (None, vec![news(&dispatch, DispatchStatus::Refused)])
            }
            task => panic!("{task:?}"),
        }
    }
    fn shutdown(&mut self) -> (OpId, Operation) {
        ("host-1".into(), Operation::Shutdown)
    }
}

fn notice(text: &str) -> Signal {
    let text = text.to_owned();
    Signal::Notice { text }
}

fn news(dispatch: &DispatchId, status: DispatchStatus) -> Signal {
    Signal::Dispatch {
        dispatch: dispatch.clone(),
        status,
        detail: None,
        turn: None,
    }
}

fn ended(exit_code: Option<i64>) -> Signal {
    Signal::Ended {
        reason: RunEnd::Exited,
        exit_code,
        detail: None,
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
    Act::Write(text.as_bytes().to_vec())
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
    let entries = Default::default();
    let connection = Silent {
        record: CapabilityRecord {
            adapter: "test".into(),
            adapter_version: "0".into(),
            transport: "test".into(),
            provider_version: "0".into(),
            host: "test".into(),
            probed: vec![],
            entries,
        },
        next: script.clone(),
    };
    let mut run = Run::start(Box::new(connection), Words, PATIENCE, 0);
    assert_eq!(acts(&mut run), [Act::Report(notice("started"))]);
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
