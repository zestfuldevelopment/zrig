//! RIG-EVT-005 and RIG-AUTH-003: after the host's history was replaced, nothing
//! that was open, read or chosen for a request carries over, also not to one
//! with the same ID, revision and digest.

mod common;

use std::time::{Duration, Instant};

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key, Line, Plain, REQUEST_DWELL};

/// The same ID and revision as the approval, for another command.
fn other() -> State {
    let mut state = waiting();
    state.requests[0] = request("req-1", 7, approval_of(command("rm -r /work")));
    state.requests[0].digest = "digest-other".into();
    state
}

/// The same digest, to stand for a card that nothing tells apart.
fn same() -> State {
    waiting()
}

/// The ways a view comes to show another history.
#[derive(Clone, Copy, Debug)]
enum Way {
    /// The host does not have the position that was named to it.
    Diverged,
    /// The view names none, after a frame that it could not read.
    FromTheStart,
}

fn answer(way: Way) -> HostFrame {
    let next = match way {
        Way::Diverged => Next::Diverged,
        Way::FromTheStart => Next::Snapshot,
    };
    on(2, attached(20, next))
}

fn lose(app: &mut App, way: Way) {
    if let Way::FromTheStart = way {
        app.unreadable();
    }
    app.disconnected();
    app.receive(welcome());
}

/// Every key and frame is taken a second after the last, and painted.
fn decisions(sent: &[ClientFrame]) -> usize {
    let decides = |f: &&ClientFrame| matches!(f, ClientFrame::Command(c) if matches!(c.body, CommandBody::Decide(_)));
    sent.iter().filter(decides).count()
}

#[test]
fn rig_auth_003_a_choice_made_for_a_card_does_not_stand_under_its_successor() {
    for way in [Way::Diverged, Way::FromTheStart] {
        for next in [other(), same()] {
            let mut app = app(waiting(), (80, 40));
            let mut person = Person::new(&mut app);
            let before = screen_text(&app.frame());
            person.press(&mut app, &[Key::Tab]);
            let fresh = screen_text(&app.frame());
            // Read, chosen and waited for: one Enter would send it.
            person.press(&mut app, &[Key::Char('1')]);
            assert_ne!(screen_text(&app.frame()), fresh, "{before}");

            lose(&mut app, way);
            app.receive(answer(way));
            // Pressed while the new history is still on its way.
            person.press(&mut app, &[Key::Tab, Key::Char('1')]);
            app.receive(on(2, snapshot(20, next)));
            draw(&mut app, person.now);
            assert_eq!(app.focus(), None, "{way:?}");
            let screen = screen_text(&app.frame());
            assert!(screen.contains("Press Esc before you type."), "{screen}");

            let sent = person.press(&mut app, &[Key::Enter, Key::Char('1'), Key::Enter]);
            assert_eq!(sent.len(), 0, "{way:?}");
            // Nor is what was typed a message.
            assert_eq!(app.draft(), "", "{way:?}");

            // Opened again, it is as new: nothing is chosen, and Enter says so.
            person.press(&mut app, &[Key::Esc, Key::Tab]);
            let sent = person.press(&mut app, &[Key::Enter]);
            assert_eq!(sent.len(), 0, "{way:?}");
            let screen = screen_text(&app.frame());
            assert!(screen.contains("Choose a number first."), "{screen}");
            // And it can be answered as any card.
            let sent = person.press(&mut app, &[Key::Char('2'), Key::Enter]);
            assert_eq!(decisions(&sent), 1, "{way:?}");
        }
    }
}

#[test]
fn rig_auth_003_typed_words_do_not_carry_over_either() {
    let mut state = ready();
    state.turns = vec![turn()];
    state.requests = vec![questions()];
    let mut app = app(state.clone(), (80, 40));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('3')]);
    person.press(&mut app, &[Key::Char('x'), Key::Char('y'), Key::Char('z')]);
    assert!(screen_text(&app.frame()).contains("answer> xyz"));

    lose(&mut app, Way::Diverged);
    app.receive(answer(Way::Diverged));
    app.receive(on(2, snapshot(20, state)));
    draw(&mut app, person.now);
    // No key has left the card: the view closed it.
    assert_eq!(app.focus(), None);
    person.press(&mut app, &[Key::Tab, Key::Char('3')]);
    let screen = screen_text(&app.frame());
    assert!(screen.contains("answer> _"), "{screen}");
}

/// The history is the same one, so the card stays as it was left.
#[test]
fn rig_cmd_002_an_ordinary_reconnect_keeps_what_was_chosen() {
    let mut app = app(waiting(), (80, 40));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('2')]);
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(20, Next::Snapshot)));
    app.receive(on(2, snapshot(20, waiting())));
    draw(&mut app, person.now);
    assert!(app.focus().is_some());
    let sent = person.press(&mut app, &[Key::Enter]);
    assert_eq!(decisions(&sent), 1);
}

/// In plain mode a number names what was printed. It names nothing afterwards,
/// and the request is printed again under a new one.
#[test]
fn rig_auth_003_a_printed_number_does_not_answer_the_successor() {
    for way in [Way::Diverged, Way::FromTheStart] {
        for next in [other(), same()] {
            let printed = Instant::now();
            let read = printed + REQUEST_DWELL;
            let later = read + Duration::from_secs(1);
            let mut printer = Plain::new(client(), 80);
            for frame in join(waiting()) {
                print(&mut printer, frame, printed);
            }
            if let Way::FromTheStart = way {
                printer.unreadable();
            }
            printer.disconnected();
            print(&mut printer, welcome(), read);
            print(&mut printer, answer(way), read);
            let rows = print(&mut printer, on(2, snapshot(20, next)), later);
            let rows = rows.0.join("\n");
            assert!(rows.contains("== request 2 =="), "{way:?}: {rows}");
            let again = later + REQUEST_DWELL;
            assert!(
                matches!(printer.line("answer 1 1", again), Line::Reply(_)),
                "{way:?}"
            );
            // The new one has to be read as any other.
            assert!(matches!(printer.line("answer 2 2", later), Line::Reply(_)));
            assert!(matches!(printer.line("answer 2 2", again), Line::Send(_)));
        }
    }
}

/// Whatever brought it: other content under the same ID and revision is another
/// request, and nothing chosen for the one before is marked on it.
#[test]
fn rig_auth_003_a_mark_does_not_stay_when_the_content_under_it_changes() {
    let mut app = app(waiting(), (80, 40));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab]);
    let fresh = screen_text(&app.frame());
    person.press(&mut app, &[Key::Char('1')]);
    let chosen = screen_text(&app.frame());
    assert_ne!(chosen, fresh);

    app.receive(snapshot(21, other()));
    draw(&mut app, person.now);
    let screen = screen_text(&app.frame());
    assert!(
        screen.contains("The request changed. Read it again."),
        "{screen}"
    );
    assert!(screen.contains("Press a number to choose."), "{screen}");
    let sent = person.press(&mut app, &[Key::Enter]);
    assert_eq!(sent.len(), 0);
    let screen = screen_text(&app.frame());
    assert!(screen.contains("Choose a number first."), "{screen}");
}

#[test]
fn rig_auth_003_nor_do_typed_words() {
    let mut state = ready();
    state.turns = vec![turn()];
    state.requests = vec![questions()];
    let mut app = app(state.clone(), (80, 40));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('3'), Key::Char('x')]);
    assert!(screen_text(&app.frame()).contains("answer> x_"));

    state.requests[0].digest = "digest-other".into();
    app.receive(snapshot(21, state));
    draw(&mut app, person.now);
    person.press(&mut app, &[Key::Char('3')]);
    let screen = screen_text(&app.frame());
    assert!(screen.contains("answer> _"), "{screen}");
}
