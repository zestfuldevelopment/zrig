//! RIG-REN-001: a line about a command of ours stands where it belongs, and
//! does not stay below the steps that came after it.

mod common;

use std::time::{Duration, Instant};

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key};

const LOST: &str = "Your answer was not applied: another came first.";
const ENDED: &str = "The request you were answering is no longer waiting.";
const APPROVE: [Key; 2] = [Key::Char('1'), Key::Enter];

fn shown(app: &mut App, at: Instant) -> String {
    screen_text(&draw(app, at))
}

fn later(at: Instant, seconds: u64) -> Instant {
    at + Duration::from_secs(seconds)
}

/// The phone's answer is the one that counted.
fn won() -> State {
    decided(waiting(), "no", "phone", DispatchStatus::Acknowledged)
}

/// The agent has gone on to another command.
fn went_on(mut state: State) -> State {
    let mut tool = item("t9", 9, ItemKind::Tool, "");
    tool.operation = Some(command("cargo test"));
    state.items.push(tool);
    state
}

/// Answers, loses to the phone, and paints the note for the first time.
fn lost(size: (u16, u16)) -> (App, Person) {
    let mut app = app(waiting(), size);
    let mut person = Person::new(&mut app);
    app.key(Key::Tab, person.now);
    draw(&mut app, person.now);
    let out = person.press(&mut app, &APPROVE);
    app.receive(snapshot(21, won()));
    let reason = Reason::AlreadyDecided;
    app.receive(result(&out[0], Outcome::Rejected { reason }));
    draw(&mut app, person.now);
    (app, person)
}

/// Sends `go`, which the host does not evaluate, and paints the note.
fn refused(size: (u16, u16)) -> (App, Person) {
    let mut app = app(ready(), size);
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Char('g'), Key::Char('o'), Key::Enter]);
    let reason = Reason::Overloaded;
    app.receive(result(&out[0], Outcome::Refused { reason }));
    draw(&mut app, person.now);
    (app, person)
}

fn answered() -> State {
    let mut state = ready();
    state.turns = vec![turn()];
    state.items = vec![said("m9", 9, "Something newer.")];
    state
}

/// Where `what` is, counted in rows from the top. It has to be there once.
fn row_of(screen: &str, what: &str) -> usize {
    let rows: Vec<usize> = screen
        .lines()
        .enumerate()
        .filter(|(_, row)| row.contains(what))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(rows.len(), 1, "{what:?} once in {screen}");
    rows[0]
}

#[test]
fn rig_ren_001_a_lost_answer_does_not_stay_below_the_next_command() {
    let (mut app, person) = lost((72, 40));
    app.receive(snapshot(22, went_on(won())));
    // In sight for long enough, whatever came meanwhile.
    let before = shown(&mut app, later(person.now, 4));
    assert_eq!(before.matches(LOST).count(), 2, "{before}");
    shown(&mut app, later(person.now, 5));
    let after = shown(&mut app, later(person.now, 6));
    // Once, at its question and above the later command.
    assert!(
        row_of(&after, "answered by") < row_of(&after, LOST),
        "{after}"
    );
    assert!(
        row_of(&after, LOST) < row_of(&after, "cargo test"),
        "{after}"
    );
}

/// And it is on the screen once, not also in the conversation above.
#[test]
fn rig_ren_001_with_nothing_newer_the_note_stays_at_the_foot() {
    let (mut app, person) = lost((72, 40));
    for seconds in [5, 60, 600] {
        let screen = shown(&mut app, later(person.now, seconds));
        // The one with a star is at the foot.
        row_of(&screen, LOST);
        assert!(screen.contains(&format!("* {LOST}")), "{screen}");
    }
    let (mut app, person) = refused((72, 32));
    shown(&mut app, later(person.now, 60));
    let screen = shown(&mut app, later(person.now, 61));
    let row = row_of(&screen, "Refused, nothing happened");
    assert!(row > 10, "at the foot: {screen}");
}

#[test]
fn rig_ren_001_a_note_that_was_hidden_is_not_taken_away_unseen() {
    let (mut app, person) = lost((72, 40));
    app.receive(snapshot(22, went_on(won())));
    // Nothing is painted in a terminal this small.
    app.resize(20, 5);
    shown(&mut app, later(person.now, 3));
    app.resize(72, 40);
    shown(&mut app, later(person.now, 6));
    let screen = shown(&mut app, later(person.now, 10));
    assert_eq!(screen.matches(LOST).count(), 2, "{screen}");
    shown(&mut app, later(person.now, 11));
    let screen = shown(&mut app, later(person.now, 12));
    assert_eq!(screen.matches(LOST).count(), 1, "{screen}");
}

/// The answer was sent before the connection dropped, and the news that it lost
/// comes only after the steps that followed.
#[test]
fn rig_ren_001_a_note_that_arrives_after_later_steps_leaves_them_too() {
    let mut app = app(waiting(), (72, 40));
    let mut person = Person::new(&mut app);
    app.key(Key::Tab, person.now);
    draw(&mut app, person.now);
    let out = person.press(&mut app, &APPROVE);
    app.receive(snapshot(22, went_on(won())));
    let reason = Reason::AlreadyDecided;
    app.receive(result(&out[0], Outcome::Rejected { reason }));
    draw(&mut app, person.now);
    shown(&mut app, later(person.now, 5));
    let screen = shown(&mut app, later(person.now, 6));
    assert!(
        row_of(&screen, LOST) < row_of(&screen, "cargo test"),
        "{screen}"
    );
}

#[test]
fn rig_ren_001_a_refusal_can_still_be_read_after_it_has_left_the_foot() {
    let what = "Refused, nothing happened: your message";
    let (mut app, person) = refused((72, 32));
    app.receive(snapshot(21, answered()));
    shown(&mut app, later(person.now, 5));
    let screen = shown(&mut app, later(person.now, 6));
    // Where it happened: above what came after.
    assert!(
        row_of(&screen, what) < row_of(&screen, "Something newer."),
        "{screen}"
    );
    assert!(screen.contains("Reason:"), "{screen}");
}

#[test]
fn rig_ren_001_an_unknown_outcome_stays_until_the_person_moves_on() {
    let mut app = app(ready(), (72, 32));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Char('a'), Key::Enter]);
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(20, Next::Diverged)));
    app.receive(on(2, snapshot(20, ready())));
    draw(&mut app, person.now);
    app.receive(on(2, snapshot(21, answered())));
    for seconds in [5, 6, 600] {
        let screen = shown(&mut app, later(person.now, seconds));
        assert!(screen.contains("Unknown outcome"), "{screen}");
    }
}

#[test]
fn rig_cmd_001_leaving_writes_the_notes_that_left_the_foot_by_themselves() {
    let (mut app, person) = lost((72, 40));
    app.receive(snapshot(22, went_on(won())));
    shown(&mut app, later(person.now, 5));
    let written = app.leaving().join("\n");
    assert!(written.contains(LOST), "{written}");
    assert!(written.contains("‹Phone› answered:"), "{written}");

    let (mut app, person) = refused((72, 32));
    app.receive(snapshot(21, answered()));
    shown(&mut app, later(person.now, 5));
    let written = app.leaving().join("\n");
    assert!(written.contains("Refused, nothing happened"), "{written}");
}

#[test]
fn rig_cmd_001_leaving_does_not_write_what_the_person_moved_on_from() {
    let (mut app, person) = lost((72, 40));
    app.key(Key::Esc, later(person.now, 1));
    let written = app.leaving().join("\n");
    assert!(!written.contains(LOST), "{written}");
    // The conversation keeps it.
    let screen = shown(&mut app, later(person.now, 2));
    assert_eq!(screen.matches(LOST).count(), 1, "{screen}");
}

/// The request is answered elsewhere before this view had it on screen.
fn answered_elsewhere_while_choosing() -> (App, Instant) {
    let mut app = app(waiting(), (72, 40));
    let now = Instant::now();
    app.key(Key::Tab, now);
    app.receive(snapshot(21, won()));
    draw(&mut app, now);
    (app, now)
}

#[test]
fn rig_ren_001_that_the_request_ended_leaves_once_something_newer_appears() {
    let (mut app, now) = answered_elsewhere_while_choosing();
    let screen = shown(&mut app, later(now, 60));
    assert!(screen.contains(ENDED), "{screen}");
    app.receive(snapshot(22, went_on(won())));
    shown(&mut app, later(now, 61));
    let screen = shown(&mut app, later(now, 62));
    assert!(!screen.contains(ENDED), "{screen}");
    assert!(screen.contains("answered by"), "{screen}");
}

/// Whether the note is on this screen, or anywhere in the conversation, which is
/// read from its top to its end. Scrolls, and ends at the newest.
fn somewhere(app: &mut App, at: Instant, what: &str) -> bool {
    let mut read = shown(app, at);
    let step = |app: &mut App, key| {
        app.key(key, at);
        shown(app, at)
    };
    for _ in 0..30 {
        step(app, Key::PageUp);
    }
    read += &shown(app, at);
    for _ in 0..30 {
        read += &step(app, Key::PageDown);
    }
    read.contains(what)
}

/// The redraws around the moment the note leaves the foot, on a screen too low
/// for the whole conversation, with `meanwhile` done just before it goes.
fn handover(meanwhile: impl Fn(&mut App, Instant)) {
    let (mut app, person) = lost((72, 20));
    app.receive(snapshot(22, went_on(won())));
    for millis in [0, 4_000, 4_900, 5_000, 5_100, 5_600, 60_000] {
        let at = person.now + Duration::from_millis(millis);
        if millis == 5_000 {
            meanwhile(&mut app, at);
        }
        let screen = shown(&mut app, at);
        if millis == 5_100 {
            assert!(!screen.contains(&format!("* {LOST}")), "gone: {screen}");
        }
        assert!(
            somewhere(&mut app, at, "was not applied"),
            "{millis}: {screen}"
        );
    }
}

#[test]
fn rig_ren_001_at_no_redraw_is_the_note_in_neither_place() {
    handover(|_, _| {});
}

#[test]
fn rig_ren_001_nor_when_the_terminal_is_resized_just_then() {
    handover(|app, _| app.resize(48, 14));
    handover(|app, _| app.resize(120, 50));
}

#[test]
fn rig_ren_001_nor_when_the_person_has_scrolled_up_just_then() {
    handover(|app, at| {
        for _ in 0..4 {
            app.key(Key::PageUp, at);
        }
    });
}

/// A newer note takes the place of an older one at the foot, and nothing has
/// come after either of them in the conversation.
#[test]
fn rig_ren_001_a_note_pushed_off_the_foot_is_in_the_conversation() {
    let mut app = app(ready(), (72, 12));
    let now = Instant::now();
    draw(&mut app, now);
    let mut sent = Vec::new();
    for message in ["one", "two"] {
        for c in message.chars() {
            app.key(Key::Char(c), now);
        }
        sent.extend(app.key(Key::Enter, now).send);
    }
    for command in &sent {
        let reason = Reason::Overloaded;
        app.receive(result(command, Outcome::Refused { reason }));
    }
    let screen = shown(&mut app, now);
    assert!(screen.contains("And 1 more"), "{screen}");
    assert_eq!(screen.matches("‹one›").count(), 1, "{screen}");
    assert_eq!(screen.matches("‹two›").count(), 1, "{screen}");
}

/// A new history need not hold the question.
#[test]
fn rig_ren_001_a_lost_answer_stays_in_a_history_without_its_question() {
    let (mut app, person) = lost((72, 40));
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(20, Next::Diverged)));
    app.receive(on(2, snapshot(20, ready())));
    draw(&mut app, person.now);
    app.key(Key::Esc, later(person.now, 1));
    let screen = shown(&mut app, later(person.now, 2));
    row_of(&screen, EARLIER);
}

/// As after `lost`, and then the host's history is replaced by one that ends at
/// `head` with this state (RIG-EVT-005).
fn replaced(app: &mut App, head: u64, state: State) {
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(head, Next::Diverged)));
    app.receive(on(2, snapshot(head, state)));
}

const EARLIER: &str = "Before the session was loaded again";

/// The older copy holds the question, and nobody has answered it there. It may
/// have gone on since, further than what was seen.
#[test]
fn rig_evt_005_a_note_from_before_says_nothing_about_an_unanswered_question() {
    for head in [12, 30] {
        let (mut app, person) = lost((100, 40));
        replaced(&mut app, head, waiting());
        for seconds in [1, 6, 7] {
            let screen = shown(&mut app, later(person.now, seconds));
            row_of(&screen, EARLIER);
            assert_eq!(screen.matches("not applied").count(), 1, "{screen}");
            assert!(!screen.contains(LOST), "{screen}");
            assert!(!screen.contains("answered:"), "{screen}");
        }
        assert!(!app.leaving().join("\n").contains("answered:"));
    }
}

/// A new incarnation, read from the start.
#[test]
fn rig_evt_005_a_new_incarnation_is_another_history() {
    let (mut app, person) = lost((100, 40));
    app.unreadable();
    app.disconnected();
    app.receive(welcome());
    let mut answer = on(2, attached(30, Next::Snapshot));
    let mut state = on(2, snapshot(30, waiting()));
    if let (HostFrame::Attached(a), HostFrame::Snapshot(s)) = (&mut answer, &mut state) {
        a.incarnation = id("inc-2");
        s.cursor.incarnation = id("inc-2");
    }
    app.receive(answer);
    app.receive(state);
    let screen = shown(&mut app, later(person.now, 1));
    row_of(&screen, EARLIER);
}

/// A reconnect to the same history leaves a note where it was.
#[test]
fn rig_ren_001_an_ordinary_reconnect_leaves_a_note_as_it_was() {
    let (mut app, person) = lost((72, 40));
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(21, Next::Snapshot)));
    app.receive(on(2, snapshot(21, won())));
    let screen = shown(&mut app, later(person.now, 1));
    assert_eq!(screen.matches(LOST).count(), 1, "{screen}");
    assert!(screen.contains("answered:"), "{screen}");
    assert!(!screen.contains(EARLIER), "{screen}");
}

/// A new run uses the same names again. What it decided is not what was lost.
#[test]
fn rig_evt_005_an_older_note_does_not_quote_the_new_answer_of_the_same_name() {
    let (mut app, person) = lost((100, 40));
    replaced(&mut app, 12, won());
    app.key(Key::Esc, later(person.now, 1));
    let screen = shown(&mut app, later(person.now, 2));
    let written = app.leaving().join("\n");
    for text in [screen, written] {
        assert!(!text.contains(LOST), "{text}");
        assert!(!text.contains("* Your answer"), "{text}");
    }
}

/// The new history counts from lower numbers. What happens in it is newer than
/// the note all the same.
#[test]
fn rig_evt_005_what_happens_in_the_new_history_comes_after_an_older_note() {
    let (mut app, person) = lost((100, 40));
    replaced(&mut app, 3, ready());
    draw(&mut app, later(person.now, 1));
    // Lower than where the answer was sent in the old one.
    let mut next = went_on(ready());
    next.items[0].sequence = 4;
    app.receive(on(2, snapshot(4, next)));
    shown(&mut app, later(person.now, 2));
    shown(&mut app, later(person.now, 7));
    let screen = shown(&mut app, later(person.now, 8));
    assert!(
        row_of(&screen, EARLIER) < row_of(&screen, "cargo test"),
        "{screen}"
    );
}

/// Without the word `diverged`: a history read from the start, which may end
/// before what was seen or well after it.
#[test]
fn rig_evt_005_a_history_read_again_from_the_start_may_be_another_one() {
    for head in [12, 30] {
        let (mut app, person) = lost((100, 40));
        app.unreadable();
        app.disconnected();
        app.receive(welcome());
        app.receive(on(2, attached(head, Next::Snapshot)));
        app.receive(on(2, snapshot(head, waiting())));
        app.key(Key::Esc, later(person.now, 1));
        for seconds in [2, 8, 9] {
            let screen = shown(&mut app, later(person.now, seconds));
            assert_eq!(screen.matches("not applied").count(), 1, "{screen}");
            assert!(!screen.contains(LOST), "{screen}");
        }
    }
}

/// Until the new state is there, the old one still stands on the screen. What
/// is newer in it says nothing about the note.
#[test]
fn rig_evt_005_no_line_goes_while_the_session_is_loaded_again() {
    let (mut app, person) = lost((100, 40));
    app.receive(snapshot(22, went_on(won())));
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(3, Next::Diverged)));
    for seconds in [1, 7, 8] {
        let screen = shown(&mut app, later(person.now, seconds));
        assert_eq!(screen.matches("not applied").count(), 1, "{screen}");
    }
    app.receive(on(2, snapshot(3, ready())));
    for seconds in [9, 30] {
        let screen = shown(&mut app, later(person.now, seconds));
        // At the foot, where nothing newer has pushed it up.
        assert!(row_of(&screen, EARLIER) > 30, "{screen}");
    }
}

/// Every answer that is turned down stands where it was sent, whatever the
/// reason and however late the news.
#[test]
fn rig_ren_001_a_rejected_answer_stands_where_it_was_sent() {
    let mut app = app(waiting(), (72, 40));
    let mut person = Person::new(&mut app);
    app.key(Key::Tab, person.now);
    draw(&mut app, person.now);
    let out = person.press(&mut app, &APPROVE);
    let mut state = went_on(waiting());
    state.requests[0].status = RequestStatus::Withdrawn;
    state.requests[0].reason = Some(WithdrawReason::Provider);
    app.receive(snapshot(22, state));
    let reason = Reason::Withdrawn;
    app.receive(result(&out[0], Outcome::Rejected { reason }));
    draw(&mut app, person.now);
    shown(&mut app, later(person.now, 5));
    let screen = shown(&mut app, later(person.now, 6));
    assert!(
        row_of(&screen, "* Rejected:") < row_of(&screen, "cargo test"),
        "{screen}"
    );
}

#[test]
fn rig_ren_001_a_refused_message_stands_where_it_was_sent() {
    let mut app = app(ready(), (72, 40));
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Char('g'), Key::Char('o'), Key::Enter]);
    app.receive(snapshot(21, answered()));
    let reason = Reason::Overloaded;
    app.receive(result(&out[0], Outcome::Refused { reason }));
    draw(&mut app, person.now);
    shown(&mut app, later(person.now, 5));
    let screen = shown(&mut app, later(person.now, 6));
    assert!(
        row_of(&screen, "Refused, nothing happened") < row_of(&screen, "Something newer."),
        "{screen}"
    );
}
