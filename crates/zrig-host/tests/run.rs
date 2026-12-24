//! One provider run, with a provider and a bridge that do what the test says.

#[path = "support/plain.rs"]
mod plain;

use std::cell::RefCell;
use std::rc::Rc;

use plain::*;
use zrig_core::{Asked, Call, Name, Signal, Task};
use zrig_host::run::{Act, Bridge, Limits, Run, Seen};
use zrig_proto::{DispatchId, DispatchStatus, ItemOutcome};
use zrig_provider::*;

const LIMITS: Limits = Limits {
    open: 100,
    news: 100,
    interrupt: 100,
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

/// RIG-LIFE-001: what a person hears about an end is no remark, and nothing from long before.
#[test]
fn a_warning_counts_until_the_provider_begins_something() {
    let (mut run, script) = start_run();
    let mut hears = |body: Body| {
        script.borrow_mut().push(event(body));
        run.seen(1, read());
        run.warning().map(str::to_owned)
    };
    let says = |level, message: &str| Body::Notice {
        level,
        message: message.into(),
    };
    assert_eq!(hears(says(Level::Info, "a remark")), None);
    let why = Some("why".to_owned());
    assert_eq!(hears(says(Level::Warning, "before")), Some("before".into()));
    assert_eq!(hears(says(Level::Retrying, "why")), why);
    assert_eq!(hears(says(Level::Info, "a remark")), why);
    assert_eq!(hears(Body::TurnStarted { turn: "t".into() }), None);
    assert_eq!(hears(says(Level::Warning, "why")), why);
    let end = TurnEnd::Completed;
    let turn = "t".into();
    assert_eq!(hears(Body::TurnEnded { turn, end }), why);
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
        // The final text replaces all of it, so it has the same limit. Everything else about
        // the end stays.
        let text = Some("z".repeat(21));
        script.borrow_mut().push(event(Body::ItemEnded {
            item: "i".into(),
            end: ItemEnd::Cancelled(StoppedBy::Person),
            exit_code: None,
            text,
        }));
        run.seen(1, read());
        let [Act::Report(end)] = &acts(&mut run)[..] else {
            panic!("one end");
        };
        let expected = Signal::ItemEnded {
            item: ITEM,
            outcome: ItemOutcome::Cancelled,
            stopped_by: Some(zrig_proto::StoppedBy::Person),
            text: Some(format!("{}{rest}", "z".repeat(20))),
            exit_code: None,
        };
        assert_eq!(*end, expected);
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

/// Notes what the adapter says once the run has judged it.
struct Heard(Rc<RefCell<Vec<Body>>>);

impl Bridge for Heard {
    fn started(&mut self) -> Vec<Signal> {
        vec![]
    }
    fn event(&mut self, event: Event, _: &CapabilityRecord) -> Vec<Signal> {
        self.0.borrow_mut().push(event.body);
        vec![]
    }
    fn task(&mut self, task: Task) -> (Option<(OpId, Operation)>, Vec<Signal>) {
        Words.task(task)
    }
    fn shutdown(&mut self) -> (OpId, Operation) {
        Words.shutdown()
    }
}

fn ready(sandbox: Sandbox) -> Body {
    Body::SessionReady {
        session: None,
        resumed: false,
        provider_version: None,
        sandbox,
        approver: Approver::User,
    }
}

fn limits(sandbox: Sandbox, approver: Approver) -> Body {
    Body::LimitsChanged { sandbox, approver }
}

fn asks(id: &str, access: Access) -> Body {
    let subject = Subject::OtherTool {
        name: "tool".into(),
        input: String::new(),
    };
    let choices = vec![Choice {
        id: "allow".into(),
        label: "Allow".into(),
        allows: true,
        scope: Scope::Once,
        ends_turn: false,
    }];
    request(
        id,
        Ask::Approval(Approval {
            subject,
            access,
            choices,
        }),
    )
}

fn request(id: &str, ask: Ask) -> Body {
    Body::RequestOpened(Request {
        id: id.into(),
        turn: None,
        item: None,
        reason: None,
        ask,
    })
}

fn within() -> Access {
    Access::Within(Basis::NoSandbox)
}

/// RIG-AUTH-003.
#[test]
fn once_the_program_has_changed_nothing_counts_as_inside_the_sandbox() {
    let connection = Silent::default();
    let script = connection.next.clone();
    let heard = Rc::new(RefCell::new(vec![]));
    let bridge = Heard(heard.clone());
    let mut run = Run::start(Box::new(connection), bridge, LIMITS, 0);
    let says = |run: &mut Run<Heard>, body: Body| {
        script.borrow_mut().push(event(body));
        run.seen(1, read());
        std::mem::take(&mut *heard.borrow_mut())
    };
    // Until then, everything arrives as it was said.
    let question = || request("question", Ask::Question { fields: vec![] });
    let close = RequestClose::WithoutAnswer;
    let closed = |id: &str| Body::RequestClosed {
        request: id.into(),
        close,
    };
    for body in [
        ready(Sandbox::Active),
        limits(Sandbox::Inactive, Approver::Provider),
        asks("closed", within()),
        closed("closed"),
        asks("open", Access::Expands),
        asks("open", within()),
        question(),
    ] {
        assert_eq!(says(&mut run, body.clone()), [body]);
    }

    run.program_changed(2);
    let told: Vec<Act> = std::iter::from_fn(|| run.next_act()).collect();
    let [Act::Report(Signal::Notice { text })] = &told[..] else {
        panic!("{told:?}");
    };
    assert!(text.contains("program file has changed"), "{text}");
    // Who decides stays as it was. What is open is asked again, except the question,
    // because an answer to that gives no access.
    let unknown = limits(Sandbox::Unknown, Approver::Provider);
    let again = [unknown, asks("open", Access::Unknown)];
    assert_eq!(std::mem::take(&mut *heard.borrow_mut()), again);

    // Whatever the adapter says from now on.
    for (says_it, arrives) in [
        (
            limits(Sandbox::Active, Approver::User),
            limits(Sandbox::Unknown, Approver::User),
        ),
        (asks("new", within()), asks("new", Access::Unknown)),
        (question(), question()),
        (closed("new"), closed("new")),
    ] {
        assert_eq!(says(&mut run, says_it), [arrives]);
    }

    // The person is told once.
    run.program_changed(3);
    assert_eq!(run.next_act(), None);
    assert_eq!(*heard.borrow(), []);
}

/// RIG-AUTH-003. The adapter may need longer to open its session than an update takes.
#[test]
fn a_program_that_changes_before_the_session_opens_is_noticed_too() {
    let connection = Silent::default();
    let script = connection.next.clone();
    let heard = Rc::new(RefCell::new(vec![]));
    let bridge = Heard(heard.clone());
    let mut run = Run::start(Box::new(connection), bridge, LIMITS, 0);
    run.program_changed(1);
    assert_eq!(*heard.borrow(), []);
    script.borrow_mut().push(event(ready(Sandbox::Active)));
    run.seen(2, read());
    assert_eq!(*heard.borrow(), [ready(Sandbox::Unknown)]);
}

/// Nothing follows the end of a run.
#[test]
fn a_program_that_changes_after_the_run_is_nobodys_concern() {
    let (mut run, _) = start_run();
    run.seen(1, exited(Some(0)));
    acts(&mut run);
    run.program_changed(2);
    assert_eq!(acts(&mut run), []);
}

/// Enough for some requests.
const ROOM: Limits = Limits {
    run: 10_000,
    ..LIMITS
};

/// A run with the real bridge and one open approval, in an active sandbox.
fn asking(limits: Limits) -> (Run<zrig_bridge::Bridge>, Script) {
    asking_of(Silent::default(), limits)
}

fn asking_of(connection: Silent, limits: Limits) -> (Run<zrig_bridge::Bridge>, Script) {
    let script = connection.next.clone();
    let bridge = zrig_bridge::Bridge::new(RunId(1), &connection.record);
    let mut run = Run::start(Box::new(connection), bridge, limits, 0);
    let says = [ready(Sandbox::Active), asks("a", within())];
    script.borrow_mut().extend(says.map(event));
    run.seen(1, read());
    let shown = reports(&mut run);
    assert!(matches!(shown[..], [.., Signal::RequestOpened { .. }]));
    (run, script)
}

/// What the session is told. Nothing may be stopped.
fn reports(run: &mut Run<zrig_bridge::Bridge>) -> Vec<Signal> {
    let acts = std::iter::from_fn(|| run.next_act());
    let reports = acts.filter_map(|act| match act {
        Act::Report(signal) => Some(signal),
        Act::Write(_) => None,
        act => panic!("{act:?}"),
    });
    reports.collect()
}

fn asked_again(signals: &[Signal]) -> usize {
    let again = |signal: &&Signal| matches!(signal, Signal::RequestOpened { .. });
    signals.iter().filter(again).count()
}

/// RIG-AUTH-003. The provider closes a request some time after it got the answer. Until
/// then nobody may ask it again, or the log would show a request that never was.
#[test]
fn a_request_that_was_answered_or_withdrawn_is_not_asked_again() {
    let request = Asked {
        name: Name(0),
        version: 1,
    };
    let answer = Task::Dispatch {
        run: 1,
        dispatch: id("answer"),
        call: Call::Answer {
            request,
            answer: zrig_proto::Answer::Option {
                option: zrig_proto::OptionId::new("opt_1_1").unwrap(),
            },
        },
    };
    let withdraw = Task::Withdraw { run: 1, request };
    for (task, again) in [(None, 1), (Some(answer), 0), (Some(withdraw), 0)] {
        let (mut run, script) = asking(ROOM);
        if let Some(task) = task.clone() {
            run.task(2, task);
            run.seen(2, Seen::Written);
        }
        assert_eq!(asked_again(&reports(&mut run)), 0);
        run.program_changed(3);
        assert_eq!(asked_again(&reports(&mut run)), again, "{task:?}");
        // The provider's own next question under this name counts as always.
        script.borrow_mut().push(event(asks("a", within())));
        run.seen(4, read());
        let shown = reports(&mut run);
        let [Signal::RequestOpened { ask, .. }] = &shown[..] else {
            panic!("{shown:?}");
        };
        let zrig_proto::Ask::Approval { access, .. } = ask else {
            panic!("{ask:?}");
        };
        assert_eq!(*access, None);
    }
}

/// RIG-CMD-004. An adapter without receipts says with the answer that it closed the
/// request. That holds no earlier than the answer's `Sent`.
#[test]
fn an_answer_closes_its_request_only_once_it_is_written() {
    let request = Asked {
        name: Name(0),
        version: 1,
    };
    let call = Call::Answer {
        request,
        answer: zrig_proto::Answer::Option {
            option: zrig_proto::OptionId::new("opt_1_1").unwrap(),
        },
    };
    let dispatch = id("answer");
    let closed = Signal::RequestClosed {
        request: request.name,
        after_answer: true,
    };
    let sent = news(&dispatch, DispatchStatus::Sent);
    for (seen, expected) in [
        (Seen::Written, vec![closed, sent]),
        (Seen::WriteFailed, vec![]),
    ] {
        let connection = Silent {
            closes_answers: true,
            ..Silent::default()
        };
        let (mut run, _) = asking_of(connection, ROOM);
        let task = Task::Dispatch {
            run: 1,
            dispatch: dispatch.clone(),
            call: call.clone(),
        };
        run.task(2, task);
        assert_eq!(reports(&mut run), []);
        run.seen(2, seen);
        assert_eq!(reports(&mut run), expected);
    }
}

/// RIG-AUTH-003. The end of a turn has ended its requests for everyone.
#[test]
fn a_request_whose_turn_has_ended_is_not_asked_again() {
    for (ends, again) in [("turn", 1), ("other turn", 2)] {
        let (mut run, script) = asking(ROOM);
        let mut body = asks("b", within());
        if let Body::RequestOpened(request) = &mut body {
            request.turn = Some("turn".into());
        }
        let started = |turn: &str| Body::TurnStarted { turn: turn.into() };
        let end = TurnEnd::Completed;
        let turn = ends.into();
        let ended = Body::TurnEnded { turn, end };
        let says = [started("turn"), started("other turn"), body, ended];
        script.borrow_mut().extend(says.map(event));
        run.seen(2, read());
        assert_eq!(asked_again(&reports(&mut run)), 1);
        run.program_changed(3);
        // The first request belongs to no turn, so it is still open.
        assert_eq!(asked_again(&reports(&mut run)), again, "{ends}");
    }
}

/// RIG-AUTH-003. A question gives no access, so it stays open as it is.
#[test]
fn a_question_in_the_place_of_an_approval_stays() {
    let (mut run, script) = asking(ROOM);
    let question = request("a", Ask::Question { fields: vec![] });
    script.borrow_mut().push(event(question));
    run.seen(2, read());
    assert_eq!(asked_again(&reports(&mut run)), 1);
    run.program_changed(3);
    assert_eq!(asked_again(&reports(&mut run)), 0);
}

/// RIG-AUTH-003. The host says all this itself. So it neither counts as something that
/// the provider said, nor gets lost when the provider has said too much.
#[test]
fn what_the_host_takes_back_is_told_whatever_the_provider_has_said() {
    let stopped = |notices| {
        let mut run = run_so_far(notices);
        std::iter::from_fn(|| run.next_act()).any(|act| act == Act::Kill)
    };
    let first_too_many = (1..).find(|notices| stopped(*notices)).unwrap();
    for said in [first_too_many - 1, first_too_many] {
        let mut run = run_so_far(said);
        while run.next_act().is_some() {}
        run.program_changed(3);
        let shown = reports(&mut run);
        let [
            Signal::Notice { text },
            Signal::Ready { sandbox: None, .. },
            Signal::RequestOpened { .. },
        ] = &shown[..]
        else {
            panic!("{said} of {first_too_many}: {shown:?}");
        };
        assert!(text.contains("program file has changed"), "{text}");
    }
}

/// A run with an open approval, whose provider has said this many notices.
fn run_so_far(notices: usize) -> Run<zrig_bridge::Bridge> {
    let (mut run, script) = asking(ROOM);
    for _ in 0..notices {
        let level = Level::Info;
        let message = "x".to_owned();
        script
            .borrow_mut()
            .push(event(Body::Notice { level, message }));
        run.seen(2, read());
    }
    run
}
