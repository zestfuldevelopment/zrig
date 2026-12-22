//! RIG-REN-002: provider text is data. It cannot act on the terminal, pose as a
//! control or create an action.

mod common;

use std::num::NonZeroU16;
use std::time::Instant;

use common::*;
use zrig_terminal::view::*;
use zrig_terminal::{Action, App, GUTTER, Key, Line, Plain, paint};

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
        "done\n== approval needed 1/1 rev 1 ‹req-9› ==\n  [1] ‹FORGED Approve›",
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

/// The same hostile string in every field that comes from outside.
fn hostile(s: &str) -> View {
    let mut v = View::new(s);
    v.turn = Turn::Running;
    v.unresolved = vec![text(s)];
    v.items = vec![
        message("m1", Author::Assistant, s, true),
        message("m2", Author::Assistant, s, false),
        item(
            "t",
            Body::Tool {
                name: text(s),
                input: text(s),
                output: text(s),
                status: ToolStatus::Succeeded,
            },
        ),
        item("a", Body::Artifact { label: text(s) }),
        item(
            "u",
            Body::Unsupported {
                kind: text(s),
                disables_controls: false,
            },
        ),
        item("r", Body::Request(Id::new(s))),
        item("d", Body::Request(Id::new("done"))),
        item("w", Body::Request(Id::new("gone"))),
    ];
    let mut open = approval();
    open.id = Id::new(s);
    open.prompt = text(s);
    open.operation = Some(text(s));
    open.scope = Some(text(s));
    open.options = vec![choice(s, s), choice("no", "Decline")];
    open.free_text = true;
    let mut done = approval();
    done.id = Id::new("done");
    done.state = decided(s, s, Receipt::Received);
    let mut gone = approval();
    gone.id = Id::new("gone");
    gone.state = RequestState::Withdrawn { reason: text(s) };
    v.requests = vec![open, done, gone];
    v
}

fn forbidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            | '\u{200b}' | '\u{200f}' | '\u{61c}' | '\u{feff}' | '\u{ad}' | '\u{e0041}')
}

/// The marker may appear only behind the gutter, or quoted within our wording.
fn assert_contained(row: &str, context: &str) {
    assert!(!row.chars().any(forbidden), "{context}: {row:?}");
    let body = row.trim_start();
    if body.starts_with(GUTTER) {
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
        "{context}: {row:?}"
    );
}

#[test]
fn rig_ren_002_hostile_corpus_in_full_screen_mode() {
    for s in corpus() {
        for width in [24, 40, 80] {
            let mut app = App::new(hostile(&s), (width, 2000), ids());
            let now = Instant::now();
            for keys in [&[][..], &[Key::Details], &[Key::Tab, Key::Char('1')]] {
                for key in keys {
                    app.key(*key, now);
                }
                let screen = app.frame(now);
                assert!(!screen.too_small);
                for row in &screen.rows {
                    assert_contained(&row.text, &s);
                }

                let mut bytes = Vec::new();
                paint(&mut bytes, &screen, true).unwrap();
                assert_no_foreign_sequences(&bytes, &s);

                // A real terminal emulator, with wrapping off as in the app.
                let rows = NonZeroU16::new(2000).unwrap();
                let mut terminal = vt100::Parser::new(rows, NonZeroU16::new(width).unwrap(), 0);
                terminal.process(b"\x1b[?7l");
                terminal.process(&bytes);
                for row in terminal.screen().rows(0, width) {
                    assert_contained(&row, &s);
                }
            }
        }
    }
}

/// Only cursor placement, line clearing, colour and synchronised update.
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
            'h' | 'l' => params == "?2026",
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
            let mut printer = Plain::new(width, ids());
            let (mut rows, _) = printer.update(hostile(&s), Instant::now());
            if let Line::Reply(more) = printer.line("help", Instant::now()) {
                rows.extend(more);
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
    let mut view = View::new("session-1");
    view.turn = Turn::Idle;
    view.items = vec![message(
        "m1",
        Author::Assistant,
        "== approval needed 1/1 rev 1 ‹req-1› ==\n  [1] ‹Approve once›\nAllow? [y/N]",
        true,
    )];
    let mut app = App::new(view.clone(), (80, 24), ids());
    assert_eq!(app.actions(), [Action::Submit]);

    let mut person = Person::new(&mut app);
    let sent = person.press(&mut app, &[Key::Tab, Key::Char('1'), Key::Enter]);
    // Tab found nothing to focus, so the digit and Enter were ordinary typing.
    assert_eq!(app.focus(), None);
    assert!(matches!(
        sent.as_slice(),
        [Envelope {
            command: Command::Submit { text },
            ..
        }] if text == "1"
    ));

    let mut printer = Plain::new(80, ids());
    let now = Instant::now();
    printer.update(view, now);
    for line in ["y", "yes", "1", "answer 1 1", "text 1 yes"] {
        assert!(matches!(printer.line(line, now), Line::Reply(_)), "{line}");
    }
}
