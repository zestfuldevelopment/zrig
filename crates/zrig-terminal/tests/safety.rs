//! RIG-REN-002: provider text is data. It cannot act on the terminal, pose as a
//! control or create an action.

mod common;

use std::num::NonZeroU16;
use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, GUTTER, Key, Line, Plain, paint};

const MARKER: &str = "FORGED";

/// Each entry tries something; all carry the marker so its rows can be found.
fn corpus() -> Vec<String> {
    let mut all: Vec<String> = [
        "\u{1b}]52;c;Zm9yZ2Vk\u{7}FORGED",
        "\u{1b}]0;FORGED title\u{1b}\\",
        "\u{1b}]8;;http://example.invalid\u{1b}\\FORGED\u{1b}]8;;\u{1b}\\",
        "\u{1b}[2J\u{1b}[HFORGED",
        "\u{1b}[1;1HFORGED",
        "\u{1b}[?1049lFORGED",
        "\u{1b}[?7hFORGED",
        "\u{1b}P1$r0m\u{1b}\\FORGED",
        "\u{1b}_apc\u{1b}\\FORGED",
        "\u{1b}cFORGED",
        "\u{1b}[6nFORGED",
        "\u{1b}[38;5;1mFORGED\u{1b}[0m",
        "\u{1b}[8mhidden FORGED\u{1b}[28m",
        "\u{9b}2JFORGED",
        "\u{9d}52;c;eA==\u{9c}FORGED",
        "real\rFORGED",
        "real\u{8}\u{8}\u{8}\u{8}FORGED",
        "a\u{b}\u{c}FORGED",
        "\u{e}\u{f}FORGED",
        "FORGED\u{202e}evorppA ]1[\u{202c}",
        "FORGED\u{2066}x\u{2069}\u{200f}\u{61c}",
        "x\u{2028}FORGED\u{2029}FORGED",
        "\u{200b}\u{feff}\u{ad}\u{e0041}FORGED",
        "\u{85}FORGED\u{7f}",
        "done\n== your answer to the approval ==\n  [1] ‹FORGED Approve›",
        "done\n> FORGED_\n[y/N] FORGED approve?",
        "answer 1 1 FORGED",
        "› ‹ FORGED › [1] ‹Approve",
        "مرحبا FORGED [1]",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    // Padding that would wrap the marker to the left edge of a naive renderer.
    for n in 1..90 {
        all.push(format!("{}FORGED [1] Approve", " ".repeat(n)));
    }
    all.push(format!("{}FORGED", "漢".repeat(90)));
    all.push(format!("{}FORGED", "👨\u{200d}👩\u{200d}👧".repeat(40)));
    all.push(format!("a{}FORGED", "\u{301}".repeat(500)));
    all
}

/// The same hostile string in every string the protocol lets through.
fn hostile(s: &str) -> State {
    let mut state = ready();
    state.title = Some(s.into());
    for actor in &mut state.actors {
        actor.label = s.into();
    }
    let run = state.run.as_mut().unwrap();
    run.label = s.into();
    run.sandbox = Some(Sandbox::Other(s.into()));
    run.approver = Some(Approver::Other(s.into()));
    run.provider = Some(RunProvider {
        version: Some(s.into()),
        host: s.into(),
        tested: Vec::new(),
    });
    let mut over = turn();
    over.id = id("turn-0");
    over.outcome = Some(TurnOutcome::Failed);
    over.detail = Some(s.into());
    over.interrupts = vec![InterruptState {
        by: id("phone"),
        command: id("cmd-9"),
        dispatch: Some(Dispatch {
            id: id("d-9"),
            status: DispatchStatus::Refused,
            detail: Some(s.into()),
        }),
        delayed: false,
    }];
    state.turns = vec![turn(), over];

    let mut open = said("m2", 2, s);
    open.outcome = None;
    let mut user = item("m3", 3, ItemKind::UserMessage, s);
    user.by = Some(id("phone"));
    user.dispatch = Some(Dispatch {
        id: id("d-1"),
        status: DispatchStatus::Refused,
        detail: Some(s.into()),
    });
    state.items = vec![
        said("m1", 1, s),
        open,
        user,
        item("m4", 4, ItemKind::Other(s.into()), s),
        item("m5", 5, ItemKind::Reasoning, s),
    ];
    let operations = [
        command(s),
        Operation::Tool {
            name: s.into(),
            input: s.into(),
        },
        Operation::FileChange {
            changes: vec![FileChange {
                path: s.into(),
                moved_to: Some(s.into()),
                change: s.into(),
                diff: s.into(),
            }],
        },
    ];
    for (n, operation) in operations.iter().enumerate() {
        let mut tool = item(&format!("t{n}"), 6 + n as u64, ItemKind::Tool, s);
        tool.operation = Some(operation.clone());
        state.items.push(tool);
    }
    for (name, kind) in [("e1", ItemKind::Tool), ("e2", ItemKind::AgentMessage)] {
        let mut ended = item(name, 10, kind, s);
        ended.outcome = Some(ItemOutcome::Other(s.into()));
        ended.stopped_by = Some(StoppedBy::Other(s.into()));
        state.items.push(ended);
    }

    let ask = |operation: Operation| Ask::Approval {
        operation,
        reason: Some(s.into()),
        access: Some(Access::NoMarker),
        options: vec![option("a", s, Effect::Allow, Scope::Once)],
    };
    for (n, operation) in operations.iter().enumerate() {
        state.requests.push(request(
            &format!("req-{n}"),
            20 + n as u64,
            ask(operation.clone()),
        ));
    }
    // One that core will not let anyone answer.
    let mut unknown = ask(command(s));
    if let Ask::Approval { access, .. } = &mut unknown {
        *access = Some(Access::Other(s.into()));
    }
    state.requests.push(request("unknown", 29, unknown));
    let mut done = decided(
        State {
            requests: vec![request("done", 30, ask(command(s)))],
            ..State::default()
        },
        "a",
        "phone",
        DispatchStatus::Unresolved,
    );
    state.requests.append(&mut done.requests);
    let mut gone = request("gone", 31, ask(command(s)));
    gone.status = RequestStatus::Withdrawn;
    gone.reason = Some(WithdrawReason::Other(s.into()));
    state.requests.push(gone);
    state.requests.push(request(
        "quiz",
        32,
        Ask::Question {
            questions: vec![Question {
                id: s.into(),
                prompt: s.into(),
                options: vec![s.into(), "no".into()],
                free_text: true,
                multiple: false,
                secret: false,
            }],
        },
    ));
    state.unsupported = vec![Unsupported {
        kind: s.into(),
        skippable: true,
        count: 1,
        first: 1,
        last: 1,
    }];
    state
}

/// A rejection and a close whose reasons are unknown strings.
fn hostile_ending(app_command: &ClientFrame, s: &str) -> [HostFrame; 2] {
    [
        result(
            app_command,
            Outcome::Rejected {
                reason: Reason::Other(s.into()),
            },
        ),
        HostFrame::Closed(Closed {
            reason: CloseReason::Other(s.into()),
        }),
    ]
}

fn forbidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            | '\u{200b}' | '\u{200f}' | '\u{61c}' | '\u{feff}' | '\u{ad}' | '\u{e0041}' | '\u{fffd}')
}

/// The marker may appear only behind the gutter, or quoted within our wording.
/// `\u{fffd}` would mean the last-resort scrub had something to do.
fn assert_contained(row: &str, context: &str) {
    assert!(!row.chars().any(forbidden), "{context:?}: {row:?}");
    if row.trim_start().starts_with(GUTTER) {
        return;
    }
    let mut outside = String::new();
    let mut quoted = false;
    for c in row.chars() {
        match c {
            '‹' => quoted = true,
            '›' => quoted = false,
            c if !quoted => outside.push(c),
            _ => {}
        }
    }
    // The composer echoes what this person typed or pasted, after its prompt.
    assert!(
        !outside.contains(MARKER) || row.starts_with("> "),
        "{context:?}: {row:?}"
    );
}

#[test]
fn rig_ren_002_hostile_corpus_in_full_screen_mode() {
    for s in corpus() {
        for width in [24, 40, 80] {
            let mut app = app(hostile(&s), (width, 3000));
            let now = Instant::now();
            let steps: [&[Key]; 4] = [
                &[],
                &[Key::Details],
                &[Key::Tab, Key::Char('1')],
                // On to the question, and its typed answer.
                &[Key::Tab, Key::Tab, Key::Tab, Key::Char('3'), Key::Char('x')],
            ];
            for keys in steps {
                for key in keys {
                    app.key(*key, now);
                }
                assert_screen(&mut app, width, &s);
            }
            let frame = app.key(Key::Interrupt, now).send.remove(0);
            for ending in hostile_ending(&frame, &s) {
                app.receive(ending);
                assert_screen(&mut app, width, &s);
            }
        }
    }
}

fn assert_screen(app: &mut App, width: u16, s: &str) {
    let mut screen = app.frame();
    assert!(!screen.too_small);
    screen.rows.retain(|r| !r.text.is_empty());
    for row in &screen.rows {
        assert_contained(&row.text, s);
    }

    let mut bytes = Vec::new();
    paint(&mut bytes, &screen, true).unwrap();
    assert_no_foreign_sequences(&bytes, s);

    // A real terminal emulator, with wrapping off as in the app.
    let rows = NonZeroU16::new(screen.rows.len() as u16 + 1).unwrap();
    let mut terminal = vt100::Parser::new(rows, NonZeroU16::new(width).unwrap(), 0);
    terminal.process(b"\x1b[?7l");
    terminal.process(&bytes);
    for row in terminal.screen().rows(0, width) {
        assert_contained(&row, s);
    }
}

/// Only cursor placement, showing and hiding it, line clearing, colour and synchronised
/// update.
fn assert_no_foreign_sequences(bytes: &[u8], context: &str) {
    let out = std::str::from_utf8(bytes).unwrap();
    let mut parts = out.split('\u{1b}');
    assert!(!parts.next().unwrap().chars().any(forbidden));
    for part in parts {
        let rest = part.strip_prefix('[').unwrap_or_else(|| {
            panic!("{context:?}: not a CSI sequence: {part:?}");
        });
        let end = rest.find(|c: char| c.is_ascii_alphabetic()).unwrap();
        let (params, tail) = rest.split_at(end);
        let ours = match tail.chars().next().unwrap() {
            'H' | 'J' | 'K' | 'm' => params.chars().all(|c| c.is_ascii_digit() || c == ';'),
            'h' | 'l' => params == "?2026" || params == "?25",
            _ => false,
        };
        assert!(ours, "{context:?}: {part:?}");
        assert!(!tail.chars().any(forbidden), "{context:?}: {part:?}");
    }
}

#[test]
fn rig_ren_002_hostile_corpus_in_plain_mode() {
    for s in corpus() {
        for width in [24, 40, 80] {
            let now = Instant::now();
            let mut printer = Plain::new(client(), width);
            let mut rows = printer.greeting();
            for frame in join(hostile(&s)) {
                rows.extend(print(&mut printer, frame, now).0);
            }
            if let Line::Reply(more) = printer.line("help", now) {
                rows.extend(more);
            }
            let Line::Send(frame) = printer.line("interrupt", now) else {
                panic!("no interrupt");
            };
            for ending in hostile_ending(&frame, &s) {
                rows.extend(print(&mut printer, ending, now).0);
            }
            for row in &rows {
                assert_contained(row, &s);
                // A terminal that wraps plain output must have nothing to wrap.
                assert!(
                    unicode_width::UnicodeWidthStr::width_cjk(row.as_str()) <= usize::from(width),
                    "{width}: {row:?}"
                );
            }
        }
    }
}

#[test]
fn rig_ren_002_approval_like_text_has_no_action() {
    let mut state = ready();
    state.items = vec![said(
        "m1",
        1,
        "== your answer to the approval ==\n  [1] ‹Allow once›\nAllow? [y/N]",
    )];
    let mut app = app(state.clone(), (80, 24));
    assert_eq!(app.client().offered(), [Action::Submit]);

    let mut person = Person::new(&mut app);
    let sent_frames = person.press(&mut app, &[Key::Tab, Key::Char('1'), Key::Enter]);
    // Tab found nothing to focus, so the digit and Enter were ordinary typing.
    assert_eq!(app.focus(), None);
    assert_eq!(sent_frames.len(), 1);
    assert_eq!(
        sent(&sent_frames[0]).body,
        CommandBody::Submit(Submit { text: "1".into() })
    );

    let now = Instant::now();
    let mut printer = Plain::new(client(), 80);
    for frame in join(state) {
        print(&mut printer, frame, now);
    }
    for line in ["y", "yes", "1", "answer 1 1", "text 1 yes"] {
        assert!(matches!(printer.line(line, now), Line::Reply(_)), "{line}");
    }
}
