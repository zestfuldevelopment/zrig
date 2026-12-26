//! RIG-REN-001: what a person types or pastes arrives as they meant it, and they see what
//! becomes of it.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key, Plain, REQUEST_DWELL, Style};

/// The text of the message that `Enter` sends.
fn sent_text(app: &mut App) -> String {
    let effect = app.key(Key::Enter, Instant::now());
    match &sent(&effect.send[0]).body {
        CommandBody::Submit(submit) => submit.text.clone(),
        other => panic!("not a message: {other:?}"),
    }
}

fn shown(app: &mut App) -> String {
    screen_text(&app.frame())
}

/// A conversation that is longer than the screen.
fn long() -> State {
    let mut state = ready();
    let item = |n: u64| {
        let text = format!("entry {n}.");
        item(&format!("m{n}"), n, ItemKind::Notice, &text)
    };
    state.items = (10..70).map(item).collect();
    state
}

#[test]
fn rig_ren_001_pasted_line_ends_are_sent_as_line_ends() {
    let mut app = app(ready(), (80, 24));
    app.paste("one\r\ntwo\rthree\nfour");
    assert_eq!(sent_text(&mut app), "one\ntwo\nthree\nfour");
}

#[test]
fn rig_ren_001_sending_returns_the_view_to_the_newest() {
    let mut app = app(long(), (80, 24));
    assert!(shown(&mut app).contains("entry 69."));
    app.key(Key::PageUp, Instant::now());
    assert!(!shown(&mut app).contains("entry 69."));
    app.paste("and now?");
    assert_eq!(sent_text(&mut app), "and now?");
    assert!(shown(&mut app).contains("entry 69."), "{}", shown(&mut app));
}

/// A view that is scrolled back has no other sign that the conversation goes on.
#[test]
fn rig_ren_001_a_view_scrolled_back_says_that_there_is_more_below() {
    const MORE: &str = "* More below: PageDown, or End for the newest.";
    let mut app = app(long(), (80, 24));
    assert!(!shown(&mut app).contains("More below"));
    app.key(Key::PageUp, Instant::now());
    assert!(shown(&mut app).contains(MORE), "{}", shown(&mut app));
    app.key(Key::End, Instant::now());
    let said = shown(&mut app);
    assert!(said.contains("entry 69."), "{said}");
    assert!(!said.contains("More below"), "{said}");
}

/// A request that does not fit is shown from its first row. `End` still goes to the end.
#[test]
fn rig_ren_001_end_goes_past_the_start_of_a_waiting_request() {
    let lines: Vec<String> = (1..60).map(|n| format!("echo step {n}.")).collect();
    let mut state = waiting();
    state.requests[0].ask = approval_of(command(&lines.join("\n")));
    let mut app = app(state, (80, 24));
    app.key(Key::Tab, Instant::now());
    let said = shown(&mut app);
    assert!(said.contains("* More below: PageDown."), "{said}");
    assert!(!said.contains("echo step 59."), "{said}");
    app.key(Key::End, Instant::now());
    let said = shown(&mut app);
    assert!(said.contains("echo step 59."), "{said}");
    assert!(!said.contains("More below"), "{said}");
}

fn press(app: &mut App, keys: &[Key]) {
    for key in keys {
        let effect = app.key(*key, Instant::now());
        assert!(effect.send.is_empty(), "{key:?} sent something");
    }
}

fn write(app: &mut App, text: &str) {
    press(app, &text.chars().map(Key::Char).collect::<Vec<_>>());
}

/// The row that holds the draft, and the column of the terminal's cursor in it.
fn input(app: &mut App) -> (String, Option<usize>) {
    let screen = app.frame();
    let (y, row) = screen
        .rows
        .iter()
        .enumerate()
        .rev()
        .find(|(_, row)| row.text.starts_with("> "))
        .unwrap();
    let column = screen.cursor.map(|(x, at)| {
        assert_eq!(at, y, "{}", screen_text(&screen));
        x
    });
    (row.text.clone(), column)
}

#[test]
fn rig_ren_001_a_new_line_in_the_draft_sends_nothing() {
    let mut app = app(ready(), (80, 24));
    write(&mut app, "one");
    press(&mut app, &[Key::NewLine]);
    write(&mut app, "two");
    assert_eq!(input(&mut app).0, "> one⏎two_");
    assert_eq!(sent_text(&mut app), "one\ntwo");
}

#[test]
fn rig_ren_001_the_cursor_moves_in_the_draft() {
    let mut app = app(ready(), (80, 24));
    write(&mut app, "helo");
    assert_eq!(input(&mut app), ("> helo_".to_string(), None));
    press(&mut app, &[Key::Left]);
    assert_eq!(input(&mut app), ("> helo".to_string(), Some(5)));
    write(&mut app, "l");
    assert_eq!(input(&mut app), ("> hello".to_string(), Some(6)));
    press(&mut app, &[Key::Home]);
    assert_eq!(input(&mut app).1, Some(2));
    // Neither goes past the text.
    press(
        &mut app,
        &[Key::Left, Key::Backspace, Key::Right, Key::Backspace],
    );
    assert_eq!(app.draft(), "ello");
    press(&mut app, &[Key::End, Key::Right]);
    assert_eq!(input(&mut app), ("> ello_".to_string(), None));
    // Pasted text goes where the cursor is, and all of it is sent.
    press(&mut app, &[Key::Left, Key::Left]);
    app.paste("é漢");
    assert_eq!(input(&mut app).1, Some(2 + 2 + 3));
    assert_eq!(sent_text(&mut app), "elé漢lo");
    // A new draft starts at its start.
    write(&mut app, "x");
    assert_eq!(app.draft(), "x");
}

#[test]
fn rig_ren_001_a_long_draft_is_shown_around_the_cursor() {
    let mut app = app(ready(), (40, 24));
    app.paste(&format!("start {}end", "word ".repeat(20)));
    let (row, column) = input(&mut app);
    assert!(row.ends_with("word end_") && column.is_none(), "{row}");
    press(&mut app, &[Key::Home]);
    let (row, column) = input(&mut app);
    assert!(
        row.starts_with("> start word") && column == Some(2),
        "{row}"
    );
    for _ in 0..50 {
        press(&mut app, &[Key::Right]);
    }
    let (row, column) = input(&mut app);
    let column = column.unwrap();
    // The cursor is in the row, with some of what follows after it.
    assert!(
        column > 2 && column + 5 < row.chars().count(),
        "{column} {row}"
    );
    assert!(row.chars().count() < 40, "{row}");
}

/// A character that is written out takes more than one column.
#[test]
fn rig_ren_001_the_cursor_stands_right_after_a_written_out_character() {
    let mut app = app(ready(), (80, 24));
    app.paste("a\u{202e}b");
    press(&mut app, &[Key::Left]);
    let (row, column) = input(&mut app);
    assert_eq!(row.chars().position(|c| c == 'b'), column, "{row}");
    assert!(!row.contains('\u{202e}'), "{row:?}");
}

/// `Alt-Enter` must not confirm a choice.
#[test]
fn rig_auth_003_a_new_line_confirms_nothing() {
    let now = Instant::now();
    let mut app = app(waiting(), (80, 30));
    press(&mut app, &[Key::Tab]);
    app.frame();
    app.painted(now);
    let later = now + REQUEST_DWELL;
    assert!(app.key(Key::Char('1'), later).send.is_empty());
    app.frame();
    app.painted(later);
    let later = later + REQUEST_DWELL;
    assert!(app.key(Key::NewLine, later).send.is_empty());
    // `Enter` at the same moment does, so it was the key that made the difference.
    assert_eq!(app.key(Key::Enter, later).send.len(), 1);
}

#[test]
fn rig_ren_001_a_typed_answer_has_new_lines_and_a_cursor_too() {
    let mut state = waiting();
    state.requests = vec![questions()];
    let mut app = app(state, (80, 30));
    let now = Instant::now();
    press(&mut app, &[Key::Tab]);
    app.frame();
    app.painted(now);
    assert!(app.key(Key::Char('3'), now + REQUEST_DWELL).send.is_empty());
    write(&mut app, "ac");
    press(&mut app, &[Key::NewLine, Key::Left, Key::Left]);
    write(&mut app, "b");
    let screen = app.frame();
    let (x, y) = screen.cursor.unwrap();
    assert_eq!(screen.rows[y].text, "  answer> abc⏎");
    assert_eq!(x, "  answer> ab".chars().count());
}

#[test]
fn rig_ren_001_the_first_screen_says_how_to_send() {
    const HOW: &str = "Type a message, Enter sends. Ctrl-J: new line.";
    let mut empty = app(ready(), (80, 24));
    assert!(shown(&mut empty).contains(HOW), "{}", shown(&mut empty));
    write(&mut empty, "h");
    assert!(!shown(&mut empty).contains(HOW));
    assert!(shown(&mut empty).contains("> h_"));
    let mut said = waiting();
    said.requests.clear();
    let mut later = app(said, (80, 24));
    assert!(!shown(&mut later).contains(HOW), "{}", shown(&mut later));
}

#[test]
fn rig_ren_001_tab_is_offered_only_where_a_request_waits() {
    let mut none = app(ready(), (80, 24));
    assert!(!shown(&mut none).contains("Tab answer"));
    let mut one = app(waiting(), (80, 30));
    assert!(shown(&mut one).contains("Tab answer"));
    // At the last one, `Tab` only leaves.
    press(&mut one, &[Key::Tab]);
    assert!(!shown(&mut one).contains("Tab answer"));
}

/// The waiting request is gone because somebody asked to stop its turn.
fn interrupted() -> State {
    let mut state = waiting();
    state.requests[0].status = RequestStatus::Withdrawn;
    state.requests[0].reason = Some(WithdrawReason::Interrupted);
    state
}

/// Whether what is typed after the request has gone goes into the draft. `before` is
/// pressed while it waits.
fn types_on(before: &[Key]) -> bool {
    let now = Instant::now();
    let mut app = app(waiting(), (80, 30));
    app.frame();
    app.painted(now);
    for key in before {
        app.key(*key, now + REQUEST_DWELL);
        app.frame();
        app.painted(now + REQUEST_DWELL);
    }
    app.receive(snapshot(21, interrupted()));
    app.frame();
    press(&mut app, &[Key::Char('x')]);
    app.draft() == "x"
}

#[test]
fn rig_cmd_003_ones_own_ctrl_c_does_not_hold_back_typing() {
    assert!(types_on(&[Key::Interrupt]));
    assert!(types_on(&[Key::Tab, Key::Interrupt]));
    // Somebody else's: a key for the request may still be on its way.
    assert!(!types_on(&[]));
    // So may one where an answer was begun.
    assert!(!types_on(&[Key::Tab, Key::Char('1'), Key::Interrupt]));
}

/// With one of two questions answered, a key for the second may still be on its way.
#[test]
fn rig_cmd_003_an_answered_first_question_is_an_answer_begun() {
    let mut asked = waiting();
    asked.requests = vec![questions()];
    let mut gone = asked.clone();
    gone.requests[0].status = RequestStatus::Withdrawn;
    gone.requests[0].reason = Some(WithdrawReason::Interrupted);

    let mut now = Instant::now();
    let mut app = app(asked, (80, 40));
    app.frame();
    app.painted(now);
    for key in [Key::Tab, Key::Char('1'), Key::Enter, Key::Interrupt] {
        now += REQUEST_DWELL;
        app.key(key, now);
        app.frame();
        app.painted(now);
    }
    app.receive(snapshot(21, gone));
    app.frame();
    press(&mut app, &[Key::Char('x')]);
    assert_eq!(app.draft(), "");
}

/// After a jump to the end, nothing on screen says which rows were passed over.
#[test]
fn rig_auth_003_enter_goes_to_what_was_jumped_over_and_confirms_nothing() {
    const PASSED: &str = "the marked row is the first";
    let lines: Vec<String> = (1..60).map(|n| format!("echo step {n}.")).collect();
    let mut state = waiting();
    state.requests[0].ask = approval_of(command(&lines.join("\n")));
    let mut app = app(state, (80, 24));
    let mut now = Instant::now();
    // A key, then a screen that the person has had time to read.
    let mut step = |app: &mut App, key: Key| {
        now += REQUEST_DWELL;
        let effect = app.key(key, now);
        app.frame();
        app.painted(now);
        effect.send.len()
    };
    step(&mut app, Key::Tab);
    step(&mut app, Key::End);
    step(&mut app, Key::Char('1'));
    assert_eq!(step(&mut app, Key::Enter), 0);
    let said = shown(&mut app);
    assert!(said.contains(PASSED), "{said}");
    // Where the passed rows begin, and no longer the end. Nothing is marked.
    assert!(said.contains("echo step 12."), "{said}");
    assert!(!said.contains("echo step 59."), "{said}");
    assert!(!said.contains("> [1]"), "{said}");
    // The first row not seen is marked, and nothing else.
    let marked = |app: &mut zrig_terminal::App| {
        let rows = app.frame().rows.into_iter();
        let marked: Vec<String> = rows
            .filter(|r| r.style == Style::Selected)
            .map(|r| r.text)
            .collect();
        marked
    };
    let first = marked(&mut app);
    assert!(
        first.len() == 1 && first[0].contains("echo step"),
        "{first:?}"
    );
    // So pressing on sends nothing, however long.
    for _ in 0..20 {
        assert_eq!(step(&mut app, Key::Enter), 0);
    }
    // With a choice marked, the row, still in view, no longer is.
    step(&mut app, Key::Char('1'));
    assert!(shown(&mut app).contains("echo step 12."));
    let after = marked(&mut app);
    assert!(after.iter().all(|r| !r.contains("echo step")), "{after:?}");
    // Read through, it goes.
    for _ in 0..10 {
        step(&mut app, Key::PageDown);
    }
    assert_eq!(step(&mut app, Key::Enter), 1);
}

/// `Alt-Enter` does not get through every terminal, so the key that always does is named.
#[test]
fn rig_ren_001_the_key_for_a_new_line_is_named_where_one_can_be_typed() {
    const KEY: &str = "Ctrl-J new line";
    let mut idle = app(ready(), (80, 24));
    assert!(shown(&mut idle).contains(KEY), "{}", shown(&mut idle));
    // No half of it where it does not fit.
    let mut narrow = app(ready(), (40, 24));
    let foot = narrow.frame().rows.pop().map(|row| row.text);
    assert_eq!(
        foot.as_deref(),
        Some("Ctrl-C/Ctrl-Q leave · Ctrl-O details")
    );
    // While a request is being answered, a line cannot be typed.
    let mut asked = app(waiting(), (80, 24));
    let mut person = Person::new(&mut asked);
    person.press(&mut asked, &[Key::Tab]);
    let said = shown(&mut asked);
    assert!(!said.contains(KEY), "{said}");
}

/// An answer whose turn was stopped, and which the provider never marked as ended.
fn stopped_answer(outcome: Option<TurnOutcome>) -> State {
    let mut state = ready();
    state.turns = vec![turn()];
    state.turns[0].outcome = outcome;
    let mut answer = said("m1", 6, "first\none two three");
    answer.outcome = None;
    answer.turn = Some(state.turns[0].id.clone());
    state.items = vec![answer];
    state
}

#[test]
fn rig_cmd_003_an_answer_that_was_stopped_does_not_read_as_streaming() {
    let screen = |outcome| shown(&mut app(stopped_answer(outcome), (80, 24)));
    let running = screen(None);
    assert!(running.contains("(streaming)"), "{running}");
    let stopped = screen(Some(TurnOutcome::Interrupted));
    assert!(stopped.contains("assistant (cut off here):"), "{stopped}");
    assert!(stopped.contains("│ first\n│ one two three"), "{stopped}");
    assert!(!stopped.contains("streaming"), "{stopped}");
    let done = screen(Some(TurnOutcome::Completed));
    assert!(done.contains("assistant (cut off here):"), "{done}");
}

#[test]
fn rig_cmd_003_plain_mode_prints_the_end_of_a_stopped_answer() {
    let now = Instant::now();
    let mut printer = Plain::new(client(), 100);
    let mut rows = Vec::new();
    for frame in join(stopped_answer(None)) {
        rows.extend(print(&mut printer, frame, now).0);
    }
    let before = rows.join("\n");
    assert!(before.contains("first"), "{before}");
    assert!(!before.contains("three"), "{before}");
    rows.extend(print(&mut printer, turn_interrupted(21), now).0);
    let after = rows.join("\n");
    assert!(after.contains("three"), "{after}");
    assert!(after.contains("(cut off here)"), "{after}");
}

/// The event that says so, after which the items are as they were.
fn turn_interrupted(sequence: u64) -> HostFrame {
    let ended = TurnEnded {
        turn: turn().id,
        outcome: TurnOutcome::Interrupted,
        detail: None,
    };
    let event = id(&format!("e-{sequence}"));
    let at = cursor(sequence);
    HostFrame::Event(Event::new(session(), at, event, 0, &ended.into(), true))
}

/// A tool can go on past its turn, so more may still come of its last line.
#[test]
fn rig_cmd_003_plain_mode_holds_back_an_open_line_of_a_tool() {
    let mut state = stopped_answer(None);
    state.items[0].kind = ItemKind::Tool;
    state.items[0].operation = Some(command("make"));
    let now = Instant::now();
    let mut printer = Plain::new(client(), 100);
    let mut rows = Vec::new();
    for frame in join(state) {
        rows.extend(print(&mut printer, frame, now).0);
    }
    rows.extend(print(&mut printer, turn_interrupted(21), now).0);
    let said = rows.join("\n");
    // The turn has ended: something can be said again.
    assert!(said.contains("you can now: say"), "{said}");
    assert!(!said.contains("one two three"), "{said}");
}
