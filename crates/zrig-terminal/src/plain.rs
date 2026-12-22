//! Append-only output for pipes, files and screen readers, and the typed lines
//! that answer it. No escape sequences are written and nothing is redrawn.

use std::collections::HashMap;
use std::time::Instant;

use crate::app::{Action, Carried, Outbox, REQUEST_DWELL, actions, lost_rows, rejection_rows};
use crate::layout::{
    Page, Row, Style, author_name, banners, option_rows, request_rows, resolution_rows, tool_status,
};
use crate::text::{Measure, clip};
use crate::view::*;

pub const HELP: &str = "commands: say <text> · answer <request> <choice> · \
text <request> <answer> · interrupt · detach";

/// What a typed line asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Send(Envelope),
    Detach,
    /// Nothing to send; these rows explain why.
    Reply(Vec<String>),
}

#[derive(Default)]
struct Printed {
    rows: Vec<String>,
    finished: bool,
}

/// A request as last printed. Its number is what the person types; a new
/// revision gets a new number, so a line cannot apply to text it did not name.
struct Listed {
    number: u64,
    revision: u64,
    /// When this revision was printed.
    since: Instant,
    state: RequestState,
}

pub struct Plain {
    page: Page,
    view: View,
    outbox: Outbox,
    items: HashMap<Id, Printed>,
    requests: HashMap<Id, Listed>,
    listed: u64,
    /// The item whose rows were printed last, so a switch gets a new header.
    last_item: Option<Id>,
    banners: Vec<Row>,
    offered: String,
    started: bool,
}

fn texts(rows: Vec<Row>) -> Vec<String> {
    rows.into_iter().map(|r| r.text).collect()
}

impl Plain {
    pub fn new(width: u16, new_id: impl FnMut() -> String + 'static) -> Self {
        Self {
            page: Page::new(width.into(), Measure::Cautious),
            view: View::new(""),
            outbox: Outbox::new(new_id),
            items: HashMap::new(),
            requests: HashMap::new(),
            listed: 0,
            last_item: None,
            banners: Vec::new(),
            offered: String::new(),
            started: false,
        }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn actions(&self) -> Vec<Action> {
        actions(&self.view, self.outbox.pending())
    }

    /// Takes a newer view: rows to append and commands to send again.
    pub fn update(&mut self, view: View, now: Instant) -> (Vec<String>, Vec<Envelope>) {
        let mut out = Vec::new();
        let mut resend = Vec::new();
        let page = self.page;
        let carried = if self.started {
            self.outbox.carry(&self.view, &view)
        } else {
            Carried::Switched
        };
        match carried {
            Carried::Keep => {}
            Carried::Resend(envelopes) => resend = envelopes,
            Carried::Dropped => page.say(
                &mut out,
                Style::Alert,
                "* Commands without a result were dropped.",
            ),
            Carried::Switched => {
                self.items.clear();
                self.requests.clear();
                self.last_item = None;
                self.offered.clear();
                page.line(
                    &mut out,
                    Style::Chrome,
                    &format!("zrig · session ‹{}›", clip(&view.session.shown(), 48)),
                );
                page.say(&mut out, Style::Chrome, HELP);
                self.started = true;
            }
        }
        self.view = view;

        let banners = banners(page, &self.view);
        if banners != self.banners {
            if banners.is_empty() {
                page.say(&mut out, Style::Chrome, "* State is current again.");
            } else {
                out.extend(banners.iter().cloned());
            }
            self.banners = banners;
        }

        let mut out = texts(out);
        for i in 0..self.view.items.len() {
            let item = self.view.items[i].clone();
            match &item.body {
                Body::Request(id) => self.request(id, now, &mut out),
                _ => self.item(&item, &mut out),
            }
        }
        let ids: Vec<Id> = self.view.requests.iter().map(|r| r.id.clone()).collect();
        for id in ids {
            self.request(&id, now, &mut out);
        }
        self.offer(&mut out);
        (out, resend)
    }

    /// Rows of an item that can no longer change.
    fn settled(&self, item: &Item) -> (Vec<Row>, bool) {
        let page = self.page;
        let mut rows = Vec::new();
        let mut finished = true;
        match &item.body {
            Body::Message {
                author,
                text,
                complete,
            } => {
                page.say(
                    &mut rows,
                    Style::Chrome,
                    &format!("{}:", author_name(*author)),
                );
                if *complete {
                    page.quote(&mut rows, "", &text.lines(), true);
                } else {
                    let (lines, open) = text.streaming_lines();
                    page.quote(&mut rows, "", &lines, true);
                    if open {
                        rows.pop();
                    }
                    finished = false;
                }
            }
            Body::Tool {
                name,
                input,
                output,
                status,
            } => {
                page.line(
                    &mut rows,
                    Style::Chrome,
                    &format!("tool {}", name.quoted(48)),
                );
                page.say(&mut rows, Style::Chrome, " input:");
                page.quote(&mut rows, "  ", &input.lines(), false);
                finished = *status != ToolStatus::Running;
                let (lines, open_line) = if finished {
                    (output.lines(), false)
                } else {
                    output.streaming_lines()
                };
                if lines.iter().any(|l| !l.is_empty()) {
                    let mut body = Vec::new();
                    page.quote(&mut body, "  ", &lines, false);
                    if open_line {
                        body.pop();
                    }
                    if !body.is_empty() {
                        page.say(&mut rows, Style::Chrome, " output:");
                        rows.extend(body);
                    }
                }
                if finished {
                    page.line(
                        &mut rows,
                        Style::Chrome,
                        &format!("tool [{}] {}", tool_status(*status), name.quoted(48)),
                    );
                }
            }
            Body::Artifact { label } => {
                page.say(&mut rows, Style::Chrome, "file or diff reference:");
                page.quote(&mut rows, "", &label.lines(), true);
            }
            Body::Unsupported {
                kind,
                disables_controls,
            } => {
                page.line(
                    &mut rows,
                    Style::Alert,
                    &format!("! unsupported event {}", kind.quoted(48)),
                );
                if *disables_controls {
                    page.say(&mut rows, Style::Alert, "  Controls it may affect are off.");
                }
            }
            Body::Request(_) => {}
        }
        (rows, finished)
    }

    fn item(&mut self, item: &Item, out: &mut Vec<String>) {
        let (rows, finished) = self.settled(item);
        let rows = texts(rows);
        let printed = self.items.entry(item.id.clone()).or_default();
        if printed.rows == rows {
            printed.finished = finished;
            return;
        }
        if rows.starts_with(&printed.rows) {
            // Hold a bare header until there is something under it.
            if printed.rows.is_empty() && rows.len() == 1 && !finished {
                return;
            }
            let fresh = &rows[printed.rows.len()..];
            if !printed.rows.is_empty() && self.last_item.as_ref() != Some(&item.id) {
                out.push(format!("{} (continued)", rows[0]));
            }
            out.extend_from_slice(fresh);
        } else {
            // Append-only output cannot take rows back.
            out.push("* Earlier text changed; showing it again:".to_string());
            out.extend_from_slice(&rows);
        }
        *printed = Printed { rows, finished };
        self.last_item = Some(item.id.clone());
    }

    fn request(&mut self, id: &Id, now: Instant, out: &mut Vec<String>) {
        let Some(request) = self.view.request(id) else {
            return;
        };
        let page = self.page;
        let pending = matches!(request.state, RequestState::Pending { .. });
        let known = self.requests.get(id);
        let mut number = known.map(|k| k.number);
        let mut since = known.map_or(now, |k| k.since);
        let mut rows = Vec::new();
        if known.is_none_or(|k| k.revision != request.revision) {
            if known.is_some() {
                page.say(
                    &mut rows,
                    Style::Alert,
                    "* A request changed. Read it again.",
                );
            }
            self.listed += 1;
            number = Some(self.listed);
            since = now;
            let tag = self.listed;
            page.say(&mut rows, Style::Alert, &format!("== request {tag} =="));
            rows.extend(request_rows(page, request));
            if pending {
                for (i, option) in request.options.iter().enumerate() {
                    option_rows(page, &mut rows, i + 1, &option.label, false);
                }
                if !request.options.is_empty() {
                    page.say(
                        &mut rows,
                        Style::Chrome,
                        &format!("  to answer: answer {tag} <choice>"),
                    );
                }
                if request.free_text {
                    page.say(
                        &mut rows,
                        Style::Chrome,
                        &format!("  to type: text {tag} <answer>"),
                    );
                }
            } else {
                rows.extend(resolution_rows(page, request));
            }
        } else if !pending && known.is_some_and(|k| k.state != request.state) {
            let tag = number.unwrap_or_default();
            page.say(&mut rows, Style::Chrome, &format!("request {tag}:"));
            rows.extend(resolution_rows(page, request));
        }
        let listed = Listed {
            number: number.unwrap_or_default(),
            revision: request.revision,
            since,
            state: request.state.clone(),
        };
        self.requests.insert(id.clone(), listed);
        if !rows.is_empty() {
            self.last_item = None;
            out.extend(texts(rows));
        }
    }

    fn number(&self, id: &Id) -> u64 {
        self.requests.get(id).map_or(0, |r| r.number)
    }

    /// Says what can be done, whenever that changes.
    fn offer(&mut self, out: &mut Vec<String>) {
        let mut can = Vec::new();
        for action in self.actions() {
            let word = match action {
                Action::Decide { request, .. } => format!("answer {}", self.number(&request)),
                Action::AnswerText { request, .. } => format!("text {}", self.number(&request)),
                Action::Submit => "say".to_string(),
                Action::Interrupt => "interrupt".to_string(),
            };
            if !can.contains(&word) {
                can.push(word);
            }
        }
        let offered = if can.is_empty() {
            "nothing".to_string()
        } else {
            can.join(" · ")
        };
        if offered != self.offered {
            let mut rows = Vec::new();
            self.page.say(
                &mut rows,
                Style::Chrome,
                &format!("> you can now: {offered}"),
            );
            out.extend(texts(rows));
            self.offered = offered;
            self.last_item = None;
        }
    }

    pub fn result(&mut self, result: CommandResult) -> Vec<String> {
        let mut out = Vec::new();
        let Some(command) = self.outbox.settle(&result) else {
            return Vec::new();
        };
        match (&result.outcome, command.request()) {
            (Outcome::Accepted, _) => {}
            (Outcome::Rejected(Rejection::AlreadyResolved), Some(id)) => {
                lost_rows(self.page, &self.view, id, &mut out)
            }
            (Outcome::Rejected(why), _) => rejection_rows(self.page, why, &mut out),
        }
        let mut out = texts(out);
        self.offer(&mut out);
        if !out.is_empty() {
            self.last_item = None;
        }
        out
    }

    /// Reads one line that arrived at `at`. An answer must name a printed
    /// request by number and arrive after it could have been read, so a stray
    /// "y" or input prepared in advance decides nothing.
    pub fn line(&mut self, line: &str, at: Instant) -> Line {
        let page = self.page;
        let reply = |text: &str| {
            let mut rows = Vec::new();
            page.say(&mut rows, Style::Chrome, text);
            Line::Reply(texts(rows))
        };
        let line = line.trim_end_matches(['\r', '\n']);
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let command = match word {
            "" => return Line::Reply(Vec::new()),
            "help" => return reply(HELP),
            "detach" | "quit" => return Line::Detach,
            "interrupt" => {
                if !self.actions().contains(&Action::Interrupt) {
                    return reply("* Not sent: nothing can be interrupted now.");
                }
                Command::Interrupt
            }
            "say" => {
                if rest.trim().is_empty() {
                    return reply("* Not sent: say what?");
                }
                if !self.actions().contains(&Action::Submit) {
                    return reply("* Not sent: sending is off.");
                }
                Command::Submit {
                    text: rest.to_string(),
                }
            }
            "answer" | "text" => match self.decision(word, rest, at) {
                Ok(command) => command,
                Err(why) => return reply(why),
            },
            _ => return reply("* Unknown command. Type help."),
        };
        Line::Send(self.outbox.send(command))
    }

    fn decision(&self, word: &str, rest: &str, at: Instant) -> Result<Command, &'static str> {
        let (Some((number, value)), true) = (rest.split_once(' '), !rest.is_empty()) else {
            return Err("* Not sent: give the request number and the answer.");
        };
        let number: u64 = number
            .parse()
            .map_err(|_| "* Not sent: give the request number and the answer.")?;
        let request = self
            .view
            .pending()
            .find(|r| {
                self.requests
                    .get(&r.id)
                    .is_some_and(|l| l.number == number && l.revision == r.revision)
            })
            .ok_or("* Not sent: no waiting request has that number.")?;
        let since = self.requests.get(&request.id).map(|l| l.since);
        if since.is_none_or(|since| at.saturating_duration_since(since) < REQUEST_DWELL) {
            return Err("* Not sent: that came before the request could be read. Send it again.");
        }
        let command = if word == "answer" {
            let option = value
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| request.options.get(n))
                .ok_or("* Not sent: no such number.")?;
            Command::Decide {
                request: request.id.clone(),
                revision: request.revision,
                option: option.id.clone(),
            }
        } else {
            Command::AnswerText {
                request: request.id.clone(),
                revision: request.revision,
                text: value.to_string(),
            }
        };
        let offered = self.actions().iter().any(|a| match (a, &command) {
            (Action::Decide { request, .. }, Command::Decide { request: r, .. }) => request == r,
            (Action::AnswerText { request, .. }, Command::AnswerText { request: r, .. }) => {
                request == r
            }
            _ => false,
        });
        offered
            .then_some(command)
            .ok_or("* Not sent: answering that is off.")
    }
}
