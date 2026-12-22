//! Interactive state: scroll, focus, drafts and commands awaiting a result.
//! Session state is only ever what the last [`View`] said.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use crate::layout::{MIN_WIDTH, Page, Row, Style, banners, option_rows, transcript};
use crate::text::{Measure, Untrusted, clip, width};
use crate::view::*;

/// A request must have been on screen this long before an answer is taken, so
/// keys typed or pasted before the person could read it decide nothing.
pub const REQUEST_DWELL: Duration = Duration::from_millis(500);
/// The same, for the highlighted choice.
pub const SELECTION_DWELL: Duration = Duration::from_millis(100);

const MIN_TRANSCRIPT: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Esc,
    Backspace,
    Up,
    Down,
    PageUp,
    PageDown,
    Interrupt,
    Detach,
    Details,
}

/// An action the person can take now.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Action {
    Decide {
        request: Id,
        revision: u64,
        option: Id,
    },
    AnswerText {
        request: Id,
        revision: u64,
    },
    Submit,
    Interrupt,
}

/// The only source of offered controls, for both modes. Built from typed view
/// state and the commands still awaiting a result; never from text.
pub fn actions(view: &View, outbox: &[Envelope]) -> Vec<Action> {
    let mut out = Vec::new();
    if view.link != Link::Connected {
        return out;
    }
    if view.sync == Sync::Current {
        for request in view.pending() {
            let answerable = matches!(
                request.state,
                RequestState::Pending {
                    answerable: Availability::Available
                }
            );
            let sent = outbox
                .iter()
                .any(|e| e.command.request() == Some(&request.id));
            if !answerable || sent {
                continue;
            }
            out.extend(request.options.iter().map(|o| Action::Decide {
                request: request.id.clone(),
                revision: request.revision,
                option: o.id.clone(),
            }));
            if request.free_text {
                out.push(Action::AnswerText {
                    request: request.id.clone(),
                    revision: request.revision,
                });
            }
        }
        if view.can_submit == Availability::Available {
            out.push(Action::Submit);
        }
    }
    // Interrupting is safe on old state, so a gap does not remove it.
    if view.can_interrupt == Availability::Available
        && view.turn == Turn::Running
        && matches!(view.interrupt, Interrupt::None | Interrupt::Unresolved)
        && !outbox.iter().any(|e| e.command == Command::Interrupt)
    {
        out.push(Action::Interrupt);
    }
    out
}

/// Commands sent and not yet answered. A retry keeps its command ID, so the
/// host can tell it from a second command.
pub(crate) struct Outbox {
    pending: Vec<Envelope>,
    new_id: Box<dyn FnMut() -> String>,
}

/// What a newer view means for commands in flight.
pub(crate) enum Carried {
    /// Keep waiting.
    Keep,
    /// The connection came back; send these again, unchanged.
    Resend(Vec<Envelope>),
    /// Access was removed; their results will never arrive.
    Dropped,
    /// The view is of another session.
    Switched,
}

impl Outbox {
    pub(crate) fn new(new_id: impl FnMut() -> String + 'static) -> Self {
        Self {
            pending: Vec::new(),
            new_id: Box::new(new_id),
        }
    }

    pub(crate) fn pending(&self) -> &[Envelope] {
        &self.pending
    }

    pub(crate) fn send(&mut self, command: Command) -> Envelope {
        let envelope = Envelope {
            command_id: (self.new_id)(),
            command,
        };
        self.pending.push(envelope.clone());
        envelope
    }

    pub(crate) fn settle(&mut self, result: &CommandResult) -> Option<Command> {
        let at = self
            .pending
            .iter()
            .position(|e| e.command_id == result.command_id)?;
        Some(self.pending.remove(at).command)
    }

    pub(crate) fn carry(&mut self, old: &View, new: &View) -> Carried {
        if old.session != new.session {
            self.pending.clear();
            Carried::Switched
        } else if new.link == Link::Revoked && !self.pending.is_empty() {
            self.pending.clear();
            Carried::Dropped
        } else if old.link == Link::Disconnected && new.link == Link::Connected {
            Carried::Resend(self.pending.clone())
        } else {
            Carried::Keep
        }
    }
}

#[derive(Debug, Default)]
pub struct Effect {
    pub send: Vec<Envelope>,
    pub detach: bool,
}

#[derive(Clone, Debug)]
enum Notice {
    Say(&'static str),
    /// Our answer to this request was not the one committed.
    Lost(Id),
    Rejected(Rejection),
}

struct Presented {
    request: Id,
    revision: u64,
    since: Instant,
    selected: Option<(usize, Instant)>,
    seen: HashSet<usize>,
    rows: usize,
}

#[derive(Default)]
struct Scroll {
    /// First transcript row shown; `None` follows the newest.
    top: Option<usize>,
    shown: usize,
    last: usize,
    page: usize,
}

/// Rows for one screen.
#[derive(Debug)]
pub struct Screen {
    pub rows: Vec<Row>,
    /// Nothing can be answered on a screen this small.
    pub too_small: bool,
}

pub struct App {
    view: View,
    size: (usize, usize),
    focus: Option<Id>,
    selected: Option<usize>,
    draft: String,
    answer: String,
    details: bool,
    scroll: Scroll,
    notice: Option<Notice>,
    outbox: Outbox,
    presented: Option<Presented>,
}

impl App {
    /// `new_id` must return an ID never used before in this session.
    pub fn new(view: View, size: (u16, u16), new_id: impl FnMut() -> String + 'static) -> Self {
        Self {
            view,
            size: (size.0.into(), size.1.into()),
            focus: None,
            selected: None,
            draft: String::new(),
            answer: String::new(),
            details: false,
            scroll: Scroll::default(),
            notice: None,
            outbox: Outbox::new(new_id),
            presented: None,
        }
    }

    pub fn view(&self) -> &View {
        &self.view
    }

    pub fn actions(&self) -> Vec<Action> {
        actions(&self.view, self.outbox.pending())
    }

    /// The request being answered.
    pub fn focus(&self) -> Option<&Id> {
        self.focus.as_ref()
    }

    pub fn draft(&self) -> &str {
        &self.draft
    }

    pub fn awaiting(&self) -> &[Envelope] {
        self.outbox.pending()
    }

    /// A command could not be handed over. It stays pending for a resend.
    pub fn send_failed(&mut self) {
        self.notice = Some(Notice::Say(
            "Could not send. It will be retried on reconnect.",
        ));
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = (width.into(), height.into());
        self.scroll.top = None;
    }

    /// Takes a newer view. Returns commands to send again after a reconnect.
    pub fn set_view(&mut self, view: View) -> Effect {
        let mut effect = Effect::default();
        match self.outbox.carry(&self.view, &view) {
            Carried::Keep => {}
            Carried::Resend(envelopes) => effect.send = envelopes,
            Carried::Dropped => {
                self.notice = Some(Notice::Say("Commands without a result were dropped."));
            }
            Carried::Switched => {
                // Nothing typed for one session may reach another.
                self.draft.clear();
                self.leave_request();
                self.notice = Some(Notice::Say("Now showing a different session."));
            }
        }
        if let Some(id) = self.focus.clone() {
            let before = self.view.request(&id).map(|r| r.revision);
            match view.request(&id) {
                Some(r) if matches!(r.state, RequestState::Pending { .. }) => {
                    if Some(r.revision) != before {
                        self.selected = None;
                        self.answer.clear();
                        self.presented = None;
                        self.notice = Some(Notice::Say("The request changed. Read it again."));
                    }
                }
                _ => {
                    self.leave_request();
                    self.notice = Some(Notice::Say(
                        "The request you were answering is no longer waiting.",
                    ));
                }
            }
        }
        self.view = view;
        effect
    }

    pub fn result(&mut self, result: CommandResult) {
        let Some(command) = self.outbox.settle(&result) else {
            return;
        };
        let Outcome::Rejected(why) = result.outcome else {
            return;
        };
        if let Command::Submit { text } = &command
            && self.draft.is_empty()
        {
            self.draft = text.clone();
        }
        self.notice = Some(match (why, command.request()) {
            (Rejection::AlreadyResolved, Some(id)) => Notice::Lost(id.clone()),
            (why, _) => Notice::Rejected(why),
        });
    }

    pub fn paste(&mut self, text: &str) {
        // Pasted text is only ever text: it cannot select or confirm.
        match &self.focus {
            None => self.draft.push_str(text),
            Some(_) if self.typing_answer() => self.answer.push_str(text),
            Some(_) => self.notice = Some(Notice::Say("Paste ignored while choosing.")),
        }
    }

    fn typing_answer(&self) -> bool {
        self.focus
            .as_ref()
            .and_then(|id| self.view.request(id))
            .is_some_and(|r| r.free_text && self.selected == Some(r.options.len()))
    }

    fn leave_request(&mut self) {
        self.focus = None;
        self.selected = None;
        self.answer.clear();
        self.presented = None;
        self.scroll.top = None;
    }

    fn next_request(&mut self) {
        let pending: Vec<Id> = self.view.pending().map(|r| r.id.clone()).collect();
        let next = match &self.focus {
            None => pending.first(),
            Some(id) => pending
                .iter()
                .position(|p| p == id)
                .and_then(|i| pending.get(i + 1)),
        }
        .cloned();
        self.leave_request();
        self.focus = next;
        self.notice = None;
    }

    fn send(&mut self, command: Command) -> Effect {
        Effect {
            send: vec![self.outbox.send(command)],
            detach: false,
        }
    }

    pub fn key(&mut self, key: Key, now: Instant) -> Effect {
        match key {
            Key::Detach => {
                return Effect {
                    detach: true,
                    ..Effect::default()
                };
            }
            Key::Interrupt => {
                if self.actions().contains(&Action::Interrupt) {
                    return self.send(Command::Interrupt);
                }
                // Nothing left to interrupt: leave, and the session goes on.
                return Effect {
                    detach: true,
                    ..Effect::default()
                };
            }
            Key::Tab => self.next_request(),
            Key::Details => self.details = !self.details,
            Key::PageUp => {
                self.scroll.top = Some(self.scroll.shown.saturating_sub(self.scroll.page.max(1)))
            }
            Key::PageDown => {
                let top = self.scroll.shown + self.scroll.page.max(1);
                self.scroll.top = if top >= self.scroll.last && self.focus.is_none() {
                    None
                } else {
                    Some(top.min(self.scroll.last))
                };
            }
            Key::Esc => {
                self.leave_request();
                self.notice = None;
            }
            _ if self.focus.is_some() => return self.request_key(key, now),
            Key::Char(c) => self.draft.push(c),
            Key::Backspace => {
                self.draft.pop();
            }
            Key::Enter => {
                if self.draft.trim().is_empty() {
                } else if self.actions().contains(&Action::Submit) {
                    let text = std::mem::take(&mut self.draft);
                    self.notice = None;
                    return self.send(Command::Submit { text });
                } else {
                    self.notice = Some(Notice::Say("Sending is off. Your text is kept."));
                }
            }
            Key::Up | Key::Down => {}
        }
        Effect::default()
    }

    fn request_key(&mut self, key: Key, now: Instant) -> Effect {
        let Some(request) = self
            .focus
            .as_ref()
            .and_then(|id| self.view.request(id))
            .cloned()
        else {
            self.leave_request();
            return Effect::default();
        };
        let choices = request.options.len() + usize::from(request.free_text);
        let typing = self.typing_answer();
        match key {
            Key::Char(c) if typing => self.answer.push(c),
            Key::Backspace if typing => {
                self.answer.pop();
            }
            Key::Char(c) => {
                if let Some(n) = c.to_digit(10).map(|n| n as usize)
                    && (1..=choices).contains(&n)
                {
                    self.selected = Some(n - 1);
                    self.notice = None;
                }
            }
            Key::Up if choices > 0 => {
                self.selected = Some(self.selected.map_or(choices - 1, |s| s.saturating_sub(1)))
            }
            Key::Down if choices > 0 => {
                self.selected = Some(self.selected.map_or(0, |s| (s + 1).min(choices - 1)))
            }
            Key::Enter => return self.confirm(&request, now),
            _ => {}
        }
        Effect::default()
    }

    fn confirm(&mut self, request: &Request, now: Instant) -> Effect {
        let Some(selected) = self.selected else {
            self.notice = Some(Notice::Say("Choose a number first."));
            return Effect::default();
        };
        let waited = |since: Instant, min| now.saturating_duration_since(since) >= min;
        let shown = self.presented.as_ref().filter(|p| {
            p.request == request.id
                && p.revision == request.revision
                && waited(p.since, REQUEST_DWELL)
                && p.selected
                    .is_some_and(|(s, at)| s == selected && waited(at, SELECTION_DWELL))
        });
        let Some(shown) = shown else {
            self.notice = Some(Notice::Say("Not sent. Check the choice, then press Enter."));
            return Effect::default();
        };
        if shown.seen.len() < shown.rows {
            self.notice = Some(Notice::Say(
                "Not sent. Read the whole request first (PageUp/PageDown).",
            ));
            return Effect::default();
        }
        let command = match request.options.get(selected) {
            Some(option) => Command::Decide {
                request: request.id.clone(),
                revision: request.revision,
                option: option.id.clone(),
            },
            None if self.answer.trim().is_empty() => return Effect::default(),
            None => Command::AnswerText {
                request: request.id.clone(),
                revision: request.revision,
                text: self.answer.clone(),
            },
        };
        let allowed = self.actions().iter().any(|a| match (a, &command) {
            (
                Action::Decide {
                    request, option, ..
                },
                Command::Decide {
                    request: r,
                    option: o,
                    ..
                },
            ) => request == r && option == o,
            (Action::AnswerText { request, .. }, Command::AnswerText { request: r, .. }) => {
                request == r
            }
            _ => false,
        });
        if !allowed {
            self.notice = Some(Notice::Say("Not sent. Answering is off."));
            return Effect::default();
        }
        self.leave_request();
        self.notice = None;
        self.send(command)
    }

    fn notice_rows(&self, page: Page, out: &mut Vec<Row>) {
        let say = |out: &mut Vec<Row>, text: &str| page.say(out, Style::Alert, text);
        match &self.notice {
            None => {}
            Some(Notice::Say(text)) => say(out, &format!("* {text}")),
            Some(Notice::Lost(id)) => lost_rows(page, &self.view, id, out),
            Some(Notice::Rejected(why)) => rejection_rows(page, why, out),
        }
    }

    /// The pending-request panel, the composer and the key hints.
    fn controls(&self, page: Page) -> Vec<Row> {
        let mut out = Vec::new();
        let pending: Vec<&Request> = self.view.pending().collect();
        let shown = self
            .focus
            .as_ref()
            .and_then(|id| pending.iter().position(|r| &r.id == id))
            .unwrap_or(0);
        let offered = self.actions();
        if let Some(request) = pending.get(shown) {
            let focused = self.focus.as_ref() == Some(&request.id);
            let kind = match request.kind {
                RequestKind::Approval => "approval needed",
                RequestKind::Question => "question",
            };
            page.line(
                &mut out,
                Style::Alert,
                &format!(
                    "== {kind} {}/{} rev {} ‹{}› ==",
                    shown + 1,
                    pending.len(),
                    request.revision,
                    clip(&request.id.shown(), 32)
                ),
            );
            let selected = self.selected.filter(|_| focused);
            for (i, option) in request.options.iter().enumerate() {
                option_rows(page, &mut out, i + 1, &option.label, selected == Some(i));
            }
            let text_at = request.options.len();
            if request.free_text {
                let style = if selected == Some(text_at) {
                    Style::Selected
                } else {
                    Style::Chrome
                };
                page.say(
                    &mut out,
                    style,
                    &format!("  [{}] type an answer", text_at + 1),
                );
                if focused && selected == Some(text_at) {
                    page.line(
                        &mut out,
                        Style::Chrome,
                        &format!("  answer> {}_", tail(&self.answer, page.width - 12)),
                    );
                }
            }
            let answerable = offered.iter().any(|a| {
                matches!(a, Action::Decide { request: r, .. } | Action::AnswerText { request: r, .. } if *r == request.id)
            });
            let sent = self
                .outbox
                .pending()
                .iter()
                .any(|e| e.command.request() == Some(&request.id));
            let hint = if sent {
                "Answer sent; waiting for the host."
            } else if !answerable {
                match request.state {
                    RequestState::Pending { answerable }
                        if answerable != Availability::Available =>
                    {
                        why_off_line(answerable)
                    }
                    _ => "Answering is off.",
                }
            } else if !focused {
                "Tab to answer."
            } else if selected.is_none() {
                "Press a number to choose. Esc goes back."
            } else {
                "Enter confirms the marked choice. Esc goes back."
            };
            page.say(&mut out, Style::Chrome, &format!("  {hint}"));
        }
        self.notice_rows(page, &mut out);
        let composer = if self.focus.is_some() {
            "> (answering a request)".to_string()
        } else if offered.contains(&Action::Submit) {
            format!("> {}_", tail(&self.draft, page.width - 4))
        } else if self.draft.is_empty() {
            "> (sending is off)".to_string()
        } else {
            format!("> (sending is off) {}", tail(&self.draft, page.width - 22))
        };
        page.line(&mut out, Style::Chrome, &composer);
        let leave = if offered.contains(&Action::Interrupt) {
            "Ctrl-C interrupt · Ctrl-Q detach"
        } else {
            "Ctrl-C/Ctrl-Q detach"
        };
        page.line(
            &mut out,
            Style::Chrome,
            &format!("{leave} · Tab answer · Ctrl-O details"),
        );
        out
    }

    /// Lays out the screen and records what the person can now see.
    pub fn frame(&mut self, now: Instant) -> Screen {
        let (cols, height) = self.size;
        let page = Page::new(cols, Measure::Normal);
        let mut head = Vec::new();
        let link = match self.view.link {
            Link::Connected => "connected",
            Link::Disconnected => "disconnected",
            Link::Revoked => "revoked",
        };
        let turn = match self.view.turn {
            Turn::Idle => "idle",
            Turn::Running => "turn running",
        };
        page.line(
            &mut head,
            Style::Chrome,
            &format!(
                "zrig · {link} · {turn} · cursor {} · {}",
                self.view.cursor,
                format_args!("‹{}›", clip(&self.view.session.shown(), 32))
            ),
        );
        head.extend(banners(page, &self.view));
        let controls = self.controls(page);

        if cols < MIN_WIDTH || height < head.len() + controls.len() + MIN_TRANSCRIPT {
            self.presented = None;
            let small = Page::new(MIN_WIDTH, Measure::Normal);
            let mut rows = Vec::new();
            small.say(&mut rows, Style::Alert, "Terminal too small.");
            small.say(&mut rows, Style::Chrome, "Enlarge it to go on.");
            rows.truncate(height);
            return Screen {
                rows,
                too_small: true,
            };
        }

        let room = height - head.len() - controls.len();
        let (body, focused) = transcript(page, &self.view, self.details, self.focus.as_ref());
        let last = body.len().saturating_sub(room);
        let top = match (self.scroll.top, &focused) {
            (Some(top), _) => top.min(last),
            // Start at the request's first row if it would otherwise be cut.
            (None, Some(block)) => last.min(block.start),
            (None, None) => last,
        };
        self.scroll.shown = top;
        self.scroll.last = last;
        self.scroll.page = room.saturating_sub(1);

        let id = self.focus.clone();
        match (id.and_then(|id| self.view.request(&id)), &focused) {
            (Some(request), Some(block)) => {
                let same = self.presented.as_ref().is_some_and(|p| {
                    p.request == request.id
                        && p.revision == request.revision
                        && p.rows == block.len()
                });
                if !same {
                    self.presented = Some(Presented {
                        request: request.id.clone(),
                        revision: request.revision,
                        since: now,
                        selected: None,
                        seen: HashSet::new(),
                        rows: block.len(),
                    });
                }
                if let Some(p) = &mut self.presented {
                    if p.selected.map(|(s, _)| s) != self.selected {
                        p.selected = self.selected.map(|s| (s, now));
                    }
                    let visible = block.start.max(top)..block.end.min(top + room);
                    p.seen.extend(visible.map(|row| row - block.start));
                }
            }
            _ => self.presented = None,
        }

        let mut rows = head;
        let end = body.len().min(top + room);
        rows.extend_from_slice(&body[top..end]);
        rows.extend((end - top..room).map(|_| Row {
            style: Style::Chrome,
            text: String::new(),
        }));
        rows.extend(controls);
        Screen {
            rows,
            too_small: false,
        }
    }
}

fn why_off_line(availability: Availability) -> &'static str {
    match availability {
        Availability::Available => "",
        Availability::NotNow => "Answering is off: not possible now.",
        Availability::Unsupported => "Answering is off: not supported by this provider.",
        Availability::UnknownEvent => "Answering is off: an unreadable event may have changed it.",
    }
}

/// The end of a draft on one row, with nothing in it left invisible.
fn tail(draft: &str, max: usize) -> String {
    let shown = Untrusted::new(draft.replace('\n', "⏎")).inline();
    let mut from = shown.len();
    for (i, _) in shown.char_indices().rev() {
        if width(&shown[i..], Measure::Cautious) > max {
            break;
        }
        from = i;
    }
    shown[from..].to_string()
}

/// Our answer lost the race; show the one that was committed.
pub(crate) fn lost_rows(page: Page, view: &View, id: &Id, out: &mut Vec<Row>) {
    page.say(
        out,
        Style::Alert,
        "* Your answer was not applied: another came first.",
    );
    if let Some(Request {
        state: RequestState::Decided { answer, actor, .. },
        ..
    }) = view.request(id)
    {
        page.line(
            out,
            Style::Alert,
            &format!("  {} answered:", actor.quoted(32)),
        );
        page.quote(out, "  ", &answer.lines(), true);
    }
}

pub(crate) fn rejection_rows(page: Page, why: &Rejection, out: &mut Vec<Row>) {
    let mut say = |text: &str| page.say(out, Style::Alert, text);
    match why {
        Rejection::AlreadyResolved => say("* Rejected: already resolved."),
        Rejection::StaleRevision => say("* Rejected: the request had changed."),
        Rejection::Revoked => say("* Rejected: access was removed."),
        Rejection::Unsupported => say("* Rejected: not supported."),
        Rejection::Other(reason) => {
            say("* Rejected by the host:");
            page.quote(out, "  ", &reason.lines(), true);
        }
    }
}
