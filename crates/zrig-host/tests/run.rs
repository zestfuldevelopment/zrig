//! One provider run, with a provider and a bridge that do what the test says.

#[path = "support/plain.rs"]
mod plain;

use std::cell::RefCell;
use std::rc::Rc;

use plain::*;
use zrig_core::{Asked, Call, Name, Session, Signal, Start, Task};
use zrig_host::run::{Act, Bridge, Limits, Run, Seen};
use zrig_proto::{
    Cursor, DispatchId, DispatchStatus, EventId, IncarnationId, ItemOutcome, SessionId,
};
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

const NO_MORE: &str = "\n[More came after this. It's left out here.]";

/// An item says this, piece by piece, and ends with a text of its own or without one.
/// Returns what the session shows of it before the end and after it.
fn said(limits: Limits, pieces: &[&str], whole: Option<&str>) -> (String, String) {
    said_after(limits, "", pieces, whole)
}

/// The same for an item that has a text when it starts.
fn said_after(
    limits: Limits,
    first: &str,
    pieces: &[&str],
    whole: Option<&str>,
) -> (String, String) {
    let (mut run, script) = start_with(Silent::default(), limits);
    let item = || "i".into();
    script.borrow_mut().push(starts_with(first));
    for text in pieces {
        let text = (*text).to_owned();
        let output = event(Body::ItemOutput { item: item(), text });
        script.borrow_mut().push(output);
    }
    run.seen(1, read());
    let mut before = String::new();
    for act in acts(&mut run) {
        match act {
            Act::Report(Signal::ItemStarted { text, .. } | Signal::ItemOutput { text, .. }) => {
                before.push_str(&text);
            }
            act => panic!("{act:?}"),
        }
    }
    script.borrow_mut().push(event(Body::ItemEnded {
        item: item(),
        end: ItemEnd::Cancelled(StoppedBy::Person),
        exit_code: None,
        text: whole.map(str::to_owned),
    }));
    run.seen(1, read());
    let [Act::Report(end)] = &acts(&mut run)[..] else {
        panic!("one end");
    };
    let Signal::ItemEnded { text, .. } = end else {
        panic!("{end:?}");
    };
    // Everything else about the end stays.
    let expected = Signal::ItemEnded {
        item: ITEM,
        outcome: ItemOutcome::Cancelled,
        stopped_by: Some(zrig_proto::StoppedBy::Person),
        text: text.clone(),
        exit_code: None,
    };
    assert_eq!(*end, expected);
    let after = text.clone().unwrap_or_else(|| before.clone());
    (before, after)
}

fn starts_with(text: &str) -> Output {
    event(tool("i", text))
}

fn tool(item: &str, text: &str) -> Body {
    let (name, input) = (text.to_owned(), String::new());
    Body::ItemStarted {
        turn: "t".into(),
        item: item.into(),
        kind: ItemKind::OtherTool { name, input },
    }
}

/// RIG-REN-001: the errors of a build are at the end of its log, so the end stays too.
#[test]
fn an_item_that_says_too_much_keeps_its_beginning_and_its_end() {
    let exact = "0123456789abcdefghij";
    // At most 20 bytes stay: 5 at the beginning and 15 at the end. The last two columns are
    // what the item shows before its end and after it.
    let cases = [
        (exact, exact.to_owned(), exact.to_owned()),
        (
            "0123456789abcdefghijk",
            format!("{exact}{NO_MORE}"),
            "01234\n[At least 1 byte is left out here.]\n6789abcdefghijk".into(),
        ),
        // Never in the middle of a character, on neither side and not before the end.
        (
            "0123\u{e9}5678901234567\u{e9}0123\u{1f980}4567890123456",
            format!("0123\u{e9}5678901234567{NO_MORE}"),
            "0123\n[At least 25 bytes are left out here.]\n4567890123456".into(),
        ),
        // A line that ends there is followed by no empty one.
        (
            "0123\n56789012345678901234",
            format!("0123\n567890123456789{NO_MORE}"),
            "0123\n[At least 5 bytes are left out here.]\n012345678901234".into(),
        ),
    ];
    for (text, before, after) in cases {
        // It makes no difference how a text arrives.
        for size in [1, 3, 7, 1_000] {
            let mut pieces: Vec<&str> = vec![];
            let mut rest = text;
            while !rest.is_empty() {
                let (piece, more) = rest.split_at(rest.ceil_char_boundary(size.min(rest.len())));
                pieces.push(piece);
                rest = more;
            }
            let expected = (before.clone(), after.clone());
            assert_eq!(said(LIMITS, &pieces, None), expected, "{size}");
            assert_eq!(said(LIMITS, &pieces, Some(text)), expected, "{size}");
            let (first, pieces) = pieces.split_first().unwrap();
            let shown = said_after(LIMITS, first, pieces, None);
            assert_eq!(shown, expected, "{size}");
        }
        let expected = (String::new(), after);
        assert_eq!(said(LIMITS, &[], Some(text)), expected);
    }
    // The final text counts, whatever came before it.
    let (_, after) = said(LIMITS, &["not all of it"], Some(exact));
    assert_eq!(after, exact);
    let long = "x".repeat(1_234_587);
    let (_, after) = said(LIMITS, &[&long, &long], Some("short"));
    assert_eq!(after, "short");
    let (_, after) = said(LIMITS, &[], Some(&long));
    let expected = "xxxxx\n[At least 1,234,567 bytes are left out here.]\nxxxxxxxxxxxxxxx";
    assert_eq!(after, expected);

    // A notice has no pieces.
    let (mut run, script) = start_run();
    let (level, message) = (Level::Info, long);
    script
        .borrow_mut()
        .push(event(Body::Notice { level, message }));
    run.seen(1, read());
    assert_eq!(acts(&mut run), [Act::Report(notice(expected))]);
}

/// As people see it, with the limits that a host has.
#[test]
fn of_a_long_output_64_kib_at_the_beginning_and_192_at_the_end_stay() {
    let kib = 1024;
    let log = format!("{}{}", "a".repeat(512 * kib), "z".repeat(512 * kib));
    for (pieces, whole) in [(&[][..], Some(log.as_str())), (&[log.as_str()], None)] {
        let (_, after) = said(Limits::default(), pieces, whole);
        let (start, end) = after
            .split_once("\n[At least 786,432 bytes are left out here.]\n")
            .unwrap();
        assert_eq!((start.len(), end.len()), (64 * kib, 192 * kib));
        assert!(log.starts_with(start) && log.ends_with(end));
    }
}

/// A log is easier to read if no line of it is cut in two.
#[test]
fn what_is_left_out_begins_and_ends_with_a_line_if_one_is_near() {
    // The beginning has up to 200 bytes and the end the rest.
    let limits = Limits {
        item: 800,
        run: 100_000,
        ..LIMITS
    };
    let log: String = (1_000..2_000).map(|n| format!("line {n}\n")).collect();
    let pieces: Vec<&str> = log.split_inclusive('7').collect();
    for (pieces, whole) in [(&pieces[..], None), (&[], Some(log.as_str()))] {
        let (_, after) = said(limits, pieces, whole);
        let lines: Vec<&str> = after.lines().collect();
        // 10 bytes each: 20 lines and 60 lines.
        assert_eq!(lines[0], "line 1000");
        assert_eq!(lines[19], "line 1019");
        assert_eq!(lines[20], "[At least 9,200 bytes are left out here.]");
        assert_eq!(lines[21], "line 1940");
        assert_eq!(lines[80], "line 1999");
        assert_eq!(lines.len(), 81);
    }
    // Moved by three bytes, so that both cuts would hit a line.
    let moved = format!("abc{log}abc");
    let (_, after) = said(limits, &[], Some(&moved));
    let lines: Vec<&str> = after.lines().collect();
    assert_eq!(lines[0], "abcline 1000");
    assert_eq!(lines[18], "line 1018");
    assert_eq!(lines[19], "[At least 9,210 bytes are left out here.]");
    assert_eq!(lines[20], "line 1940");
    assert_eq!(lines[79..], ["line 1999", "abc"]);
    // Too much would be lost up to the next line, so these are cut.
    let wide: String = (0..9)
        .map(|n| format!("{n}{}\n", "x".repeat(398)))
        .collect();
    let wide = format!("first\n{wide}");
    let (_, after) = said(limits, &[], Some(&wide));
    let (start, end) = after
        .split_once("\n[At least 2,806 bytes are left out here.]\n")
        .unwrap();
    assert_eq!(start, &wide[..200]);
    assert_eq!(end, &wide[3_006..]);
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

/// A provider can send an output in pieces, as a whole or both. It counts once.
#[test]
fn an_output_counts_the_same_however_it_arrives() {
    let limits = Limits {
        item: 1_000,
        run: 20_500,
        ..LIMITS
    };
    // How many commands with this output a run can have before it is stopped.
    let fit = |pieces: &[&str], whole: Option<&str>| {
        let (mut run, script) = start_with(Silent::default(), limits);
        for commands in 0.. {
            let item = format!("i{commands}");
            let mut says = vec![tool(&item, "")];
            says.extend(pieces.iter().map(|text| goes_on(&item, text)));
            says.push(ends(&item, whole));
            script.borrow_mut().extend(says.into_iter().map(event));
            run.seen(1, read());
            if acts(&mut run).contains(&Act::Kill) {
                return commands;
            }
        }
        unreachable!()
    };
    // Some of it is left out of the longer one, and then the size is that of what stays.
    for output in ["x".repeat(1_000), "x".repeat(50_000)] {
        let (first, second) = output.split_at(output.len() / 2);
        let whole = Some(output.as_str());
        assert_eq!(fit(&[], whole), 15);
        assert_eq!(fit(&[first, second], None), 15);
        assert_eq!(fit(&[first, second], whole), 15);
    }
    // What stays can be much less than what was said before.
    assert_eq!(fit(&[&"x".repeat(1_000)], Some("")), 72);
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

/// A run with the real bridge, and the real session logic that it reports to.
struct Whole {
    run: Run<zrig_bridge::Bridge>,
    script: Script,
    session: Session,
    events: u64,
    ids: u64,
    stopped: bool,
}

impl Whole {
    fn start(limits: Limits) -> Self {
        let connection = Silent::default();
        let script = connection.next.clone();
        let bridge = zrig_bridge::Bridge::new(RunId(1), &connection.record);
        let mut whole = Self {
            run: Run::start(Box::new(connection), bridge, limits, 0),
            script,
            session: Session::new(),
            events: 0,
            ids: 0,
            stopped: false,
        };
        whole.takes(zrig_core::Input::Created);
        whole.takes(zrig_core::Input::StartRun(Start::default()));
        whole.says(ready(Sandbox::Active));
        whole
    }

    /// The provider says this, and the session gets what the run reports of it.
    fn says(&mut self, body: Body) {
        self.script.borrow_mut().push(event(body));
        self.run.seen(1, read());
        while let Some(act) = self.run.next_act() {
            match act {
                Act::Report(signal) => self.takes(zrig_core::Input::Signal { run: 1, signal }),
                Act::Kill => self.stopped = true,
                act => panic!("{act:?}"),
            }
        }
    }

    fn takes(&mut self, input: zrig_core::Input) {
        let ids = &mut self.ids;
        let step = self.session.decide(input, &mut || {
            *ids += 1;
            format!("id-{ids}")
        });
        for (index, body) in step.events.iter().enumerate() {
            self.events += 1;
            let event = zrig_proto::Event::new(
                SessionId::new("s").unwrap(),
                Cursor {
                    incarnation: IncarnationId::new("i").unwrap(),
                    sequence: self.events,
                },
                EventId::new(format!("e-{}", self.events)).unwrap(),
                0,
                body,
                index + 1 == step.events.len(),
            );
            self.session.apply(&event);
        }
    }

    /// What a view gets that attaches, in bytes.
    fn size(&self) -> usize {
        serde_json::to_vec(self.session.state()).unwrap().len()
    }
}

fn begins(item: &str) -> Body {
    Body::ItemStarted {
        turn: "t".into(),
        item: item.into(),
        kind: ItemKind::Message,
    }
}

fn goes_on(item: &str, text: &str) -> Body {
    Body::ItemOutput {
        item: item.into(),
        text: text.into(),
    }
}

fn ends(item: &str, text: Option<&str>) -> Body {
    Body::ItemEnded {
        item: item.into(),
        end: ItemEnd::Completed,
        exit_code: None,
        text: text.map(str::to_owned),
    }
}

/// Only while an item goes on does its last text take the place of what it has said. What is
/// said before its start or after its end stands in the session as entries of its own.
#[test]
fn what_is_said_outside_an_item_counts_in_full() {
    let limits = Limits {
        item: 1_000,
        run: 50_000,
        ..LIMITS
    };
    // An adapter says one of these again and again, each time with a new name to use.
    type Says = fn(new: &str, long: &str) -> Vec<Body>;
    let rounds: [(&str, Says); 6] = [
        ("another end", |_, long| {
            vec![goes_on("over", long), ends("over", Some("x"))]
        }),
        ("another start", |_, long| {
            vec![
                begins("over"),
                goes_on("over", long),
                ends("over", Some("x")),
            ]
        }),
        ("a late start", |new, long| {
            vec![goes_on(new, long), begins(new), ends(new, Some("x"))]
        }),
        ("no start", |new, long| {
            vec![goes_on(new, long), ends(new, Some("x"))]
        }),
        ("short outputs", |_, _| vec![goes_on("over", "x")]),
        ("short ends", |_, _| vec![ends("over", Some("x"))]),
    ];
    let long = "x".repeat(1_000);
    let mut too_much = Vec::new();
    for (what, says) in rounds {
        let mut whole = Whole::start(limits);
        whole.says(begins("over"));
        whole.says(ends("over", None));
        let mut all = (0..).flat_map(|round| says(&format!("new-{round}"), &long));
        // Each round adds an entry, so one of the two happens.
        while !whole.stopped && whole.size() <= limits.run {
            whole.says(all.next().unwrap());
        }
        if whole.size() > limits.run {
            too_much.push(what);
        }
    }
    assert_eq!(too_much, [""; 0], "of {} bytes", limits.run);
}

/// The session has an item once, so another start changes nothing.
#[test]
fn an_item_that_starts_again_keeps_what_it_has_said() {
    let limits = Limits {
        item: 40,
        run: 50_000,
        ..LIMITS
    };
    let text = |again: Option<Body>| {
        let mut whole = Whole::start(limits);
        whole.says(begins("i"));
        whole.says(goes_on("i", "The beginning.\n"));
        again.into_iter().for_each(|body| whole.says(body));
        whole.says(goes_on("i", &"A line in the middle.\n".repeat(9)));
        whole.says(goes_on("i", "The end.\n"));
        whole.says(ends("i", None));
        let [item] = &whole.session.state().items[..] else {
            panic!("{:?}", whole.session.state().items);
        };
        item.text.clone()
    };
    let once = text(None);
    assert!(once.starts_with("The begin"), "{once}");
    assert!(once.ends_with("The end.\n"), "{once}");
    assert_eq!(text(Some(begins("i"))), once);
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
