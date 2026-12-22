//! RIG-CMD-001/002 as seen by the client, and RIG-PLAT-001 across resize and
//! reconnect. The host's own atomicity is tested with the host.

mod common;

use std::time::{Duration, Instant};

use common::*;
use zrig_terminal::view::*;
use zrig_terminal::{Action, App, Key, Line, Plain, REQUEST_DWELL};

const APPROVE: [Key; 3] = [Key::Tab, Key::Char('1'), Key::Enter];

fn app() -> App {
    App::new(waiting(), (64, 24), ids())
}

fn decide(option: &str) -> Command {
    Command::Decide {
        request: Id::new("req-1"),
        revision: 1,
        option: Id::new(option),
    }
}

fn shown(app: &mut App, now: Instant) -> String {
    screen_text(&app.frame(now))
}

#[test]
fn rig_cmd_002_choose_then_confirm_sends_one_decision() {
    let mut app = app();
    let mut person = Person::new(&mut app);
    let sent = person.press(&mut app, &APPROVE);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].command, decide("once"));
    // While it is in flight the request offers nothing further.
    assert!(person.press(&mut app, &APPROVE).is_empty());
    assert!(
        !app.actions()
            .iter()
            .any(|a| matches!(a, Action::Decide { .. }))
    );
}

#[test]
fn keys_queued_before_the_request_was_readable_decide_nothing() {
    // Type-ahead or a paste on a console without bracketed paste: the keys
    // arrive together, however often the screen redraws in between.
    let mut app = app();
    let now = Instant::now();
    app.frame(now);
    for key in APPROVE {
        assert!(app.key(key, now).send.is_empty());
        app.frame(now);
    }
    // A key read before the request was drawn.
    let late = now + REQUEST_DWELL * 4;
    app.frame(late);
    assert!(app.key(Key::Enter, now).send.is_empty());
}

#[test]
fn enter_alone_chooses_nothing_and_paste_cannot_choose() {
    let mut app = app();
    let mut person = Person::new(&mut app);
    assert!(person.press(&mut app, &[Key::Tab, Key::Enter]).is_empty());
    app.paste("1\r\n");
    assert!(person.press(&mut app, &[Key::Enter]).is_empty());
}

#[test]
fn text_to_approve_is_never_cut_by_a_wide_terminal() {
    // These draw one or two columns wide depending on the terminal.
    let mut view = waiting();
    view.requests[0].operation = Some(text(&"±".repeat(100)));
    let mut app = App::new(view, (40, 40), ids());
    let screen = app.frame(Instant::now());
    let rows: Vec<&str> = screen
        .rows
        .iter()
        .map(|r| r.text.as_str())
        .filter(|r| r.contains('±'))
        .collect();
    assert_eq!(rows.concat().matches('±').count(), 100);
    assert!(
        rows.iter().all(|r| r.matches('±').count() <= 19),
        "{rows:?}"
    );
}

#[test]
fn an_operation_must_be_read_to_the_end_before_approval() {
    let mut view = waiting();
    let long: Vec<String> = (0..60).map(|i| format!("step {i}")).collect();
    view.requests[0].operation = Some(text(&long.join("\n")));
    let mut app = App::new(view, (64, 20), ids());
    let mut person = Person::new(&mut app);
    assert!(person.press(&mut app, &APPROVE).is_empty());
    assert!(shown(&mut app, person.now).contains("Read the whole request first"));
    person.press(&mut app, &[Key::PageDown; 12]);
    assert_eq!(person.press(&mut app, &[Key::Enter]).len(), 1);
}

#[test]
fn a_new_revision_clears_the_choice() {
    let mut app = app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);
    let mut changed = waiting();
    changed.requests[0].revision = 2;
    changed.requests[0].operation = Some(text("rm -rf /"));
    app.set_view(changed);
    assert!(person.press(&mut app, &[Key::Enter]).is_empty());
    let sent = person.press(&mut app, &[Key::Char('2'), Key::Enter]);
    assert!(matches!(
        sent[0].command,
        Command::Decide { revision: 2, .. }
    ));
}

#[test]
fn rig_cmd_002_losing_the_race_shows_the_winner() {
    // Both orders: the rejection before the newer view, and after it.
    for result_first in [true, false] {
        let mut app = app();
        let mut person = Person::new(&mut app);
        let sent = person.press(&mut app, &APPROVE);
        let mut won = waiting();
        won.requests[0].state = decided("Decline", "phone", Receipt::Received);
        let rejection = CommandResult {
            command_id: sent[0].command_id.clone(),
            outcome: Outcome::Rejected(Rejection::AlreadyResolved),
        };
        if result_first {
            app.result(rejection);
            app.set_view(won);
        } else {
            app.set_view(won);
            app.result(rejection);
        }
        let screen = shown(&mut app, person.now);
        assert!(screen.contains("not applied"), "{screen}");
        assert!(screen.contains("‹phone› answered:"), "{screen}");
        assert!(screen.contains("│ Decline"), "{screen}");
        assert!(
            !app.actions()
                .iter()
                .any(|a| matches!(a, Action::Decide { .. }))
        );
    }
}

#[test]
fn rig_plat_001_resize_keeps_state_and_decision_ids() {
    for (name, view) in checkpoints() {
        let mut app = App::new(view.clone(), (64, 24), ids());
        app.frame(Instant::now());
        let before = app.actions();
        for size in [(200, 60), (24, 30), (5, 3), (64, 24)] {
            app.resize(size.0, size.1);
            app.frame(Instant::now());
            assert_eq!(app.actions(), before, "{name} {size:?}");
            assert_eq!(app.view(), &view, "{name} {size:?}");
        }
    }
}

#[test]
fn a_screen_too_small_to_read_answers_nothing() {
    let mut app = app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);
    app.resize(20, 5);
    assert!(app.frame(person.now).too_small);
    assert!(person.press(&mut app, &[Key::Enter]).is_empty());
}

#[test]
fn rig_cmd_001_reconnect_resends_the_same_command_id() {
    let mut app = app();
    let mut person = Person::new(&mut app);
    let sent = person.press(&mut app, &APPROVE);
    person.press(&mut app, &[Key::Char('h'), Key::Char('i')]);

    let mut down = waiting();
    down.link = Link::Disconnected;
    assert!(app.set_view(down).send.is_empty());
    assert!(app.actions().is_empty());

    assert_eq!(app.set_view(waiting()).send, sent);
    assert_eq!(app.draft(), "hi");
    assert_eq!(app.view().requests[0].id, Id::new("req-1"));

    app.result(CommandResult {
        command_id: sent[0].command_id.clone(),
        outcome: Outcome::Accepted,
    });
    assert!(app.awaiting().is_empty());
}

#[test]
fn nothing_crosses_into_another_session() {
    let mut app = app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &APPROVE);
    person.press(&mut app, &[Key::Char('x')]);
    let mut other = waiting();
    other.session = Id::new("session-2");
    assert!(app.set_view(other).send.is_empty());
    assert!(app.awaiting().is_empty());
    assert_eq!(app.draft(), "");
}

#[test]
fn a_question_takes_typed_text() {
    let mut view = waiting();
    view.items = vec![item("r2", Body::Request(Id::new("req-2")))];
    view.requests = vec![question()];
    let mut app = App::new(view, (64, 24), ids());
    let mut person = Person::new(&mut app);
    let sent = person.press(
        &mut app,
        &[
            Key::Tab,
            Key::Char('2'),
            Key::Char('d'),
            Key::Char('e'),
            Key::Char('v'),
            Key::Enter,
        ],
    );
    assert!(matches!(&sent[0].command, Command::AnswerText { text, .. } if text == "dev"));
}

#[test]
fn interrupt_is_sent_once_then_the_key_detaches() {
    let mut app = app();
    let now = Instant::now();
    let first = app.key(Key::Interrupt, now);
    assert_eq!(first.send[0].command, Command::Interrupt);
    assert!(!first.detach);
    let second = app.key(Key::Interrupt, now + Duration::from_millis(5));
    assert!(second.send.is_empty() && second.detach);
}

#[test]
fn a_rejected_message_returns_to_the_composer() {
    let mut app = App::new(View::new("s"), (64, 24), ids());
    let mut person = Person::new(&mut app);
    let sent = person.press(&mut app, &[Key::Char('h'), Key::Enter]);
    assert_eq!(app.draft(), "");
    app.result(CommandResult {
        command_id: sent[0].command_id.clone(),
        outcome: Outcome::Rejected(Rejection::Other(text("busy"))),
    });
    assert_eq!(app.draft(), "h");
}

#[test]
fn plain_answers_name_a_printed_request() {
    let mut printer = Plain::new(80, ids());
    let printed = Instant::now();
    let read = printed + REQUEST_DWELL;
    // Nothing printed yet: input prepared in advance has nothing to answer.
    assert!(matches!(printer.line("answer 1 1", read), Line::Reply(_)));
    printer.update(waiting(), printed);
    // The right line, sent before the request could have been read.
    for early in [printed, printed + REQUEST_DWELL / 2] {
        assert!(matches!(printer.line("answer 1 1", early), Line::Reply(_)));
    }
    for wrong in [
        "answer 1 3",
        "answer 1 0",
        "answer 2 1",
        "answer 1",
        "answer req-1 1",
        "approve",
        "y",
    ] {
        assert!(
            matches!(printer.line(wrong, read), Line::Reply(_)),
            "{wrong}"
        );
    }

    // A new revision is a new number; the old line no longer applies.
    let mut changed = waiting();
    changed.requests[0].revision = 2;
    printer.update(changed.clone(), printed);
    assert!(matches!(printer.line("answer 1 1", read), Line::Reply(_)));
    let Line::Send(envelope) = printer.line("answer 2 2\r\n", read) else {
        panic!("not sent");
    };
    assert!(matches!(
        &envelope.command,
        Command::Decide { revision: 2, option, .. } if option.as_wire() == "no"
    ));
    assert!(matches!(printer.line("answer 2 1", read), Line::Reply(_)));

    changed.requests[0].state = decided("Approve once", "phone", Receipt::Waiting);
    printer.update(changed, read);
    let rows = printer
        .result(CommandResult {
            command_id: envelope.command_id,
            outcome: Outcome::Rejected(Rejection::AlreadyResolved),
        })
        .join("\n");
    assert!(rows.contains("not applied"), "{rows}");
    assert!(rows.contains("│ Approve once"), "{rows}");
}

#[test]
fn plain_streaming_text_appends_without_repeating() {
    let mut printer = Plain::new(40, ids());
    let whole = "one two three four five six seven eight nine ten eleven twelve\n\
                 \u{1b}[31mred\u{1b}[0m and the end";
    let mut view = View::new("s");
    let mut all = Vec::new();
    for (end, _) in whole.char_indices().skip(1) {
        view.items = vec![message("m", Author::Assistant, &whole[..end], false)];
        all.extend(printer.update(view.clone(), Instant::now()).0);
    }
    view.items = vec![message("m", Author::Assistant, whole, true)];
    all.extend(printer.update(view, Instant::now()).0);
    assert!(!all.iter().any(|r| r.contains("changed")), "{all:#?}");
    let joined: String = all.iter().filter_map(|r| r.strip_prefix("│ ")).collect();
    assert_eq!(
        joined,
        "one two three four five six seven eight nine ten eleven twelvered and the end"
    );
}
