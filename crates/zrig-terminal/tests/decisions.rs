//! RIG-CMD-001/002 as seen by the client, and RIG-PLAT-001 across resize and
//! reconnect. The host's own atomicity is tested with the host.

mod common;

use std::collections::VecDeque;
use std::io::{self, BufReader, Read, Write};
use std::num::NonZeroU16;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::zrig_core::{Sync, digest};
use zrig_terminal::{App, Deliver, GUTTER, Key, Line, Plain, REQUEST_DWELL, Session, paint, plain};

const APPROVE: [Key; 3] = [Key::Tab, Key::Char('1'), Key::Enter];

fn waiting_app() -> App {
    app(waiting(), (64, 24))
}

fn decision(frame: &ClientFrame) -> &Decide {
    match &sent(frame).body {
        CommandBody::Decide(decide) => decide,
        other => panic!("not a decision: {other:?}"),
    }
}

fn shown(app: &mut App, now: Instant) -> String {
    screen_text(&draw(app, now))
}

fn can_decide(app: &App) -> bool {
    app.client()
        .offered()
        .iter()
        .any(|a| matches!(a, Action::Decide { .. }))
}

#[test]
fn rig_cmd_002_choose_then_confirm_sends_one_decision() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &APPROVE);
    assert_eq!(out.len(), 1);
    assert_eq!(
        *decision(&out[0]),
        Decide {
            request: id("req-1"),
            revision: 1,
            digest: digest(&approval().ask),
            answer: Answer::Option { option: id("once") },
        }
    );
    assert_eq!(sent(&out[0]).incarnation, id("inc-1"));
    // While it is in flight the request offers nothing further.
    assert!(person.press(&mut app, &APPROVE).is_empty());
    assert!(!can_decide(&app));
}

#[test]
fn keys_queued_before_the_request_was_readable_decide_nothing() {
    // Type-ahead or a paste on a console without bracketed paste: the keys
    // arrive together, however often the screen redraws in between.
    let mut app = waiting_app();
    let now = Instant::now();
    draw(&mut app, now);
    for key in APPROVE {
        assert!(app.key(key, now).send.is_empty());
        draw(&mut app, now);
    }
    // A key read before the request was drawn.
    draw(&mut app, now + REQUEST_DWELL * 4);
    assert!(app.key(Key::Enter, now).send.is_empty());
}

#[test]
fn enter_alone_chooses_nothing_and_paste_cannot_choose() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    assert!(person.press(&mut app, &[Key::Tab, Key::Enter]).is_empty());
    app.paste("1\r\n");
    assert!(person.press(&mut app, &[Key::Enter]).is_empty());
}

#[test]
fn an_operation_must_be_read_to_the_end_before_approval() {
    let mut state = waiting();
    let long: Vec<String> = (0..60).map(|i| format!("step {i}")).collect();
    state.requests[0].ask = approval_of(command(&long.join("\n")));
    let mut app = app(state, (64, 20));
    let mut person = Person::new(&mut app);
    assert!(person.press(&mut app, &APPROVE).is_empty());
    assert!(shown(&mut app, person.now).contains("Read the whole request first"));
    person.press(&mut app, &[Key::PageDown; 14]);
    // The refusal took the mark off the choice: `Enter` alone decides nothing.
    assert!(person.press(&mut app, &[Key::Enter]).is_empty());
    let chosen = [Key::Char('1'), Key::Enter];
    assert_eq!(person.press(&mut app, &chosen).len(), 1);
}

#[test]
fn text_to_approve_is_never_cut_by_a_wide_terminal() {
    // These draw one or two columns wide depending on the terminal.
    let mut state = waiting();
    state.requests[0].ask = approval_of(command(&"±".repeat(100)));
    let mut app = app(state, (40, 40));
    let screen = app.frame();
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

/// The waiting state with its approval changed.
fn asking(basis: Option<Access>, choices: Vec<ApprovalOption>) -> State {
    let mut state = waiting();
    let Ask::Approval {
        options, access, ..
    } = &mut state.requests[0].ask
    else {
        unreachable!()
    };
    *access = basis;
    *options = choices;
    state
}

#[test]
fn a_label_cannot_disguise_what_an_option_does() {
    let choice = option("a", "Deny", Effect::Allow, Scope::Session);
    let mut app = app(asking(Some(Access::NoMarker), vec![choice]), (80, 30));
    let screen = shown(&mut app, Instant::now());
    assert!(
        screen.contains("[1] (allow for the SESSION) ‹Deny›"),
        "{screen}"
    );
}

fn plain_after(state: State, lines: &[&str]) -> (String, Vec<ClientFrame>) {
    let printed = Instant::now();
    let mut printer = Plain::new(client(), 80).here(started());
    let mut rows = Vec::new();
    for frame in join(state) {
        rows.extend(print(&mut printer, frame, printed).0);
    }
    let mut frames = Vec::new();
    for line in lines {
        match printer.line(line, printed + REQUEST_DWELL) {
            Line::Send(frame) => frames.push(frame),
            Line::Reply(more) => rows.extend(more),
            Line::Detach => {}
        }
    }
    (rows.join("\n"), frames)
}

fn yes_or_no() -> Vec<ApprovalOption> {
    vec![
        option("once", "Allow once", Effect::Allow, Scope::Once),
        option("no", "Deny", Effect::Deny, Scope::Once),
    ]
}

/// A newer host knows what the value means, and may be waiting for a person.
#[test]
fn rig_auth_003_a_grant_with_an_unknown_reason_can_only_be_declined() {
    let trusted = || Some(Access::Other("trusted".into()));
    let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let why = "so it cannot be allowed here. A newer version may be able to allow it.";
    let no = Answer::Option { option: id("no") };
    let state = asking(trusted(), yes_or_no());
    let mut decided = state.clone();
    let mut app = app(state.clone(), (80, 40));
    let mut person = Person::new(&mut app);
    let screen = shown(&mut app, person.now);
    assert!(words(&screen).contains(why), "{screen}");
    assert!(!screen.contains("allow once"), "{screen}");
    let sent = person.press(&mut app, &APPROVE);
    assert_eq!(sent.len(), 1);
    assert_eq!(decision(&sent[0]).answer, no);

    let (out, frames) = plain_after(state.clone(), &["answer 1 2"]);
    assert!(frames.is_empty(), "{out}");
    assert!(words(&out).contains(why), "{out}");
    let (out, frames) = plain_after(state, &["answer 1 1"]);
    assert_eq!(frames.len(), 1, "{out}");
    assert_eq!(decision(&frames[0]).answer, no);

    // Once somebody has answered, no version can.
    decided.requests[0].status = RequestStatus::Decided;
    for text in both_modes(&join(decided)) {
        assert!(
            text.contains("does not know what allowing it adds"),
            "{text}"
        );
        assert!(!text.contains("newer version"), "{text}");
    }

    // Without a denial nothing can be chosen.
    let state = asking(trusted(), yes_or_no()[..1].to_vec());
    let (out, frames) = plain_after(state, &["answer 1 1"]);
    assert!(frames.is_empty() && !out.contains("to answer"), "{out}");
}

#[test]
fn rig_auth_003_a_grant_that_may_widen_access_cannot_be_allowed() {
    // The last says there is no sandbox, and the run does not say so.
    for access in [Some(Access::Expands), None, Some(Access::NoSandbox)] {
        let state = asking(access, yes_or_no());
        let mut app = app(state.clone(), (80, 40));
        assert!(!can_decide(&app));
        let mut person = Person::new(&mut app);
        assert!(person.press(&mut app, &APPROVE).is_empty());
        let screen = shown(&mut app, person.now);
        let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words(&screen).contains("cannot be allowed"), "{screen}");
        assert!(screen.contains("Answering is off"), "{screen}");
        assert!(!screen.contains("[1]"), "{screen}");

        let (out, frames) = plain_after(state, &["answer 1 1", "answer 1 2"]);
        assert!(frames.is_empty());
        assert!(words(&out).contains("cannot be allowed"), "{out}");
        assert!(!out.contains("to answer"), "{out}");
    }
}

/// What screen and plain mode show of a session whose latest run has this mode, with one
/// space between words. Without a status there is no run yet.
fn said_of_the_mode(run: Option<(Option<RunMode>, RunStatus)>) -> [String; 2] {
    let mut state = waiting();
    state.requests.clear();
    match run {
        Some(run) => {
            let latest = state.run.as_mut().unwrap();
            (latest.mode, latest.status) = run;
        }
        None => state.run = None,
    }
    let mut app = app(state.clone(), (80, 40));
    let screen = shown(&mut app, Instant::now());
    [screen, plain_after(state, &[]).0]
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The words for a mode, as the phone says them.
fn mode_words(row: &str) -> String {
    let file = include_str!("../../../fixtures/text/mode.json");
    let words: serde_json::Value = serde_json::from_str(file).unwrap();
    words[row].as_str().unwrap().to_string()
}

/// The line is there once, whatever has become of the run, and no other mode's with it.
fn the_line_stays(mode: Option<RunMode>, expected: &str) {
    let all = ["edits", "reads_and_edits", "sandbox", "none"].map(mode_words);
    for status in [RunStatus::Starting, RunStatus::Ready, RunStatus::Ended] {
        for text in said_of_the_mode(Some((mode.clone(), status))) {
            assert_eq!(text.matches(expected).count(), 1, "{status:?}: {text}");
            // One line is a part of another one.
            for other in all
                .iter()
                .filter(|other| !expected.contains(other.as_str()))
            {
                assert!(!text.contains(other.as_str()), "{status:?}: {text}");
            }
        }
    }
}

#[test]
fn rig_auth_003_the_mode_line_for_edits() {
    the_line_stays(Some(RunMode::Edits), &mode_words("edits"));
}

#[test]
fn rig_auth_003_the_mode_line_for_reads_and_edits() {
    let words = mode_words("reads_and_edits");
    the_line_stays(Some(RunMode::ReadsAndEdits), &words);
}

#[test]
fn rig_auth_003_the_mode_line_for_sandbox() {
    the_line_stays(Some(RunMode::Sandbox), &mode_words("sandbox"));
}

/// What a newer host sends is text from outside.
#[test]
fn rig_auth_003_the_mode_line_for_an_unknown_word() {
    let unknown = mode_words("unknown");
    let other = |word: &str| Some(RunMode::Other(word.into()));
    the_line_stays(other("all"), &unknown.replace("{word}", "all"));
    for text in said_of_the_mode(Some((other("a\u{1b}[2J\u{203a}b"), RunStatus::Ready))) {
        assert!(text.contains("isn't known to this version"), "{text}");
        assert!(
            !text.contains('\u{1b}') && !text.contains("\u{203a}b"),
            "{text:?}"
        );
    }
    for text in said_of_the_mode(Some((other(&"x".repeat(500)), RunStatus::Ready))) {
        // Clipped where the phone clips it.
        assert!(text.contains(&"x".repeat(40)), "{text}");
        assert!(!text.contains(&"x".repeat(49)), "{text}");
    }
}

#[test]
fn rig_auth_003_the_mode_line_for_a_run_that_states_none() {
    the_line_stays(None, &mode_words("none"));
}

/// The longest of these lines wraps in a narrow window, and no word of it is cut.
#[test]
fn rig_ren_001_the_mode_line_wraps_in_a_narrow_window() {
    let mut state = waiting();
    state.requests.clear();
    state.run.as_mut().unwrap().mode = Some(RunMode::ReadsAndEdits);
    let mut app = app(state, (40, 24));
    let screen = shown(&mut app, Instant::now());
    let text = screen.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(text.contains(&mode_words("reads_and_edits")), "{screen}");
}

/// Plain mode says that a warning is over, also where the mode line stays. It does not say
/// so when there was none.
#[test]
fn rig_ren_001_plain_mode_with_a_mode_line_still_says_that_a_warning_is_over() {
    // The second mode's line is a warning itself.
    for mode in [RunMode::Edits, RunMode::ReadsAndEdits] {
        says_that_a_warning_is_over(mode);
    }
}

fn says_that_a_warning_is_over(mode: RunMode) {
    let mut starting = waiting();
    starting.requests.clear();
    let run = starting.run.as_mut().unwrap();
    (run.mode, run.status) = (Some(mode), RunStatus::Starting);
    let mut ready = starting.clone();
    ready.run.as_mut().unwrap().status = RunStatus::Ready;

    let now = Instant::now();
    let mut printer = Plain::new(client(), 80);
    let mut said = Vec::new();
    for frame in join(ready.clone()) {
        said.extend(print(&mut printer, frame, now).0);
    }
    let out = said.join("\n");
    assert!(!out.contains("current again"), "{out}");

    let mut printer = Plain::new(client(), 80);
    for frame in join(starting) {
        print(&mut printer, frame, now);
    }
    let out = print(&mut printer, snapshot(21, ready), now).0.join("\n");
    assert!(out.contains("* State is current again."), "{out}");
}

#[test]
fn rig_auth_003_no_mode_line_before_the_first_run() {
    for text in said_of_the_mode(None) {
        for row in ["edits", "reads_and_edits", "sandbox", "none"] {
            assert!(!text.contains(&mode_words(row)), "{text}");
        }
        assert!(!text.contains("isn't known to this version"), "{text}");
    }
}

/// A newer host asks for more than this version knows. Its digest covers that too, so it is
/// not the one of what is left here.
fn of_a_newer_host(state: State) -> Vec<HostFrame> {
    let mut frames = join(state);
    let Some(HostFrame::Snapshot(snapshot)) = frames.last_mut() else {
        panic!("no snapshot");
    };
    snapshot.state.requests[0].digest = format!("sha256:{:064}", 1);
    frames
}

/// What both modes show of these frames, with one space between words.
fn both_modes(frames: &[HostFrame]) -> [String; 2] {
    let now = Instant::now();
    let mut app = App::new(client(), (80, 40));
    let mut printer = Plain::new(client(), 80);
    let mut printed = Vec::new();
    for frame in frames {
        app.receive(frame.clone());
        printed.extend(print(&mut printer, frame.clone(), now).0);
    }
    [shown(&mut app, now), printed.join("\n")]
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[test]
fn rig_auth_003_a_request_that_is_not_known_in_full_is_not_judged() {
    let choices = vec![option("once", "Allow once", Effect::Allow, Scope::Once)];
    for access in [None, Some(Access::Expands), Some(Access::NoMarker)] {
        let open = asking(access, choices.clone());
        let mut decided = open.clone();
        decided.requests[0].status = RequestStatus::Decided;
        decided.requests[0].decision = Some(Decision {
            answer: Answer::Option { option: id("once") },
            by: id("act_other"),
            command: id("cmd_other"),
            dispatch: None,
        });
        for (state, more) in [(open, true), (decided, false)] {
            // The check can tell: what is known in full is judged and has no such note.
            for text in both_modes(&join(state.clone())) {
                assert!(!text.contains("does not know all"), "{text}");
                let refused = state.requests[0].ask.clone();
                let judged = !matches!(
                    refused,
                    Ask::Approval {
                        access: Some(Access::NoMarker),
                        ..
                    }
                );
                assert_eq!(text.contains("The host declines it."), judged, "{text}");
            }
            for text in both_modes(&of_a_newer_host(state)) {
                let note = "This version of zrig does not know all of this request";
                assert!(text.contains(note), "{text}");
                assert_eq!(
                    text.contains("A newer version can answer it."),
                    more,
                    "{text}"
                );
                assert!(!text.contains("declines"), "{text}");
            }
        }
    }
}

#[test]
fn rig_auth_003_a_request_that_is_not_known_in_full_cannot_be_answered() {
    for request in [approval(), questions()] {
        let mut state = waiting();
        state.requests = vec![request];
        let newer = of_a_newer_host(state);

        let mut app = App::new(client(), (80, 40));
        for frame in newer.clone() {
            app.receive(frame);
        }
        let mut person = Person::new(&mut app);
        let out = person.press(&mut app, &APPROVE);
        assert!(out.is_empty(), "{out:?}");
        let screen = shown(&mut app, person.now);
        assert!(screen.contains("does not know all of this"), "{screen}");
        let why = "Answering is off: this version of zrig does not know all of it.";
        assert!(screen.contains(why), "{screen}");
        assert!(!screen.contains("[1]"), "{screen}");
        // It holds no interrupt back.
        assert_eq!(person.press(&mut app, &[Key::Interrupt]).len(), 1);

        let now = Instant::now();
        let mut printer = Plain::new(client(), 80);
        let rows = newer
            .into_iter()
            .flat_map(|frame| print(&mut printer, frame, now).0);
        let out = rows.collect::<Vec<_>>().join("\n");
        assert_eq!(out.matches("does not know all of").count(), 1, "{out}");
        assert!(!out.contains("to answer"), "{out}");
        let read = now + REQUEST_DWELL;
        assert!(matches!(printer.line("answer 1 1", read), Line::Reply(_)));
        assert!(matches!(printer.line("interrupt", read), Line::Send(_)));
    }
}

#[test]
fn rig_auth_003_only_what_core_offers_is_numbered() {
    let state = asking(
        Some(Access::NoMarker),
        vec![
            option("always", "Always", Effect::Allow, Scope::Persistent),
            option("once", "Allow once", Effect::Allow, Scope::Once),
            option("no", "Deny", Effect::Deny, Scope::Once),
        ],
    );
    let mut app = app(state.clone(), (80, 40));
    let screen = shown(&mut app, Instant::now());
    assert!(screen.contains("[1] (allow once)"), "{screen}");
    assert!(!screen.contains("REMEMBER"), "{screen}");
    assert!(
        screen.contains("Not every choice the provider gave"),
        "{screen}"
    );
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &APPROVE);
    let once = Answer::Option { option: id("once") };
    assert_eq!(decision(&out[0]).answer, once);

    let (_, frames) = plain_after(state, &["answer 1 3", "answer 1 1"]);
    assert_eq!(frames.len(), 1);
    assert_eq!(decision(&frames[0]).answer, once);
}

#[test]
fn a_refusal_by_the_host_says_why_the_grant_was_not_offered() {
    let mut state = asking(
        None,
        vec![option("once", "Allow once", Effect::Allow, Scope::Once)],
    );
    state.requests[0].status = RequestStatus::Withdrawn;
    state.requests[0].reason = Some(WithdrawReason::ExpandsAccess);
    let mut app = app(state, (80, 40));
    let screen = shown(&mut app, Instant::now());
    assert!(screen.contains("cannot tell whether"), "{screen}");
    assert!(
        screen.contains("refused by the host: it might widen access"),
        "{screen}"
    );
}

#[test]
fn a_new_revision_clears_the_choice() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);
    let mut changed = waiting();
    changed.requests[0].revision = 2;
    changed.requests[0].ask = approval_of(command("rm -r /"));
    app.receive(snapshot(21, changed));
    assert!(person.press(&mut app, &[Key::Enter]).is_empty());
    let out = person.press(&mut app, &[Key::Char('2'), Key::Enter]);
    assert_eq!(decision(&out[0]).revision, 2);
    let ask = approval_of(command("rm -r /"));
    assert_eq!(decision(&out[0]).digest, digest(&ask));
}

#[test]
fn rig_cmd_002_losing_the_race_shows_the_winner() {
    let won = || decided(waiting(), "no", "phone", DispatchStatus::Acknowledged);
    // The protocol sends the events first; the other order must also be safe.
    for result_first in [false, true] {
        let mut app = waiting_app();
        let mut person = Person::new(&mut app);
        let out = person.press(&mut app, &APPROVE);
        let rejection = result(
            &out[0],
            Outcome::Rejected {
                reason: Reason::AlreadyDecided,
            },
        );
        if result_first {
            app.receive(rejection);
            app.receive(snapshot(21, won()));
        } else {
            app.receive(snapshot(21, won()));
            app.receive(rejection);
        }
        let screen = shown(&mut app, person.now);
        assert!(screen.contains("not applied"), "{screen}");
        assert!(screen.contains("‹Phone› answered:"), "{screen}");
        assert!(screen.contains("│ Deny"), "{screen}");
        assert!(!can_decide(&app));
    }
}

#[test]
fn rig_plat_001_resize_keeps_state_and_decision_ids() {
    let mut state = waiting();
    state.requests.push(questions());
    let mut app = app(state.clone(), (64, 24));
    app.frame();
    let before = app.client().offered();
    for size in [(200, 60), (24, 30), (5, 3), (64, 24)] {
        app.resize(size.0, size.1);
        app.frame();
        assert_eq!(app.client().offered(), before, "{size:?}");
        assert_eq!(app.client().state(), &state, "{size:?}");
    }
}

#[test]
fn a_screen_too_small_to_read_answers_nothing() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);
    app.resize(20, 5);
    assert!(draw(&mut app, person.now).too_small);
    assert!(person.press(&mut app, &[Key::Enter]).is_empty());
}

#[test]
fn rig_cmd_001_reconnect_sends_the_same_command_again() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &APPROVE);
    person.press(&mut app, &[Key::Char('h'), Key::Char('i')]);

    app.disconnected();
    assert!(app.client().offered().is_empty());

    let attach = app.receive(welcome()).send;
    assert!(matches!(attach.as_slice(), [ClientFrame::Attach(a)] if a.after.is_some()));
    assert_eq!(app.receive(on(2, attached(20, Next::Events))).send, out);
    assert_eq!(app.draft(), "hi");

    app.receive(result(&out[0], Outcome::Accepted));
    assert_eq!(app.client().unsettled().count(), 0);
}

#[test]
fn nothing_is_sent_again_into_a_diverged_history() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &APPROVE);
    app.disconnected();
    app.receive(welcome());
    assert!(
        app.receive(on(2, attached(21, Next::Diverged)))
            .send
            .is_empty()
    );
    // It is told once the state is current.
    assert_eq!(app.client().unsettled().count(), 1);
    assert!(app.receive(on(2, snapshot(21, waiting()))).send.is_empty());
    assert_eq!(app.client().unsettled().count(), 0);
    let screen = shown(&mut app, person.now);
    assert!(screen.contains("Unknown outcome"), "{screen}");
}

/// The unreadable frame may have been an event or `diverged`, so the next attach
/// names no position, and nothing is safe to send again after it.
#[test]
fn rig_cmd_001_an_attach_without_a_position_never_resends() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &APPROVE);
    app.unreadable();
    app.disconnected();
    app.receive(welcome());
    assert!(
        app.receive(on(2, attached(20, Next::Snapshot)))
            .send
            .is_empty()
    );
    assert!(!app.client().may_resend());
    app.receive(on(2, snapshot(20, waiting())));
    let screen = shown(&mut app, person.now);
    assert!(screen.contains("Unknown outcome"), "{screen}");

    // A later attach that the host confirms does not bring it back.
    app.disconnected();
    app.receive(welcome());
    assert!(
        app.receive(on(3, attached(20, Next::Events)))
            .send
            .is_empty()
    );
    assert!(app.client().may_resend());
}

#[test]
fn a_command_that_the_state_shows_is_not_called_unknown() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &APPROVE);
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(22, Next::Diverged)));
    let mut state = decided(waiting(), "once", "me", DispatchStatus::Sent);
    state.requests[0].decision.as_mut().unwrap().command = sent(&out[0]).id.clone();
    app.receive(on(2, snapshot(22, state)));
    let screen = shown(&mut app, person.now);
    assert!(!screen.contains("Unknown"), "{screen}");
}

/// A first copy that the host refuses did nothing. After a second copy, the first
/// may have run.
#[test]
fn rig_cmd_001_refused_and_unknown_are_told_apart() {
    for reason in [Reason::Fenced, Reason::WrongIncarnation] {
        for sent_twice in [false, true] {
            let mut app = waiting_app();
            let mut person = Person::new(&mut app);
            let out = person.press(&mut app, &APPROVE);
            if sent_twice {
                app.disconnected();
                app.receive(welcome());
                assert_eq!(app.receive(on(2, attached(20, Next::Events))).send, out);
            }
            let refused = Outcome::Refused {
                reason: reason.clone(),
            };
            app.receive(result(&out[0], refused));
            assert_eq!(app.client().unsettled().count(), 0);
            let screen = shown(&mut app, person.now);
            assert_eq!(screen.contains("Unknown outcome"), sent_twice, "{screen}");
            assert_eq!(screen.contains("nothing happened"), !sent_twice, "{screen}");
        }
    }
}

#[test]
fn rig_auth_003_a_tool_outside_the_sandbox_and_an_unknown_approver_are_said() {
    let mut state = waiting();
    state.run.as_mut().unwrap().approver = None;
    if let Ask::Approval { access, .. } = &mut state.requests[0].ask {
        *access = Some(Access::NeverSandboxed);
    }
    let mut app = app(state.clone(), (80, 40));
    let screen = shown(&mut app, Instant::now());
    assert!(screen.contains("runs OUTSIDE the sandbox"), "{screen}");
    assert!(screen.contains("not known who decides"), "{screen}");
    assert!(screen.contains("[1] (allow once)"), "{screen}");
    let (out, _) = plain_after(state, &[]);
    assert!(out.contains("runs OUTSIDE the sandbox"), "{out}");
}

#[test]
fn a_gap_blocks_actions_and_asks_once() {
    let mut app = waiting_app();
    assert!(app.receive(event(25)).send.is_empty());
    assert_eq!(*app.client().sync(), Sync::Gap { missing: 21 });
    assert!(app.client().offered().is_empty());

    let asked = app.recover().send;
    assert!(
        matches!(asked.as_slice(), [ClientFrame::Attach(a)] if a.attach == 2 && a.after.is_some())
    );
    assert!(app.recover().send.is_empty());
    assert!(app.receive(event(26)).send.is_empty());
    assert!(app.client().offered().is_empty());
    let screen = shown(&mut app, Instant::now());
    assert!(screen.contains("Events were lost on the way"), "{screen}");
    // The turn was running when last heard, so the key sends nothing and stays.
    let pressed = app.key(Key::Interrupt, Instant::now());
    assert!(pressed.send.is_empty() && !pressed.detach);
}

#[test]
fn rig_evt_003_after_an_unreadable_frame_the_attach_starts_from_nothing() {
    let mut app = waiting_app();
    app.unreadable();
    assert!(app.client().offered().is_empty());
    app.disconnected();
    let attach = app.receive(welcome()).send;
    assert!(matches!(attach.as_slice(), [ClientFrame::Attach(a)] if a.after.is_none()));
}

#[test]
fn rig_cmd_001_a_late_answer_to_an_earlier_attach_changes_nothing() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &APPROVE);
    app.disconnected();
    app.receive(welcome());
    assert!(
        app.receive(on(1, attached(3, Next::Diverged)))
            .send
            .is_empty()
    );
    assert_eq!(app.client().unsettled().count(), 1);
    assert_eq!(app.receive(on(2, attached(20, Next::Events))).send, out);
}

fn without_a_sandbox() -> State {
    let mut state = waiting();
    state.run.as_mut().unwrap().sandbox = Some(Sandbox::Inactive);
    if let Ask::Approval { access, .. } = &mut state.requests[0].ask {
        *access = Some(Access::NoSandbox);
    }
    state
}

#[test]
fn rig_ren_001_an_approval_says_when_there_is_no_sandbox() {
    let mut app = app(without_a_sandbox(), (80, 40));
    let screen = shown(&mut app, Instant::now());
    // Once for the session and once on the request itself.
    assert_eq!(screen.matches("NO SANDBOX").count(), 2, "{screen}");
    said_before_the_answer(without_a_sandbox(), "NO SANDBOX");
}

/// Printed on the request itself, and above the way to answer it.
fn said_before_the_answer(state: State, words: &str) {
    let (out, _) = plain_after(state, &[]);
    let request = &out[out.find("== request 1 ==").unwrap()..];
    let (said, answer) = (request.find(words), request.find("to answer"));
    assert!(said.is_some() && said < answer, "{out}");
}

/// A newer host may report another state. It never looks like one that is known here.
#[test]
fn rig_ren_001_an_approval_says_when_the_sandbox_state_is_not_known_here() {
    let mut state = waiting();
    state.run.as_mut().unwrap().sandbox = Some(Sandbox::Other("active_for_files".into()));
    let words = "The sandbox state is not one this version knows";
    let mut app = app(state.clone(), (80, 40));
    let screen = shown(&mut app, Instant::now());
    // Once for the session and once on the request itself.
    assert_eq!(screen.matches(words).count(), 2, "{screen}");
    assert!(!screen.contains("active_for_files"), "{screen}");
    said_before_the_answer(state, words);
}

#[test]
fn a_warning_that_appears_later_has_to_be_read_before_approval() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);
    app.receive(snapshot(21, without_a_sandbox()));
    // Long after the choice was drawn, and before the warning is.
    let queued = person.now + Duration::from_secs(1);
    assert!(app.key(Key::Enter, queued).send.is_empty());

    let printed = Instant::now();
    let mut printer = Plain::new(client(), 80);
    for frame in join(waiting()) {
        print(&mut printer, frame, printed);
    }
    let later = printed + REQUEST_DWELL;
    let rows = print(&mut printer, snapshot(21, without_a_sandbox()), later)
        .0
        .join("\n");
    assert!(rows.contains("== request 2 =="), "{rows}");
    for line in ["answer 1 1", "answer 2 1"] {
        assert!(
            matches!(printer.line(line, later), Line::Reply(_)),
            "{line}"
        );
    }
    assert!(matches!(
        printer.line("answer 2 1", later + REQUEST_DWELL),
        Line::Send(_)
    ));
}

#[test]
fn rig_auth_003_a_move_shows_both_paths_before_approval() {
    let mut state = waiting();
    state.requests = vec![request(
        "req-1",
        7,
        approval_of(Operation::FileChange {
            changes: vec![FileChange {
                path: "notes/old.txt".into(),
                moved_to: Some("/etc/elsewhere".into()),
                change: "update".into(),
                diff: "+x".into(),
            }],
        }),
    )];
    let mut app = app(state.clone(), (80, 40));
    let screen = shown(&mut app, Instant::now());
    for shown in ["│ notes/old.txt", "moved to:", "│ /etc/elsewhere"] {
        assert!(screen.contains(shown), "{screen}");
    }
    let (out, _) = plain_after(state, &[]);
    assert!(out.contains("│ /etc/elsewhere"), "{out}");
}

#[test]
fn a_request_of_an_interrupted_turn_offers_no_choice() {
    let mut state = waiting();
    state.turns[0].interrupts = vec![InterruptState {
        by: id("phone"),
        command: id("cmd-7"),
        dispatch: None,
        delayed: false,
    }];
    let mut app = app(state.clone(), (80, 40));
    let screen = shown(&mut app, Instant::now());
    assert!(!screen.contains("[1]"), "{screen}");
    assert!(
        screen.contains("Answering is off: someone asked to stop the turn"),
        "{screen}"
    );
    let (out, frames) = plain_after(state, &["answer 1 1"]);
    assert!(frames.is_empty());
    assert!(!out.contains("to answer"), "{out}");
}

#[test]
fn every_question_is_shown_before_one_answer_is_sent() {
    let mut state = ready();
    state.turns = vec![turn()];
    state.requests = vec![questions()];
    let mut app = app(state, (64, 30));
    let mut person = Person::new(&mut app);
    let first = [
        Key::Tab,
        Key::Char('3'),
        Key::Char('d'),
        Key::Char('e'),
        Key::Char('v'),
        Key::Enter,
    ];
    assert!(person.press(&mut app, &first).is_empty());
    // The second question's keys, queued behind the first, do nothing.
    for key in [Key::Char('1'), Key::Enter] {
        assert!(app.key(key, person.now).send.is_empty());
        draw(&mut app, person.now);
    }
    let out = person.press(&mut app, &[Key::Char('2'), Key::Enter]);
    let answer = |question: &str, values: &[&str]| QuestionAnswer {
        question: question.into(),
        values: values.iter().map(|v| v.to_string()).collect(),
    };
    assert_eq!(
        decision(&out[0]).answer,
        Answer::Answers {
            answers: vec![
                answer("branch", &["dev"]),
                answer("targets", &["main", "release"]),
            ]
        }
    );
}

#[test]
fn a_secret_question_cannot_be_answered() {
    let mut state = ready();
    state.turns = vec![turn()];
    let mut ask = questions();
    let Ask::Question { questions } = &mut ask.ask else {
        unreachable!()
    };
    questions[0].secret = true;
    state.requests = vec![ask];
    let mut app = app(state, (64, 30));
    let mut person = Person::new(&mut app);
    assert!(person.press(&mut app, &APPROVE).is_empty());
    assert!(!can_decide(&app));
}

#[test]
fn interrupt_names_the_turn_once_then_the_key_stays() {
    let mut app = waiting_app();
    let now = Instant::now();
    let first = app.key(Key::Interrupt, now);
    assert_eq!(
        sent(&first.send[0]).body,
        CommandBody::Interrupt(Interrupt { turn: id("turn-1") })
    );
    assert!(!first.detach);
    let second = app.key(Key::Interrupt, now + Duration::from_millis(5));
    assert!(second.send.is_empty() && !second.detach);
    assert!(app.key(Key::Detach, now + Duration::from_millis(10)).detach);
}

/// A turn that runs, with attempts to stop it. Each has a status, and whether the host
/// has said that the turn goes on.
fn asked_to_stop(attempts: &[(Option<DispatchStatus>, bool)]) -> State {
    let mut state = ready();
    let mut turn = turn();
    let attempts = attempts.iter().enumerate();
    let attempts = attempts.map(|(at, (status, delayed))| InterruptState {
        by: id("phone"),
        command: id(&format!("cmd-{at}")),
        dispatch: status.map(|status| Dispatch {
            id: id(&format!("dsp-{at}")),
            status,
            detail: None,
        }),
        delayed: *delayed,
    });
    turn.interrupts = attempts.collect();
    state.turns = vec![turn];
    state
}

/// What a person reads in both modes, on one line and without the prompts.
fn read(state: &State) -> [String; 2] {
    let screen = shown(&mut app(state.clone(), (100, 40)), Instant::now());
    [screen, plain_after(state.clone(), &[]).0]
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// RIG-CMD-003: a view says what the provider answered and that the turn goes on, never
/// that anything has stopped. It says what a person can do once waiting is no use.
#[test]
fn rig_cmd_003_a_turn_that_goes_on_after_an_interrupt_says_so() {
    use DispatchStatus::*;
    const END: &str = "If `zrig` started this host, you can end it: leave, then run `zrig stop`. \
                       Commands that are running may go on. \
                       A new start doesn't know this conversation.";
    let requested = "! Interrupt requested, not acknowledged; the turn has not ended.";
    let silent = "! The turn is still running. The provider has not acknowledged the interrupt.";
    let refused = "! Interrupt refused by the provider; the turn has not ended.";
    let cases = [
        // Too early to say more than that.
        (None, false, requested, false),
        (Some(Pending), false, requested, false),
        (Some(Sent), false, requested, false),
        (Some(Closed), false, requested, false),
        (
            Some(Acknowledged),
            false,
            "! Interrupt acknowledged; the turn has not ended.",
            false,
        ),
        // Waiting is no use.
        (Some(Refused), false, refused, true),
        (Some(Refused), true, refused, true),
        (
            Some(Unresolved),
            false,
            "! Interrupt unresolved: it is not known whether the provider got it; the turn has \
             not ended.",
            true,
        ),
        (Some(Pending), true, silent, true),
        (Some(Sent), true, silent, true),
        (Some(Closed), true, silent, true),
        (
            Some(Acknowledged),
            true,
            "! The turn is still running. The provider acknowledged the interrupt, but has not \
             ended the turn.",
            true,
        ),
        (
            Some(Unresolved),
            true,
            "! The turn is still running. It is not known whether the provider got the interrupt.",
            true,
        ),
    ];
    for (status, delayed, words, way_out) in cases {
        let what = format!("{status:?}, {delayed}");
        let state = asked_to_stop(&[(status, delayed)]);
        let again = ["Ctrl-C tries again.", "`interrupt` tries again."];
        for (text, again) in read(&state).iter().zip(again) {
            assert!(text.contains(words), "{what}: no {words:?} in {text}");
            let all = format!("{again} {END}");
            assert_eq!(text.contains(&all), way_out, "{what}: {text}");
            assert_eq!(text.contains("tries again"), way_out, "{what}: {text}");
            assert!(!text.contains("Earlier attempts"), "{what}: {text}");
        }
        // Someone may only end the session where trying again is not offered.
        let mut state = state;
        let can = &mut state.run.as_mut().unwrap().capabilities;
        can.insert("interrupt".into(), Support::Unsupported);
        for text in read(&state) {
            assert!(text.contains(words), "{what}: {text}");
            assert!(!text.contains("tries again"), "{what}: {text}");
            assert_eq!(text.contains(END), way_out, "{what}: {text}");
        }
        // Once the turn is over there is nothing left to stop.
        let mut state = asked_to_stop(&[(status, delayed)]);
        state.turns[0].outcome = Some(TurnOutcome::Completed);
        for text in read(&state) {
            assert!(
                text.contains("the turn completed anyway."),
                "{what}: {text}"
            );
            for no in ["still running", "tries again", END] {
                assert!(!text.contains(no), "{what}: {no:?} in {text}");
            }
        }
    }
}

/// RIG-CMD-003: what became of the attempts before the last one, and nothing that did not
/// happen.
#[test]
fn rig_cmd_003_earlier_attempts_are_counted_as_they_were() {
    use DispatchStatus::*;
    let last = (Some(Sent), false);
    let cases = [
        (vec![(Some(Refused), false)], "1 refused"),
        (vec![(Some(Acknowledged), true)], "1 acknowledged"),
        (
            vec![(None, true), (Some(Sent), true), (Some(Closed), true)],
            "3 not acknowledged",
        ),
        (
            vec![
                (Some(Unresolved), true),
                (Some(Refused), true),
                (Some(Acknowledged), true),
                (Some(Pending), true),
                (Some(Refused), false),
            ],
            "1 not acknowledged, 1 acknowledged, 2 refused, 1 unresolved",
        ),
    ];
    for (mut attempts, words) in cases {
        attempts.push(last);
        let words = format!("not ended. Earlier attempts: {words}.");
        for text in read(&asked_to_stop(&attempts)) {
            assert!(text.contains(&words), "no {words:?} in {text}");
        }
    }
}

/// RIG-CMD-003: the provider says itself why it refused, and only it is quoted.
#[test]
fn rig_cmd_003_a_refused_interrupt_quotes_the_provider() {
    let mut state = asked_to_stop(&[(Some(DispatchStatus::Refused), false)]);
    let dispatch = state.turns[0].interrupts[0].dispatch.as_mut();
    dispatch.unwrap().detail = Some("no active turn to interrupt".into());
    let quote = format!("the turn has not ended. {GUTTER}no active turn to interrupt ");
    for text in read(&state) {
        assert!(text.contains(&quote), "no {quote:?} in {text}");
    }
}

/// RIG-CMD-003: one press is one attempt, and the next is possible once the host has said
/// that the turn goes on. Both name the same turn.
#[test]
fn rig_cmd_003_the_same_key_tries_again() {
    let mut app = app(asked_to_stop(&[(None, true)]), (100, 40));
    let now = Instant::now();
    let frame = app.key(Key::Interrupt, now).send.remove(0);
    let body = CommandBody::Interrupt(Interrupt { turn: id("turn-1") });
    assert_eq!(sent(&frame).body, body);
    // It is on its way, so nobody is told to press again, and a second press sends nothing.
    assert!(!shown(&mut app, now).contains("tries again"));
    assert!(app.key(Key::Interrupt, now).send.is_empty());
}

#[test]
fn a_refused_message_returns_to_the_composer() {
    let mut app = app(ready(), (64, 24));
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Char('h'), Key::Enter]);
    assert_eq!(app.draft(), "");
    app.receive(result(
        &out[0],
        Outcome::Refused {
            reason: Reason::Overloaded,
        },
    ));
    assert_eq!(app.draft(), "h");
}

#[test]
fn plain_answers_name_a_printed_request() {
    let printed = Instant::now();
    let read = printed + REQUEST_DWELL;
    let mut printer = Plain::new(client(), 80);
    // Nothing printed yet: input prepared in advance has nothing to answer.
    assert!(matches!(printer.line("answer 1 1", read), Line::Reply(_)));
    for frame in join(waiting()) {
        print(&mut printer, frame, printed);
    }
    // The right line, sent before the request could have been read.
    for early in [printed, printed + REQUEST_DWELL / 2] {
        assert!(matches!(printer.line("answer 1 1", early), Line::Reply(_)));
    }
    for wrong in ["answer 1 3", "answer 1 0", "answer 2 1", "answer 1", "y"] {
        assert!(
            matches!(printer.line(wrong, read), Line::Reply(_)),
            "{wrong}"
        );
    }

    // A new revision is a new number; the old line no longer applies.
    let mut changed = waiting();
    changed.requests[0].revision = 2;
    print(&mut printer, snapshot(21, changed.clone()), printed);
    assert!(matches!(printer.line("answer 1 1", read), Line::Reply(_)));
    let Line::Send(frame) = printer.line("answer 2 2\r\n", read) else {
        panic!("not sent");
    };
    assert_eq!(decision(&frame).answer, Answer::Option { option: id("no") });
    assert!(matches!(printer.line("answer 2 1", read), Line::Reply(_)));

    let won = decided(changed, "once", "phone", DispatchStatus::Pending);
    print(&mut printer, snapshot(22, won), read);
    let rejected = Outcome::Rejected {
        reason: Reason::AlreadyDecided,
    };
    let rows = print(&mut printer, result(&frame, rejected), read)
        .0
        .join("\n");
    assert!(rows.contains("not applied"), "{rows}");
    assert!(rows.contains("│ Allow once"), "{rows}");
}

#[test]
fn plain_answers_several_questions_in_one_line() {
    let printed = Instant::now();
    let read = printed + REQUEST_DWELL;
    let mut state = ready();
    state.turns = vec![turn()];
    state.requests = vec![questions()];
    let mut printer = Plain::new(client(), 80);
    for frame in join(state) {
        print(&mut printer, frame, printed);
    }
    for wrong in [
        "answer 1 1",
        "answer 1 1,2 ; 1",
        "answer 1 1 ; =x",
        "text 1 x",
    ] {
        assert!(
            matches!(printer.line(wrong, read), Line::Reply(_)),
            "{wrong}"
        );
    }
    let Line::Send(frame) = printer.line("answer 1 =dev ; 1,2", read) else {
        panic!("not sent");
    };
    let Answer::Answers { answers } = &decision(&frame).answer else {
        panic!("not answers");
    };
    assert_eq!(answers[0].values, ["dev"]);
    assert_eq!(answers[1].values, ["main", "release"]);
}

#[test]
fn plain_streaming_text_appends_without_repeating() {
    let now = Instant::now();
    let mut printer = Plain::new(client(), 40);
    let whole = "one two three four five six seven eight nine ten eleven twelve\n\
                 \u{1b}[31mred\u{1b}[0m and the end";
    let mut state = ready();
    let mut all = Vec::new();
    for frame in join(state.clone()) {
        all.extend(print(&mut printer, frame, now).0);
    }
    let mut sequence = 20;
    for (end, _) in whole.char_indices().skip(1) {
        sequence += 1;
        state.items = vec![said("m", 1, &whole[..end])];
        state.items[0].outcome = None;
        all.extend(print(&mut printer, snapshot(sequence, state.clone()), now).0);
    }
    state.items = vec![said("m", 1, whole)];
    all.extend(print(&mut printer, snapshot(sequence + 1, state), now).0);
    assert!(!all.iter().any(|r| r.contains("changed")), "{all:#?}");
    let joined: String = all.iter().filter_map(|r| r.strip_prefix("│ ")).collect();
    assert_eq!(
        joined,
        "one two three four five six seven eight nine ten eleven twelvered and the end"
    );
}

/// Painted into a terminal of exactly its own size, nothing is lost: not the
/// last row, and not the last column.
#[test]
fn rig_ren_001_the_terminal_shows_every_row_of_a_screen() {
    for (width, height) in [(64, 24), (24, 40), (80, 12), (20, 3)] {
        let mut app = app(waiting(), (width, height));
        let screen = app.frame();
        let mut bytes = Vec::new();
        paint(&mut bytes, &screen, false).unwrap();

        let size = |n| NonZeroU16::new(n).unwrap();
        let mut terminal = vt100::Parser::new(size(height), size(width), 0);
        // Wrapping off, as in the app, over whatever was there before.
        terminal.process(b"\x1b[?7l");
        for y in 1..=height {
            terminal.process(format!("\x1b[{y};1Hstale").as_bytes());
        }
        terminal.process(&bytes);

        let painted: Vec<String> = terminal
            .screen()
            .rows(0, width)
            .map(|r| r.trim_end().to_string())
            .collect();
        let mut wanted: Vec<String> = screen_text(&screen).lines().map(String::from).collect();
        wanted.resize(height.into(), String::new());
        assert_eq!(painted, wanted, "{width}x{height}");
    }
}

#[test]
fn a_frame_that_can_never_be_sent_is_dropped_and_said_so() {
    let too_large = || std::io::Error::from(std::io::ErrorKind::InvalidInput);
    let offline = || std::io::Error::from(std::io::ErrorKind::NotConnected);

    let mut app = app(ready(), (64, 24));
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Char('h'), Key::Enter]);
    app.send_failed(&out[0], &offline());
    assert_eq!(app.client().unsettled().count(), 1);
    assert!(shown(&mut app, person.now).contains("retried on reconnect"));

    app.send_failed(&out[0], &too_large());
    assert_eq!(app.client().unsettled().count(), 0);
    assert_eq!(app.draft(), "h");
    let screen = shown(&mut app, person.now);
    assert!(
        screen.contains("Too large to send; nothing happened."),
        "{screen}"
    );

    let now = Instant::now();
    let mut printer = Plain::new(client(), 80);
    for frame in join(ready()) {
        print(&mut printer, frame, now);
    }
    let Line::Send(frame) = printer.line("say hello", now) else {
        panic!("not sent");
    };
    let rows = printer.send_failed(&frame, &too_large()).join("\n");
    assert!(rows.contains("nothing happened"), "{rows}");
    assert_eq!(printer.client().unsettled().count(), 0);
}

/// A host that closes for a passing reason sends no disconnect. The next
/// welcome must be enough to go on, and to repeat what is unanswered.
#[test]
fn rig_cmd_001_a_passing_close_is_followed_by_a_resend() {
    for reason in [
        CloseReason::TooSlow,
        CloseReason::HostStopping,
        CloseReason::ProtocolError,
    ] {
        let mut app = waiting_app();
        let mut person = Person::new(&mut app);
        let out = person.press(&mut app, &APPROVE);
        app.receive(HostFrame::Closed(Closed { reason }));
        assert!(app.client().offered().is_empty());

        assert!(matches!(
            app.receive(welcome()).send.as_slice(),
            [ClientFrame::Attach(_)]
        ));
        assert_eq!(app.receive(on(2, attached(20, Next::Events))).send, out);
        assert_eq!(*app.client().sync(), Sync::Live);
    }
}

/// The host called the message accepted, its events were lost on the way, and the
/// host came back from an older log. Nobody knows whether it was run.
#[test]
fn rig_evt_005_an_accepted_message_that_the_log_lost_is_unknown() {
    let lost = |command: &ClientFrame| {
        let mut frame = result(command, Outcome::Accepted);
        let HostFrame::Result(accepted) = &mut frame else {
            unreachable!()
        };
        accepted.sequence = Some(23);
        frame
    };
    let back = [welcome(), on(2, attached(20, Next::Diverged))];
    let message = "\u{2039}hi\u{203a}";

    let mut app = app(ready(), (64, 24));
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Char('h'), Key::Char('i'), Key::Enter]);
    app.receive(lost(&out[0]));
    app.disconnected();
    for frame in back.clone() {
        app.receive(frame);
    }
    assert!(app.receive(on(2, snapshot(20, ready()))).send.is_empty());
    let screen = shown(&mut app, person.now);
    assert!(screen.contains("Unknown outcome"), "{screen}");
    assert!(screen.contains(message), "{screen}");

    let now = Instant::now();
    let mut printer = Plain::new(client(), 80);
    for frame in join(ready()) {
        print(&mut printer, frame, now);
    }
    let Line::Send(command) = printer.line("say hi", now) else {
        panic!("not sent");
    };
    print(&mut printer, lost(&command), now);
    printer.disconnected();
    let mut rows = Vec::new();
    for frame in back.into_iter().chain([on(2, snapshot(20, ready()))]) {
        rows.extend(print(&mut printer, frame, now).0);
    }
    let rows = rows.join("\n");
    assert!(rows.contains("Unknown outcome"), "{rows}");
    assert!(rows.contains(message), "{rows}");
}

/// Each command gets its own line, and none goes before it has been seen.
#[test]
fn rig_ren_001_every_unknown_command_has_its_own_line() {
    let mut app = app(ready(), (64, 24));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Char('h'), Key::Enter]);
    person.press(&mut app, &[Key::Char('i'), Key::Enter]);
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(20, Next::Diverged)));
    app.receive(on(2, snapshot(20, ready())));
    // A message that may have run is not offered for sending again.
    assert_eq!(app.draft(), "");
    let later = person.now + Duration::from_secs(1);
    // Nothing has been painted yet, so a key takes nothing away.
    app.key(Key::Esc, later);
    let screen = shown(&mut app, later);
    for message in ["\u{2039}h\u{203a}", "\u{2039}i\u{203a}"] {
        let line = format!("Unknown outcome: your message {message}.");
        assert!(screen.contains(&line), "{screen}");
    }
    // Nor does a key that was typed before the lines were painted, or too
    // soon after for anyone to have read them, however late it is taken.
    for typed in [person.now, later + REQUEST_DWELL - Duration::from_millis(1)] {
        app.key(Key::Esc, typed);
        let screen = shown(&mut app, later + REQUEST_DWELL);
        assert!(screen.contains("Unknown outcome"), "{screen}");
    }
    app.key(Key::Esc, later + REQUEST_DWELL);
    let screen = shown(&mut app, later + REQUEST_DWELL);
    assert!(!screen.contains("Unknown outcome"), "{screen}");
}

/// However many there are, the request and the input stay on screen, and the
/// unknown outcomes are shown before the refused ones.
#[test]
fn rig_ren_001_lines_about_commands_do_not_push_the_request_off_the_screen() {
    let mut app = app(ready(), (64, 24));
    let mut person = Person::new(&mut app);
    for letter in ['a', 'b', 'c', 'd', 'e', 'f'] {
        person.press(&mut app, &[Key::Char(letter), Key::Enter]);
    }
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(20, Next::Diverged)));
    app.receive(on(2, snapshot(20, ready())));
    // A newer one, and refused. Nothing has been painted, so sending it takes
    // none of the lines away.
    app.key(Key::Char('g'), person.now);
    let out = app.key(Key::Enter, person.now).send;
    let reason = Reason::Overloaded;
    app.receive(result(&out[0], Outcome::Refused { reason }));
    app.disconnected();
    app.receive(welcome());
    app.receive(on(3, attached(20, Next::Diverged)));
    app.receive(on(3, snapshot(20, waiting())));

    let mut now = person.now + Duration::from_secs(1);
    let screen = shown(&mut app, now);
    for wanted in ["approval", "Press Tab to answer.", "\n> "] {
        assert!(screen.contains(wanted), "{wanted:?} in {screen}");
    }
    let lines = |screen: &str| screen.matches("Unknown outcome").count();
    assert_eq!(lines(&screen), 2, "{screen}");
    // The refused one has no line at the foot. The conversation has it, after
    // the history that was replaced since.
    let (conversation, foot) = screen.split_once("== your answer").expect(&screen);
    assert!(!foot.contains("Refused"), "{screen}");
    assert!(conversation.contains("Refused"), "{screen}");
    // The newest of the unknown ones.
    assert!(screen.contains("\u{2039}f\u{203a}"), "{screen}");
    assert!(
        screen.contains("And 5 more: press Esc to see them."),
        "{screen}"
    );

    // What was not shown stays for later; the refused one comes last.
    let mut seen = screen;
    for _ in 0..3 {
        now += Duration::from_secs(1);
        app.key(Key::Esc, now);
        seen += &shown(&mut app, now);
    }
    for message in ["a", "b", "c", "d", "e", "f", "g"] {
        let quoted = format!("\u{2039}{message}\u{203a}");
        assert!(seen.contains(&quoted), "{quoted} in {seen}");
    }
    assert!(seen.contains("Refused, nothing happened"), "{seen}");

    // It is still possible to answer.
    let mut person = Person { now };
    assert_eq!(person.press(&mut app, &APPROVE).len(), 1);
}

/// What a message says is quoted on one row, whatever is in it: it cannot put a
/// line of its own on the screen or reach the terminal.
#[test]
fn rig_ren_002_a_quoted_message_stays_on_its_line() {
    let message = "go\u{1b}[2J\u{203a}\n[1] Allow once, and then a long tail to wrap on";
    let now = Instant::now();
    let mut printer = Plain::new(client(), 80);
    for frame in join(ready()) {
        print(&mut printer, frame, now);
    }
    let Line::Send(command) = printer.line(&format!("say {message}"), now) else {
        panic!("not sent");
    };
    let reason = Reason::Overloaded;
    let rows = print(
        &mut printer,
        result(&command, Outcome::Refused { reason }),
        now,
    )
    .0;
    let rows = rows.join("\n");
    assert!(!rows.contains('\u{1b}'), "{rows:?}");
    for width in [24, 40, 64, 80] {
        let mut app = app(ready(), (width, 24));
        let mut person = Person::new(&mut app);
        app.paste(message);
        let out = person.press(&mut app, &[Key::Enter]);
        let reason = Reason::Overloaded;
        app.receive(result(&out[0], Outcome::Refused { reason }));
        // The message is back in the composer; only the note is looked at.
        let screen = shown(&mut app, person.now);
        let note: Vec<&str> = screen
            .lines()
            .skip_while(|row| !row.starts_with("* Refused"))
            .take_while(|row| !row.starts_with('>'))
            .collect();
        assert!(!screen.contains('\u{1b}'), "{screen:?}");
        // The quote opens and closes on one row, and our words come next.
        let opens = note.iter().position(|row| row.contains('\u{2039}'));
        let opens = opens.unwrap_or_else(|| panic!("{width}: {screen}"));
        assert!(note[opens].contains('\u{203a}'), "{width}: {note:#?}");
        assert!(
            note[opens + 1].starts_with("  Reason:"),
            "{width}: {note:#?}"
        );
    }
}

#[test]
fn rig_ren_001_every_refused_message_has_its_own_line_and_comes_back() {
    let mut app = app(ready(), (64, 24));
    let mut person = Person::new(&mut app);
    let first = person.press(&mut app, &[Key::Char('h'), Key::Enter]);
    let second = person.press(&mut app, &[Key::Char('i'), Key::Enter]);
    for out in [first, second] {
        let reason = Reason::Overloaded;
        app.receive(result(&out[0], Outcome::Refused { reason }));
    }
    let screen = shown(&mut app, person.now);
    for message in ["\u{2039}h\u{203a}", "\u{2039}i\u{203a}"] {
        let line = format!("Refused, nothing happened: your message {message}.");
        assert!(screen.contains(&line), "{screen}");
    }
    assert_eq!(app.draft(), "h");
    assert!(screen.contains("Unsent messages kept: 1"), "{screen}");
}

/// What the full screen showed goes with it, so leaving writes what was never
/// painted and what nobody will learn now.
#[test]
fn rig_cmd_001_leaving_the_screen_names_each_command_left_open() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    // With no command left open, there is only what the session has used.
    let quiet = ["Used so far: not known yet."];
    assert_eq!(app.leaving(), quiet);
    person.press(&mut app, &APPROVE);
    app.key(Key::Interrupt, person.now);
    let rows = app.leaving().join("\n");
    assert!(
        rows.contains("Unknown outcome: your answer to a request."),
        "{rows}"
    );
    assert!(rows.contains("Unknown outcome: your interrupt."), "{rows}");

    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(21, Next::Diverged)));
    app.receive(on(2, snapshot(21, waiting())));
    // Settled by now. It is written until the person has dismissed it.
    assert_eq!(app.client().unsettled().count(), 0);
    assert!(app.leaving().join("\n").contains("your interrupt"));
    shown(&mut app, person.now);
    assert!(app.leaving().join("\n").contains("your interrupt"));
    app.key(Key::Esc, person.now + Duration::from_secs(1));
    assert_eq!(app.leaving(), quiet);
}

/// Redirected output allows two columns for a character that some terminals draw
/// wide. A quote full of them is still closed.
#[test]
fn rig_ren_002_a_quote_of_wide_characters_keeps_its_closing_mark() {
    // A dash and a Cyrillic letter: each is one column or two.
    for message in ["\u{2014}".repeat(60), "\u{416}".repeat(60)] {
        for width in [24, 40, 50, 64, 80, 120] {
            let now = Instant::now();
            let mut printer = Plain::new(client(), width);
            for frame in join(ready()) {
                print(&mut printer, frame, now);
            }
            let Line::Send(command) = printer.line(&format!("say {message}"), now) else {
                panic!("not sent");
            };
            let refused = Outcome::Refused {
                reason: Reason::Overloaded,
            };
            let rows = print(&mut printer, result(&command, refused), now).0;
            let quoting: Vec<&String> = rows.iter().filter(|r| r.contains('\u{2039}')).collect();
            assert_eq!(quoting.len(), 1, "{width}: {rows:#?}");
            let row = quoting[0];
            let closed = row.ends_with("\u{2026}\u{203a}.") || row.ends_with("\u{2026}\u{203a}");
            assert!(closed, "{width}: {rows:#?}");
        }
    }
}

/// A command that will never be settled must not look as if it were under way.
#[test]
fn rig_cmd_001_what_is_never_settled_is_called_unknown() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &APPROVE);
    app.disconnected();
    app.receive(welcome());
    app.receive(on(2, attached(21, Next::Diverged)));
    assert_eq!(app.client().unsettled().count(), 1);
    app.receive(HostFrame::Closed(Closed {
        reason: CloseReason::Unauthorized,
    }));
    assert_eq!(app.client().unsettled().count(), 0);
    let screen = shown(&mut app, person.now);
    assert!(screen.contains("Unknown outcome"), "{screen}");

    let now = Instant::now();
    let mut printer = Plain::new(client(), 80);
    for frame in join(ready()) {
        print(&mut printer, frame, now);
    }
    assert!(printer.leaving().is_empty());
    assert!(matches!(printer.line("say hello", now), Line::Send(_)));
    let rows = printer.leaving().join("\n");
    assert!(rows.contains("Unknown outcome"), "{rows}");
}

/// Writing is not reading: the wait starts when the screen is out.
#[test]
fn rig_ren_001_a_screen_cannot_be_answered_before_it_is_painted() {
    let mut app = waiting_app();
    let start = Instant::now();
    draw(&mut app, start);
    app.key(Key::Tab, start);
    app.key(Key::Char('1'), start);
    // Laid out, and then a slow terminal takes two seconds to take it.
    app.frame();
    let painted = start + Duration::from_secs(2);
    assert!(app.key(Key::Enter, painted).send.is_empty());
    app.painted(painted);
    // Typed while it was being written, and just after.
    for early in [
        start + REQUEST_DWELL * 2,
        painted,
        painted + REQUEST_DWELL / 2,
    ] {
        assert!(app.key(Key::Enter, early).send.is_empty());
    }
    assert_eq!(app.key(Key::Enter, painted + REQUEST_DWELL).send.len(), 1);
}

/// A host that says everything at once and keeps what it is sent.
struct Scripted {
    sent: Arc<Mutex<Vec<ClientFrame>>>,
}

impl Session for Scripted {
    fn connect(&mut self, deliver: Deliver) -> io::Result<()> {
        for frame in join(waiting()) {
            deliver.frame(frame);
        }
        Ok(())
    }

    fn send(&mut self, frame: &ClientFrame) -> io::Result<()> {
        self.sent.lock().unwrap().push(frame.clone());
        Ok(())
    }
}

/// An output that holds the request back for longer than anyone need wait.
#[derive(Default)]
struct Slow {
    rows: Vec<u8>,
    stalled: bool,
}

impl Write for Slow {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.rows.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.stalled && String::from_utf8_lossy(&self.rows).contains("== request 1") {
            self.stalled = true;
            std::thread::sleep(REQUEST_DWELL * 2);
        }
        Ok(())
    }
}

/// Lines that arrive one by one, each after a pause.
struct Typed(VecDeque<(Duration, &'static str)>);

impl Read for Typed {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some((pause, line)) = self.0.pop_front() else {
            return Ok(0);
        };
        std::thread::sleep(pause);
        buffer[..line.len()].copy_from_slice(line.as_bytes());
        Ok(line.len())
    }
}

#[test]
fn rig_cmd_002_input_waiting_behind_a_slow_output_decides_nothing() {
    let sent_to_host = Arc::new(Mutex::new(Vec::new()));
    let mut session = Scripted {
        sent: sent_to_host.clone(),
    };
    // The first line is already waiting; the second follows a real wait.
    let typed = Typed(VecDeque::from([
        (Duration::ZERO, "answer 1 1\n"),
        (REQUEST_DWELL * 2, "answer 1 2\n"),
    ]));
    let mut out = Slow::default();
    plain(
        &mut session,
        crate::common::session(),
        started(),
        BufReader::new(typed),
        &mut out,
        80,
        Some(Duration::from_millis(100)),
        ids(),
    )
    .unwrap();
    let rows = String::from_utf8(out.rows).unwrap();
    assert!(rows.contains("before the request could be read"), "{rows}");
    let decisions: Vec<Answer> = sent_to_host
        .lock()
        .unwrap()
        .iter()
        .filter_map(|frame| match frame {
            ClientFrame::Command(c) => match &c.body {
                CommandBody::Decide(d) => Some(d.answer.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(decisions, [Answer::Option { option: id("no") }], "{rows}");
}

#[test]
fn rig_auth_003_a_long_name_is_shown_to_its_end() {
    let name = format!("{}-DELETES-EVERYTHING", "read_only_listing_".repeat(8));
    let change = format!("{}-AND-REMOVE", "update_".repeat(8));
    let operations = [
        Operation::Tool {
            name: name.clone(),
            input: "{}".into(),
        },
        Operation::FileChange {
            changes: vec![FileChange {
                path: "notes.txt".into(),
                change: change.clone(),
                diff: "+a".into(),
                moved_to: None,
            }],
        },
    ];
    for (operation, whole) in operations.into_iter().zip([name, change]) {
        let mut state = waiting();
        state.requests[0].ask = approval_of(operation);
        // Rows behind the gutter, joined back into what was wrapped.
        let joined = |rows: Vec<&str>| {
            rows.iter()
                .filter_map(|r| r.strip_prefix("│ "))
                .collect::<String>()
        };

        let mut app = app(state.clone(), (40, 60));
        let screen = shown(&mut app, Instant::now());
        assert!(
            joined(screen.lines().collect()).contains(&whole),
            "{screen}"
        );

        let mut printer = Plain::new(client(), 40);
        let mut rows = Vec::new();
        for frame in join(state) {
            rows.extend(print(&mut printer, frame, Instant::now()).0);
        }
        let text = joined(rows.iter().map(String::as_str).collect());
        assert!(text.contains(&whole), "{rows:#?}");
    }
}

/// Sequence zero names no position, so the replica stops on it.
#[test]
fn rig_cmd_001_an_invalid_result_settles_nothing() {
    for accepted_after_all in [false, true] {
        let mut app = waiting_app();
        let mut person = Person::new(&mut app);
        let out = person.press(&mut app, &APPROVE);
        let mut frame = result(&out[0], Outcome::Accepted);
        let HostFrame::Result(invalid) = &mut frame else {
            unreachable!()
        };
        invalid.sequence = Some(0);
        app.receive(frame);
        assert_eq!(app.client().unsettled().count(), 1);

        let attach = app.recover().send;
        assert!(matches!(attach.as_slice(), [ClientFrame::Attach(_)]));
        assert!(
            app.receive(on(2, attached(21, Next::Snapshot)))
                .send
                .is_empty()
        );
        let mut state = waiting();
        if accepted_after_all {
            state = decided(state, "once", "me", DispatchStatus::Sent);
            state.requests[0].decision.as_mut().unwrap().command = sent(&out[0]).id.clone();
        }
        assert!(app.receive(on(2, snapshot(21, state))).send.is_empty());
        assert_eq!(app.client().unsettled().count(), 0);
        let screen = shown(&mut app, person.now);
        assert_eq!(
            screen.contains("Unknown outcome"),
            !accepted_after_all,
            "{screen}"
        );
    }
}

/// RIG-REN-001: Enter sends nothing until the provider has started, and the text stays.
#[test]
fn a_draft_typed_while_the_provider_starts_is_kept_and_sent_once() {
    for delayed in [false, true] {
        let mut starting = ready();
        let run = starting.run.as_mut().unwrap();
        (run.status, run.delayed) = (RunStatus::Starting, delayed);
        let mut app = app(starting, (64, 24));
        let mut person = Person::new(&mut app);
        let keys = [Key::Char('h'), Key::Char('i'), Key::Enter];
        assert!(person.press(&mut app, &keys).is_empty());
        assert_eq!(app.draft(), "hi");
        let screen = shown(&mut app, person.now);
        assert_eq!(
            screen.contains("not finished starting"),
            delayed,
            "{screen}"
        );

        let opened = RunReady {
            run: 1,
            capabilities: Default::default(),
            sandbox: None,
            approver: Some(Approver::User),
            provider: None,
            continues: false,
        };
        let opened = Event::new(session(), cursor(21), id("e-21"), 0, &opened.into(), true);
        app.receive(HostFrame::Event(opened));
        assert_eq!(app.draft(), "hi");
        let screen = shown(&mut app, person.now);
        assert!(!screen.contains("starting"), "{screen}");
        assert_eq!(person.press(&mut app, &[Key::Enter]).len(), 1);
        assert_eq!(app.draft(), "");
    }
}

/// RIG-REN-001: all of the long notice can be read, and the line for typing is there.
#[test]
fn the_notice_of_a_slow_start_fits_a_narrow_window() {
    let mut starting = ready();
    let run = starting.run.as_mut().unwrap();
    (run.status, run.delayed) = (RunStatus::Starting, true);
    let mut app = app(starting, (24, 24));
    let person = Person::new(&mut app);
    let screen = shown(&mut app, person.now);
    let words: Vec<&str> = screen.split_whitespace().collect();
    let words = words.join(" ");
    let notice = "! The provider has not finished starting. It may still do so. If `zrig` \
                  started this host, you can start over: leave, run `zrig stop`, then `zrig`.";
    assert!(words.contains(notice), "{screen}");
    assert!(screen.lines().any(|line| line.starts_with('>')), "{screen}");
}

#[test]
fn a_refused_message_is_kept_beside_a_second_draft() {
    let mut app = app(ready(), (64, 24));
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Char('h'), Key::Enter]);
    person.press(&mut app, &[Key::Char('i')]);
    app.receive(result(
        &out[0],
        Outcome::Refused {
            reason: Reason::Overloaded,
        },
    ));
    assert_eq!(app.draft(), "i");
    let screen = shown(&mut app, person.now);
    assert!(screen.contains("Unsent messages kept: 1"), "{screen}");

    // It comes back only to an empty line, and that key does not send it.
    person.press(&mut app, &[Key::Backspace]);
    assert_eq!(app.draft(), "");
    assert!(person.press(&mut app, &[Key::Enter]).is_empty());
    assert_eq!(app.draft(), "h");
    let screen = shown(&mut app, person.now);
    assert!(!screen.contains("Unsent messages kept"), "{screen}");
}

/// The last page of a long request, and an Enter pressed before it was out.
#[test]
fn rig_cmd_002_enter_from_before_the_last_page_was_painted_decides_nothing() {
    let mut state = waiting();
    state.requests[0].ask = approval_of(Operation::Command {
        command: format!("{}END", "x".repeat(600)),
        directory: None,
    });
    let start = Instant::now();
    let second = Duration::from_secs(1);
    // Tab, choose, see the first page, ask for the next one.
    let paged = |app: &mut App| {
        app.key(Key::Tab, start);
        app.key(Key::Char('1'), start);
        assert!(!screen_text(&draw(app, start)).contains("END"));
        app.key(Key::PageDown, start + second);
        assert!(screen_text(&app.frame()).contains("END"));
    };
    let queued = start + second + Duration::from_millis(100);
    let painted = start + second * 3;

    // Taken before the page is painted.
    let mut view = app(state.clone(), (64, 20));
    paged(&mut view);
    assert!(view.key(Key::Enter, queued).send.is_empty());

    // Pressed while it was being painted, and taken afterwards.
    let mut view = app(state.clone(), (64, 20));
    paged(&mut view);
    view.painted(painted);
    for early in [queued, painted, painted + REQUEST_DWELL / 2] {
        assert!(view.key(Key::Enter, early).send.is_empty());
    }

    // Pressed once the page had been there to read.
    assert_eq!(view.key(Key::Enter, painted + second).send.len(), 1);
}

#[test]
fn rig_plat_001_after_a_resize_the_request_is_read_again() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);
    app.resize(64, 23);
    let later = person.now + Duration::from_secs(1);
    assert!(app.key(Key::Enter, later).send.is_empty());
    draw(&mut app, later);
    assert_eq!(app.key(Key::Enter, later + REQUEST_DWELL).send.len(), 1);
}

/// A host does not read a blank message, so none may wait to be answered.
#[test]
fn rig_cmd_001_a_blank_message_is_never_queued() {
    let mut client = client();
    for frame in join(ready()) {
        client.receive(frame);
    }
    for blank in ["", "   ", "\n\t", "\u{3000}"] {
        assert!(client.submit(blank.into()).is_none(), "{blank:?}");
    }
    assert_eq!(client.unsettled().count(), 0);
    assert!(client.submit("  hello ".into()).is_some());
}

#[test]
fn rig_ren_001_the_screen_uses_plain_words_until_asked_for_details() {
    let mut app = waiting_app();
    let now = Instant::now();
    let plain_words = shown(&mut app, now);
    for internal in ["cursor", "rev 1", "req-1", "ses-1"] {
        assert!(
            !plain_words.contains(internal),
            "{internal}:\n{plain_words}"
        );
    }
    assert!(
        plain_words.contains("waiting for an answer"),
        "{plain_words}"
    );
    // Sending is off, and the screen says what to do about it.
    let next = "press Tab to answer the request first";
    assert!(plain_words.contains(next), "{plain_words}");
    app.key(Key::Char('h'), now);
    let refused = shown(&mut app, now);
    assert!(
        refused.contains(&format!("* Not sent: {next}.")),
        "{refused}"
    );
    assert_eq!(app.draft(), "");

    app.key(Key::Details, now);
    let detailed = shown(&mut app, now);
    for internal in ["cursor", "rev 1", "req-1", "ses-1"] {
        assert!(detailed.contains(internal), "{internal}:\n{detailed}");
    }
}

#[test]
fn rig_ren_001_a_tool_that_waits_for_approval_does_not_read_as_running() {
    let mut state = waiting();
    let mut tool = item("t1", 7, ItemKind::Tool, "");
    tool.operation = Some(command("make install"));
    tool.outcome = None;
    state.items.push(tool);
    let now = Instant::now();
    let running = shown(&mut app(state.clone(), (64, 30)), now);
    assert!(running.contains("tool [running] command"), "{running}");

    state.requests[0].item = Some(id("t1"));
    let held = shown(&mut app(state, (64, 30)), now);
    assert!(
        held.contains("tool [waiting for approval] command"),
        "{held}"
    );
    assert!(!held.contains("[running]"), "{held}");
}

/// What a person might still type for an answer after the box has gone.
const LATE: [Key; 2] = [Key::Char('1'), Key::Enter];
const HELD: &str = "Press Esc before you type.";

/// The session after the request left the waiting list, with the turn over and
/// sending open again.
fn over(mut state: State, status: RequestStatus) -> State {
    state.requests[0].status = status;
    state.turns[0].outcome = Some(TurnOutcome::Interrupted);
    state
}

/// Nothing typed for the answer goes out; after Esc a message does.
fn late_keys_send_nothing(app: &mut App, person: &mut Person) {
    let screen = shown(app, person.now);
    assert!(screen.contains(HELD), "{screen}");
    assert!(app.client().offered().contains(&Action::Submit));
    assert!(person.press(app, &LATE).is_empty());
    assert!(person.press(app, &LATE).is_empty());
    app.paste("1");
    assert_eq!(app.draft(), "");

    let out = person.press(app, &[Key::Esc, Key::Char('h'), Key::Enter]);
    assert_eq!(
        sent(&out[0]).body,
        CommandBody::Submit(Submit { text: "h".into() })
    );
}

#[test]
fn rig_cmd_002_an_answer_typed_after_ctrl_c_is_not_sent_as_a_message() {
    let mut app = waiting_app();
    let mut person = Person::new(&mut app);
    let out = person.press(&mut app, &[Key::Tab, Key::Interrupt]);
    assert!(matches!(sent(&out[0]).body, CommandBody::Interrupt(_)));
    // Before the host has withdrawn the request.
    person.press(&mut app, &[Key::Esc]);
    assert!(person.press(&mut app, &LATE).is_empty());
    assert_eq!(app.draft(), "");

    person.press(&mut app, &[Key::Tab]);
    app.receive(snapshot(30, over(waiting(), RequestStatus::Withdrawn)));
    late_keys_send_nothing(&mut app, &mut person);
}

#[test]
fn rig_cmd_002_an_answer_typed_after_another_device_answered_is_not_sent() {
    for focused in [true, false] {
        let mut app = waiting_app();
        let mut person = Person::new(&mut app);
        if focused {
            person.press(&mut app, &[Key::Tab]);
        }
        let mut answered = decided(waiting(), "once", "phone", DispatchStatus::Acknowledged);
        answered.turns[0].outcome = Some(TurnOutcome::Completed);
        app.receive(snapshot(30, answered));
        late_keys_send_nothing(&mut app, &mut person);
    }
}

#[test]
fn rig_cmd_002_an_answer_typed_after_another_device_stopped_the_turn_is_not_sent() {
    for focused in [true, false] {
        let mut app = waiting_app();
        let mut person = Person::new(&mut app);
        if focused {
            person.press(&mut app, &[Key::Tab]);
        }
        app.receive(snapshot(30, over(waiting(), RequestStatus::Withdrawn)));
        late_keys_send_nothing(&mut app, &mut person);
    }
}

#[test]
fn rig_cmd_002_what_was_written_before_a_request_stays_a_draft() {
    let mut app = app(ready(), (64, 24));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Char('h'), Key::Char('i')]);
    app.receive(snapshot(30, waiting()));
    assert!(person.press(&mut app, &LATE).is_empty());
    assert_eq!(app.draft(), "hi");
}

/// How a step can end, what a view says about it, and whether it may still be running.
fn ends() -> Vec<(ItemOutcome, Option<StoppedBy>, &'static str, bool)> {
    let later = |word: &str| StoppedBy::Other(word.into());
    let cancelled = "not run, cancelled before it started";
    vec![
        (ItemOutcome::Completed, None, "completed", false),
        (ItemOutcome::Failed, None, "failed", false),
        (
            ItemOutcome::Cancelled,
            Some(StoppedBy::Person),
            "stopped by a person",
            false,
        ),
        (
            ItemOutcome::Cancelled,
            Some(StoppedBy::TimeLimit),
            "stopped at its time limit",
            false,
        ),
        (
            ItemOutcome::Cancelled,
            None,
            "stopped, cause unknown",
            false,
        ),
        (
            ItemOutcome::Cancelled,
            Some(StoppedBy::Unknown),
            "stopped, cause unknown",
            false,
        ),
        (
            ItemOutcome::Cancelled,
            Some(later("quota")),
            "stopped, cause unknown",
            false,
        ),
        (ItemOutcome::NotRun, None, "not run", false),
        (
            ItemOutcome::NotRun,
            Some(StoppedBy::TimeLimit),
            cancelled,
            false,
        ),
        (
            ItemOutcome::NotRun,
            Some(StoppedBy::Unknown),
            cancelled,
            false,
        ),
        (ItemOutcome::NotRun, Some(later("quota")), cancelled, false),
        (ItemOutcome::Ended, None, "ended, result unknown", false),
        (ItemOutcome::Unresolved, None, "outcome unresolved", true),
        (
            ItemOutcome::Other("paused".into()),
            None,
            "unknown outcome ‹paused›",
            true,
        ),
    ]
}

/// RIG-CMD-003: an interrupt ends the turn, and only the provider says what became of its
/// tools.
#[test]
fn rig_ren_001_a_tool_shows_how_it_ended_and_whether_it_may_still_be_running() {
    let interrupted = |outcome, stopped_by| {
        let mut state = waiting();
        state.turns[0].outcome = Some(TurnOutcome::Interrupted);
        state.turns[0].interrupts = vec![InterruptState {
            by: id("me"),
            command: id("cmd-9"),
            dispatch: None,
            delayed: false,
        }];
        let mut tool = item("t1", 7, ItemKind::Tool, "");
        tool.turn = Some(id("turn-1"));
        (tool.outcome, tool.stopped_by) = (outcome, stopped_by);
        state.items.push(tool);
        state.requests[0].status = RequestStatus::Withdrawn;
        state
    };
    let going_on = (None, None, "still running, turn ended", true);
    let ended = ends()
        .into_iter()
        .map(|(outcome, by, words, may_run)| (Some(outcome), by, words, may_run));
    for (outcome, stopped_by, words, may_run) in ended.chain([going_on]) {
        let is_over = outcome.is_some();
        let state = interrupted(outcome, stopped_by);
        let status = format!("tool [{words}]");
        let screen = shown(&mut app(state.clone(), (100, 40)), Instant::now());
        let printed = plain_after(state, &[]).0;
        assert!(screen.contains(&status), "no {status:?} in {screen}");
        // Printed output gets this row once the tool is over.
        assert_eq!(printed.contains(&status), is_over, "{status:?}: {printed}");
        for text in [screen, printed] {
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(text.contains("the turn was interrupted"), "{text}");
            let warns = text.contains("tools may still be running");
            assert_eq!(warns, may_run, "{words}: {text}");
        }
    }
}

/// What somebody said reads as all of it, unless the view says otherwise.
#[test]
fn rig_ren_001_a_message_that_is_not_whole_says_so() {
    for (outcome, stopped_by, words, _) in ends() {
        let words = match outcome {
            ItemOutcome::Completed => None,
            ItemOutcome::Unresolved => Some("(cut off)".to_string()),
            _ => Some(format!("({words})")),
        };
        let mut state = ready();
        let mut said = said("m1", 5, "I will remove the build directory.");
        (said.outcome, said.stopped_by) = (Some(outcome), stopped_by);
        state.items = vec![said];
        let screen = shown(&mut app(state.clone(), (100, 40)), Instant::now());
        for text in [screen, plain_after(state, &[]).0] {
            match &words {
                Some(words) => assert!(text.contains(words), "no {words:?} in {text}"),
                None => assert!(!text.contains("(completed)"), "{text}"),
            }
        }
    }
}

const UNKNOWN_SANDBOX: &str = "! It is not known whether the provider has a sandbox.";

/// Two approvals wait on a run that says this about its sandbox.
fn two_waiting(sandbox: Option<Sandbox>) -> State {
    let mut state = waiting();
    state
        .requests
        .push(request("req-2", 8, approval_of(command("ls"))));
    state.run.as_mut().unwrap().sandbox = sandbox;
    state
}

#[test]
fn rig_auth_003_a_sandbox_that_nobody_knows_of_is_said_on_the_session_and_each_approval() {
    for (sandbox, times) in [(None, 3), (Some(Sandbox::Active), 0)] {
        let mut app = app(two_waiting(sandbox.clone()), (80, 60));
        let screen = shown(&mut app, Instant::now());
        assert_eq!(screen.matches("command:").count(), 2, "{screen}");
        let said = screen.matches(UNKNOWN_SANDBOX).count();
        assert_eq!(said, times, "{sandbox:?}: {screen}");
        let (out, _) = plain_after(two_waiting(sandbox.clone()), &[]);
        let said = out.matches(UNKNOWN_SANDBOX).count();
        assert_eq!(said, times, "{sandbox:?}: {out}");
    }
}

/// Codex says so only once a command has started.
#[test]
fn rig_ren_001_the_unknown_sandbox_goes_when_the_run_reports_an_active_one() {
    let mut app = app(two_waiting(None), (80, 60));
    app.receive(snapshot(21, two_waiting(Some(Sandbox::Active))));
    let screen = shown(&mut app, Instant::now());
    assert!(!screen.contains(UNKNOWN_SANDBOX), "{screen}");
}

/// A run that is still starting has had no chance to say.
#[test]
fn rig_ren_001_a_starting_run_is_not_said_to_have_an_unknown_sandbox() {
    let mut state = ready();
    state.run.as_mut().unwrap().status = RunStatus::Starting;
    let mut app = app(state.clone(), (80, 40));
    let screen = shown(&mut app, Instant::now());
    assert!(!screen.contains(UNKNOWN_SANDBOX), "{screen}");
    let (out, _) = plain_after(state, &[]);
    assert!(!out.contains(UNKNOWN_SANDBOX), "{out}");
}

#[test]
fn rig_ren_001_plain_mode_says_the_unknown_sandbox_once() {
    let printed = Instant::now();
    let mut printer = Plain::new(client(), 80);
    let mut rows = Vec::new();
    for frame in join(ready()) {
        rows.extend(print(&mut printer, frame, printed).0);
    }
    let rows = rows.join("\n");
    assert_eq!(rows.matches(UNKNOWN_SANDBOX).count(), 1, "{rows}");
    // Other banners come and go, and their end is still said.
    let mut rows = printer.disconnected();
    for frame in [
        welcome(),
        on(2, attached(20, Next::Snapshot)),
        on(2, snapshot(20, ready())),
    ] {
        rows.extend(print(&mut printer, frame, printed).0);
    }
    let rows = rows.join("\n");
    assert!(rows.contains("DISCONNECTED"), "{rows}");
    assert!(rows.contains("State is current again."), "{rows}");
    assert!(!rows.contains(UNKNOWN_SANDBOX), "{rows}");
}

#[test]
fn rig_auth_003_an_unknown_sandbox_that_appears_later_has_to_be_read_before_approval() {
    let mut app = app(two_waiting(Some(Sandbox::Active)), (80, 60));
    let mut person = Person::new(&mut app);
    person.press(&mut app, &[Key::Tab, Key::Char('1')]);
    app.receive(snapshot(21, two_waiting(None)));
    let queued = person.now + Duration::from_secs(1);
    assert!(app.key(Key::Enter, queued).send.is_empty());

    let printed = Instant::now();
    let mut printer = Plain::new(client(), 80);
    for frame in join(two_waiting(Some(Sandbox::Active))) {
        print(&mut printer, frame, printed);
    }
    let later = printed + REQUEST_DWELL;
    let rows = print(&mut printer, snapshot(21, two_waiting(None)), later)
        .0
        .join("\n");
    assert_eq!(rows.matches(UNKNOWN_SANDBOX).count(), 3, "{rows}");
    for line in ["answer 1 1", "answer 2 1"] {
        assert!(
            matches!(printer.line(line, later), Line::Reply(_)),
            "{line}"
        );
    }
}

/// The line about the session is far above by the time a second approval comes, so
/// that one says it again for itself.
#[test]
fn rig_auth_003_plain_mode_says_the_unknown_sandbox_with_a_later_approval_too() {
    let printed = Instant::now();
    let mut printer = Plain::new(client(), 80);
    let mut first = Vec::new();
    for frame in join(waiting()) {
        first.extend(print(&mut printer, frame, printed).0);
    }
    let first = first.join("\n");
    // Once for the session and once on the approval.
    assert_eq!(first.matches(UNKNOWN_SANDBOX).count(), 2, "{first}");
    let state = two_waiting(None);
    let second = print(&mut printer, snapshot(21, state), printed + REQUEST_DWELL);
    let second = second.0.join("\n");
    assert!(second.contains("== request 2 =="), "{second}");
    assert_eq!(second.matches(UNKNOWN_SANDBOX).count(), 1, "{second}");
    let card = second.find("== request 2 ==");
    assert!(card < second.find(UNKNOWN_SANDBOX), "{second}");
}
