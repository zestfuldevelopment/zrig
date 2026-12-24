//! RIG-EVT-005 and RIG-AUTH-003: after the host's history was replaced, nothing
//! that was open, read or chosen for a request carries over, also not to one
//! with the same ID, revision and digest.

mod common;

use std::time::{Duration, Instant};

use common::*;
use zrig_terminal::zrig_core::digest;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Key, Line, Plain, REQUEST_DWELL};

/// The same ID and revision as the approval, for another command.
fn other() -> State {
    let mut state = waiting();
    state.requests[0] = request("req-1", 7, approval_of(command("rm -r /work")));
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

    // The same ID and revision, but it asks something else.
    if let Ask::Question { questions } = &mut state.requests[0].ask {
        questions[0].prompt = "Which tag?".into();
    }
    app.receive(snapshot(21, state));
    draw(&mut app, person.now);
    person.press(&mut app, &[Key::Char('3')]);
    let screen = screen_text(&app.frame());
    assert!(screen.contains("answer> _"), "{screen}");
}

/// What comes between the state that was read and the next current one.
enum Step {
    Unreadable,
    /// The same connection asks again.
    Recover,
    Drop,
    Frame(Box<HostFrame>),
}

fn reattach(n: u64, incarnation: &str, head: u64, next: Next) -> [Step; 3] {
    let mut frame = on(n, attached(head, next));
    if let HostFrame::Attached(attached) = &mut frame {
        attached.incarnation = id(incarnation);
    }
    [
        Step::Drop,
        Step::Frame(welcome().into()),
        Step::Frame(frame.into()),
    ]
}

fn current(n: u64, incarnation: &str, head: u64, state: &State) -> Step {
    let mut frame = on(n, snapshot(head, state.clone()));
    if let HostFrame::Snapshot(snapshot) = &mut frame {
        snapshot.cursor.incarnation = id(incarnation);
    }
    Step::Frame(frame.into())
}

/// The steps that rebuild `state`, as a host that still has its log sends them.
fn replay(state: &State) -> Vec<HostFrame> {
    let admitted = |actor: &str| {
        ActorAdmitted {
            actor: id(actor),
            label: "Terminal".into(),
            can: vec![CommandKind::Submit, CommandKind::Decide],
        }
        .into()
    };
    let starting = RunStarting {
        run: 1,
        label: "Fake provider".into(),
        directory: None,
        mode: None,
        continues: false,
    };
    let started = RunReady {
        run: 1,
        capabilities: Default::default(),
        sandbox: None,
        approver: Some(Approver::User),
        provider: None,
        continues: false,
    };
    let mut bodies: Vec<EventBody> = vec![admitted("me"), starting.into(), started.into()];
    bodies.extend(state.requests.iter().map(|request| {
        let opened = RequestOpened {
            request: request.id.clone(),
            revision: request.revision,
            turn: None,
            item: None,
            ask: request.ask.clone(),
            digest: request.digest.clone(),
        };
        opened.into()
    }));
    bodies.push(admitted("phone"));
    let steps = bodies.into_iter().zip(1..);
    steps.map(|(body, at)| happened(at, body)).collect()
}

/// A reload that no state ends, and whether what was shown is gone by then.
fn cut_off() -> Vec<(&'static str, Vec<Step>, bool)> {
    let after = |next, last: Step| {
        // Only an attach that names no position replays from the start.
        let mut steps = Vec::from_iter((next == Next::Events).then_some(Step::Unreadable));
        steps.extend(reattach(2, "inc-1", 12, next));
        steps.push(last);
        steps
    };
    let closed = || {
        let reason = CloseReason::Revoked;
        Step::Frame(HostFrame::Closed(Closed { reason }).into())
    };
    vec![
        ("closed for good", after(Next::Diverged, closed()), false),
        ("closed in a replay", after(Next::Events, closed()), true),
        ("connection lost", after(Next::Diverged, Step::Drop), false),
        ("lost in a replay", after(Next::Events, Step::Drop), true),
    ]
}

/// Every way to an attach that the host does not confirm, when 22 is the newest
/// that was seen. Each ends with `state`.
fn reloads(state: &State) -> Vec<(&'static str, Vec<Step>)> {
    let once = |unreadable: bool, incarnation, head, next| {
        let mut steps = Vec::from_iter(unreadable.then_some(Step::Unreadable));
        steps.extend(reattach(2, incarnation, head, next));
        steps.push(current(2, incarnation, head, state));
        steps
    };
    let mut twice = Vec::from(reattach(2, "inc-1", 12, Next::Diverged));
    twice.extend(reattach(3, "inc-1", 30, Next::Snapshot));
    twice.push(current(3, "inc-1", 30, state));
    // The connection stays, and the view asks again on it.
    let mut same = vec![Step::Unreadable, Step::Recover];
    same.push(
        reattach(2, "inc-1", 12, Next::Snapshot)
            .into_iter()
            .last()
            .unwrap(),
    );
    same.push(current(2, "inc-1", 12, state));
    // The host closes for a while in the middle of it, and is reached again.
    let passing = |reason| {
        let mut steps = Vec::from(reattach(2, "inc-1", 12, Next::Diverged));
        steps.push(Step::Frame(HostFrame::Closed(Closed { reason }).into()));
        steps.extend(reattach(3, "inc-1", 30, Next::Snapshot));
        steps.push(current(3, "inc-1", 30, state));
        steps
    };
    // Read again event by event, and with nothing left to read.
    let events = replay(state);
    let head = events.len() as u64;
    // Only an attach that names no position replays from the start.
    let unasked = |incarnation, head| {
        let mut steps = vec![Step::Unreadable];
        steps.extend(reattach(2, incarnation, head, Next::Events));
        steps
    };
    let mut again = unasked("inc-1", head);
    again.extend(events.into_iter().map(|frame| Step::Frame(frame.into())));
    vec![
        ("replayed by events", again),
        ("an empty history", unasked("inc-2", 0)),
        ("on the same connection", same),
        ("the host stops", passing(CloseReason::HostStopping)),
        ("the view is too slow", passing(CloseReason::TooSlow)),
        ("a protocol error", passing(CloseReason::ProtocolError)),
        (
            "another incarnation, unasked",
            once(true, "inc-2", 30, Next::Snapshot),
        ),
        ("diverged", once(false, "inc-1", 12, Next::Diverged)),
        (
            "another incarnation",
            once(false, "inc-2", 30, Next::Diverged),
        ),
        (
            "from the start, ending before",
            once(true, "inc-1", 12, Next::Snapshot),
        ),
        (
            "from the start, ending there",
            once(true, "inc-1", 22, Next::Snapshot),
        ),
        (
            "from the start, ending after",
            once(true, "inc-1", 30, Next::Snapshot),
        ),
        ("a second one in the middle", twice),
    ]
}

/// What the person had on screen when the connection went.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Begun {
    Card,
    Message,
    Nothing,
}

#[test]
fn rig_auth_003_every_unconfirmed_attach_is_treated_alike() {
    const EARLIER: &str = "Before the session was loaded again, your answer was not applied";
    const HELD: &str = "The session was loaded again. Press Esc before you type.";
    for begun in [Begun::Card, Begun::Message, Begun::Nothing] {
        // With nothing begun, the new state is without the request that waited
        // on screen. Otherwise it holds one of the same name and digest.
        let mut after = match begun {
            Begun::Nothing => ready(),
            _ => waiting(),
        };
        after.items.push(item("t11", 11, ItemKind::Tool, "loaded"));
        let loaded = reloads(&after)
            .into_iter()
            .map(|(way, steps)| (way, steps, None));
        let cut = cut_off()
            .into_iter()
            .map(|(way, steps, gone)| (way, steps, Some(gone)));
        for (way, steps, cut) in loaded.chain(cut) {
            let case = format!("{way}, {begun:?}");
            // An answer of ours lost to the phone, and the note is on screen.
            let mut app = app(waiting(), (100, 40));
            let mut person = Person::new(&mut app);
            app.key(Key::Tab, person.now);
            draw(&mut app, person.now);
            let out = person.press(&mut app, &[Key::Char('1'), Key::Enter]);
            let mut won = decided(waiting(), "no", "phone", DispatchStatus::Acknowledged);
            app.receive(snapshot(21, won.clone()));
            let reason = Reason::AlreadyDecided;
            app.receive(result(&out[0], Outcome::Rejected { reason }));
            let now = person.now;
            if begun != Begun::Message {
                won.requests
                    .push(request("req-2", 8, approval_of(command("ls"))));
            }
            won.items.push(item("t21", 21, ItemKind::Tool, "gone"));
            app.receive(snapshot(22, won));
            draw(&mut app, now);
            match begun {
                Begun::Card => {
                    app.key(Key::Tab, now);
                    assert!(app.focus().is_some(), "{case}");
                }
                Begun::Message => {
                    app.key(Key::Char('g'), now);
                    app.key(Key::Char('o'), now);
                }
                Begun::Nothing => {}
            }
            draw(&mut app, now);
            let draft = app.draft().to_owned();

            let (mut loading, last) = (false, steps.len() - 1);
            for (i, step) in steps.into_iter().enumerate() {
                match step {
                    Step::Unreadable => app.unreadable(),
                    Step::Recover => drop(app.recover()),
                    Step::Drop => app.disconnected(),
                    Step::Frame(frame) => {
                        loading |= matches!(*frame, HostFrame::Attached(_));
                        app.receive(*frame);
                    }
                }
                draw(&mut app, person.now);
                if !loading || i == last {
                    continue;
                }
                // No line, no card, and no key but the ones that leave.
                let screen = screen_text(&app.frame());
                assert!(!screen.contains("not applied"), "{case}: {screen}");
                let keys = [
                    Key::Tab,
                    Key::Esc,
                    Key::Char('1'),
                    Key::Backspace,
                    Key::Enter,
                    Key::Details,
                    Key::PageUp,
                ];
                assert!(person.press(&mut app, &keys).is_empty(), "{case}");
                app.paste("yes");
                assert_eq!((app.focus(), app.draft()), (None, &draft[..]), "{case}");
                assert!(app.key(Key::Detach, person.now).detach, "{case}");
            }

            if let Some(gone) = cut {
                // Nothing was loaded. The line says so only if what it was
                // said of is gone, and nobody loses it unread.
                let before = "Before the session was loaded again";
                for seconds in [1, 20, 21] {
                    let then = person.now + Duration::from_secs(seconds);
                    let screen = screen_text(&draw(&mut app, then));
                    assert_eq!(
                        screen.contains(before),
                        gone && screen.contains("not applied")
                    );
                    // Read, it is on the screen once.
                    if way.starts_with("closed") && seconds == 21 {
                        let lines = screen.matches("not applied").count();
                        assert_eq!(lines, 1, "{case}: {screen}");
                    }
                }
                let left = app.leaving().join("\n");
                assert_eq!(left.matches("not applied").count(), 1, "{case}: {left}");
                assert_eq!(left.contains(before), gone, "{case}: {left}");
                continue;
            }

            // One line, tied to nothing that is there now.
            let then = person.now + Duration::from_secs(1);
            draw(&mut app, then);
            let screen = screen_text(&app.frame());
            assert_eq!(screen.matches("not applied").count(), 1, "{case}: {screen}");
            assert!(screen.contains(EARLIER), "{case}: {screen}");
            assert!(!screen.contains("answered:"), "{case}: {screen}");
            assert_eq!(app.focus(), None, "{case}");
            assert_eq!(app.draft(), draft, "{case}");
            let held = begun != Begun::Nothing;
            assert_eq!(screen.contains(HELD), held, "{case}: {screen}");
            let asked = screen.contains("Press Esc before you type.");
            assert_eq!(asked, held, "{case}: {screen}");
            // It does not go by itself while nothing newer comes.
            let then = then + Duration::from_secs(20);
            draw(&mut app, then);
            let screen = screen_text(&draw(&mut app, then));
            let row = screen.lines().position(|row| row.contains(EARLIER));
            assert!(row.is_some_and(|row| row > 30), "{case}: {screen}");
            assert_eq!(screen.matches("not applied").count(), 1, "{case}: {screen}");
            let left = app.leaving().join("\n");
            assert!(
                left.contains("Before the session was loaded again"),
                "{case}"
            );
            assert!(!left.contains("answered:"), "{case}: {left}");

            if held {
                person.now = then;
                let keys = [Key::Enter, Key::Char('1'), Key::Enter];
                assert!(person.press(&mut app, &keys).is_empty(), "{case}");
                assert_eq!(app.draft(), draft, "{case}");
                person.press(&mut app, &[Key::Esc]);
                let screen = screen_text(&app.frame());
                assert!(!screen.contains(HELD), "{case}: {screen}");
                assert_eq!(app.draft(), draft, "{case}");
            }
        }
    }
}

#[test]
fn rig_auth_003_plain_mode_treats_every_unconfirmed_attach_alike() {
    let mut both = waiting();
    both.requests
        .push(request("req-2", 8, approval_of(command("ls"))));
    let now = Instant::now();
    let read = now + REQUEST_DWELL;
    for (way, steps) in reloads(&both) {
        // It holds no request to print.
        if way == "an empty history" {
            continue;
        }
        let mut printer = Plain::new(client(), 80);
        for frame in join(both.clone()) {
            print(&mut printer, frame, now);
        }
        print(&mut printer, snapshot(22, both.clone()), now);
        let (mut rows, mut loading) = (Vec::new(), false);
        let last = steps.len() - 1;
        for (i, step) in steps.into_iter().enumerate() {
            match step {
                Step::Unreadable => rows.extend(printer.unreadable()),
                Step::Recover => drop(printer.recover()),
                Step::Drop => rows.extend(printer.disconnected()),
                Step::Frame(frame) => {
                    loading |= matches!(*frame, HostFrame::Attached(_));
                    rows.extend(print(&mut printer, *frame, now).0);
                }
            }
            if loading && i != last {
                let line = printer.line("answer 1 1", read);
                assert!(matches!(line, Line::Reply(_)), "{way}");
            }
        }
        let rows = rows.join("\n");
        for number in [3, 4] {
            let heading = format!("== request {number} ==");
            assert!(rows.contains(&heading), "{way}: {rows}");
        }
        assert_eq!(rows.matches("== request").count(), 2, "{way}: {rows}");
        let again = rows.matches("The session was loaded again").count();
        assert_eq!(again, 2, "{way}: {rows}");
        assert!(!rows.contains("A request changed"), "{way}: {rows}");
        // Numbers given out before name nothing.
        for old in ["answer 1 1", "answer 2 1"] {
            assert!(matches!(printer.line(old, read), Line::Reply(_)), "{way}");
        }
        assert!(
            matches!(printer.line("answer 3 1", read), Line::Send(_)),
            "{way}"
        );
    }
}

/// The answer to a command can still come while the session is loaded again,
/// on the same connection. Its line is from before too.
#[test]
fn rig_evt_005_a_result_that_comes_during_a_reload_is_from_before_too() {
    let mut app = app(waiting(), (80, 40));
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Tab, Key::Char('1'), Key::Enter]);
    app.unreadable();
    app.recover();
    app.receive(on(2, attached(20, Next::Snapshot)));
    let reason = Reason::AlreadyDecided;
    app.receive(result(&out[0], Outcome::Rejected { reason }));
    app.receive(on(2, snapshot(20, waiting())));
    draw(&mut app, person.now);
    let screen = screen_text(&app.frame());
    assert_eq!(screen.matches("not applied").count(), 1, "{screen}");
    assert!(screen.contains("Before the session was loaded"), "{screen}");
}

/// The line in its new words has not been read, however long the old one was.
#[test]
fn rig_evt_005_a_key_right_after_the_reload_does_not_take_the_line() {
    let mut app = app(waiting(), (80, 40));
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Tab, Key::Char('1'), Key::Enter]);
    let reason = Reason::AlreadyDecided;
    app.receive(snapshot(21, ready()));
    app.receive(result(&out[0], Outcome::Rejected { reason }));
    draw(&mut app, person.now);
    lose(&mut app, Way::Diverged);
    app.receive(answer(Way::Diverged));
    app.receive(on(2, snapshot(20, ready())));
    let later = person.now + Duration::from_secs(30);
    draw(&mut app, later);
    app.key(Key::Esc, later);
    let screen = screen_text(&draw(&mut app, later));
    // Still at the foot, not yet moved on from.
    let row = screen.lines().position(|row| row.contains("not applied"));
    assert!(row.is_some_and(|row| row > 30), "{screen}");
}

/// An answer of ours to `waiting`, turned down in the commit at `sequence`.
fn turned_down(command: &ClientFrame, sequence: u64) -> HostFrame {
    let reason = Reason::AlreadyDecided;
    let mut frame = result(command, Outcome::Rejected { reason });
    if let HostFrame::Result(result) = &mut frame {
        result.sequence = Some(sequence);
    }
    frame
}

/// A result comes between the events of a replay, before the steps that the
/// history has after it. Its line stands after all of them, once.
#[test]
fn rig_evt_005_a_result_in_a_replay_is_placed_after_all_that_is_loaded() {
    let mut app = app(waiting(), (80, 40));
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Tab, Key::Char('1'), Key::Enter]);
    app.unreadable();
    app.recover();
    app.receive(on(2, attached(5, Next::Events)));
    for (n, frame) in replayed(approval().ask).into_iter().enumerate() {
        app.receive(frame);
        if n == 2 {
            app.receive(turned_down(&out[0], 3));
        }
    }
    for seconds in [1, 20, 21] {
        let screen = screen_text(&draw(&mut app, person.now + Duration::from_secs(seconds)));
        assert_eq!(screen.matches("not applied").count(), 1, "{screen}");
        let row = screen.lines().position(|row| row.contains("not applied"));
        assert!(row.is_some_and(|row| row > 30), "{screen}");
    }
}

/// Closed for good in the middle of a reload: nothing typed can be sent any
/// more, so nothing is said about typing.
#[test]
fn rig_evt_005_a_close_for_good_ends_the_holding_of_typing() {
    let mut app = app(waiting(), (80, 40));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab]);
    app.unreadable();
    app.recover();
    app.receive(on(2, attached(20, Next::Snapshot)));
    let held = screen_text(&draw(&mut app, person.now));
    assert!(held.contains("before you type"), "{held}");
    let reason = CloseReason::Revoked;
    app.receive(HostFrame::Closed(Closed { reason }));
    let screen = screen_text(&draw(&mut app, person.now));
    assert!(!screen.contains("before you type"), "{screen}");
}

/// The new history has a request under the old name, and goes on. The old line
/// stands after what was loaded, not at that request.
#[test]
fn rig_evt_005_an_old_lost_answer_is_not_placed_at_a_request_of_its_name() {
    let mut app = app(waiting(), (80, 40));
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Tab, Key::Char('1'), Key::Enter]);
    app.receive(turned_down(&out[0], 20));
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(22, Next::Diverged)));
    let mut loaded = waiting();
    loaded
        .items
        .push(item("t21", 21, ItemKind::AgentMessage, "fresh step"));
    app.receive(on(2, snapshot(22, loaded.clone())));
    draw(&mut app, person.now);
    loaded
        .items
        .push(item("t30", 30, ItemKind::AgentMessage, "later step"));
    app.receive(on(2, snapshot(30, loaded)));
    // It has left the foot by the third look.
    for seconds in [1, 20] {
        draw(&mut app, person.now + Duration::from_secs(seconds));
    }
    let screen = screen_text(&draw(&mut app, person.now + Duration::from_secs(21)));
    let row = |what: &str| screen.lines().position(|row| row.contains(what));
    assert_eq!(screen.matches("not applied").count(), 1, "{screen}");
    let loaded_at = row("fresh step");
    assert!(
        loaded_at.is_some() && row("not applied") > loaded_at,
        "{screen}"
    );
}

/// Plain mode only appends, so a line heard while loading says at once that it
/// is from before.
#[test]
fn rig_evt_005_plain_mode_says_that_a_line_heard_while_loading_is_from_before() {
    let now = Instant::now();
    let mut printer = Plain::new(client(), 80);
    for frame in join(waiting()) {
        print(&mut printer, frame, now);
    }
    let Line::Send(out) = printer.line("answer 1 1", now + REQUEST_DWELL) else {
        panic!("the answer was not sent");
    };
    printer.unreadable();
    printer.recover();
    print(&mut printer, on(2, attached(20, Next::Snapshot)), now);
    let reason = Reason::AlreadyDecided;
    let frame = result(&out, Outcome::Rejected { reason });
    let mut rows = print(&mut printer, frame, now).0;
    rows.extend(print(&mut printer, on(2, snapshot(20, waiting())), now).0);
    let rows = rows.join(" ");
    assert!(rows.contains("Before the session was loaded"), "{rows}");
}

/// Also the number of a request that has ended: news of it must not go by it.
#[test]
fn rig_auth_003_an_ended_request_loses_its_number_too() {
    let now = Instant::now();
    let ended = |status| decided(waiting(), "once", "phone", status);
    let mut printer = Plain::new(client(), 80);
    for frame in join(waiting()) {
        print(&mut printer, frame, now);
    }
    print(&mut printer, snapshot(21, ended(DispatchStatus::Sent)), now);
    printer.disconnected();
    print(&mut printer, welcome(), now);
    print(&mut printer, answer(Way::Diverged), now);
    let same = on(2, snapshot(20, ended(DispatchStatus::Sent)));
    let rows = print(&mut printer, same, now).0.join("\n");
    assert!(!rows.contains("request"), "{rows}");
    let moved = on(2, snapshot(21, ended(DispatchStatus::Acknowledged)));
    let rows = print(&mut printer, moved, now).0.join("\n");
    assert!(rows.contains("== request 2 =="), "{rows}");
    assert!(!rows.contains("request 1"), "{rows}");
    assert!(!rows.contains("loaded again"), "{rows}");
}

/// The first attach is unconfirmed too, and takes nothing back: nothing was
/// shown yet.
#[test]
fn rig_ren_001_what_is_typed_while_the_session_first_loads_is_kept() {
    let mut app = App::new(client(), (80, 40));
    let mut person = Person::new(&mut app);
    app.receive(welcome());
    person.press(&mut app, &[Key::Char('h')]);
    app.receive(attached(20, Next::Snapshot));
    person.press(&mut app, &[Key::Char('i')]);
    app.receive(snapshot(20, ready()));
    let sent = person.press(&mut app, &[Key::Enter]);
    assert_eq!(sent.len(), 1);
}

fn happened(sequence: u64, body: EventBody) -> HostFrame {
    let event = Event::new(
        session(),
        cursor(sequence),
        id(&format!("n-{sequence}")),
        0,
        &body,
        true,
    );
    HostFrame::Event(event)
}

/// A history read again event by event: a request appears before the state is
/// current.
fn replayed(ask: Ask) -> Vec<HostFrame> {
    let admitted = |actor: &str| {
        ActorAdmitted {
            actor: id(actor),
            label: "Terminal".into(),
            can: vec![CommandKind::Submit, CommandKind::Decide],
        }
        .into()
    };
    let starting = RunStarting {
        run: 1,
        label: "Fake provider".into(),
        directory: None,
        mode: None,
        continues: false,
    };
    let started = RunReady {
        run: 1,
        capabilities: Default::default(),
        sandbox: None,
        approver: Some(Approver::User),
        provider: None,
        continues: false,
    };
    let opened = RequestOpened {
        request: id("req-1"),
        revision: 1,
        turn: None,
        item: None,
        digest: digest(&ask),
        ask,
    };
    [
        admitted("me"),
        starting.into(),
        started.into(),
        opened.into(),
        admitted("phone"),
    ]
    .into_iter()
    .zip(1..)
    .map(|(body, sequence)| happened(sequence, body))
    .collect()
}

#[test]
fn rig_auth_003_plain_mode_prints_a_request_again_only_once() {
    let now = Instant::now();
    for ask in [waiting(), other()].map(|state| state.requests[0].ask.clone()) {
        let mut printer = Plain::new(client(), 80);
        for frame in join(waiting()) {
            print(&mut printer, frame, now);
        }
        printer.unreadable();
        printer.disconnected();
        print(&mut printer, welcome(), now);
        let mut rows = print(&mut printer, on(2, attached(5, Next::Events)), now).0;
        for frame in replayed(ask) {
            rows.extend(print(&mut printer, frame, now).0);
        }
        let rows = rows.join("\n");
        assert_eq!(rows.matches("== request").count(), 1, "{rows}");
        assert_eq!(rows.matches("Read").count(), 1, "{rows}");
    }
}

/// A request that was gone when the session was loaded again, and whose name
/// is used later, is new.
#[test]
fn rig_auth_003_a_name_used_again_later_is_printed_as_a_new_request() {
    let now = Instant::now();
    let mut printer = Plain::new(client(), 80);
    for frame in join(waiting()) {
        print(&mut printer, frame, now);
    }
    printer.disconnected();
    print(&mut printer, welcome(), now);
    print(&mut printer, answer(Way::Diverged), now);
    print(&mut printer, on(2, snapshot(20, ready())), now);
    let rows = print(&mut printer, on(2, snapshot(21, waiting())), now).0;
    let rows = rows.join("\n");
    assert!(rows.contains("== request 2 =="), "{rows}");
    assert!(!rows.contains("Read"), "{rows}");
    let read = now + REQUEST_DWELL;
    assert!(matches!(printer.line("answer 1 1", read), Line::Reply(_)));
}
