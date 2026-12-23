//! Interactive state: scroll, focus, drafts and what has been chosen but not
//! sent. Session state is core's, held by the [`Client`].

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::io;
use std::ops::Range;
use std::time::{Duration, Instant};

use zrig_core::proto::*;
use zrig_core::{Sync, offered};

use crate::client::{Client, Note, Reaction};
use crate::layout::{
    MIN_WIDTH, Page, Row, Style, actor_name, answer_rows, banners, effect_words, identity,
    option_rows, pending, place, reason_words, status_line, transcript,
};
use crate::text::{self, Measure, width};

/// A request must have been on screen this long before an answer is taken, so
/// keys typed or pasted before the person could read it decide nothing.
pub const REQUEST_DWELL: Duration = Duration::from_millis(500);
/// The same, for the highlighted choice.
pub const SELECTION_DWELL: Duration = Duration::from_millis(100);

const MIN_TRANSCRIPT: usize = 3;

pub(crate) const RETRY: &str = "Could not send. It will be retried on reconnect.";
pub(crate) const NEVER: &str = "Too large to send; nothing happened.";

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

#[derive(Debug, Default)]
pub struct Effect {
    pub send: Vec<ClientFrame>,
    pub detach: bool,
}

#[derive(Clone, Debug)]
enum Notice {
    Say(&'static str),
    /// A message was not sent. The reason shown is the one that holds now.
    NotSent,
}

/// What has been picked so far for the focused request.
#[derive(Default)]
struct Picking {
    /// Which of a request's questions is being answered.
    step: usize,
    selected: BTreeSet<usize>,
    /// Where the arrows are.
    at: Option<usize>,
    typed: String,
    answers: Vec<QuestionAnswer>,
}

struct Presented {
    request: RequestId,
    revision: u64,
    digest: String,
    step: usize,
    sandbox: Option<Sandbox>,
    /// The choice drawn as marked, and when that was first painted.
    selected: Option<(BTreeSet<usize>, Option<Instant>)>,
    /// Rows that have been painted.
    seen: HashSet<usize>,
    /// Rows of the latest layout, which count only once it is painted.
    laid_out: Range<usize>,
    /// When the last of the rows not yet seen was painted; `None` until then.
    read_at: Option<Instant>,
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
    /// Rows the terminal has; `rows` may be fewer.
    pub height: usize,
    /// Nothing can be answered on a screen this small.
    pub too_small: bool,
}

pub struct App {
    client: Client,
    size: (usize, usize),
    focus: Option<RequestId>,
    picking: Picking,
    draft: String,
    /// Messages that were not sent while another draft was being written.
    kept: VecDeque<String>,
    details: bool,
    scroll: Scroll,
    notice: Option<Notice>,
    /// What became of commands, one note each. A note goes only after it has
    /// been painted and the person has moved on.
    told: Vec<Note>,
    /// How many of them are in the screen being written.
    laid_told: usize,
    /// How many have been painted.
    painted_told: usize,
    presented: Option<Presented>,
    /// Waiting requests in the screen being written, if it shows current state.
    laid_waiting: Option<Vec<RequestId>>,
    /// The ones a person has had on screen.
    on_screen: Vec<RequestId>,
    /// One of those stopped waiting without an answer from here. Keys meant
    /// for it may still arrive, so none is taken as a message until Esc.
    held: bool,
}

/// The question at `step`, if the request asks questions.
fn question(request: &Request, step: usize) -> Option<&Question> {
    match &request.ask {
        Ask::Question { questions } => questions.get(step),
        Ask::Approval { .. } => None,
    }
}

/// How many numbers can be chosen at this step.
fn choices(request: &Request, step: usize) -> usize {
    match &request.ask {
        Ask::Approval { .. } => offered(&request.ask).len(),
        Ask::Question { .. } => {
            question(request, step).map_or(0, |q| q.options.len() + usize::from(q.free_text))
        }
    }
}

impl App {
    pub fn new(client: Client, size: (u16, u16)) -> Self {
        Self {
            client,
            size: (size.0.into(), size.1.into()),
            focus: None,
            picking: Picking::default(),
            draft: String::new(),
            kept: VecDeque::new(),
            details: false,
            scroll: Scroll::default(),
            notice: None,
            told: Vec::new(),
            laid_told: 0,
            painted_told: 0,
            presented: None,
            laid_waiting: None,
            on_screen: Vec::new(),
            held: false,
        }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// The request being answered.
    pub fn focus(&self) -> Option<&RequestId> {
        self.focus.as_ref()
    }

    pub fn draft(&self) -> &str {
        &self.draft
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = (width.into(), height.into());
        self.scroll.top = None;
        // What was painted at the old size may never have been visible.
        self.presented = None;
    }

    pub fn receive(&mut self, frame: HostFrame) -> Effect {
        let shown = self.focused().map(|r| r.revision);
        let others: Vec<RequestId> = self
            .on_screen
            .iter()
            .filter(|id| !self.client.awaiting_decision(id))
            .cloned()
            .collect();
        let reaction = self.client.receive(frame);
        let waiting = self.answerable();
        if others.iter().any(|id| !waiting.contains(id)) {
            self.held = true;
        }
        self.on_screen.retain(|id| waiting.contains(id));
        let effect = self.react(reaction);
        self.check_focus(shown);
        effect
    }

    /// Asks again for what was lost, and says so: the new attach ends the gap
    /// before the screen is drawn. Call it after [`App::receive`].
    pub fn recover(&mut self) -> Effect {
        let words = match self.client.sync() {
            Sync::Gap { .. } => "Events were lost on the way, so they were asked for again.",
            Sync::Resync { .. } => "The state could not be continued, so it was asked for again.",
            _ => return Effect::default(),
        };
        self.notice = Some(Notice::Say(words));
        Self::sending(self.client.recover())
    }

    /// The connection dropped.
    pub fn disconnected(&mut self) {
        self.client.disconnected();
    }

    /// The host sent a frame that could not be read.
    pub fn unreadable(&mut self) {
        self.client.unreadable();
    }

    /// A frame could not be handed over.
    pub fn send_failed(&mut self, frame: &ClientFrame, error: &io::Error) {
        let words = match self.client.unsent(frame, error) {
            None => RETRY,
            Some(returned) => {
                if let Some(text) = returned {
                    self.give_back(text);
                }
                NEVER
            }
        };
        self.notice = Some(Notice::Say(words));
    }

    fn react(&mut self, reaction: Reaction) -> Effect {
        for text in reaction.returned {
            self.give_back(text);
        }
        if !reaction.notes.is_empty() {
            self.notice = None;
            self.told.extend(reaction.notes);
        }
        Effect {
            send: reaction.send,
            detach: false,
        }
    }

    /// A message that was not sent goes back to its author, without touching
    /// what they are writing now.
    fn give_back(&mut self, text: String) {
        if self.draft.is_empty() {
            self.draft = text;
        } else {
            self.kept.push_back(text);
        }
    }

    fn focused(&self) -> Option<&Request> {
        let id = self.focus.as_ref()?;
        self.client.state().requests.iter().find(|r| r.id == *id)
    }

    fn check_focus(&mut self, shown: Option<u64>) {
        if self.focus.is_none() {
            return;
        }
        match self.focused() {
            Some(r) if r.status == RequestStatus::Pending => {
                if Some(r.revision) != shown {
                    self.picking = Picking::default();
                    self.presented = None;
                    self.notice = Some(Notice::Say("The request changed. Read it again."));
                }
            }
            _ => {
                self.leave_request();
                // A note about our own command says more than this would, and
                // so does the line shown while typing is held back.
                if self.held {
                    self.notice = None;
                } else if self.told.is_empty() {
                    self.notice = Some(Notice::Say(
                        "The request you were answering is no longer waiting.",
                    ));
                }
            }
        }
    }

    /// Requests that wait, could be answered and have no answer on its way
    /// from here.
    fn answerable(&self) -> Vec<RequestId> {
        pending(self.client.state())
            .into_iter()
            .filter(|r| self.client.unanswerable(r).is_none())
            .filter(|r| !self.client.awaiting_decision(&r.id))
            .map(|r| r.id.clone())
            .collect()
    }

    /// Why nothing typed may go into a message now. A key pressed to answer a
    /// request must never be sent as one.
    fn shut(&self) -> Option<&'static str> {
        if self.held {
            Some("press Esc to type a message")
        } else if !self.answerable().is_empty() {
            Some("press Tab to answer the request first")
        } else {
            None
        }
    }

    pub fn paste(&mut self, text: &str) {
        // Pasted text is only ever text: it cannot select or confirm.
        match &self.focus {
            None if self.shut().is_some() => self.notice = Some(Notice::NotSent),
            None => self.draft.push_str(text),
            Some(_) if self.typing() => self.picking.typed.push_str(text),
            Some(_) => self.notice = Some(Notice::Say("Paste ignored while choosing.")),
        }
    }

    /// Whether keys go into a typed answer.
    fn typing(&self) -> bool {
        self.focused()
            .and_then(|r| question(r, self.picking.step))
            .is_some_and(|q| q.free_text && self.picking.selected.contains(&q.options.len()))
    }

    fn leave_request(&mut self) {
        self.focus = None;
        self.picking = Picking::default();
        self.presented = None;
        self.scroll.top = None;
    }

    fn next_request(&mut self) {
        let waiting: Vec<RequestId> = pending(self.client.state())
            .iter()
            .map(|r| r.id.clone())
            .collect();
        let next = match &self.focus {
            None => waiting.first(),
            Some(id) => waiting
                .iter()
                .position(|p| p == id)
                .and_then(|i| waiting.get(i + 1)),
        }
        .cloned();
        self.leave_request();
        // Going to another request shows that the change was seen.
        self.held &= next.is_none();
        self.focus = next;
        self.move_on();
    }

    fn sending(frame: Option<ClientFrame>) -> Effect {
        Effect {
            send: frame.into_iter().collect(),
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
                return match self.client.interrupt() {
                    Some(frame) => Self::sending(Some(frame)),
                    // Nothing to interrupt: leave, and the session goes on.
                    None => Effect {
                        detach: true,
                        ..Effect::default()
                    },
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
                self.held = false;
                self.move_on();
            }
            _ if self.focus.is_some() => return self.request_key(key, now),
            Key::Char(_) | Key::Enter if self.shut().is_some() => {
                self.notice = Some(Notice::NotSent);
            }
            Key::Char(c) => self.draft.push(c),
            Key::Backspace => {
                self.draft.pop();
            }
            Key::Enter => {
                if self.draft.trim().is_empty() {
                    // Brought back only when asked, and not sent by this key.
                    if let Some(text) = self.kept.pop_front() {
                        self.draft = text;
                    }
                } else if self.client.offered().contains(&Action::Submit) {
                    let text = std::mem::take(&mut self.draft);
                    self.move_on();
                    return Self::sending(self.client.submit(text));
                } else {
                    self.notice = Some(Notice::NotSent);
                }
            }
            Key::Up | Key::Down => {}
        }
        Effect::default()
    }

    /// Marks or unmarks a number. One answer unless the question takes several.
    fn choose(&mut self, n: usize, multiple: bool) {
        if !multiple {
            self.picking.selected.clear();
            self.picking.selected.insert(n);
        } else if !self.picking.selected.remove(&n) {
            self.picking.selected.insert(n);
        }
        self.picking.at = Some(n);
        self.move_on();
    }

    fn request_key(&mut self, key: Key, now: Instant) -> Effect {
        let Some(request) = self.focused().cloned() else {
            self.leave_request();
            return Effect::default();
        };
        let step = self.picking.step;
        let count = choices(&request, step);
        let multiple = question(&request, step).is_some_and(|q| q.multiple);
        let typing = self.typing();
        match key {
            Key::Char(c) if typing => self.picking.typed.push(c),
            Key::Backspace if typing => {
                self.picking.typed.pop();
            }
            Key::Char(' ') if multiple => {
                if let Some(at) = self.picking.at {
                    self.choose(at, true);
                }
            }
            Key::Char(c) => {
                if let Some(n) = c.to_digit(10).map(|n| n as usize)
                    && (1..=count).contains(&n)
                {
                    self.choose(n - 1, multiple);
                }
            }
            Key::Up | Key::Down if count > 0 => {
                let next = match (self.picking.at, key) {
                    (None, Key::Up) => count - 1,
                    (None, _) => 0,
                    (Some(at), Key::Up) => at.saturating_sub(1),
                    (Some(at), _) => (at + 1).min(count - 1),
                };
                if multiple {
                    self.picking.at = Some(next);
                } else {
                    self.choose(next, false);
                }
            }
            Key::Enter => return self.confirm(&request, now),
            _ => {}
        }
        Effect::default()
    }

    fn refuse(&mut self, words: &'static str) -> Effect {
        self.notice = Some(Notice::Say(words));
        Effect::default()
    }

    fn confirm(&mut self, request: &Request, now: Instant) -> Effect {
        if self.picking.selected.is_empty() {
            return self.refuse("Choose a number first.");
        }
        let waited = |since: Option<Instant>, min| {
            since
                .and_then(|since| now.checked_duration_since(since))
                .is_some_and(|waited| waited >= min)
        };
        // Frames may have arrived since the last paint.
        let sandbox = self
            .client
            .state()
            .run
            .as_ref()
            .and_then(|r| r.sandbox.clone());
        let shown = self.presented.as_ref().filter(|p| {
            p.request == request.id
                && p.revision == request.revision
                && p.digest == request.digest
                && p.sandbox == sandbox
                && p.step == self.picking.step
                && p.selected.as_ref().is_some_and(|(s, at)| {
                    *s == self.picking.selected && waited(*at, SELECTION_DWELL)
                })
        });
        let Some(shown) = shown else {
            return self.refuse("Not sent. Check the choice, then press Enter.");
        };
        if shown.seen.len() < shown.rows {
            return self.refuse("Not sent. Read the whole request first (PageUp/PageDown).");
        }
        // Counted from the last row to appear, so a key queued while that page
        // was still being written does not pass.
        if !waited(shown.read_at, REQUEST_DWELL) {
            return self.refuse("Not sent. Check the choice, then press Enter.");
        }
        let (revision, digest) = (shown.revision, shown.digest.clone());

        let answer = match &request.ask {
            Ask::Approval { .. } => {
                let options = offered(&request.ask);
                let chosen = self.picking.selected.iter().next();
                let Some(option) = chosen.and_then(|&n| options.get(n)) else {
                    return self.refuse("Choose a number first.");
                };
                Answer::Option {
                    option: option.id.clone(),
                }
            }
            Ask::Question { questions } => {
                let Some(asked) = questions.get(self.picking.step) else {
                    return Effect::default();
                };
                let mut values = Vec::new();
                for &n in &self.picking.selected {
                    match asked.options.get(n) {
                        Some(option) => values.push(option.clone()),
                        None if self.picking.typed.trim().is_empty() => {
                            return self.refuse("Type the answer first.");
                        }
                        None => values.push(self.picking.typed.clone()),
                    }
                }
                let answered = QuestionAnswer {
                    question: asked.id.clone(),
                    values,
                };
                if self.picking.step + 1 < questions.len() {
                    // The next question has to be shown before it is answered.
                    self.picking.answers.push(answered);
                    self.picking.step += 1;
                    self.picking.selected.clear();
                    self.picking.at = None;
                    self.picking.typed.clear();
                    self.presented = None;
                    self.move_on();
                    return Effect::default();
                }
                let mut answers = self.picking.answers.clone();
                answers.push(answered);
                Answer::Answers { answers }
            }
        };
        let frame = self
            .client
            .decide(request.id.clone(), revision, digest, answer);
        if frame.is_none() {
            return self.refuse("Not sent. Answering is off.");
        }
        self.leave_request();
        self.move_on();
        Self::sending(frame)
    }

    fn move_on(&mut self) {
        self.notice = None;
        self.told.drain(..std::mem::take(&mut self.painted_told));
        self.laid_told = 0;
    }

    /// What to write once the screen is gone: what became of commands and was
    /// never painted, and what nobody will learn now.
    pub fn leaving(&mut self) -> Vec<String> {
        let mut heard = Reaction::default();
        self.client.hear(&mut heard);
        self.told.extend(heard.notes);
        let unsettled = self.client.unsettled();
        let unknown: Vec<Note> = unsettled.map(|c| Note::Unknown(c.body.clone())).collect();
        let page = Page::new(self.size.0, Measure::Normal);
        let mut rows = Vec::new();
        for note in self.told[self.painted_told..].iter().chain(&unknown) {
            note_rows(page, &self.client, note, &mut rows);
        }
        rows.into_iter()
            .map(|r| text::scrub(&r.text).into_owned())
            .collect()
    }

    fn notice_rows(&self, page: Page, out: &mut Vec<Row>) {
        for note in &self.told {
            note_rows(page, &self.client, note, out);
        }
        match &self.notice {
            None => {}
            Some(Notice::Say(words)) => page.say(out, Style::Alert, &format!("* {words}")),
            Some(Notice::NotSent) => {
                // While held, the line above has said it already.
                let can = self.shut().is_none() && self.client.offered().contains(&Action::Submit);
                if !self.held && !can {
                    let why = self.why_not_send();
                    let words = format!("* Not sent: {why}.");
                    page.say(out, Style::Alert, &words);
                }
            }
        }
    }

    /// What stands between the person and sending, and what to do about it.
    fn why_not_send(&self) -> String {
        if self.client.connecting() {
            return "waiting for the host".into();
        }
        // Tab is offered as the way on only while an answer can be given.
        let decide = |a: &Action| matches!(a, Action::Decide { .. });
        if let Some(why) = self.shut()
            && (self.held || self.client.offered().iter().any(decide))
        {
            return why.into();
        }
        let blocked = self.client.controls().blocked;
        let reason = blocked.iter().find(|b| b.action == Action::Submit);
        match reason.map(|b| &b.reason) {
            Some(Reason::Busy) => "wait until this has finished".into(),
            Some(Reason::NotReady) => "the provider is not ready".into(),
            Some(reason) => reason_words(reason),
            None if self.shut().is_some() => "a request is waiting".into(),
            None => "sending is off".into(),
        }
    }

    /// The pending-request panel, the composer and the key hints.
    fn controls(&self, page: Page) -> Vec<Row> {
        let mut out = Vec::new();
        let state = self.client.state();
        let waiting = pending(state);
        let shown = self
            .focus
            .as_ref()
            .and_then(|id| waiting.iter().position(|r| r.id == *id))
            .unwrap_or(0);
        let actions = self.client.offered();
        let blocked = self.client.controls().blocked;
        if let Some(request) = waiting.get(shown) {
            let focused = self.focus.as_ref() == Some(&request.id);
            let kind = match request.ask {
                Ask::Approval { .. } => "approval",
                Ask::Question { .. } => "question",
            };
            let mut known = place(state, &request.id);
            if self.details {
                known.push_str(&identity(request));
            }
            page.line(
                &mut out,
                Style::Alert,
                &format!("== your answer to the {kind}{known} =="),
            );
            let unanswerable = self.client.unanswerable(request);
            if unanswerable.is_none() {
                self.choice_rows(page, request, focused, &mut out);
            }

            let decidable = actions
                .iter()
                .any(|a| matches!(a, Action::Decide { request: r, .. } if *r == request.id));
            let why = blocked.iter().find_map(|b| match &b.action {
                Action::Decide { request: r, .. } if *r == request.id => Some(&b.reason),
                _ => None,
            });
            let hint = if self.client.awaiting_decision(&request.id) {
                "Answer sent; waiting for the host.".to_string()
            } else if !decidable {
                match unanswerable.as_ref().or(why) {
                    Some(reason) => format!("Answering is off: {}.", reason_words(reason)),
                    None => "Answering is off.".to_string(),
                }
            } else if !focused {
                "Press Tab to answer.".to_string()
            } else if self.picking.selected.is_empty() {
                "Press a number to choose. Esc goes back.".to_string()
            } else {
                "Enter confirms the marked choice. Esc goes back.".to_string()
            };
            page.say(&mut out, Style::Chrome, &format!("  {hint}"));
        }
        if self.held && self.focus.is_none() {
            let words = "* A request stopped waiting. Press Esc before you type.";
            page.say(&mut out, Style::Alert, words);
        }
        self.notice_rows(page, &mut out);
        if !self.kept.is_empty() {
            let count = self.kept.len();
            let words =
                format!("* Unsent messages kept: {count}. Enter on an empty line returns one.");
            page.say(&mut out, Style::Alert, &words);
        }

        let composer = if self.focus.is_some() {
            "> (answering; Esc goes back)".to_string()
        } else if actions.contains(&Action::Submit) && self.shut().is_none() {
            format!("> {}_", tail(&self.draft, page.width - 4))
        } else if self.draft.is_empty() {
            format!("> ({})", self.why_not_send())
        } else {
            // The draft stays in sight, whatever the reason takes.
            let why = format!("> (not yet: {}) ", self.why_not_send());
            let room = page.width.saturating_sub(width(&why, Measure::Cautious));
            format!("{why}{}", tail(&self.draft, room.max(8)))
        };
        page.line(&mut out, Style::Chrome, &composer);
        let leave = if actions
            .iter()
            .any(|a| matches!(a, Action::Interrupt { .. }))
        {
            "Ctrl-C interrupt · Ctrl-Q leave"
        } else {
            "Ctrl-C/Ctrl-Q leave"
        };
        page.line(
            &mut out,
            Style::Chrome,
            &format!("{leave} · Tab answer · Ctrl-O details"),
        );
        out
    }

    /// The numbered choices of the request in the panel.
    fn choice_rows(&self, page: Page, request: &Request, focused: bool, out: &mut Vec<Row>) {
        let step = if focused { self.picking.step } else { 0 };
        let marked = |n| focused && self.picking.selected.contains(&n);
        match &request.ask {
            Ask::Approval { .. } => {
                for (i, option) in offered(&request.ask).into_iter().enumerate() {
                    let ours = effect_words(option);
                    option_rows(page, out, i + 1, &ours, &option.label, marked(i));
                }
            }
            Ask::Question { questions } => {
                let Some(asked) = questions.get(step) else {
                    return;
                };
                if questions.len() > 1 {
                    page.say(
                        out,
                        Style::Chrome,
                        &format!("  for question {} of {}:", step + 1, questions.len()),
                    );
                }
                for (i, option) in asked.options.iter().enumerate() {
                    option_rows(page, out, i + 1, "", option, marked(i));
                }
                let typed_at = asked.options.len();
                if asked.free_text {
                    let style = if marked(typed_at) {
                        Style::Selected
                    } else {
                        Style::Chrome
                    };
                    page.say(out, style, &format!("  [{}] type an answer", typed_at + 1));
                    if marked(typed_at) {
                        page.line(
                            out,
                            Style::Chrome,
                            &format!("  answer> {}_", tail(&self.picking.typed, page.width - 12)),
                        );
                    }
                }
            }
        }
    }

    /// Lays out the screen and records what it holds. Say when it has been
    /// painted with [`App::painted`]; until then it counts as unread.
    pub fn frame(&mut self) -> Screen {
        self.laid_waiting = None;
        self.laid_told = 0;
        let (cols, height) = self.size;
        let page = Page::new(cols, Measure::Normal);
        let state = self.client.state();
        // Before anything arrives there is no state to warn about.
        let sync = (!self.client.connecting()).then(|| self.client.sync());
        let mut head = vec![status_line(
            page,
            state,
            sync,
            self.client.cursor(),
            self.client.session(),
            self.details,
        )];
        if let Some(sync) = sync {
            head.extend(banners(page, state, sync));
        }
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
                height,
                too_small: true,
            };
        }

        let room = height - head.len() - controls.len();
        let (body, focused) = transcript(page, &self.client, self.details, self.focus.as_ref());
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

        let request = self
            .focus
            .as_ref()
            .and_then(|id| state.requests.iter().find(|r| r.id == *id));
        match (request, &focused) {
            (Some(request), Some(block)) => {
                let step = self.picking.step;
                let sandbox = state.run.as_ref().and_then(|r| r.sandbox.clone());
                let same = self.presented.as_ref().is_some_and(|p| {
                    p.request == request.id
                        && p.revision == request.revision
                        && p.digest == request.digest
                        && p.step == step
                        && p.sandbox == sandbox
                        && p.rows == block.len()
                });
                if !same {
                    self.presented = Some(Presented {
                        request: request.id.clone(),
                        revision: request.revision,
                        digest: request.digest.clone(),
                        step,
                        sandbox,
                        selected: None,
                        seen: HashSet::new(),
                        laid_out: 0..0,
                        read_at: None,
                        rows: block.len(),
                    });
                }
                if let Some(p) = &mut self.presented {
                    if p.selected.as_ref().map(|(s, _)| s) != Some(&self.picking.selected) {
                        p.selected = Some((self.picking.selected.clone(), None));
                    }
                    let visible = block.start.max(top)..block.end.min(top + room);
                    p.laid_out = visible.start.saturating_sub(block.start)
                        ..visible.end.saturating_sub(block.start);
                }
            }
            _ => self.presented = None,
        }

        if *self.client.sync() == Sync::Live {
            self.laid_waiting = Some(self.answerable());
        }
        self.laid_told = self.told.len();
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
            height,
            too_small: false,
        }
    }

    /// The last frame was written out at `at`. Time spent writing it is not
    /// time the person had to read it.
    pub fn painted(&mut self, at: Instant) {
        self.painted_told = self.painted_told.max(self.laid_told);
        if let Some(waiting) = self.laid_waiting.take() {
            self.on_screen = waiting;
        }
        if let Some(p) = &mut self.presented {
            p.seen.extend(p.laid_out.clone());
            if p.seen.len() >= p.rows {
                p.read_at.get_or_insert(at);
            }
            if let Some((_, since)) = &mut p.selected {
                since.get_or_insert(at);
            }
        }
    }
}

/// Says what happened to a command.
pub(crate) fn note_rows(page: Page, client: &Client, note: &Note, out: &mut Vec<Row>) {
    match note {
        Note::Lost(id) => {
            page.say(
                out,
                Style::Alert,
                "* Your answer was not applied: another came first.",
            );
            let state = client.state();
            if let Some(request) = state.requests.iter().find(|r| r.id == *id)
                && let Some(decision) = &request.decision
            {
                let by = actor_name(state, client.actor(), &decision.by);
                page.line(out, Style::Alert, &format!("  {by} answered:"));
                answer_rows(page, out, request, &decision.answer);
            }
        }
        Note::Rejected(reason) => {
            let words = format!("* Rejected: {}.", reason_words(reason));
            page.line(out, Style::Alert, &words);
        }
        Note::Refused(command, reason) => {
            let (what, why) = (named(command), reason_words(reason));
            let words = format!("* Refused, nothing happened: {what}. Reason: {why}.");
            page.say(out, Style::Alert, &words);
        }
        Note::Unknown(command) => {
            let what = named(command);
            let words = format!("* Unknown outcome: {what}. Check before you do it again.");
            page.say(out, Style::Alert, &words);
        }
    }
}

/// Which command a line is about, in words. No IDs: they mean nothing to a
/// person.
fn named(command: &CommandBody) -> String {
    match command {
        CommandBody::Submit(submit) => {
            format!("your message {}", text::quoted(&submit.text, 32))
        }
        CommandBody::Decide(_) => "your answer to a request".to_string(),
        CommandBody::Interrupt(_) => "your interrupt".to_string(),
        CommandBody::Other(_) => "a command".to_string(),
    }
}

/// The end of a draft on one row, with nothing in it left invisible.
fn tail(draft: &str, max: usize) -> String {
    let shown = text::inline(&draft.replace('\n', "⏎"));
    let mut from = shown.len();
    for (i, _) in shown.char_indices().rev() {
        if width(&shown[i..], Measure::Cautious) > max {
            break;
        }
        from = i;
    }
    shown[from..].to_string()
}
