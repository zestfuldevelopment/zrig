//! Turns a [`View`] into rows. Pure: no terminal, no clock.
//!
//! The rule that keeps provider text from posing as a control: a row holding
//! provider text either starts with [`GUTTER`] (after any indent), or is our own
//! wording with the text quoted in ‹ › and clipped so it cannot wrap. We wrap
//! provider text ourselves and never leave that to the terminal.

use crate::text::{Measure, Untrusted, clip, width, wrap};
use crate::view::*;

pub const GUTTER: &str = "│ ";
pub const MIN_WIDTH: usize = 24;

/// Cap on a quoted identifier or name inside a status line.
const NAME_WIDTH: usize = 48;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// Our own wording.
    Chrome,
    /// Our own wording for a state that needs attention.
    Alert,
    Selected,
    /// Text from somewhere else.
    Provider,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Row {
    pub style: Style,
    pub text: String,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Page {
    pub width: usize,
    pub measure: Measure,
}

impl Page {
    pub(crate) fn new(width: usize, measure: Measure) -> Self {
        Self {
            width: width.max(MIN_WIDTH),
            measure,
        }
    }

    /// Our own fixed wording, wrapped with a hanging indent.
    pub(crate) fn say(&self, out: &mut Vec<Row>, style: Style, text: &str) {
        for (i, part) in wrap(text, self.width - 2, self.measure, true)
            .into_iter()
            .enumerate()
        {
            let indent = if i == 0 { "" } else { "  " };
            out.push(Row {
                style,
                text: format!("{indent}{part}"),
            });
        }
    }

    /// Our wording with quoted untrusted parts: one row, clipped.
    pub(crate) fn line(&self, out: &mut Vec<Row>, style: Style, text: &str) {
        // Cautious even on screen, so a clipped line never reaches the margin.
        let mut text = clip(text, self.width);
        while width(&text, self.measure) > self.width {
            text.pop();
        }
        out.push(Row { style, text });
    }

    /// Already sanitised lines, each row behind the gutter.
    pub(crate) fn quote(&self, out: &mut Vec<Row>, indent: &str, lines: &[String], words: bool) {
        for line in lines {
            let room = self.width - indent.len() - width(GUTTER, self.measure);
            for part in wrap(line, room, self.measure, words) {
                // Keeps a right-to-left line from moving the gutter.
                let mark = if part.chars().any(is_rtl) {
                    "\u{200E}"
                } else {
                    ""
                };
                out.push(Row {
                    style: Style::Provider,
                    text: format!("{indent}{GUTTER}{mark}{part}"),
                });
            }
        }
    }
}

fn is_rtl(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
        | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}')
}

pub(crate) fn author_name(author: Author) -> &'static str {
    match author {
        Author::User => "you",
        Author::Assistant => "assistant",
        Author::System => "system",
    }
}

pub(crate) fn tool_status(status: ToolStatus) -> &'static str {
    match status {
        ToolStatus::Running => "running",
        ToolStatus::Succeeded => "succeeded",
        ToolStatus::Failed => "failed",
        ToolStatus::Unresolved => "outcome unresolved",
    }
}

fn kind_name(kind: RequestKind) -> &'static str {
    match kind {
        RequestKind::Approval => "approval",
        RequestKind::Question => "question",
    }
}

/// Banners for every state the person must not mistake for normal.
pub(crate) fn banners(page: Page, view: &View) -> Vec<Row> {
    let mut out = Vec::new();
    let mut say = |text: &str| page.say(&mut out, Style::Alert, text);
    match view.link {
        Link::Connected => {}
        Link::Disconnected => {
            say("! DISCONNECTED: this is the last state received. Nothing can be sent.")
        }
        Link::Revoked => say("! REVOKED: this client's access was removed. Nothing can be sent."),
    }
    match view.sync {
        Sync::Current => {}
        Sync::Gap => say("! GAP: events are missing. Decisions are off until they are replayed."),
        Sync::Stale => say("! STALE: newer state has not arrived. Decisions are off."),
    }
    match view.interrupt {
        Interrupt::None => {}
        Interrupt::Requested => say("! Interrupt requested; not yet acknowledged."),
        Interrupt::Acknowledged => say("! Interrupt acknowledged; the turn has not ended."),
        Interrupt::Unresolved => {
            say("! Interrupt unresolved: it is not known whether the provider stopped.")
        }
    }
    for what in &view.unresolved {
        page.say(
            &mut out,
            Style::Alert,
            "! Dispatch unresolved (not retried automatically):",
        );
        page.quote(&mut out, "  ", &what.lines(), true);
    }
    out
}

/// The parts of a request a person needs to read before answering it.
pub(crate) fn request_rows(page: Page, request: &Request) -> Vec<Row> {
    let mut out = Vec::new();
    let kind = kind_name(request.kind);
    page.line(
        &mut out,
        Style::Chrome,
        &format!(
            "{kind} request rev {} ‹{}›",
            request.revision,
            clip(&request.id.shown(), NAME_WIDTH)
        ),
    );
    page.quote(&mut out, "", &request.prompt.lines(), true);
    // Wrapped cautiously: with wrapping off, a terminal that draws some
    // characters wider than expected would otherwise cut off the end.
    let exact = Page {
        measure: Measure::Cautious,
        ..page
    };
    if let Some(operation) = &request.operation {
        page.say(&mut out, Style::Chrome, "operation (exact):");
        exact.quote(&mut out, "", &operation.exact_lines(), false);
    }
    if let Some(scope) = &request.scope {
        page.say(&mut out, Style::Chrome, "scope:");
        exact.quote(&mut out, "", &scope.exact_lines(), false);
    }
    out
}

/// What became of a request.
pub(crate) fn resolution_rows(page: Page, request: &Request) -> Vec<Row> {
    let mut out = Vec::new();
    match &request.state {
        RequestState::Pending { .. } => {
            page.say(&mut out, Style::Chrome, "  waiting for an answer")
        }
        RequestState::Decided {
            answer,
            actor,
            receipt,
        } => {
            let receipt = match receipt {
                Receipt::Waiting => "the provider has not confirmed it",
                Receipt::Received => "the provider has it",
                Receipt::Unresolved => "unresolved whether the provider has it",
            };
            page.line(
                &mut out,
                Style::Chrome,
                &format!("  answered by {}:", actor.quoted(NAME_WIDTH)),
            );
            page.quote(&mut out, "  ", &answer.lines(), true);
            page.say(&mut out, Style::Chrome, &format!("  {receipt}"));
        }
        RequestState::Withdrawn { reason } => {
            page.say(&mut out, Style::Chrome, "  withdrawn without an answer:");
            page.quote(&mut out, "  ", &reason.lines(), true);
        }
        RequestState::Superseded => page.say(&mut out, Style::Chrome, "  superseded"),
    }
    out
}

/// A numbered choice. A label too long for one row continues behind the gutter.
pub(crate) fn option_rows(
    page: Page,
    out: &mut Vec<Row>,
    number: usize,
    label: &Untrusted,
    selected: bool,
) {
    let style = if selected {
        Style::Selected
    } else {
        Style::Chrome
    };
    let mark = if selected { ">" } else { " " };
    let head = format!("{mark} [{number}]");
    let one = format!("{head} ‹{}›", label.inline());
    if width(&one, page.measure) <= page.width {
        out.push(Row { style, text: one });
    } else {
        out.push(Row { style, text: head });
        page.quote(out, "    ", &[label.inline()], true);
    }
}

fn item_rows(page: Page, view: &View, item: &Item, details: bool) -> Vec<Row> {
    let mut out = Vec::new();
    match &item.body {
        Body::Message {
            author,
            text,
            complete,
        } => {
            let (more, lines) = if *complete {
                ("", text.lines())
            } else {
                (" (streaming)", text.streaming_lines().0)
            };
            page.say(
                &mut out,
                Style::Chrome,
                &format!("{}{more}:", author_name(*author)),
            );
            page.quote(&mut out, "", &lines, true);
        }
        Body::Tool {
            name,
            input,
            output,
            status,
        } => {
            // The status is ours and comes first, so a name cannot displace it.
            page.line(
                &mut out,
                Style::Chrome,
                &format!(
                    "tool [{}] {}",
                    tool_status(*status),
                    name.quoted(NAME_WIDTH)
                ),
            );
            let input = input.lines();
            let output = output.lines();
            let empty = |l: &[String]| l.iter().all(String::is_empty);
            if details {
                page.say(&mut out, Style::Chrome, " input:");
                page.quote(&mut out, "  ", &input, false);
                if !empty(&output) {
                    page.say(&mut out, Style::Chrome, " output:");
                    page.quote(&mut out, "  ", &output, false);
                }
            } else {
                let first = clip(&input[0], page.width.saturating_sub(8));
                page.quote(&mut out, "  ", &[first], false);
                let count = |l: &[String]| if empty(l) { 0 } else { l.len() };
                page.say(
                    &mut out,
                    Style::Chrome,
                    &format!(
                        "  (input lines: {}, output lines: {}; Ctrl-O shows them)",
                        count(&input),
                        count(&output)
                    ),
                );
            }
        }
        Body::Artifact { label } => {
            page.say(&mut out, Style::Chrome, "file or diff reference:");
            page.quote(&mut out, "", &label.lines(), true);
        }
        Body::Request(id) => {
            if let Some(request) = view.request(id) {
                out = request_rows(page, request);
                out.extend(resolution_rows(page, request));
            }
        }
        Body::Unsupported {
            kind,
            disables_controls,
        } => {
            page.line(
                &mut out,
                Style::Alert,
                &format!("! unsupported event {}", kind.quoted(NAME_WIDTH)),
            );
            if *disables_controls {
                page.say(&mut out, Style::Alert, "  Controls it may affect are off.");
            }
        }
    }
    out
}

/// The whole conversation, and where `focus` sits inside it.
pub(crate) fn transcript(
    page: Page,
    view: &View,
    details: bool,
    focus: Option<&Id>,
) -> (Vec<Row>, Option<std::ops::Range<usize>>) {
    let mut rows = Vec::new();
    let mut at = None;
    for item in &view.items {
        let start = rows.len();
        rows.extend(item_rows(page, view, item, details));
        if let Body::Request(id) = &item.body
            && Some(id) == focus
            && let Some(request) = view.request(id)
        {
            at = Some(start..start + request_rows(page, request).len());
        }
    }
    // A request no item refers to is still shown, so it can be read.
    for request in view.pending() {
        let placed = view
            .items
            .iter()
            .any(|i| matches!(&i.body, Body::Request(id) if *id == request.id));
        if !placed {
            let block = request_rows(page, request);
            if focus == Some(&request.id) {
                at = Some(rows.len()..rows.len() + block.len());
            }
            rows.extend(block);
        }
    }
    (rows, at)
}
