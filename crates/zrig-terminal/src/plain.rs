//! Append-only output for pipes, files and screen readers, and the typed lines
//! that answer it. No escape sequences are written and nothing is redrawn.

use std::collections::{HashMap, HashSet};
use std::io;
use std::time::Instant;

use zrig_core::Sync;
use zrig_core::proto::*;

use crate::app::{NEVER, REQUEST_DWELL, RETRY, note_rows};
use crate::choices::in_order;
use crate::client::{Client, Note, Reaction};
use crate::layout::{
    CUT_OFF_HERE, Can, Chance, Entry, Here, Page, Row, Style, effect_words, folder,
    fresh_start_rows, interrupt_word, item_heading, left_open, message_dispatch, mode_rows,
    operation_rows, option_rows, pending, reason_words, receipt_words, request_rows,
    resolution_rows, short_answer, state_banners, text_status, timeline, tool_name, tool_status,
    turn_rows, unanswered_rows, unknown_sandbox, unknown_sandbox_rows, unsupported_rows, was_open,
};
use crate::text::{self, Measure};
use crate::usage;

pub const HELP: &str = "commands: say <text> · answer <request> <choices> [; <choices>] · \
text <request> <answer> · interrupt · detach";

/// What a typed line asked for.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    Send(ClientFrame),
    Detach,
    /// Nothing to send; these rows explain why.
    Reply(Vec<String>),
}

#[derive(Default)]
struct Printed {
    rows: Vec<String>,
    /// What the rows were built from, to skip items that have not changed.
    built_from: Option<(usize, Option<ItemOutcome>, bool)>,
    dispatch: Option<&'static str>,
}

/// A request as last printed. Its number is what the person types; a new
/// revision gets a new number, so a line cannot apply to text it did not name.
struct Listed {
    number: u64,
    revision: u64,
    digest: String,
    /// Whether it was printed with a warning about the sandbox.
    sandbox: Option<Sandbox>,
    /// When this revision had been written out; `None` until then.
    since: Option<Instant>,
    status: RequestStatus,
    receipt: &'static str,
    /// To be printed again, with a word on why: the session was loaded again.
    stale: bool,
}

/// The lines about an ended turn, as they were said.
struct EndSaid {
    turn: TurnId,
    /// Them without what hangs on the moment, so that only news is said again.
    rows: Vec<Row>,
    /// Whether they asked for the message again.
    asked: bool,
}

pub struct Plain {
    here: Here,
    page: Page,
    client: Client,
    items: HashMap<ItemId, Printed>,
    requests: HashMap<RequestId, Listed>,
    listed: u64,
    /// The item whose rows were printed last, so a switch gets a new header.
    last_item: Option<ItemId>,
    banners: Vec<Row>,
    /// Whether those warn of something that can get over.
    warned: bool,
    said_unknown_sandbox: bool,
    /// What was last said of a turn that is over.
    ended: Option<EndSaid>,
    /// Where the conversation last said that the provider began anew.
    fresh_start: Option<u64>,
    /// The folder that was said last.
    folder: Option<String>,
    unsupported: HashSet<(String, bool)>,
    offered: String,
    /// The state has been current at least once.
    been_live: bool,
    /// The last state shown was not current.
    behind: bool,
    said_loading: bool,
    /// The session is being loaded again after requests were printed, and the
    /// state is not current yet. No request is printed until it is.
    reloading: bool,
}

fn texts(rows: Vec<Row>) -> Vec<String> {
    rows.into_iter()
        .map(|r| text::scrub(&r.text).into_owned())
        .collect()
}

impl Plain {
    /// With what the caller knows about where the view is.
    pub fn here(mut self, here: Here) -> Self {
        self.here = here;
        self
    }

    pub fn new(client: Client, width: u16) -> Self {
        Self {
            here: Here::default(),
            page: Page::new(width.into(), Measure::Cautious),
            client,
            items: HashMap::new(),
            requests: HashMap::new(),
            listed: 0,
            last_item: None,
            banners: Vec::new(),
            warned: false,
            said_unknown_sandbox: false,
            ended: None,
            fresh_start: None,
            folder: None,
            unsupported: HashSet::new(),
            offered: String::new(),
            been_live: false,
            behind: false,
            said_loading: false,
            reloading: false,
        }
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// The first rows of a run.
    pub fn greeting(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.page.line(
            &mut out,
            Style::Chrome,
            &format!(
                "zrig · session {}",
                text::quoted(self.client.session().as_str(), 48)
            ),
        );
        if !self.client.is_stopped() {
            self.page.say(&mut out, Style::Chrome, HELP);
        }
        texts(out)
    }

    /// All of a stopped session. There is no more to come.
    pub fn stored(&mut self) -> Vec<String> {
        let mut rows = Vec::new();
        usage::at_the_end(self.page, &self.client, &mut rows);
        let mut out = self.react(Reaction::default()).0;
        out.extend(texts(rows));
        out
    }

    /// Takes a frame from the host: rows to append and frames to send.
    pub fn receive(&mut self, frame: HostFrame) -> (Vec<String>, Vec<ClientFrame>) {
        let reaction = self.client.receive(frame);
        self.reloading |= reaction.unconfirmed && !self.requests.is_empty();
        self.react(reaction)
    }

    /// The rows returned so far were written out at `at`. Until this is said, a
    /// request they print cannot be answered: writing may take any length of
    /// time, and none of it is time to read.
    pub fn shown(&mut self, at: Instant) {
        for listed in self.requests.values_mut() {
            listed.since.get_or_insert(at);
        }
    }

    /// Asks again for what was lost. Call it after [`Plain::receive`], which
    /// has already said what is wrong.
    pub fn recover(&mut self) -> Option<ClientFrame> {
        self.client.recover()
    }

    /// The host sent a frame that could not be read.
    pub fn unreadable(&mut self) -> Vec<String> {
        self.client.unreadable();
        self.react(Reaction::default()).0
    }

    /// The last rows of a run: what is left open behind it.
    pub fn leaving(&mut self) -> Vec<String> {
        let mut heard = Reaction::default();
        self.client.hear(&mut heard);
        let unsettled = self.client.unsettled();
        let unknown = unsettled.map(|c| Note::Unknown(c.body.clone()));
        let heard = heard.notes.into_iter().map(|(note, _)| note);
        let notes: Vec<Note> = heard.chain(unknown).collect();
        let mut rows = Vec::new();
        if !pending(self.client.state()).is_empty() {
            let words = if *self.client.sync() == Sync::Live {
                "* Detached with a request still waiting."
            } else {
                "* Detached with a request that was still waiting."
            };
            self.page.say(&mut rows, Style::Chrome, words);
        }
        for note in &notes {
            note_rows(self.page, &self.client, note, self.reloading, &mut rows);
        }
        usage::at_the_end(self.page, &self.client, &mut rows);
        texts(rows)
    }

    /// The connection dropped.
    pub fn disconnected(&mut self) -> Vec<String> {
        self.client.disconnected();
        self.react(Reaction::default()).0
    }

    /// A frame could not be handed over.
    pub fn send_failed(&mut self, frame: &ClientFrame, error: &io::Error) -> Vec<String> {
        let words = match self.client.unsent(frame, error) {
            None => RETRY,
            Some(_) => NEVER,
        };
        let mut rows = Vec::new();
        self.page
            .say(&mut rows, Style::Alert, &format!("* {words}"));
        self.last_item = None;
        texts(rows)
    }

    /// The lines among the banners that have been said of a turn that is over, and hold
    /// nothing new. Notes what is being said of it for the first time.
    fn said_before(&mut self, can: Can) -> Vec<Row> {
        let live = *self.client.sync() == Sync::Live;
        let state = self.client.state();
        let Some(turn) = state.turns.last().filter(|turn| turn.outcome.is_some()) else {
            return Vec::new();
        };
        let lines = |current, send| {
            let can = Can {
                send,
                again: None,
                ..can
            };
            let mut rows = Vec::new();
            turn_rows(self.page, &mut rows, &self.here, state, current, can);
            rows
        };
        let rows = lines(true, false);
        let said = self.ended.as_ref().is_some_and(|said| {
            said.turn == turn.id && said.rows == rows && (said.asked || !can.send)
        });
        if said {
            return lines(live, can.send);
        }
        // What is said while behind may be said otherwise once current.
        if live {
            self.ended = Some(EndSaid {
                turn: turn.id.clone(),
                rows,
                asked: can.send,
            });
        }
        Vec::new()
    }

    /// Voids every number. A request that waits, or did when it was last
    /// printed, is printed again now; another when there is news of it. One
    /// that is gone is forgotten.
    fn renumber(&mut self) {
        self.ended = None;
        let requests = &self.client.state().requests;
        self.requests
            .retain(|id, _| requests.iter().any(|r| r.id == *id));
        for request in requests {
            if let Some(listed) = self.requests.get_mut(&request.id) {
                let waited = listed.status == RequestStatus::Pending;
                listed.stale = waited || request.status == RequestStatus::Pending;
                listed.number = 0;
            }
        }
    }

    fn react(&mut self, reaction: Reaction) -> (Vec<String>, Vec<ClientFrame>) {
        if self.client.connecting() {
            return (Vec::new(), reaction.send);
        }
        let page = self.page;
        let mut head = Vec::new();
        // What is heard with the frame that ends a reload is from before it.
        let earlier = self.reloading;
        // A request of the same name need not be the same request
        // (RIG-AUTH-003), so no number given out before a reload stays.
        if self.reloading && *self.client.sync() == Sync::Live {
            self.reloading = false;
            self.renumber();
        }
        // While the history first loads, what it passes through is not news.
        self.been_live |= *self.client.sync() == Sync::Live;
        let loading = !self.been_live && matches!(self.client.sync(), Sync::CatchingUp { .. });
        if loading && !self.said_loading {
            self.said_loading = true;
            page.say(
                &mut head,
                Style::Chrome,
                "* Loading the session; actions are off.",
            );
        }
        let mut can = Can::of(&self.client, "`interrupt` tries again.");
        can.says_unknown_sandbox = true;
        let state_now = if loading {
            Vec::new()
        } else {
            state_banners(
                page,
                &self.here,
                self.client.state(),
                self.client.sync(),
                can,
            )
        };
        // Said once, and again if a later run works elsewhere.
        if !loading
            && let Some(at) = folder(self.client.state())
            && self.folder.as_deref() != Some(at)
        {
            self.folder = Some(at.to_owned());
            let room = page.width.saturating_sub(12);
            let at = text::quoted_end(at, room, page.measure);
            page.line(&mut head, Style::Chrome, &format!("* Folder: {at}"));
        }
        if !loading {
            // Warnings about the run stay, so being current again is its own news.
            let behind = *self.client.sync() != Sync::Live;
            let caught_up = self.behind && !behind;
            self.behind = behind;
            let changed = state_now != self.banners;
            // Something was warned of and nothing is now. The mode line stays, also
            // where it is a warning itself.
            let mode = mode_rows(page, self.client.state());
            let warns = state_now
                .iter()
                .any(|row| row.style == Style::Alert && !mode.contains(row));
            if caught_up || (changed && self.warned && !warns) {
                page.say(&mut head, Style::Chrome, "* State is current again.");
            }
            if changed {
                // From the end, where the lines about the turn are.
                let mut news = state_now.clone();
                for row in self.said_before(can).iter().rev() {
                    if let Some(at) = news.iter().rposition(|n| n == row) {
                        news.remove(at);
                    }
                }
                head.append(&mut news);
                self.banners = state_now;
                self.warned = warns;
            }
            // A provider that never says would have this repeated with every banner.
            let unknown = unknown_sandbox(self.client.state());
            if unknown && !self.said_unknown_sandbox && !self.client.is_stopped() {
                unknown_sandbox_rows(page, &mut head);
            }
            self.said_unknown_sandbox = unknown;
        }
        // Once per kind: a flood of one kind must not flood the output.
        for event in &self.client.state().unsupported {
            if self
                .unsupported
                .insert((event.kind.clone(), event.skippable))
            {
                unsupported_rows(page, &mut head, event);
            }
        }
        if !head.is_empty() {
            self.last_item = None;
        }
        let mut out = texts(head);

        let state = self.client.state().clone();
        for entry in timeline(&state) {
            match entry {
                Entry::Item(item) => self.item(&state, item, &mut out),
                Entry::Request(request) if !self.reloading => {
                    self.request(&state, request, &mut out)
                }
                Entry::Request(_) => {}
                Entry::FreshStart(at) => {
                    if self.fresh_start != Some(at) {
                        self.fresh_start = Some(at);
                        let mut rows = Vec::new();
                        fresh_start_rows(page, &mut rows, &state);
                        out.extend(texts(rows));
                        self.last_item = None;
                    }
                }
            }
        }

        let mut notes = Vec::new();
        for (note, _) in &reaction.notes {
            note_rows(page, &self.client, note, earlier, &mut notes);
        }
        if !notes.is_empty() {
            self.last_item = None;
            out.extend(texts(notes));
        }
        if !loading && !self.client.is_stopped() {
            self.offer(&mut out);
        }
        (out, reaction.send)
    }

    /// Rows of an item that can no longer change.
    fn settled(&self, state: &State, item: &Item) -> Vec<Row> {
        let page = self.page;
        let current = !self.client.is_stopped();
        let left = left_open(state, item);
        let finished = item.outcome.is_some() || !current;
        let mut rows = Vec::new();
        let (lines, open) = if finished || left {
            (text::lines(&item.text), false)
        } else {
            text::streaming_lines(&item.text)
        };
        let mut body = Vec::new();
        if lines.iter().any(|l| !l.is_empty()) {
            let tool = item.kind == ItemKind::Tool;
            page.quote(&mut body, if tool { "  " } else { "" }, &lines, !tool);
            if open {
                body.pop();
            }
        }
        let heading = item_heading(state, self.client.actor(), item);
        if item.kind == ItemKind::Tool {
            page.line(&mut rows, Style::Chrome, &heading);
            if let Some(operation) = &item.operation {
                let folder = self.here.folder.as_deref();
                operation_rows(page, &mut rows, operation, false, folder);
            }
            if !body.is_empty() {
                page.say(&mut rows, Style::Chrome, "output:");
                rows.extend(body);
            }
            if finished {
                page.line(
                    &mut rows,
                    Style::Chrome,
                    &format!(
                        "tool [{}] {}",
                        tool_status(state, item, current),
                        tool_name(item)
                    ),
                );
            }
        } else {
            page.line(&mut rows, Style::Chrome, &format!("{heading}:"));
            rows.extend(body);
            let was_said = matches!(item.kind, ItemKind::AgentMessage | ItemKind::Reasoning);
            // A host that was killed could not even end the turn.
            let was_going_on = !current && item.outcome.is_none() && was_said;
            let stopped = if left {
                Some(CUT_OFF_HERE.into())
            } else {
                was_going_on.then_some("was streaming".into())
            };
            if let Some(words) = text_status(item).or(stopped) {
                let words = format!("({words})");
                // Someone else's word is clipped to one row, never wrapped.
                if matches!(item.outcome, Some(ItemOutcome::Other(_))) {
                    page.line(&mut rows, Style::Chrome, &words);
                } else {
                    page.say(&mut rows, Style::Chrome, &words);
                }
            }
        }
        rows
    }

    // What is written here is a record made as things arrive, and cannot be taken
    // back, so it is in the present tense. The banners say when that ends.
    fn item(&mut self, state: &State, item: &Item, out: &mut Vec<String>) {
        let left = left_open(state, item);
        let built_from = Some((item.text.len(), item.outcome.clone(), left));
        let changed = self
            .items
            .get(&item.id)
            .is_none_or(|p| p.built_from != built_from);
        if changed {
            let rows = texts(self.settled(state, item));
            let finished = item.outcome.is_some() || left;
            let printed = self.items.entry(item.id.clone()).or_default();
            // Hold a bare heading until there is something under it.
            let bare = printed.rows.is_empty() && rows.len() == 1 && !finished;
            if !bare && printed.rows != rows {
                if rows.starts_with(&printed.rows) {
                    if !printed.rows.is_empty() && self.last_item.as_ref() != Some(&item.id) {
                        out.push(format!("{} (continued)", rows[0]));
                    }
                    out.extend_from_slice(&rows[printed.rows.len()..]);
                } else {
                    // Append-only output cannot take rows back.
                    out.push("* Earlier text changed; showing it again:".to_string());
                    out.extend_from_slice(&rows);
                }
                printed.rows = rows;
                self.last_item = Some(item.id.clone());
            }
            if !bare {
                printed.built_from = built_from;
            }
        }
        // Delivery changes on its own, so it is reported on its own.
        let dispatch = message_dispatch(item, true).filter(|_| {
            !item
                .dispatch
                .as_ref()
                .is_some_and(|d| d.status == DispatchStatus::Pending)
        });
        let printed = self.items.entry(item.id.clone()).or_default();
        if printed.dispatch != dispatch {
            printed.dispatch = dispatch;
            if let Some(words) = dispatch {
                let mut rows = Vec::new();
                self.page
                    .say(&mut rows, Style::Alert, &format!("* {words}"));
                out.extend(texts(rows));
                self.last_item = None;
            }
        }
    }

    fn request(&mut self, state: &State, request: &Request, out: &mut Vec<String>) {
        let page = self.page;
        let waiting = request.status == RequestStatus::Pending;
        let receipt = receipt_words(request, true);
        let known = self.requests.get(&request.id);
        let mut number = known.map_or(0, |k| k.number);
        let mut since = known.and_then(|k| k.since);
        let mut rows = Vec::new();
        let sandbox = state.run.as_ref().and_then(|r| r.sandbox.clone());
        let changed = |k: &Listed| {
            k.revision != request.revision
                || k.digest != request.digest
                || (waiting && k.sandbox != sandbox)
        };
        // With its number voided, news of it is printed as of a new request.
        let known = known.filter(|k| {
            let news = changed(k) || k.status != request.status || k.receipt != receipt;
            k.stale || k.number > 0 || !news
        });
        if known.is_none_or(|k| changed(k) || k.stale) {
            if let Some(known) = known {
                let words = if changed(known) {
                    "* A request changed. Read it again."
                } else {
                    "* The session was loaded again. Read the request again."
                };
                page.say(&mut rows, Style::Alert, words);
            }
            self.listed += 1;
            number = self.listed;
            since = None;
            // Answered and done before it is printed here: the tool's line came before this.
            if let Some((_, words)) = short_answer(state, self.client.actor(), request) {
                page.say(
                    &mut rows,
                    Style::Chrome,
                    &format!("request {number}: {words}"),
                );
            } else {
                page.say(&mut rows, Style::Alert, &format!("== request {number} =="));
                let refused = self.client.unanswerable(request);
                let refused = refused.as_ref();
                let current = !self.client.is_stopped();
                let folder = self.here.folder.as_deref();
                let chance = if was_open(&self.client, request) {
                    Chance::Never
                } else {
                    Chance::Unless(refused)
                };
                rows.extend(request_rows(
                    page, request, state, chance, "", current, folder,
                ));
                if was_open(&self.client, request) {
                    unanswered_rows(page, &mut rows);
                } else if waiting {
                    self.how_to_answer(request, number, &mut rows);
                } else {
                    let actor = self.client.actor();
                    rows.extend(resolution_rows(page, state, actor, request, true));
                }
            }
        } else if let Some(k) = known {
            if k.status != request.status {
                page.say(&mut rows, Style::Chrome, &format!("request {number}:"));
                let actor = self.client.actor();
                rows.extend(resolution_rows(page, state, actor, request, true));
            } else if !waiting
                && k.receipt != receipt
                && short_answer(state, self.client.actor(), request).is_none()
            {
                page.say(
                    &mut rows,
                    Style::Chrome,
                    &format!("request {number}: {receipt}"),
                );
            }
        }
        self.requests.insert(
            request.id.clone(),
            Listed {
                number,
                revision: request.revision,
                digest: request.digest.clone(),
                sandbox,
                since,
                status: request.status,
                receipt,
                stale: false,
            },
        );
        if !rows.is_empty() {
            self.last_item = None;
            out.extend(texts(rows));
        }
    }

    fn how_to_answer(&self, request: &Request, number: u64, rows: &mut Vec<Row>) {
        let page = self.page;
        if let Some(reason) = self.client.unanswerable(request) {
            // The request's own rows explain why nothing can be granted.
            if !matches!(
                reason,
                Reason::ExpandsAccess | Reason::NotAnswerable | Reason::UnsupportedRequest
            ) {
                let words = format!("* Answering is off: {}.", reason_words(&reason));
                page.line(rows, Style::Alert, &words);
            }
            return;
        }
        match &request.ask {
            Ask::Approval { .. } => {
                let options = in_order(&request.ask);
                for (i, option) in options.iter().enumerate() {
                    let ours = effect_words(option);
                    option_rows(page, rows, i + 1, &ours, &option.label, false);
                }
                if !options.is_empty() {
                    page.say(
                        rows,
                        Style::Chrome,
                        &format!("  to answer: answer {number} <choice>"),
                    );
                }
            }
            Ask::Question { questions } => {
                let mut parts = Vec::new();
                for (i, question) in questions.iter().enumerate() {
                    if questions.len() > 1 {
                        page.say(rows, Style::Chrome, &format!("  for question {}:", i + 1));
                    }
                    for (n, option) in question.options.iter().enumerate() {
                        option_rows(page, rows, n + 1, "", option, false);
                    }
                    let choice = if question.multiple {
                        "<choice,choice>"
                    } else {
                        "<choice>"
                    };
                    parts.push(match (question.options.is_empty(), question.free_text) {
                        (true, _) => "=<words>".to_string(),
                        (false, true) => format!("{choice}|=<words>"),
                        (false, false) => choice.to_string(),
                    });
                }
                page.say(
                    rows,
                    Style::Chrome,
                    &format!("  to answer: answer {number} {}", parts.join(" ; ")),
                );
                if let [only] = questions.as_slice()
                    && only.free_text
                {
                    page.say(
                        rows,
                        Style::Chrome,
                        &format!("  to type: text {number} <answer>"),
                    );
                }
            }
        }
    }

    fn number(&self, id: &RequestId) -> u64 {
        self.requests.get(id).map_or(0, |r| r.number)
    }

    /// Says what can be done, whenever that changes.
    fn offer(&mut self, out: &mut Vec<String>) {
        let mut can = Vec::new();
        for action in self.client.offered() {
            let word = match action {
                Action::Decide { request, .. } => format!("answer {}", self.number(&request)),
                Action::Submit => "say".to_string(),
                Action::Interrupt { .. } => interrupt_word(self.client.state()).to_string(),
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

    /// Reads one line that arrived at `at`. An answer must name a printed
    /// request by number and arrive after it could have been read, so a stray
    /// "y" or input prepared in advance decides nothing.
    pub fn line(&mut self, line: &str, at: Instant) -> Line {
        let page = self.page;
        let reply = |words: &str| {
            let mut rows = Vec::new();
            page.say(&mut rows, Style::Chrome, words);
            Line::Reply(texts(rows))
        };
        let line = line.trim_end_matches(['\r', '\n']);
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let frame = match word {
            "" => return Line::Reply(Vec::new()),
            "help" => return reply(HELP),
            "detach" | "quit" => return Line::Detach,
            "interrupt" => match self.client.interrupt() {
                Some(frame) => frame,
                None => return reply("* Not sent: nothing can be interrupted now."),
            },
            "say" => {
                if rest.trim().is_empty() {
                    return reply("* Not sent: say what?");
                }
                match self.client.submit(rest.to_string()) {
                    Some(frame) => frame,
                    None => return reply("* Not sent: sending is off."),
                }
            }
            "answer" | "text" => match self.decision(word, rest, at) {
                Ok(frame) => frame,
                Err(why) => return reply(why),
            },
            _ => return reply("* Unknown command. Type help."),
        };
        Line::Send(frame)
    }

    fn decision(
        &mut self,
        word: &str,
        rest: &str,
        at: Instant,
    ) -> Result<ClientFrame, &'static str> {
        const USAGE: &str = "* Not sent: give the request number and the answer.";
        let (number, value) = rest.split_once(' ').ok_or(USAGE)?;
        let number: u64 = number.parse().map_err(|_| USAGE)?;
        let (request, listed) = pending(self.client.state())
            .into_iter()
            .find_map(|r| {
                self.requests
                    .get(&r.id)
                    .filter(|l| {
                        l.number == number && l.revision == r.revision && l.digest == r.digest
                    })
                    .map(|l| (r.clone(), (l.since, l.revision, l.digest.clone())))
            })
            .ok_or("* Not sent: no waiting request has that number.")?;
        let (since, revision, digest) = listed;
        let read = since.and_then(|since| at.checked_duration_since(since));
        if read.is_none_or(|read| read < REQUEST_DWELL) {
            return Err("* Not sent: that came before the request could be read. Send it again.");
        }
        let answer = match word {
            "answer" => answer_from(&request, value)?,
            _ => typed_answer(&request, value)?,
        };
        self.client
            .decide(request.id, revision, digest, answer)
            .ok_or("* Not sent: answering that is off.")
    }
}

/// Numbers as printed, or `= words` for a typed answer, one part per question.
fn answer_from(request: &Request, value: &str) -> Result<Answer, &'static str> {
    const NO_SUCH: &str = "* Not sent: no such number.";
    let index = |n: &str| {
        n.trim()
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .ok_or(NO_SUCH)
    };
    match &request.ask {
        Ask::Approval { .. } => {
            let option = *in_order(&request.ask).get(index(value)?).ok_or(NO_SUCH)?;
            Ok(Answer::Option {
                option: option.id.clone(),
            })
        }
        Ask::Question { questions } => {
            let parts: Vec<&str> = value.split(';').map(str::trim).collect();
            if parts.len() != questions.len() {
                return Err("* Not sent: answer every question, separated by ;");
            }
            let mut answers = Vec::new();
            for (question, part) in questions.iter().zip(parts) {
                let values = match part.strip_prefix('=') {
                    Some(words) if question.free_text && !words.trim().is_empty() => {
                        vec![words.trim().to_string()]
                    }
                    Some(_) => return Err("* Not sent: that question takes no typed answer."),
                    None => {
                        let chosen: Vec<&str> = part.split(',').collect();
                        if chosen.len() > 1 && !question.multiple {
                            return Err("* Not sent: that question takes one choice.");
                        }
                        chosen
                            .into_iter()
                            .map(|n| question.options.get(index(n)?).cloned().ok_or(NO_SUCH))
                            .collect::<Result<_, _>>()?
                    }
                };
                answers.push(QuestionAnswer {
                    question: question.id.clone(),
                    values,
                });
            }
            Ok(Answer::Answers { answers })
        }
    }
}

/// The rest of the line, verbatim, to a single question.
fn typed_answer(request: &Request, value: &str) -> Result<Answer, &'static str> {
    match &request.ask {
        Ask::Question { questions } => match questions.as_slice() {
            [only] if only.free_text && !value.trim().is_empty() => Ok(Answer::Answers {
                answers: vec![QuestionAnswer {
                    question: only.id.clone(),
                    values: vec![value.to_string()],
                }],
            }),
            _ => Err("* Not sent: that request takes no typed answer."),
        },
        Ask::Approval { .. } => Err("* Not sent: that request takes no typed answer."),
    }
}
