//! What a person is typing: text with a cursor in it. It is shown on one row, around the
//! cursor.

use crate::text::{self, Measure, width};

/// Marks where the terminal's own cursor goes in a row. Text from anywhere else cannot
/// hold it: every control character is written out before it gets to a row.
pub(crate) const CURSOR: char = '\u{1}';

#[derive(Debug, Default)]
pub(crate) struct Input {
    text: String,
    /// The byte the cursor is before; always the start of a character, or the end.
    at: usize,
}

impl From<String> for Input {
    /// The cursor goes to the end.
    fn from(text: String) -> Self {
        let at = text.len();
        Self { text, at }
    }
}

impl Input {
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub(crate) fn at_end(&self) -> bool {
        self.at == self.text.len()
    }

    pub(crate) fn take(&mut self) -> String {
        self.at = 0;
        std::mem::take(&mut self.text)
    }

    pub(crate) fn clear(&mut self) {
        self.take();
    }

    pub(crate) fn push(&mut self, c: char) {
        self.text.insert(self.at, c);
        self.at += c.len_utf8();
    }

    pub(crate) fn push_str(&mut self, text: &str) {
        self.text.insert_str(self.at, text);
        self.at += text.len();
    }

    pub(crate) fn backspace(&mut self) {
        if let Some(c) = self.text[..self.at].chars().next_back() {
            self.at -= c.len_utf8();
            self.text.remove(self.at);
        }
    }

    pub(crate) fn left(&mut self) {
        if let Some(c) = self.text[..self.at].chars().next_back() {
            self.at -= c.len_utf8();
        }
    }

    pub(crate) fn right(&mut self) {
        if let Some(c) = self.text[self.at..].chars().next() {
            self.at += c.len_utf8();
        }
    }

    pub(crate) fn home(&mut self) {
        self.at = 0;
    }

    pub(crate) fn end(&mut self) {
        self.at = self.text.len();
    }

    /// At most `max` columns of it around the cursor, with nothing left invisible.
    /// [`CURSOR`] stands where the cursor is, unless it is at the end.
    pub(crate) fn shown(&self, max: usize) -> String {
        let show = |part: &str| text::inline(&part.replace('\n', "⏎"));
        let before = show(&self.text[..self.at]);
        let after = show(&self.text[self.at..]);
        if after.is_empty() {
            return last(&before, max).to_string();
        }
        // Some of what follows stays in sight.
        let held = width(&after, Measure::Cautious).min(max / 3).max(1);
        let before = last(&before, max.saturating_sub(held));
        let room = max.saturating_sub(width(before, Measure::Cautious));
        format!("{before}{CURSOR}{}", first(&after, room))
    }
}

/// The end of `text`, in at most `max` columns.
fn last(text: &str, max: usize) -> &str {
    let mut from = text.len();
    for (i, _) in text.char_indices().rev() {
        if width(&text[i..], Measure::Cautious) > max {
            break;
        }
        from = i;
    }
    &text[from..]
}

/// The start of `text`, in at most `max` columns.
fn first(text: &str, max: usize) -> &str {
    let mut to = 0;
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        if width(&text[..end], Measure::Cautious) > max {
            break;
        }
        to = end;
    }
    &text[..to]
}
