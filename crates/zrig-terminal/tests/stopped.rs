//! RIG-SES-001, RIG-LIFE-001: a session that has no host can be read as it was stored.
//! Nothing is said to be going on, and nothing can be answered or sent.

mod common;

use std::time::{Duration, Instant};

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Client, Here, Key, print_stopped};

fn stored(state: State) -> Snapshot {
    let HostFrame::Snapshot(mut stored) = snapshot(20, state) else {
        unreachable!("it is one");
    };
    // Whoever has stored it knows of no attach.
    stored.attach = 0;
    stored
}

fn read(state: State) -> App {
    App::new(Client::stopped(stored(state), id("me")).unwrap(), (60, 30))
}

fn printed(state: State) -> String {
    let mut out = Vec::new();
    print_stopped(stored(state), id("me"), Here::default(), &mut out, 60).unwrap();
    String::from_utf8(out).unwrap()
}

/// Something of every kind that was going on.
fn interrupted() -> State {
    let mut state = waiting();
    let mut tool = item("t1", 8, ItemKind::Tool, "");
    tool.operation = Some(command("make test"));
    tool.outcome = None;
    let mut half = said("m3", 9, "Half a sen");
    half.outcome = None;
    state.items.extend([tool, half]);
    state
}

#[test]
fn an_open_request_and_a_running_turn_are_shown_as_past() {
    let screen = screen_text(&draw(&mut read(waiting()), Instant::now()));
    assert_eq!(
        screen,
        "\
zrig · stopped · was waiting for an answer · ‹Fake provider›
! STOPPED: zrig wasn't running this session when this was
  read. This is what was stored. Nothing can be sent.
Asks before edits, except what your own rules or hooks
  allow.
! This turn was lost, and zrig doesn't know what it did
  last. Check your files. ‹Fake provider› doesn't remember
  this conversation.
you:
│ Clean the build directory.
assistant:
│ I will remove it.
approval request:
the provider's reason:
│ The command deletes files
command:
│ rm -r build
in directory:
│ /work/demo
  This request got no answer before the session stopped.








> (stopped: Enter goes on to starting it again)
Enter start again · Ctrl-C/Ctrl-Q leave · Ctrl-O details
"
    );
}

#[test]
fn plain_mode_writes_the_same_and_offers_nothing() {
    let printed = printed(interrupted());
    let rows: Vec<&str> = printed.lines().map(str::trim_end).collect();
    let expected = "\
zrig · session ‹ses-1›
! STOPPED: zrig wasn't running this session when this was
  read. This is what was stored. Nothing can be sent.
Asks before edits, except what your own rules or hooks
  allow.
! This turn was lost, and zrig doesn't know what it did
  last. Check your files. ‹Fake provider› doesn't remember
  this conversation.
you:
│ Clean the build directory.
assistant:
│ I will remove it.
== request 1 ==
approval request:
the provider's reason:
│ The command deletes files
command:
│ rm -r build
in directory:
│ /work/demo
  This request got no answer before the session stopped.
tool command
command:
  │ make test
in directory:
  │ /work/demo
tool [was running] command
assistant:
│ Half a sen
(was streaming)
Used so far: not known yet.";
    assert_eq!(rows, expected.lines().collect::<Vec<_>>());
}

/// RIG-AUTH-003: no key answers, sends or stops anything. `Enter` starts nothing yet.
#[test]
fn only_reading_and_leaving_are_possible() {
    let mut app = read(interrupted());
    let mut now = Instant::now();
    let first = screen_text(&draw(&mut app, now));
    let others = [
        Key::Tab,
        Key::Char('1'),
        Key::Char('y'),
        Key::NewLine,
        Key::Up,
        Key::Down,
        Key::Esc,
        Key::Backspace,
        Key::Left,
        Key::Right,
        Key::Home,
    ];
    for key in others {
        now += Duration::from_secs(1);
        let effect = app.key(key, now);
        assert!(effect.send.is_empty() && !effect.detach && !effect.start_again);
        app.paste("yes\n");
        assert_eq!(screen_text(&draw(&mut app, now)), first, "{key:?}");
    }
    app.key(Key::Details, now);
    assert_ne!(screen_text(&draw(&mut app, now)), first);
    for (key, again) in [
        (Key::Enter, true),
        (Key::Interrupt, false),
        (Key::Detach, false),
    ] {
        let effect = read(interrupted()).key(key, now);
        assert!(effect.send.is_empty() && effect.detach);
        assert_eq!(effect.start_again, again, "{key:?}");
    }
}

/// What would speak against an answer is no use to anybody any more.
#[test]
fn a_request_that_is_over_has_no_warnings() {
    let warned = "MORE ACCESS";
    let mut state = waiting();
    let Ask::Approval { access, .. } = &mut state.requests[0].ask else {
        unreachable!("it is one");
    };
    *access = Some(Access::Expands);
    let live = screen_text(&draw(&mut app(state.clone(), (60, 30)), Instant::now()));
    assert!(live.contains(warned), "{live}");
    let screen = screen_text(&draw(&mut read(state.clone()), Instant::now()));
    for shown in [screen, printed(state)] {
        assert!(shown.contains("rm -r build"), "{shown}");
        assert!(!shown.contains(warned), "{shown}");
    }
}
