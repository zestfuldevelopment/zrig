//! RIG-AUTH-003: a terminal may reorder right-to-left letters, so a card that
//! holds them shows its operation a second time with those letters written out.
//! In that copy nothing is left to reorder.

mod common;

use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key, Plain};

const WHY: &str = "Some terminals reorder these letters. In the order that runs:";
const BELOW: &str = "* More below: PageDown.";

fn asking(operation: Operation) -> State {
    let mut state = waiting();
    state.requests = vec![request("req-1", 7, approval_of(operation))];
    state
}

/// Every row of the request, on a screen tall enough for all of it.
fn card(operation: Operation) -> String {
    let mut app = app(asking(operation), (80, 60));
    screen_text(&app.frame())
}

/// The part of the screen that follows the line that says why.
fn copy(screen: &str) -> &str {
    let (_, after) = screen.split_once(WHY).expect("no second copy");
    after.split("== your answer").next().unwrap()
}

/// What a terminal that reorders would move: these, by their direction class.
fn moves(c: char) -> bool {
    matches!(c,
        '\u{05D0}'..='\u{05EA}' | '\u{0621}'..='\u{064A}' | '\u{0660}'..='\u{0669}'
            | '\u{07C0}'..='\u{07EA}' | '\u{10900}'..='\u{10915}')
}

#[test]
fn rig_auth_003_a_move_between_two_hebrew_names_is_also_shown_in_order() {
    let screen = card(command("mv א ב"));
    // What will run is still shown as it is, and then spelled out.
    assert!(screen.contains("mv א ב"), "{screen}");
    let copy = copy(&screen);
    assert!(copy.contains("│ mv <U+05D0> <U+05D1>\n"), "{screen}");
    // The whole operation, not only the row with the letters.
    assert!(copy.contains("in directory:\n│ /work/demo\n"), "{screen}");
    assert!(!copy.chars().any(moves), "{screen}");
}

#[test]
fn rig_auth_003_arabic_letters_and_digits_and_the_marks_on_them_are_written_out() {
    let screen = card(command("cat ملف.txt; sleep ١ ٢"));
    let copy = copy(&screen);
    assert!(
        copy.contains("cat <U+0645><U+0644><U+0641>.txt; sleep <U+0661> <U+0662>"),
        "{screen}"
    );
    // A point on a letter goes with the letter, and would be lost on the mark
    // that closes its spelling. A mark on another letter stays.
    let screen = card(command("echo ב\u{05B0} e\u{0301}"));
    assert!(
        screen.contains("echo <U+05D1><U+05B0> e\u{0301}"),
        "{screen}"
    );
    // Scripts that a list of well-known alphabets would leave out.
    let screen = card(command("echo ߊ 𐤀"));
    assert!(screen.contains("echo <U+07CA> <U+10900>"), "{screen}");
}

#[test]
fn rig_auth_003_every_part_of_an_operation_counts() {
    let change = Operation::FileChange {
        changes: vec![FileChange {
            path: "src/a.rs".into(),
            change: "update".into(),
            diff: "+// שלום".into(),
            moved_to: None,
        }],
    };
    let tool = Operation::Tool {
        name: "run".into(),
        input: "{\"to\":\"ב\"}".into(),
    };
    let elsewhere = Operation::Command {
        command: "rm -r build".into(),
        directory: Some("/work/א".into()),
    };
    for (operation, spelled) in [
        (change, "+// <U+05E9><U+05DC><U+05D5><U+05DD>"),
        (tool, "{\"to\":\"<U+05D1>\"}"),
        (elsewhere, "/work/<U+05D0>"),
    ] {
        let screen = card(operation);
        assert!(copy(&screen).contains(spelled), "{screen}");
    }
}

#[test]
fn rig_auth_003_an_operation_without_such_letters_is_shown_once() {
    for line in ["rm -r build", "echo ß ж 中 e\u{0301} 1 2 👍"] {
        let screen = card(command(line));
        assert!(!screen.contains(WHY), "{screen}");
        assert_eq!(screen.matches("command:").count(), 1, "{screen}");
    }
}

#[test]
fn rig_auth_003_plain_mode_prints_the_copy_too() {
    let mut printer = Plain::new(client(), 80);
    let mut out = String::new();
    for frame in join(asking(command("mv א ב"))) {
        out += &print(&mut printer, frame, Instant::now()).0.join("\n");
        out.push('\n');
    }
    assert!(out.contains(WHY), "{out}");
    assert!(out.contains("│ mv <U+05D0> <U+05D1>\n"), "{out}");
}

/// The choices stay in sight, the screen says that there is more, and no answer
/// is taken until all of it has been.
#[test]
fn rig_auth_003_a_long_command_on_a_small_screen_says_that_there_is_more() {
    let line = format!("mv {}א ב", "./some/long/path ".repeat(20));
    let mut app = app(asking(command(&line)), (48, 20));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);

    let shown = |app: &mut App| screen_text(&app.frame());
    let first = shown(&mut app);
    // The line has its own row, and pushes nothing off the screen.
    assert_eq!(app.frame().rows.len(), 20);
    assert!(first.contains("[1]") && first.contains("[2]"), "{first}");
    assert!(first.contains(BELOW), "{first}");
    assert!(!first.contains("<U+05D1>"), "{first}");
    assert!(person.press(&mut app, &[Key::Enter]).is_empty());

    let mut seen = first;
    for _ in 0..40 {
        if !seen.contains(BELOW) {
            break;
        }
        person.press(&mut app, &[Key::PageDown]);
        seen = shown(&mut app);
        assert!(seen.contains("[1]"), "{seen}");
    }
    assert!(!seen.contains(BELOW), "the line never went: {seen}");
    assert!(seen.contains("<U+05D0> <U+05D1>"), "{seen}");
    let chosen = [Key::Char('1'), Key::Enter];
    assert_eq!(person.press(&mut app, &chosen).len(), 1);
}

/// No row counts as read that the line about more took the place of.
#[test]
fn rig_auth_003_the_line_about_more_hides_no_row() {
    let line: String = (0..30).map(|n| format!("echo {n:02} א\n")).collect();
    let mut app = app(asking(command(&line)), (48, 20));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);
    let mut seen = screen_text(&app.frame());
    for _ in 0..20 {
        person.press(&mut app, &[Key::PageDown]);
        seen += &screen_text(&app.frame());
    }
    for n in 0..30 {
        assert!(seen.contains(&format!("echo {n:02} א")), "row {n}");
        assert!(seen.contains(&format!("echo {n:02} <U+05D0>")), "copy {n}");
    }
}

/// Any card that goes on below says so before `Enter` has to, and one that fits
/// does not.
#[test]
fn rig_auth_003_every_card_that_goes_on_below_says_so() {
    let long = "./some/long/path ".repeat(60);
    for (line, goes_on) in [(long.as_str(), true), ("rm -r build", false)] {
        let mut app = app(asking(command(line)), (48, 24));
        let mut person = Person::new(&mut app);
        person.press(&mut app, &[Key::Tab]);
        let screen = screen_text(&app.frame());
        assert_eq!(screen.contains(BELOW), goes_on, "{screen}");
    }

    let mut ask = questions().ask;
    if let Ask::Question { questions } = &mut ask {
        questions[0].prompt = "Which of these branches, and why that one? ".repeat(20);
    }
    let mut state = waiting();
    state.requests = vec![request("req-1", 7, ask)];
    let mut app = app(state, (48, 24));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab]);
    let screen = screen_text(&app.frame());
    assert!(screen.contains("question 1 of"), "{screen}");
    assert!(screen.contains(BELOW), "{screen}");
}
