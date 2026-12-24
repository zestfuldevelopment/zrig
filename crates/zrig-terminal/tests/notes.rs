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
