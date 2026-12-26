//! Untrusted text and the only way to put it on a screen.
//!
//! Everything that came from a provider, a tool or the network is held as
//! [`Untrusted`]. It has no `Display` and no accessor outside this crate, so the
//! renderer can only obtain a printable string through the functions here.

use unicode_bidi::{BidiClass, bidi_class};
use unicode_general_category::{GeneralCategory as Category, get_general_category};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

// Every function here takes text whose author is not this program.

/// Lines safe to read. Colour sequences are dropped; every other control or
/// invisible character is spelled out.
pub(crate) fn lines(text: &str) -> Vec<String> {
    split(text, Fidelity::Display).0
}

/// Lines for text a person is about to approve. Nothing is dropped.
pub(crate) fn exact_lines(text: &str) -> Vec<String> {
    split(text, Fidelity::Exact).0
}

/// Whether a terminal that reorders text would move `c`: a letter written right
/// to left, or an Arabic digit, by its direction class.
pub(crate) fn reorders(c: char) -> bool {
    matches!(bidi_class(c), BidiClass::R | BidiClass::AL | BidiClass::AN)
}

/// Lines of [`exact_lines`] with every such character written out, so that what
/// remains is drawn in the order it is stored. A mark on one is written out with
/// it.
pub(crate) fn in_stored_order(lines: &[String]) -> Vec<String> {
    let spell = |line: &String| {
        let mut out = String::new();
        let mut written_out = false;
        for c in line.chars() {
            written_out = reorders(c) || (written_out && is_mark(c));
            if written_out {
                escape(c, &mut out);
            } else {
                out.push(c);
            }
        }
        out
    };
    lines.iter().map(spell).collect()
}

/// As [`lines`] for text still arriving: anything that could be drawn
/// differently later is held back. The flag says whether more text could
/// extend the last line.
pub(crate) fn streaming_lines(text: &str) -> (Vec<String>, bool) {
    split(&text[..stable_len(text)], Fidelity::Display)
}

/// One quoted, clipped line for use inside our own wording.
pub(crate) fn quoted(text: &str, max_width: usize) -> String {
    quoted_in(text, max_width, Measure::Normal)
}

/// As [`quoted`], for a row whose width is taken by `measure`. Cut by another
/// one, the row could be cut again and lose the closing mark.
pub(crate) fn quoted_in(text: &str, max_width: usize, measure: Measure) -> String {
    format!("‹{}›", clip_in(&inline(text), max_width, measure))
}

/// As [`quoted_in`] for a path, whose end says the most: cut at the front.
pub(crate) fn quoted_end(text: &str, max_width: usize, measure: Measure) -> String {
    let shown = inline(text);
    if width(&shown, measure) <= max_width {
        return format!("‹{shown}›");
    }
    let room = max_width.saturating_sub(width("…", measure));
    let mut from = shown.len();
    for (at, _) in shown.grapheme_indices(true).rev() {
        if width(&shown[at..], measure) > room {
            break;
        }
        from = at;
    }
    format!("‹…{}›", &shown[from..])
}

/// The last thing done before writing a row: whatever slipped past the
/// functions above still cannot act on the terminal.
pub(crate) fn scrub(row: &str) -> std::borrow::Cow<'_, str> {
    let ok = |c: char| c == '\u{200E}' || visible(c, Fidelity::Display);
    if row.chars().all(ok) {
        row.into()
    } else {
        row.chars()
            .map(|c| if ok(c) { c } else { '\u{FFFD}' })
            .collect::<String>()
            .into()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fidelity {
    Display,
    Exact,
}

/// Combining marks kept on one base character. More can paint over other rows.
const MAX_MARKS: usize = 8;

fn escape(c: char, out: &mut String) {
    out.push_str(&format!("<U+{:04X}>", c as u32));
}

/// Length in bytes of a complete colour (SGR) sequence at the start of `s`.
fn sgr_len(s: &str) -> Option<usize> {
    let rest = s.strip_prefix("\u{1b}[")?;
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == ';' || c == ':'))?;
    (rest.as_bytes()[end] == b'm').then_some(2 + end + 1)
}

/// Bytes of `text` whose rendering cannot change when more text is appended.
fn stable_len(text: &str) -> usize {
    if let Some(at) = text.rfind('\u{1b}') {
        let tail = &text[at + 1..];
        let unfinished = tail.is_empty()
            || tail.strip_prefix('[').is_some_and(|p| {
                p.chars()
                    .all(|c| c.is_ascii_digit() || c == ';' || c == ':')
            });
        if unfinished {
            return at;
        }
    }
    if text.ends_with('\r') {
        return text.len() - 1;
    }
    text.len()
}

fn visible(c: char, fidelity: Fidelity) -> bool {
    use Category::*;
    // Default-ignorable letters and marks that draw nothing.
    let blank = matches!(
        c,
        '\u{034F}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}' | '\u{3164}' | '\u{FFA0}'
    );
    if blank {
        return false;
    }
    let exact = fidelity == Fidelity::Exact;
    match get_general_category(c) {
        Control | LineSeparator | ParagraphSeparator | Unassigned | Surrogate => false,
        // Joiners shape emoji and several scripts and cannot reorder text.
        Format => !exact && matches!(c, '\u{200C}' | '\u{200D}'),
        PrivateUse => !exact,
        SpaceSeparator => !exact || c == ' ',
        _ => !(exact && matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')),
    }
}

fn is_mark(c: char) -> bool {
    matches!(
        get_general_category(c),
        Category::NonspacingMark | Category::EnclosingMark
    )
}

fn split(text: &str, fidelity: Fidelity) -> (Vec<String>, bool) {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut marks = 0;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if fidelity == Fidelity::Display
            && let Some(n) = sgr_len(rest)
        {
            rest = &rest[n..];
            continue;
        }
        rest = &rest[c.len_utf8()..];
        if is_mark(c) {
            marks += 1;
            if marks > MAX_MARKS {
                if fidelity == Fidelity::Exact {
                    escape(c, &mut line);
                }
                continue;
            }
        } else {
            marks = 0;
        }
        match c {
            '\n' => lines.push(std::mem::take(&mut line)),
            // A CRLF line ending; a lone CR would rewrite the line, so show it.
            '\r' if fidelity == Fidelity::Display && rest.starts_with('\n') => {}
            '\t' if fidelity == Fidelity::Display => line.push_str("    "),
            c if visible(c, fidelity) => line.push(c),
            c => escape(c, &mut line),
        }
    }
    let open = !line.is_empty() || lines.is_empty();
    if open {
        lines.push(line);
    }
    (lines, open)
}

/// Unclipped single line, for places that wrap it themselves.
pub(crate) fn inline(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        // ‹ › delimit quoted text, so they cannot appear inside it.
        if visible(c, Fidelity::Display) && c != '‹' && c != '›' {
            out.push(c);
        } else {
            escape(c, &mut out);
        }
    }
    out
}

/// How wide a character is assumed to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Measure {
    /// For a screen where the terminal's own wrapping is switched off.
    Normal,
    /// Counts ambiguous-width characters as two, for output a terminal may wrap.
    Cautious,
}

pub(crate) fn width(s: &str, measure: Measure) -> usize {
    match measure {
        Measure::Normal => s.width(),
        Measure::Cautious => s.width_cjk(),
    }
}

/// Cuts `s` to `max` columns, marking the cut.
pub(crate) fn clip(s: &str, max: usize) -> String {
    clip_in(s, max, Measure::Normal)
}

fn clip_in(s: &str, max: usize, measure: Measure) -> String {
    if width(s, measure) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = width("…", measure);
    for g in s.graphemes(true) {
        used += width(g, measure);
        if used > max {
            break;
        }
        out.push_str(g);
    }
    out.push('…');
    out
}

/// A safe line in rows of at most `max` columns that break between words, those after
/// the first set in by `indent`.
pub fn hanging(line: &str, max: usize, indent: usize) -> Vec<String> {
    let mut rows = wrap(line, max, Measure::Cautious, true);
    let first = rows.remove(0);
    let rest = rows.concat();
    let mut rows = vec![first.trim_end().to_string()];
    if !rest.is_empty() {
        let room = max.saturating_sub(indent);
        let more = wrap(&rest, room, Measure::Cautious, true);
        // A space that no longer fitted is at the start of the row after.
        let set_in = |row: &String| format!("{}{}", " ".repeat(indent), row.trim());
        rows.extend(more.iter().map(set_in));
    }
    rows
}

/// Splits a safe line into rows of at most `max` columns. With `words`, rows
/// break after a space where possible. No character is lost unless it is wider
/// than a whole row. Earlier rows never change when text is appended.
pub(crate) fn wrap(line: &str, max: usize, measure: Measure, words: bool) -> Vec<String> {
    let max = max.max(2);
    let mut rows = Vec::new();
    let mut row = String::new();
    let mut used = 0;
    for g in line.graphemes(true) {
        let mut g = g;
        let mut w = width(g, measure);
        if w > max {
            (g, w) = ("?", 1);
        }
        if used + w > max {
            let cut = if words && g != " " {
                row.rfind(' ').map(|i| i + 1)
            } else {
                None
            };
            let carry = match cut {
                Some(i) if i < row.len() => row.split_off(i),
                _ => String::new(),
            };
            rows.push(std::mem::replace(&mut row, carry));
            used = width(&row, measure);
            if used + w > max {
                rows.push(std::mem::take(&mut row));
                used = 0;
            }
        }
        row.push_str(g);
        used += w;
    }
    rows.push(row);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(s: &str) -> String {
        lines(s).join("\n")
    }

    /// ZrigKit's tests read the same table, so that both views spell the same things out.
    #[test]
    fn rig_ren_001_text_from_outside_is_drawn_as_the_shared_table_says() {
        let table = include_str!("../../../fixtures/text/untrusted.json");
        let cases: Vec<serde_json::Value> = serde_json::from_str(table).unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let name = &case["name"];
            let text = case["in"].as_str().unwrap();
            let rows =
                |key: &str| -> Vec<String> { serde_json::from_value(case[key].clone()).unwrap() };
            assert_eq!(exact_lines(text), rows("exact"), "{name}: exact");
            assert_eq!(lines(text), rows("lines"), "{name}: lines");
            assert_eq!(inline(text), case["inline"], "{name}: inline");
        }
    }

    #[test]
    fn colour_is_dropped_on_display_and_kept_in_exact_text() {
        let t = "\u{1b}[1;32mok\u{1b}[0m";
        assert_eq!(lines(t), ["ok"]);
        assert_eq!(exact_lines(t), ["<U+001B>[1;32mok<U+001B>[0m"]);
    }

    #[test]
    fn controls_are_spelled_out() {
        assert_eq!(
            one("a\u{1b}]52;c;eA==\u{7}b"),
            "a<U+001B>]52;c;eA==<U+0007>b"
        );
        assert_eq!(one("safe\rEVIL"), "safe<U+000D>EVIL");
        assert_eq!(one("a\r\nb"), "a\nb");
        assert_eq!(one("x\u{202E}cba"), "x<U+202E>cba");
        assert_eq!(one("\u{9B}2J"), "<U+009B>2J");
        assert_eq!(one("a\u{2028}b"), "a<U+2028>b");
    }

    #[test]
    fn joiners_survive_display_but_not_exact_text() {
        let t = "👨\u{200D}👩";
        assert_eq!(lines(t), ["👨\u{200D}👩"]);
        assert_eq!(exact_lines(t), ["👨<U+200D>👩"]);
    }

    #[test]
    fn stacked_marks_are_bounded() {
        let zalgo = format!("a{}", "\u{0301}".repeat(100));
        assert_eq!(one(&zalgo).chars().count(), 1 + MAX_MARKS);
    }

    #[test]
    fn streaming_holds_back_an_unfinished_sequence() {
        assert_eq!(
            streaming_lines("go\u{1b}[3"),
            (vec!["go".to_string()], true)
        );
        // A colour code after a newline does not reopen the finished line.
        assert_eq!(
            streaming_lines("go\n\u{1b}[31m"),
            (vec!["go".to_string()], false)
        );
    }

    #[test]
    fn scrub_catches_what_was_not_sanitised() {
        assert_eq!(scrub("a\u{1b}[2J\u{202e}"), "a\u{fffd}[2J\u{fffd}");
        assert_eq!(scrub("│ \u{200e}שלום"), "│ \u{200e}שלום");
    }

    #[test]
    fn rig_ren_001_a_hanging_line_breaks_between_words() {
        let line = "zrig: the sandbox does not limit reading anything";
        assert_eq!(
            hanging(line, 20, 6),
            [
                "zrig: the sandbox",
                "      does not limit",
                "      reading",
                "      anything"
            ]
        );
        assert_eq!(hanging("short", 20, 6), ["short"]);
    }

    #[test]
    fn wrapping_loses_nothing_and_stays_stable() {
        let text = "alpha beta  gamma-delta-epsilon 漢字漢字 z";
        for max in 2..20 {
            for words in [false, true] {
                let rows = wrap(text, max, Measure::Normal, words);
                assert_eq!(rows.concat(), text, "width {max}");
                assert!(rows.iter().all(|r| width(r, Measure::Normal) <= max));
                for (cut, _) in text.char_indices().skip(1) {
                    let early = wrap(&text[..cut], max, Measure::Normal, words);
                    let done = early.len() - 1;
                    assert_eq!(early[..done], rows[..done], "width {max} cut {cut}");
                }
            }
        }
    }
}
