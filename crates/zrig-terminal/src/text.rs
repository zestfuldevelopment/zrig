//! Untrusted text and the only way to put it on a screen.
//!
//! Everything that came from a provider, a tool or the network is held as
//! [`Untrusted`]. It has no `Display` and no accessor outside this crate, so the
//! renderer can only obtain a printable string through the functions here.

use unicode_general_category::{GeneralCategory as Category, get_general_category};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Text whose author is not this program.
#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub struct Untrusted(String);

impl Untrusted {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    pub fn push(&mut self, more: &str) {
        self.0.push_str(more);
    }

    pub(crate) fn raw(&self) -> &str {
        &self.0
    }

    /// Lines safe to read. Colour sequences are dropped; every other control
    /// or invisible character is spelled out.
    pub(crate) fn lines(&self) -> Vec<String> {
        sanitize(&self.0, Fidelity::Display)
    }

    /// Lines for text a person is about to approve. Nothing is dropped.
    pub(crate) fn exact_lines(&self) -> Vec<String> {
        sanitize(&self.0, Fidelity::Exact)
    }

    /// As [`Self::lines`] for text still arriving: anything that could be
    /// drawn differently later is held back. The flag says whether more text
    /// could extend the last line.
    pub(crate) fn streaming_lines(&self) -> (Vec<String>, bool) {
        let so_far = &self.0[..stable_len(&self.0)];
        split(so_far, Fidelity::Display)
    }

    /// One quoted, clipped line for use inside our own wording.
    pub(crate) fn quoted(&self, max_width: usize) -> String {
        format!("‹{}›", clip(&inline(&self.0), max_width))
    }

    /// Unclipped single line, for places that wrap it themselves.
    pub(crate) fn inline(&self) -> String {
        inline(&self.0)
    }
}

impl std::fmt::Debug for Untrusted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Untrusted({})", inline(&self.0))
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

fn sanitize(text: &str, fidelity: Fidelity) -> Vec<String> {
    split(text, fidelity).0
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

fn inline(text: &str) -> String {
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
    if width(s, Measure::Normal) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut used = 1;
    for g in s.graphemes(true) {
        used += width(g, Measure::Normal);
        if used > max {
            break;
        }
        out.push_str(g);
    }
    out.push('…');
    out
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
        Untrusted::new(s).lines().join("\n")
    }

    #[test]
    fn colour_is_dropped_on_display_and_kept_in_exact_text() {
        let t = Untrusted::new("\u{1b}[1;32mok\u{1b}[0m");
        assert_eq!(t.lines(), ["ok"]);
        assert_eq!(t.exact_lines(), ["<U+001B>[1;32mok<U+001B>[0m"]);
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
        let t = Untrusted::new("👨\u{200D}👩");
        assert_eq!(t.lines(), ["👨\u{200D}👩"]);
        assert_eq!(t.exact_lines(), ["👨<U+200D>👩"]);
    }

    #[test]
    fn stacked_marks_are_bounded() {
        let zalgo = format!("a{}", "\u{0301}".repeat(100));
        assert_eq!(one(&zalgo).chars().count(), 1 + MAX_MARKS);
    }

    #[test]
    fn streaming_holds_back_an_unfinished_sequence() {
        let t = Untrusted::new("go\u{1b}[3");
        assert_eq!(t.streaming_lines(), (vec!["go".to_string()], true));
        // A colour code after a newline does not reopen the finished line.
        let t = Untrusted::new("go\n\u{1b}[31m");
        assert_eq!(t.streaming_lines(), (vec!["go".to_string()], false));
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
