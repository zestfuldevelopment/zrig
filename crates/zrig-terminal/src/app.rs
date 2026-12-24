//! Interactive state: scroll, focus, drafts and what has been chosen but not
//! sent. Session state is core's, held by the [`Client`].

use std::collections::{BTreeSet, HashSet, VecDeque};
use std::io;
use std::ops::Range;
use std::time::{Duration, Instant};

use zrig_core::Sync;
use zrig_core::proto::*;

use crate::choices::in_order;
use crate::client::{Client, Note, Reaction, newest};
use crate::input::{self, Input};
use crate::layout::{
    Can, Here, MIN_WIDTH, Page, Row, Spot, Style, actor_name, answer_rows, banners, effect_words,
    identity, interrupt_word, option_rows, pending, place, reason_words, status_line, transcript,
};
use crate::text::{self, Measure, width};
use crate::usage;

/// A request must have been on screen this long before an answer is taken, so
/// keys typed or pasted before the person could read it decide nothing.
pub const REQUEST_DWELL: Duration = Duration::from_millis(500);
/// The same, for the highlighted choice.
pub const SELECTION_DWELL: Duration = Duration::from_millis(100);
/// A line at the foot is in sight this long, at least, before it goes by itself.
const NOTE_DWELL: Duration = Duration::from_secs(5);

const MIN_TRANSCRIPT: usize = 3;

pub(crate) const RETRY: &str = "Could not send. It will be retried on reconnect.";
pub(crate) const NEVER: &str = "Too large to send; nothing happened.";
const LOST: &str = "Your answer was not applied: another came first.";
const LOST_EARLIER: &str = "Before the session was loaded again, your answer was not applied: \
                            another came first.";
const ENDED: &str = "The request you were answering is no longer waiting.";
const LOADING: &str = "The session is still loading, so it is not known whether a turn is running. \
                       Ctrl-Q leaves; a running turn goes on.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Char(char),
    Enter,
    /// A line end in what is being typed. It sends and confirms nothing.
    NewLine,
    Left,
    Right,
    Home,
    Tab,
    Esc,
    Backspace,
    Up,
    Down,
    PageUp,
    PageDown,
    End,
    Interrupt,
    Detach,
    Details,
}

#[derive(Debug, Default)]
pub struct Effect {
    pub send: Vec<ClientFrame>,
    pub detach: bool,
    /// Leaving a stopped session, somebody wants to go on to starting it again.
    pub start_again: bool,
}

#[derive(Clone, Debug)]
enum Notice {
    Say(&'static str),
    /// A message was not sent. The reason shown is the one that holds now.
    NotSent,
    /// The request in focus ended, and the conversation says how.
    Ended(Stay),
    /// `Ctrl-C` did not leave because this turn runs. Said while it does, in the
    /// words that hold now.
    TurnRuns(TurnId),
    /// `Ctrl-C` did not leave because the session is loading. Said while it is.
    Loading,
}

/// Decides when a line at the foot goes without the person doing anything: it
/// has been in sight for [`NOTE_DWELL`], and something newer has appeared. Only a
/// line whose news the conversation also holds may go that way.
#[derive(Clone, Copy, Debug)]
struct Stay {
    /// The sequence of the newest tool, request or message that the line is not
    /// older than.
    after: u64,
    /// Since when it has been on every screen painted.
    since: Option<Instant>,
}

impl Stay {
    fn after(after: u64) -> Self {
        Self { after, since: None }
    }

    /// Takes a screen painted at `at` with the line on it.
    fn over(&mut self, at: Instant, newest: u64) -> bool {
        let since = *self.since.get_or_insert(at);
        newest > self.after && at.saturating_duration_since(since) >= NOTE_DWELL
    }
}

/// Whether a line about a command is still at the foot.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Foot {
    Shown,
    /// It went by itself, so it is still written out on leaving.
    Left,
    /// The person moved on from it.
    Dismissed,
}

/// What became of a command, as the person is told.
struct Told {
    note: Note,
    /// When it was first painted.
    painted: Option<Instant>,
    stay: Stay,
    foot: Foot,
    /// The session has been loaded again since. No request or step is now known
    /// to be the one the note is about, whatever its name or number.
    earlier: bool,
}

/// Whether the conversation shows how this request ended.
fn ended(state: &State, id: &RequestId) -> bool {
    state.requests.iter().any(|r| {
        r.id == *id
            && match r.status {
                RequestStatus::Pending => false,
                RequestStatus::Decided => r.decision.is_some(),
                RequestStatus::Withdrawn => true,
            }
    })
}

/// Whether the conversation holds what this note says.
fn held_by_conversation(state: &State, note: &Note, earlier: bool) -> bool {
    match note {
        // An earlier one is in the conversation as a line of its own.
        Note::Lost(id) => earlier || ended(state, id),
        Note::Rejected(_) | Note::Refused(..) => true,
        // It asks for something to be checked.
        Note::Unknown(_) => false,
    }
}

/// What has been picked so far for the focused request.
#[derive(Default)]
struct Picking {
    /// Which of a request's questions is being answered.
    step: usize,
    selected: BTreeSet<usize>,
    /// Where the arrows are.
    at: Option<usize>,
    typed: Input,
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
    /// The row of the conversation at which the request starts.
    at: usize,
    /// The row that was jumped to as the first not seen, marked until a choice is.
    unread: Option<usize>,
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
    /// Where the terminal's cursor goes, as column and row: inside what is being typed.
    /// At its end the row draws a cursor of its own.
    pub cursor: Option<(usize, usize)>,
}

pub struct App {
    client: Client,
    here: Here,
    size: (usize, usize),
    focus: Option<RequestId>,
    picking: Picking,
    draft: Input,
    /// Messages that were not sent while another draft was being written.
    kept: VecDeque<String>,
    details: bool,
    scroll: Scroll,
    notice: Option<Notice>,
    /// What became of commands, one note each. A note leaves the foot when the
    /// person moves on, if they have had time to see it, or by its [`Stay`].
    /// The conversation goes on saying it, unless the outcome is unknown.
    told: Vec<Told>,
    /// Which of them are in the screen being written.
    laid_told: Vec<usize>,
    /// Whether the notice is in it.
    laid_notice: bool,
    /// When the key being taken was typed.
    typed_at: Option<Instant>,
    presented: Option<Presented>,
    /// Waiting requests in the screen being written, if it shows current state.
    laid_waiting: Option<Vec<RequestId>>,
    /// The ones a person has had on screen.
    on_screen: Vec<RequestId>,
    /// One of those stopped waiting without an answer from here. Keys meant
    /// for it may still arrive, so none is taken as a message until Esc.
    held: bool,
    /// The turn that `Ctrl-C` asked from here to stop.
    stopped: Option<TurnId>,
    /// The session is being loaded again, and the state is not current yet.
    reloading: bool,
    /// What was shown when that began is no longer at hand: it was emptied for
    /// a replay, or replaced.
    old_gone: bool,
    /// The state has been current at least once. Before that, nothing has been
    /// shown that a reload could take back.
    been_live: bool,
    /// Why typing is held back is that the session was loaded again.
    reloaded: bool,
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
        Ask::Approval { .. } => in_order(&request.ask).len(),
        Ask::Question { .. } => {
            question(request, step).map_or(0, |q| q.options.len() + usize::from(q.free_text))
        }
    }
}

impl App {
    /// With what the caller knows about where the view is.
    pub fn here(mut self, here: Here) -> Self {
        self.here = here;
        self
    }

    pub fn new(client: Client, size: (u16, u16)) -> Self {
        Self {
            client,
            here: Here::default(),
            size: (size.0.into(), size.1.into()),
            focus: None,
            picking: Picking::default(),
            draft: Input::default(),
            kept: VecDeque::new(),
            details: false,
            scroll: Scroll::default(),
            notice: None,
            told: Vec::new(),
            laid_told: Vec::new(),
            laid_notice: false,
            typed_at: None,
            presented: None,
            laid_waiting: None,
            on_screen: Vec::new(),
            held: false,
            stopped: None,
            reloading: false,
            old_gone: false,
            been_live: false,
            reloaded: false,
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
        self.draft.text()
    }

    pub fn resize(&mut self, width: u16, height: u16) {
        self.size = (width.into(), height.into());
        self.scroll.top = None;
        // What was painted at the old size may never have been visible.
        self.presented = None;
    }

    pub fn receive(&mut self, frame: HostFrame) -> Effect {
        let shown = self.focused().map(|r| (r.revision, r.digest.clone()));
        let others: Vec<RequestId> = self
            .on_screen
            .iter()
            .filter(|id| !self.client.awaiting_decision(id))
            .cloned()
            .collect();
        let at = self.client.cursor().cloned();
        let reaction = self.client.receive(frame);
        let began = reaction.unconfirmed && !self.reloading;
        if began && (self.been_live || self.focus.is_some()) {
            self.begin_reload();
        }
        // The state is another one once it stands elsewhere.
        self.old_gone |= self.reloading && self.client.cursor() != at.as_ref();
        let waiting = self.answerable();
        // A reload has decided about typing at its beginning.
        let gone = |id| !waiting.contains(id) && !self.given_up(id);
        if !self.reloading && others.iter().any(gone) {
            self.held = true;
        }
        self.on_screen.retain(|id| waiting.contains(id));
        let effect = self.react(reaction);
        self.check_focus(shown);
        let sync = self.client.sync();
        let live = *sync == Sync::Live;
        // After any other close the host is reached again, and the reload goes
        // on. After a final one no state is to come.
        let over = matches!(sync, Sync::Closed { reason } if reason.is_final());
        self.been_live |= live;
        if self.reloading && (live || over) {
            self.end_reload(live);
        }
        if matches!(self.notice, Some(Notice::Loading)) && !self.turn_unknown() {
            self.notice = None;
        }
        effect
    }

    /// Whether a request stopped waiting because of what the person did: they pressed
    /// `Ctrl-C` here on its turn, and had not begun to answer it. No key of theirs is then
    /// still on its way to it.
    fn given_up(&self, id: &RequestId) -> bool {
        let begun = !self.picking.selected.is_empty()
            || !self.picking.typed.is_empty()
            || !self.picking.answers.is_empty();
        let answering = self.focus.as_ref() == Some(id) && begun;
        let request = self.client.state().requests.iter().find(|r| r.id == *id);
        request.is_some_and(|r| {
            r.turn.is_some()
                && r.turn == self.stopped
                && r.reason == Some(WithdrawReason::Interrupted)
        }) && !answering
    }

    /// Whether the session is being loaded, for the first time or again, over a
    /// connection that is there. What is at hand then does not say whether a
    /// turn runs.
    fn loading(&self) -> bool {
        (self.reloading || !self.been_live) && !matches!(self.client.sync(), Sync::Closed { .. })
    }

    /// What is at hand does not say whether a turn runs: the session is loading,
    /// or the view is catching up and the last state heard had none running.
    fn turn_unknown(&self) -> bool {
        let behind = matches!(self.client.sync(), Sync::CatchingUp { .. });
        self.loading() || (behind && self.client.running_turn().is_none())
    }

    /// The host did not confirm where this view was, so nothing from before
    /// counts (RIG-AUTH-003, RIG-EVT-005). The open request is closed, no note
    /// names a request or a step any more, and typing is held back if a request
    /// was open or a message begun. Until the state is current, nothing more is
    /// decided, and nothing typed is taken.
    fn begin_reload(&mut self) {
        self.reloading = true;
        if self.focus.is_some() || !self.draft.is_empty() {
            self.held = true;
            self.reloaded = true;
        }
        // A notice about what was shown goes with it.
        if self.focus.is_some() || matches!(self.notice, Some(Notice::Ended(_))) {
            self.notice = None;
        }
        self.leave_request();
    }

    /// The state is current, or none is to come. What was said before is from
    /// before only if what it was said of is gone (RIG-EVT-005).
    fn end_reload(&mut self, live: bool) {
        let gone = live || self.old_gone;
        (self.reloading, self.old_gone) = (false, false);
        // Nothing can be sent once the session is closed for good.
        if !live {
            (self.held, self.reloaded) = (false, false);
        }
        let newest = newest(self.client.state());
        for told in &mut self.told {
            // It comes back to the screen, so it has not been read yet.
            (told.painted, told.stay.since) = (None, None);
            if gone {
                told.earlier = true;
                // After all that the state holds, naming none of it.
                told.stay.after = newest;
            }
        }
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
            for (note, sent) in reaction.notes {
                // The news of a command is older than whatever came after it was
                // sent, also if it arrives later than those steps.
                let after = sent.unwrap_or_else(|| newest(self.client.state()));
                self.told.push(Told {
                    earlier: false,
                    note,
                    painted: None,
                    stay: Stay::after(after),
                    foot: Foot::Shown,
                });
            }
        }
        Effect {
            send: reaction.send,
            ..Effect::default()
        }
    }

    /// A message that was not sent goes back to its author, without touching
    /// what they are writing now.
    fn give_back(&mut self, text: String) {
        if self.draft.is_empty() {
            self.draft = text.into();
        } else {
            self.kept.push_back(text);
        }
    }

    fn focused(&self) -> Option<&Request> {
        let id = self.focus.as_ref()?;
        self.client.state().requests.iter().find(|r| r.id == *id)
    }

    fn check_focus(&mut self, shown: Option<(u64, String)>) {
        if self.focus.is_none() {
            return;
        }
        match self.focused() {
            Some(r) if r.status == RequestStatus::Pending => {
                let shown = shown.as_ref().map(|(revision, digest)| (*revision, digest));
                if Some((r.revision, &r.digest)) != shown {
                    self.picking = Picking::default();
                    self.presented = None;
                    self.notice = Some(Notice::Say("The request changed. Read it again."));
                }
            }
            _ => {
                let state = self.client.state();
                let shows = self.focus.as_ref().is_some_and(|id| ended(state, id));
                let newest = newest(state);
                self.leave_request();
                // A note about our own command says more than this would, and
                // so does the line shown while typing is held back.
                if self.held {
                    self.notice = None;
                } else if !self.told.iter().any(|told| told.foot == Foot::Shown) {
                    self.notice = Some(if shows {
                        Notice::Ended(Stay::after(newest))
                    } else {
                        Notice::Say(ENDED)
                    });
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
        if self.reloading || self.client.is_stopped() {
            return;
        }
        // A terminal hands pasted line ends over as carriage returns.
        let text = &text.replace("\r\n", "\n").replace('\r', "\n");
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

    /// The request that `Tab` goes to.
    fn after_focus(&self) -> Option<RequestId> {
        let waiting = pending(self.client.state());
        let next = match &self.focus {
            None => waiting.first(),
            Some(id) => waiting
                .iter()
                .position(|p| p.id == *id)
                .and_then(|i| waiting.get(i + 1)),
        };
        next.map(|r| r.id.clone())
    }

    fn next_request(&mut self) {
        let next = self.after_focus();
        self.leave_request();
        // Going to another request shows that the change was seen.
        self.held &= next.is_none();
        self.reloaded &= self.held;
        self.focus = next;
        self.move_on();
    }

    fn sending(frame: Option<ClientFrame>) -> Effect {
        Effect {
            send: frame.into_iter().collect(),
            ..Effect::default()
        }
    }

    pub fn key(&mut self, key: Key, now: Instant) -> Effect {
        // While the session is loaded again, what is typed was meant for what
        // stood there before. Only the keys that leave are taken.
        if self.reloading && !matches!(key, Key::Detach | Key::Interrupt) {
            return Effect::default();
        }
        self.typed_at = Some(now);
        if self.client.is_stopped() {
            // There is nothing to type, to answer or to interrupt.
            match key {
                Key::Detach | Key::Interrupt | Key::Enter => {
                    return Effect {
                        detach: true,
                        start_again: matches!(key, Key::Enter),
                        ..Effect::default()
                    };
                }
                Key::Details | Key::PageUp | Key::PageDown | Key::End => {}
                _ => return Effect::default(),
            }
        }
        match key {
            Key::Detach => {
                return Effect {
                    detach: true,
                    ..Effect::default()
                };
            }
            Key::Interrupt => {
                if let Some(frame) = self.client.interrupt() {
                    if let ClientFrame::Command(command) = &frame
                        && let CommandBody::Interrupt(interrupt) = &command.body
                    {
                        self.stopped = Some(interrupt.turn.clone());
                    }
                    return Self::sending(Some(frame));
                }
                // While a turn runs, or may, this key never leaves: a view that
                // closed would look like a turn that stopped.
                if self.turn_unknown() {
                    self.notice = Some(Notice::Loading);
                } else if let Some(turn) = self.client.running_turn() {
                    self.notice = Some(Notice::TurnRuns(turn.id.clone()));
                } else {
                    return Effect {
                        detach: true,
                        ..Effect::default()
                    };
                }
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
            // In what is being typed, while there is some.
            Key::End if self.focus.is_none() && !self.draft.is_empty() => self.draft.end(),
            Key::End if self.typing() && !self.picking.typed.is_empty() => self.picking.typed.end(),
            // Or to the newest, also past a request in focus.
            Key::End => self.scroll.top = self.focus.is_some().then_some(usize::MAX),
            Key::Esc => {
                self.leave_request();
                self.held = false;
                self.reloaded = false;
                self.move_on();
            }
            _ if self.focus.is_some() => return self.request_key(key, now),
            Key::Char(_) | Key::Enter | Key::NewLine if self.shut().is_some() => {
                self.notice = Some(Notice::NotSent);
            }
            Key::Char(c) => self.draft.push(c),
            Key::NewLine => self.draft.push('\n'),
            Key::Backspace => self.draft.backspace(),
            Key::Left => self.draft.left(),
            Key::Right => self.draft.right(),
            Key::Home => self.draft.home(),
            Key::Enter => {
                if self.draft.text().trim().is_empty() {
                    // Brought back only when asked, and not sent by this key.
                    if let Some(text) = self.kept.pop_front() {
                        self.draft = text.into();
                    }
                } else if self.client.offered().contains(&Action::Submit) {
                    let text = self.draft.take();
                    // What was just sent, and the answer to it, are at the end.
                    self.scroll.top = None;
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
            Key::NewLine if typing => self.picking.typed.push('\n'),
            Key::Backspace if typing => self.picking.typed.backspace(),
            Key::Left if typing => self.picking.typed.left(),
            Key::Right if typing => self.picking.typed.right(),
            Key::Home if typing => self.picking.typed.home(),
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
        if let Some(unread) = (0..shown.rows).find(|row| !shown.seen.contains(row)) {
            // Go there. The mark comes off the choice, so that `Enter` alone never leads
            // on to a confirmation.
            self.scroll.top = Some(shown.at + unread);
            self.picking.selected.clear();
            if let Some(presented) = &mut self.presented {
                presented.unread = Some(unread);
            }
            return self.refuse(
                "Not sent. Read the whole request first: the marked row is the first you have \
                 not seen.",
            );
        }
        // Counted from the last row to appear, so a key queued while that page
        // was still being written does not pass.
        if !waited(shown.read_at, REQUEST_DWELL) {
            return self.refuse("Not sent. Check the choice, then press Enter.");
        }
        let (revision, digest) = (shown.revision, shown.digest.clone());

        let answer = match &request.ask {
            Ask::Approval { .. } => {
                let options = in_order(&request.ask);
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
                        None if self.picking.typed.text().trim().is_empty() => {
                            return self.refuse("Type the answer first.");
                        }
                        None => values.push(self.picking.typed.text().to_string()),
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

    /// The person has done something. What they were told can go, if the key
    /// came long enough after it was painted: the same wait as for an answer.
    fn move_on(&mut self) {
        self.notice = None;
        let typed = self.typed_at;
        for told in &mut self.told {
            let seen = typed.zip(told.painted);
            let seen = seen.is_some_and(|(typed, painted)| {
                typed.saturating_duration_since(painted) >= REQUEST_DWELL
            });
            if seen && told.foot == Foot::Shown {
                told.foot = Foot::Dismissed;
            }
        }
    }

    /// What to write once the screen is gone: what the person was still being
    /// told or had not moved on from, and what nobody will learn now.
    pub fn leaving(&mut self) -> Vec<String> {
        let mut heard = Reaction::default();
        self.client.hear(&mut heard);
        let unsettled = self.client.unsettled();
        let unknown = unsettled.map(|c| Note::Unknown(c.body.clone()));
        let heard = heard.notes.into_iter().map(|(note, _)| note);
        let still: Vec<Note> = heard.chain(unknown).collect();
        let page = Page::new(self.size.0, Measure::Normal);
        let mut rows = Vec::new();
        let told = self.told.iter().filter(|t| t.foot != Foot::Dismissed);
        // Left in the middle of a reload, the old state may be gone already.
        let told = told.map(|t| (&t.note, t.earlier || self.old_gone));
        for (note, earlier) in told.chain(still.iter().map(|note| (note, self.old_gone))) {
            note_rows(page, &self.client, note, earlier, &mut rows);
        }
        usage::at_the_end(page, &self.client, &mut rows);
        rows.into_iter()
            .map(|r| text::scrub(&r.text).into_owned())
            .collect()
    }

    /// The lines about commands that fit in `most` rows, and which notes they
    /// are. Unknown outcomes come first, and the newest of each kind first.
    /// The rest are counted, and shown once these have gone.
    fn told_rows(&self, page: Page, most: usize) -> (Vec<Row>, Vec<usize>) {
        let shown = |&i: &usize| !self.reloading && self.told[i].foot == Foot::Shown;
        let mut order: Vec<usize> = (0..self.told.len()).rev().filter(shown).collect();
        order.sort_by_key(|&i| !matches!(self.told[i].note, Note::Unknown(_)));
        let (mut rows, mut laid) = (Vec::new(), Vec::new());
        for &i in &order {
            let mut block = Vec::new();
            let told = &self.told[i];
            note_rows(page, &self.client, &told.note, told.earlier, &mut block);
            let count_line = usize::from(laid.len() + 1 < order.len());
            let space = most.saturating_sub(rows.len() + count_line);
            if block.len() > space {
                // The first is cut short and not left out.
                if !laid.is_empty() || space == 0 {
                    break;
                }
                block.truncate(space);
            }
            rows.extend(block);
            laid.push(i);
        }
        let left = order.len() - laid.len();
        if left > 0 && most > 0 {
            let words = if laid.is_empty() {
                format!("* Commands to hear about: {left}. Enlarge the window.")
            } else {
                format!("* And {left} more: press Esc to see them.")
            };
            page.line(&mut rows, Style::Alert, &words);
        }
        (rows, laid)
    }

    /// What to say when `Ctrl-C` did not leave, while that turn still runs.
    fn turn_runs_words(&self, of: &TurnId) -> Option<&'static str> {
        let turn = self.client.running_turn().filter(|turn| turn.id == *of)?;
        if *self.client.sync() != Sync::Live {
            return Some(
                "* Nothing was sent. The turn was running when last heard. Ctrl-Q leaves this \
                 view.",
            );
        }
        let asked = !turn.interrupts.is_empty()
            || self
                .client
                .unsettled()
                .any(|c| matches!(&c.body, CommandBody::Interrupt(i) if i.turn == turn.id));
        let offered = self.client.offered();
        let offered = offered
            .iter()
            .any(|a| matches!(a, Action::Interrupt { .. }));
        Some(if asked || offered {
            "* The turn is still running. Ctrl-Q leaves while it goes on."
        } else {
            "* Nothing was sent: no interrupt is offered. The turn is still running, and \
             Ctrl-Q leaves while it goes on."
        })
    }

    fn notice_rows(&self, page: Page, out: &mut Vec<Row>) {
        match &self.notice {
            None => {}
            Some(Notice::Say(words)) => page.say(out, Style::Alert, &format!("* {words}")),
            Some(Notice::Ended(_)) => page.say(out, Style::Alert, &format!("* {ENDED}")),
            Some(Notice::TurnRuns(turn)) => {
                if let Some(words) = self.turn_runs_words(turn) {
                    page.say(out, Style::Alert, words);
                }
            }
            Some(Notice::Loading) => {
                if self.turn_unknown() {
                    page.say(out, Style::Alert, &format!("* {LOADING}"));
                }
            }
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
    /// Whether nobody has sent anything in this session yet.
    fn nothing_said(&self) -> bool {
        let state = self.client.state();
        let by_a_person = |item: &Item| item.kind == ItemKind::UserMessage;
        state.turns.is_empty() && !state.items.iter().any(by_a_person)
    }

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

    /// What the conversation keeps of the lines about our commands: each one,
    /// unless it is at the foot of this screen with nothing after it, where a
    /// second copy would read as a second event. So no redraw has a line in
    /// neither place.
    fn record_rows(&self, page: Page) -> Vec<(Spot, Vec<Row>)> {
        let state = self.client.state();
        let newest = newest(state);
        let mut kept = Vec::new();
        for (i, told) in self.told.iter().enumerate() {
            let at_foot = self.laid_told.contains(&i) && newest <= told.stay.after;
            if self.reloading || at_foot {
                continue;
            }
            let mut rows = Vec::new();
            let spot = match &told.note {
                // Its question shows the answer that counted. A new history
                // need not hold the question.
                Note::Lost(id) if !told.earlier && state.requests.iter().any(|r| r.id == *id) => {
                    page.say(&mut rows, Style::Alert, &format!("  {LOST}"));
                    Spot::Request(id.clone())
                }
                Note::Lost(_) | Note::Rejected(_) | Note::Refused(..) => {
                    note_rows(page, &self.client, &told.note, told.earlier, &mut rows);
                    Spot::After(told.stay.after)
                }
                Note::Unknown(_) => continue,
            };
            kept.push((spot, rows));
        }
        kept
    }

    /// The pending-request panel, the composer and the key hints.
    ///
    /// Also says where in it the lines about commands belong.
    fn controls(&self, page: Page) -> (Vec<Row>, usize) {
        let mut out = Vec::new();
        if self.client.is_stopped() {
            for words in [
                "> (stopped: Enter goes on to starting it again)",
                "Enter start again · Ctrl-C/Ctrl-Q leave · Ctrl-O details",
            ] {
                page.line(&mut out, Style::Chrome, words);
            }
            return (out, 0);
        }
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
                if *self.client.sync() == Sync::Live {
                    "Answer sent; waiting for the host.".to_string()
                } else {
                    "Answer sent; the host had not replied.".to_string()
                }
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
            let words = if self.reloaded {
                "* The session was loaded again. Press Esc before you type."
            } else {
                "* A request stopped waiting. Press Esc before you type."
            };
            page.say(&mut out, Style::Alert, words);
        }
        let notes_at = out.len();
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
            let end = if self.draft.at_end() { "_" } else { "" };
            let how = if self.draft.is_empty() && self.nothing_said() {
                "  Type a message, Enter sends. Ctrl-J: new line."
            } else {
                ""
            };
            format!("> {}{end}{how}", self.draft.shown(page.width - 4))
        } else if self.draft.is_empty() {
            format!("> ({})", self.why_not_send())
        } else {
            // The draft stays in sight, whatever the reason takes.
            let why = format!("> (not yet: {}) ", self.why_not_send());
            let room = page.width.saturating_sub(width(&why, Measure::Cautious));
            format!("{why}{}", self.draft.shown(room.max(8)))
        };
        page.line(&mut out, Style::Chrome, &composer);
        let leave = if actions
            .iter()
            .any(|a| matches!(a, Action::Interrupt { .. }))
        {
            let interrupt = interrupt_word(self.client.state());
            format!("Ctrl-C {interrupt} · Ctrl-Q leave")
        } else if self.turn_unknown() || self.client.running_turn().is_some() {
            "Ctrl-Q leave".to_string()
        } else {
            "Ctrl-C/Ctrl-Q leave".to_string()
        };
        // Offered only where it leads somewhere.
        let tab = if self.after_focus().is_some() {
            " · Tab answer"
        } else {
            ""
        };
        // A key that no longer fits goes to a row of its own, so that none is cut off.
        let mut keys: Vec<String> = Vec::new();
        for key in format!("{leave}{tab} · Ctrl-O details").split(" · ") {
            let longer = keys.last().map(|row| format!("{row} · {key}"));
            match longer.filter(|row| width(row, Measure::Cautious) <= page.width) {
                Some(row) => *keys.last_mut().expect("there is a row") = row,
                None => keys.push(key.to_owned()),
            }
        }
        // `Alt-Enter` does not get through every terminal, so the key that always does is
        // named wherever a line can be typed.
        let typing = self.typing()
            || (self.focus.is_none() && self.shut().is_none() && actions.contains(&Action::Submit));
        if let Some(row) = keys.last_mut().filter(|_| typing) {
            let longer = format!("{row} · Ctrl-J new line");
            if width(&longer, Measure::Cautious) <= page.width {
                *row = longer;
            }
        }
        for row in &keys {
            page.line(&mut out, Style::Chrome, row);
        }
        (out, notes_at)
    }

    /// The numbered choices of the request in the panel.
    fn choice_rows(&self, page: Page, request: &Request, focused: bool, out: &mut Vec<Row>) {
        let step = if focused { self.picking.step } else { 0 };
        let marked = |n| focused && self.picking.selected.contains(&n);
        match &request.ask {
            Ask::Approval { .. } => {
                for (i, option) in in_order(&request.ask).into_iter().enumerate() {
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
                        let typed = &self.picking.typed;
                        let end = if typed.at_end() { "_" } else { "" };
                        let shown = typed.shown(page.width - 12);
                        page.line(out, Style::Chrome, &format!("  answer> {shown}{end}"));
                    }
                }
            }
        }
    }

    /// Lays out the screen and records what it holds. Say when it has been
    /// painted with [`App::painted`]; until then it counts as unread.
    pub fn frame(&mut self) -> Screen {
        self.laid_waiting = None;
        self.laid_told.clear();
        self.laid_notice = false;
        let (cols, height) = self.size;
        let page = Page::new(cols, Measure::Normal);
        let state = self.client.state();
        // Before anything arrives there is no state to warn about.
        let sync = (!self.client.connecting()).then(|| self.client.sync());
        let mut head = status_line(
            page,
            state,
            sync,
            self.client.cursor(),
            self.client.session(),
            self.details,
            self.client.is_stopped(),
        );
        if let Some(sync) = sync {
            let can = Can::of(&self.client, "Ctrl-C tries again.");
            head.extend(banners(page, &self.here, state, sync, can));
        }
        let (mut controls, notes_at) = self.controls(page);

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
                cursor: None,
            };
        }

        // Lines about commands take a quarter of the screen at most, and never
        // what the request and the input need.
        let spare = height - head.len() - controls.len() - MIN_TRANSCRIPT;
        let (lines, laid) = self.told_rows(page, spare.min((height / 4).max(3)));
        controls.splice(notes_at..notes_at, lines);
        self.laid_told = laid;
        self.laid_notice = true;
        let mut room = height - head.len() - controls.len();
        let kept = self.record_rows(page);
        let focus = self.focus.as_ref();
        let (body, focused) =
            transcript(page, &self.client, self.details, focus, &kept, &self.here);
        let chosen = self.scroll.top;
        // Where the transcript starts when it has `room` rows.
        let view = |room: usize| {
            let last = body.len().saturating_sub(room);
            let top = match (chosen, &focused) {
                (Some(top), _) => top.min(last),
                // Start at the request's first row if it would otherwise be cut.
                (None, Some(block)) => last.min(block.start),
                (None, None) => last,
            };
            (top, last)
        };
        let request = self
            .focus
            .as_ref()
            .and_then(|id| state.requests.iter().find(|r| r.id == *id));
        let (mut top, mut last) = view(room);
        // Whatever goes on below says so, a card before `Enter` has to.
        // The line takes a row of the transcript, so that no row counts as read
        // under it.
        let cut = request.is_some() && focused.as_ref().is_some_and(|b| b.end > top + room);
        if cut || top < last {
            let words = if cut || !self.draft.is_empty() {
                "* More below: PageDown."
            } else {
                "* More below: PageDown, or End for the newest."
            };
            let mut more = Vec::new();
            page.line(&mut more, Style::Alert, words);
            room = room.saturating_sub(more.len());
            (top, last) = view(room);
            controls.splice(0..0, more);
        }
        self.scroll.shown = top;
        self.scroll.last = last;
        self.scroll.page = room.saturating_sub(1);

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
                        at: block.start,
                        unread: None,
                    });
                }
                if let Some(p) = &mut self.presented {
                    p.at = block.start;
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
        let mut rows = head;
        let end = body.len().min(top + room);
        let start = rows.len();
        rows.extend_from_slice(&body[top..end]);
        let unread = self
            .presented
            .as_ref()
            .filter(|_| self.picking.selected.is_empty())
            .and_then(|p| p.unread.map(|row| p.at + row));
        if let Some(at) = unread.filter(|at| (top..end).contains(at)) {
            rows[start + at - top].style = Style::Selected;
        }
        rows.extend((end - top..room).map(|_| Row {
            style: Style::Chrome,
            text: String::new(),
        }));
        rows.extend(controls);
        let cursor = take_cursor(&mut rows, page.measure);
        Screen {
            rows,
            height,
            too_small: false,
            cursor,
        }
    }

    /// The last frame was written out at `at`. Time spent writing it is not
    /// time the person had to read it.
    pub fn painted(&mut self, at: Instant) {
        let state = self.client.state();
        let newest = newest(state);
        let laid = std::mem::take(&mut self.laid_told);
        for (i, told) in self.told.iter_mut().enumerate() {
            if !laid.contains(&i) {
                told.stay.since = None;
                continue;
            }
            told.painted.get_or_insert(at);
            // Gone from the next screen, not from the one just written.
            let held = held_by_conversation(state, &told.note, told.earlier);
            let over = told.stay.over(at, newest) && held;
            if over && told.foot == Foot::Shown {
                told.foot = Foot::Left;
            }
        }
        let laid = std::mem::take(&mut self.laid_notice);
        if let Some(Notice::Ended(stay)) = &mut self.notice {
            if !laid {
                stay.since = None;
            } else if stay.over(at, newest) {
                self.notice = None;
            }
        }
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
/// `earlier` is whether the history has changed since the note was made.
pub(crate) fn note_rows(
    page: Page,
    client: &Client,
    note: &Note,
    earlier: bool,
    out: &mut Vec<Row>,
) {
    match note {
        // The question it was about is not one that can be looked up now.
        Note::Lost(_) if earlier => page.say(out, Style::Alert, &format!("* {LOST_EARLIER}")),
        Note::Lost(id) => {
            page.say(out, Style::Alert, &format!("* {LOST}"));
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
            named_rows(page, out, "* Refused, nothing happened:", command);
            let words = format!("  Reason: {}.", reason_words(reason));
            page.say(out, Style::Alert, &words);
        }
        Note::Unknown(command) => {
            named_rows(page, out, "* Unknown outcome:", command);
            page.say(out, Style::Alert, "  Check before you do it again.");
        }
    }
}

/// Which command a note is about. No IDs: they mean nothing to a person. A
/// quoted message stays on one row, so that no part of it can pass for a line
/// of ours.
fn named_rows(page: Page, out: &mut Vec<Row>, outcome: &str, command: &CommandBody) {
    let what = match command {
        CommandBody::Submit(submit) => {
            let ours = format!("{outcome} your message");
            let marks = width(&ours, Measure::Cautious) + width(" ‹….›", Measure::Cautious);
            let room = page.width.saturating_sub(marks);
            if room >= 8 {
                let quoted = text::quoted_in(&submit.text, room.min(32), page.measure);
                page.line(out, Style::Alert, &format!("{ours} {quoted}."));
            } else {
                page.say(out, Style::Alert, &format!("{ours}."));
                let room = page.width.saturating_sub(8);
                let quoted = text::quoted_in(&submit.text, room, page.measure);
                page.line(out, Style::Alert, &format!("  {quoted}"));
            }
            return;
        }
        CommandBody::Decide(_) => "your answer to a request",
        CommandBody::Interrupt(_) => "your interrupt",
        CommandBody::Other(_) => "a command",
    };
    page.say(out, Style::Alert, &format!("{outcome} {what}."));
}

/// Takes the mark of the cursor out of the rows, and says where it was.
fn take_cursor(rows: &mut [Row], measure: Measure) -> Option<(usize, usize)> {
    let (y, row) = rows
        .iter_mut()
        .enumerate()
        .rev()
        .find(|(_, row)| row.text.contains(input::CURSOR))?;
    let at = row.text.find(input::CURSOR)?;
    row.text.remove(at);
    Some((width(&row.text[..at], measure), y))
}
