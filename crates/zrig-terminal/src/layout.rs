//! Turns core's [`State`] into rows. Pure: no terminal, no clock.
//!
//! Every string in the state may come from a provider, so none is put in a row
//! except through [`crate::text`]. The rule that keeps such text from posing as
//! a control: a row holding it either starts with [`GUTTER`] (after any
//! indent), or is our own wording with the text quoted in ‹ › and clipped so it
//! cannot wrap. We wrap it ourselves and never leave that to the terminal.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use zrig_core::proto::*;
use zrig_core::{ResyncReason, Sync, is_understood, offered, tools_may_run};

use crate::answered;
use crate::client::Client;
use crate::paths;
use crate::restart;
use crate::text::{self, Measure, clip, width, wrap};
use crate::unknown;
use crate::usage;

pub const GUTTER: &str = "│ ";
pub const MIN_WIDTH: usize = 24;

/// Cap on a quoted identifier or name inside our own line.
pub(crate) const NAME_WIDTH: usize = 48;
/// Columns a long folder needs to stay on the top line.
const FOLDER_WIDTH: usize = 16;
/// Kinds of unsupported event listed before the rest are only counted.
const UNSUPPORTED_SHOWN: usize = 3;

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
    pub(crate) fn say(&self, out: &mut Vec<Row>, style: Style, words: &str) {
        for (i, part) in wrap(words, self.width - 2, self.measure, true)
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
    pub(crate) fn line(&self, out: &mut Vec<Row>, style: Style, words: &str) {
        // Cautious even on screen, so a clipped line never reaches the margin.
        let mut words = clip(words, self.width);
        while width(&words, self.measure) > self.width {
            words.pop();
        }
        out.push(Row { style, text: words });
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

    /// Text to be approved: nothing dropped, and wrapped cautiously so that a
    /// terminal drawing some characters wider cannot cut off the end.
    fn exact(&self, out: &mut Vec<Row>, lines: &[String]) {
        let page = Page {
            measure: Measure::Cautious,
            ..*self
        };
        page.quote(out, "", lines, false);
    }
}

fn is_rtl(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
        | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}')
}

/// Why nobody can answer a question of a turn that was interrupted. The turn may still
/// run, so this does not say that it has stopped.
const ASKED_TO_STOP: &str = "someone asked to stop the turn";

pub(crate) fn reason_words(reason: &Reason) -> String {
    let words = match reason {
        Reason::NotAdmitted => "this device has no access",
        Reason::NotPermitted => "this device may not do that",
        Reason::IdReused => "the command ID was already used",
        Reason::WrongIncarnation | Reason::Fenced => "the session history changed",
        Reason::WrongSession => "wrong session",
        Reason::Malformed => "the host could not read it",
        Reason::Overloaded => "the host has too much queued",
        Reason::UnsupportedEvent => "an event this version cannot read",
        Reason::UnknownCommand => "the host does not know that command",
        Reason::ExpandsAccess => "it would or might widen the provider's access",
        Reason::NotReady => "the provider is not ready",
        Reason::Busy => "a turn is active",
        Reason::Unsupported => "not supported by this provider",
        Reason::UnknownTurn => "no such turn",
        Reason::Interrupted => ASKED_TO_STOP,
        Reason::TurnEnded => "the turn has ended",
        Reason::AlreadyRequested => "already requested",
        Reason::UnknownRequest => "no such request",
        Reason::AlreadyDecided => "already answered",
        Reason::Withdrawn => "the request was withdrawn",
        Reason::StaleRevision => "the request changed",
        Reason::OperationChanged => "the operation changed",
        Reason::NotAnswerable => "it cannot be answered here",
        Reason::UnsupportedRequest => "this version of zrig does not know all of it",
        Reason::InvalidAnswer => "the answer is not valid",
        Reason::CatchingUp => "catching up",
        Reason::Gap => "events are missing",
        Reason::Resync => "out of sync",
        Reason::Closed => "not connected",
        Reason::Other(other) => return text::quoted(other, NAME_WIDTH),
    };
    words.to_string()
}

/// Who did something, in our words or quoted.
pub(crate) fn actor_name(state: &State, me: Option<&ActorId>, id: &ActorId) -> String {
    if me == Some(id) {
        return "you".to_string();
    }
    let label = state.actors.iter().find(|a| a.id == *id);
    text::quoted(label.map_or(id.as_str(), |a| &a.label), 24)
}

/// The sentence that can stand for an answered approval's card, and the tool that it is
/// about ([`answered::settled`]).
pub(crate) fn short_answer<'a>(
    state: &State,
    me: Option<&ActorId>,
    request: &'a Request,
) -> Option<(&'a ItemId, String)> {
    if let Some((item, refusal)) = answered::refused(state, request) {
        return Some((item, refusal.words()));
    }
    let (item, said) = answered::settled(state, request)?;
    let by = &request.decision.as_ref()?.by;
    let who = if me == Some(by) {
        "You".to_string()
    } else {
        actor_name(state, me, by)
    };
    Some((item, said.words(&who)))
}

/// Requests still waiting, oldest first.
pub(crate) fn pending(state: &State) -> Vec<&Request> {
    state
        .requests
        .iter()
        .filter(|r| r.status == RequestStatus::Pending)
        .collect()
}

/// `now` while the connection is live, and `then` once what is shown is only
/// what was last received: nothing may then be said to be going on.
fn tense(current: bool, now: &'static str, then: &'static str) -> &'static str {
    if current { now } else { then }
}

/// Whether there is anything from the session to show.
fn received(state: &State) -> bool {
    state.run.is_some() || !state.items.is_empty() || !state.requests.is_empty()
}

pub(crate) fn status_line(
    page: Page,
    state: &State,
    sync: Option<&Sync>,
    cursor: Option<&Cursor>,
    session: &SessionId,
    details: bool,
    stopped: bool,
) -> Vec<Row> {
    let Some(sync) = sync else {
        let mut out = Vec::new();
        page.line(
            &mut out,
            Style::Chrome,
            "zrig · connecting to the session host",
        );
        return out;
    };
    let link = match sync {
        _ if stopped => "stopped",
        Sync::Live => "connected",
        Sync::CatchingUp { .. } => "catching up",
        Sync::Gap { .. } => "missing events",
        Sync::Resync { .. } => "out of sync",
        Sync::Closed {
            reason: CloseReason::Revoked,
        } => "revoked",
        Sync::Closed { .. } => "disconnected",
    };
    let current = *sync == Sync::Live;
    let doing = if !pending(state).is_empty() {
        Some(tense(
            current,
            "waiting for an answer",
            "was waiting for an answer",
        ))
    } else if state.turns.iter().any(|t| t.outcome.is_none()) {
        Some(tense(current, "working", "was working"))
    } else if current {
        Some("idle")
    } else {
        // Nothing has been heard of a session that no event arrived from.
        cursor.map(|_| "was idle")
    };
    let mut words = format!("zrig · {link}");
    if let Some(doing) = doing {
        words.push_str(&format!(" · {doing}"));
    }
    // Ahead of the names, which may be long enough to cut off what follows.
    if details {
        let at = cursor.map_or(0, |c| c.sequence);
        let session = text::quoted(session.as_str(), 48);
        words.push_str(&format!(" · cursor {at} · {session}"));
    }
    if let Some(title) = &state.title {
        words.push_str(&format!(" · {}", text::quoted(title, 32)));
    }
    if let Some(run) = &state.run {
        words.push_str(&format!(" · {}", text::quoted(&run.label, 32)));
    }
    // Last, and cut at the front to what is left, so that the folder's own name stays.
    // With too little left it has a row to itself.
    let mut below = None;
    if let Some(folder) = folder(state) {
        let wide = |text: &str| width(text, page.measure);
        let room = page.width.saturating_sub(wide(&words) + wide(" · ‹›"));
        if room >= FOLDER_WIDTH || wide(&text::inline(folder)) <= room {
            let folder = text::quoted_end(folder, room, page.measure);
            words.push_str(&format!(" · {folder}"));
        } else {
            below = Some(folder_line(page, folder));
        }
    }
    let mut out = Vec::new();
    page.line(&mut out, Style::Chrome, &words);
    if let Some(below) = below {
        page.line(&mut out, Style::Chrome, &below);
    }
    out
}

/// Where the latest run works, if it says.
pub(crate) fn folder(state: &State) -> Option<&str> {
    let folder = state.run.as_ref()?.directory.as_deref()?;
    (!folder.is_empty()).then_some(folder)
}

/// The folder on a row of its own.
pub(crate) fn folder_line(page: Page, folder: &str) -> String {
    let room = page.width.saturating_sub(width("  in ‹›", page.measure));
    format!("  in {}", text::quoted_end(folder, room, page.measure))
}

fn sync_banner(page: Page, out: &mut Vec<Row>, sync: &Sync, received: bool) {
    let words = match sync {
        Sync::Live => return,
        Sync::CatchingUp { .. } => "! CATCHING UP: newer state has not arrived. Actions are off.",
        Sync::Gap { .. } => "! GAP: events are missing. Actions are off until they arrive.",
        Sync::Resync {
            reason: ResyncReason::Conflict,
        } => "! OUT OF SYNC: two events disagree. Loading again; actions are off.",
        Sync::Resync {
            reason: ResyncReason::Incarnation,
        } => "! OUT OF SYNC: the session history changed. Loading again.",
        Sync::Resync {
            reason: ResyncReason::Invalid,
        } => "! OUT OF SYNC: the host sent something that does not fit. Loading again.",
        Sync::Closed { reason } => match reason {
            CloseReason::Disconnected if !received => {
                "! DISCONNECTED: nothing can be sent. Trying to reconnect."
            }
            CloseReason::Disconnected => {
                "! DISCONNECTED: this is the last state received. Nothing can be sent. Trying to \
                 reconnect."
            }
            CloseReason::Revoked => {
                "! REVOKED: this client's access was removed. Nothing can be sent."
            }
            CloseReason::Unauthorized => {
                "! REFUSED: the host does not know this device. If it is on this computer, this \
                 zrig cannot write to the host's folder, for example in a sandbox or a container."
            }
            CloseReason::UnsupportedSchema => {
                "! INCOMPATIBLE: the host is from another version of zrig. If you have just \
                 updated zrig, end the host and start it again. Otherwise update zrig."
            }
            CloseReason::TooSlow => "! CLOSED: this client fell too far behind.",
            CloseReason::HostStopping => "! CLOSED: the host is stopping. Trying to reconnect.",
            CloseReason::ProtocolError => "! CLOSED: protocol error.",
            CloseReason::Other(_) => "! CLOSED by the host, and not reconnecting.",
        },
    };
    // The one for a dropped connection says it itself.
    let last = matches!(sync, Sync::Closed { reason } if *reason != CloseReason::Disconnected);
    if last && received {
        let words = format!("{words} This is the last state received.");
        page.say(out, Style::Alert, &words);
    } else {
        page.say(out, Style::Alert, words);
    }
}

/// What an interrupt is called where it is offered. If nobody has seen this version of the
/// provider stop, that stands next to it, because it is only an attempt then (RIG-PRV-004).
pub(crate) fn interrupt_word(state: &State) -> &'static str {
    let run = state.run.as_ref();
    match run.and_then(|run| run.capabilities.get("interrupt")) {
        Some(Support::Supported) => "interrupt",
        _ => "interrupt (unchecked)",
    }
}

/// True after a crash of the host too, when a command may still be running.
/// In the past tense, because this view doesn't hear of a host that starts later.
const STOPPED: &str = "! STOPPED: zrig wasn't running this session when this was read. This is what \
                       was stored. Nothing can be sent.";

const NO_ANSWER: &str = "This request got no answer before the session stopped.";

/// Whether the last run left this request without an answer. A host that stopped has
/// withdrawn it, and one that was killed could not. A provider that is stopped can still
/// close its own just before it exits. Its turn is lost all the same.
pub fn was_unanswered(state: &State, request: &Request) -> bool {
    let last = state.run.as_ref().map(|run| run.id);
    let mut turns = state.turns.iter();
    let turn = turns.find(|it| Some(&it.id) == request.turn.as_ref());
    let was_open = match (&request.status, &request.reason) {
        (RequestStatus::Pending, _)
        | (RequestStatus::Withdrawn, Some(WithdrawReason::RunEnded)) => true,
        (RequestStatus::Withdrawn, Some(WithdrawReason::Provider)) => {
            turn.is_some_and(|turn| turn.outcome == Some(TurnOutcome::Lost))
        }
        _ => false,
    };
    was_open && turn.is_none_or(|turn| Some(turn.run) == last)
}

/// Whether nobody can answer this any more, because its session has stopped. For requests of
/// earlier runs, the usual words hold.
pub(crate) fn was_open(client: &Client, request: &Request) -> bool {
    client.is_stopped() && was_unanswered(client.state(), request)
}

pub(crate) fn unanswered_rows(page: Page, out: &mut Vec<Row>) {
    page.say(out, Style::Alert, &format!("  {NO_ANSWER}"));
}

/// What the program that opens a view knows about where it is.
#[derive(Clone, Debug, Default)]
pub struct Here {
    /// The commands that end this host and start another: stop, then start.
    /// Without them, no view says how to start over.
    pub start_over: Option<(String, String)>,
    /// The session's folder on this machine, with links resolved. Paths inside it are
    /// shown from there on; without it every path is shown whole.
    pub folder: Option<PathBuf>,
}

impl Here {
    /// The way to a new provider run. Not every host is one that the commands
    /// reach, and the new provider starts without what the last one knew. A run that has
    /// `ended` makes room for another in the same host. One that hangs does not.
    fn way_to_start_over(&self, ended: bool) -> Option<String> {
        let (stop, start) = self.start_over.as_ref()?;
        let (stop, start) = (text::inline(stop), text::inline(start));
        let steps = if ended {
            format!("leave, then run `{start}` again")
        } else {
            format!("leave, run `{stop}`, then `{start}`")
        };
        Some(format!(
            "If `zrig` started this host, you can start over: {steps}. The new start doesn't \
             know this conversation."
        ))
    }

    /// The way out when a turn goes on. What the provider started may outlive it.
    fn way_to_end(&self) -> Option<String> {
        let (stop, _) = self.start_over.as_ref()?;
        Some(format!(
            "If `zrig` started this host, you can end it: leave, then run `{}`. Commands that \
             are running may go on. A new start doesn't know this conversation.",
            text::inline(stop)
        ))
    }
}

/// What this view offers now, so that a banner advises nothing that would be refused.
#[derive(Clone, Copy)]
pub(crate) struct Can {
    /// A message can be sent.
    pub(crate) send: bool,
    /// How to ask the turn to stop once more, if that is offered.
    pub(crate) again: Option<&'static str>,
    /// The view says by itself that no sandbox is known of, so the banners leave it out.
    pub(crate) says_unknown_sandbox: bool,
    /// The session has no host, and only what was stored of it is shown.
    pub(crate) stopped: bool,
}

impl Can {
    /// `again` is what this mode says about another interrupt.
    pub(crate) fn of(client: &Client, again: &'static str) -> Self {
        let offered = client.offered();
        let interrupt = |action: &Action| matches!(action, Action::Interrupt { .. });
        Self {
            send: offered.contains(&Action::Submit),
            again: offered.iter().any(interrupt).then_some(again),
            says_unknown_sandbox: false,
            stopped: client.is_stopped(),
        }
    }
}

/// The state of the provider run and of the latest turn, where it is not the
/// normal course of things.
fn run_banners(
    page: Page,
    out: &mut Vec<Row>,
    here: &Here,
    state: &State,
    current: bool,
    can: Can,
) {
    if let Some(run) = &state.run {
        match run.status {
            RunStatus::Ready => {}
            RunStatus::Starting if run.delayed => {
                if current {
                    let mut words =
                        "! The provider has not finished starting. It may still do so.".to_string();
                    if let Some(way) = here.way_to_start_over(false) {
                        words = format!("{words} {way}");
                    }
                    page.say(out, Style::Alert, &words);
                } else {
                    let words = "! The provider had not finished starting.";
                    page.say(out, Style::Alert, words);
                }
            }
            RunStatus::Starting => {
                let words = tense(
                    current,
                    "! The provider is starting.",
                    "! The provider was starting.",
                );
                page.say(out, Style::Alert, words);
            }
            RunStatus::Ended => {
                let how = match (&run.reason, run.exit_code) {
                    (Some(RunEnd::Exited), Some(code)) => format!("exited with code {code}"),
                    (Some(RunEnd::Exited), None) => "exited".to_string(),
                    (Some(RunEnd::Lost), _) => tense(
                        current,
                        "was lost; it may still be running",
                        "was lost; it might still have been running",
                    )
                    .to_string(),
                    (Some(RunEnd::NotStarted), _) => "could not be started".to_string(),
                    _ => "ended".to_string(),
                };
                page.say(out, Style::Alert, &format!("! The provider {how}."));
                if let Some(detail) = &run.detail {
                    page.quote(out, "  ", &text::lines(detail), true);
                }
                // Heard from a view that is not current, it may be long done.
                if current && let Some(way) = here.way_to_start_over(true) {
                    page.say(out, Style::Alert, &format!("! {way}"));
                }
            }
        }
        // What holds while a provider runs is no news of one that zrig has stopped.
        if run.status == RunStatus::Ready && !can.stopped {
            match &run.approver {
                Some(Approver::User) => {}
                Some(Approver::Provider) => page.say(
                    out,
                    Style::Alert,
                    "! The provider may approve actions itself, without asking.",
                ),
                None | Some(Approver::Other(_)) => page.say(
                    out,
                    Style::Alert,
                    "! It is not known who decides approvals in this run.",
                ),
            }
        }
        // Also once the run has ended: it is how the session is kept.
        out.extend(mode_rows(page, state));
        if run.status != RunStatus::Ended && !can.stopped {
            let said =
                run.sandbox.is_some() || (unknown_sandbox(state) && !can.says_unknown_sandbox);
            if let Some(words) = sandbox_words(run.sandbox.as_ref()).filter(|_| said) {
                page.say(out, Style::Alert, words);
            }
            untested_rows(page, out, run.provider.as_ref());
        }
    }
    turn_rows(page, out, here, state, current, can);
}

/// What is to be said of the latest turn: how it ended, and what became of the attempts
/// to stop it.
pub(crate) fn turn_rows(
    page: Page,
    out: &mut Vec<Row>,
    here: &Here,
    state: &State,
    current: bool,
    can: Can,
) {
    let Some(turn) = state.turns.last() else {
        return;
    };
    match turn.outcome {
        Some(TurnOutcome::Failed) => page.say(out, Style::Alert, "! The turn failed."),
        Some(TurnOutcome::Lost) if can.stopped || restart::forgotten(state, turn) => {
            let words = format!("! {}", restart::lost_turn(state, can.send));
            page.say(out, Style::Alert, &words);
        }
        Some(TurnOutcome::Lost) => {
            // A message is not asked for while it would be refused.
            let again = if can.send {
                ", then send your message again"
            } else {
                ""
            };
            let words = format!(
                "! The turn was lost: what it did last is unknown. Check what it changed{again}."
            );
            page.say(out, Style::Alert, &words);
        }
        // Its end was not stored, and nobody will hear of it.
        None if can.stopped => {
            let words = format!("! {}", restart::lost_turn(state, false));
            page.say(out, Style::Alert, &words);
        }
        _ => {}
    }
    if turn.outcome.is_some()
        && let Some(detail) = &turn.detail
    {
        page.quote(out, "  ", &text::lines(detail), true);
    }
    interrupt_rows(page, out, here, state, turn, current, can.again);
}

/// What became of the attempts to stop this turn. While it has not ended, that comes
/// first, because an answer of the provider does not say that it has stopped anything.
/// `again` says how to try once more, if that is offered now.
fn interrupt_rows(
    page: Page,
    out: &mut Vec<Row>,
    here: &Here,
    state: &State,
    turn: &Turn,
    current: bool,
    again: Option<&str>,
) {
    let Some((interrupt, earlier)) = turn.interrupts.split_last() else {
        return;
    };
    let dispatch = interrupt.dispatch.as_ref();
    let status = dispatch.map(|dispatch| dispatch.status);
    let refused = status == Some(DispatchStatus::Refused);
    let after = match turn.outcome {
        None => tense(current, "the turn has not ended", "the turn had not ended"),
        Some(TurnOutcome::Interrupted) if tools_may_run(state, &turn.id) => tense(
            current,
            "the turn was interrupted; tools may still be running",
            "the turn was interrupted; tools might still have been running",
        ),
        Some(TurnOutcome::Interrupted) => "the turn was interrupted",
        Some(TurnOutcome::Completed) => "the turn completed anyway",
        Some(TurnOutcome::Failed) => "the turn failed",
        Some(TurnOutcome::Lost) => "the turn was lost",
    };
    let goes_on = turn.outcome.is_none() && interrupt.delayed && !refused;
    let words = match status {
        _ if goes_on => {
            let runs = tense(
                current,
                "The turn is still running.",
                "The turn was still running.",
            );
            let answer = match status {
                Some(DispatchStatus::Acknowledged) => tense(
                    current,
                    "The provider acknowledged the interrupt, but has not ended the turn.",
                    "The provider acknowledged the interrupt, but had not ended the turn.",
                ),
                Some(DispatchStatus::Unresolved) => {
                    "It is not known whether the provider got the interrupt."
                }
                _ => tense(
                    current,
                    "The provider has not acknowledged the interrupt.",
                    "The provider had not acknowledged the interrupt.",
                ),
            };
            format!("! {runs} {answer}")
        }
        None | Some(DispatchStatus::Pending | DispatchStatus::Sent | DispatchStatus::Closed) => {
            format!("! Interrupt requested, not acknowledged; {after}.")
        }
        Some(DispatchStatus::Acknowledged) => format!("! Interrupt acknowledged; {after}."),
        Some(DispatchStatus::Refused) => {
            format!("! Interrupt refused by the provider; {after}.")
        }
        Some(DispatchStatus::Unresolved) => {
            format!("! Interrupt unresolved: it is not known whether the provider got it; {after}.")
        }
    };
    page.say(out, Style::Alert, &words);
    if refused && let Some(detail) = dispatch.and_then(|dispatch| dispatch.detail.as_ref()) {
        page.quote(out, "  ", &text::lines(detail), true);
    }
    if !earlier.is_empty() {
        let kinds = ["not acknowledged", "acknowledged", "refused", "unresolved"];
        let kind = |attempt: &InterruptState| match attempt.dispatch.as_ref().map(|d| d.status) {
            None
            | Some(DispatchStatus::Pending | DispatchStatus::Sent | DispatchStatus::Closed) => 0,
            Some(DispatchStatus::Acknowledged) => 1,
            Some(DispatchStatus::Refused) => 2,
            Some(DispatchStatus::Unresolved) => 3,
        };
        let count = |of| earlier.iter().filter(|attempt| kind(attempt) == of).count();
        let told = kinds.iter().enumerate().map(|(of, name)| (count(of), name));
        let told: Vec<_> = told
            .filter(|(count, _)| *count > 0)
            .map(|(count, name)| format!("{count} {name}"))
            .collect();
        let words = format!("  Earlier attempts: {}.", told.join(", "));
        page.say(out, Style::Alert, &words);
    }
    // While an attempt may still work, there is nothing to do yet.
    let failed = refused || status == Some(DispatchStatus::Unresolved);
    if current && turn.outcome.is_none() && (goes_on || failed) {
        let ways = [again.map(str::to_owned), here.way_to_end()];
        let ways = ways.into_iter().flatten().collect::<Vec<_>>().join(" ");
        if !ways.is_empty() {
            page.say(out, Style::Alert, &format!("  {ways}"));
        }
    }
}

/// The rows of the line that says in what mode the latest run was started.
pub(crate) fn mode_rows(page: Page, state: &State) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(run) = &state.run {
        let (style, words) = mode_words(run.mode.as_ref());
        page.say(&mut rows, style, &words);
    }
    rows
}

/// What the latest run's mode says about how much it does unasked (RIG-AUTH-003). The words
/// are the phone's, and are kept in `fixtures/text/mode.json`. A line is marked as a warning
/// unless the mode is one that asks before it edits and adds nothing to read.
fn mode_words(mode: Option<&RunMode>) -> (Style, String) {
    let words = match mode {
        Some(RunMode::Edits) => return (Style::Chrome, "Asks before edits, except what your own rules or hooks allow.".into()),
        Some(RunMode::ReadsAndEdits) => {
            "! Reads files by itself, also outside the project. Asks before edits, except what your own rules or hooks allow.".into()
        }
        Some(RunMode::Sandbox) => {
            "! Edits files and runs commands in its sandbox without asking.".into()
        }
        Some(RunMode::Other(word)) => format!(
            "! The mode {} isn't known to this version of zrig.",
            text::quoted(word, 48)
        ),
        None => "! This session doesn't say which mode it runs in.".into(),
    };
    (Style::Alert, words)
}

const UNKNOWN_SANDBOX: &str = "! It is not known whether the provider has a sandbox.";

/// Whether the session has to say that no sandbox is known of. A run that is still
/// starting has had no chance to say.
pub(crate) fn unknown_sandbox(state: &State) -> bool {
    let ready = |run: &Run| run.status == RunStatus::Ready && run.sandbox.is_none();
    state.run.as_ref().is_some_and(ready)
}

pub(crate) fn unknown_sandbox_rows(page: Page, out: &mut Vec<Row>) {
    page.say(out, Style::Alert, UNKNOWN_SANDBOX);
}

/// Said wherever something could be allowed while nothing confines it, or nothing says
/// whether anything does.
fn sandbox_words(sandbox: Option<&Sandbox>) -> Option<&'static str> {
    match sandbox {
        None => Some(UNKNOWN_SANDBOX),
        Some(Sandbox::Active) => None,
        Some(Sandbox::Inactive) => {
            Some("! NO SANDBOX: whatever is allowed runs with your own access.")
        }
        Some(Sandbox::Other(_)) => Some("! The sandbox state is not one this version knows."),
    }
}

fn untested_rows(page: Page, out: &mut Vec<Row>, provider: Option<&RunProvider>) {
    let Some(provider) = provider else {
        return;
    };
    let Some(version) = &provider.version else {
        page.say(
            out,
            Style::Alert,
            "! The provider has not said its version, so it is not known to be tested.",
        );
        return;
    };
    if !is_tested(provider) {
        page.line(
            out,
            Style::Alert,
            &format!(
                "! UNTESTED provider version {} on {}",
                text::quoted(version, 24),
                text::quoted(&provider.host, 24)
            ),
        );
    }
}

/// Dispatches nobody knows the outcome of, wherever they are in the timeline.
fn unresolved_banner(page: Page, out: &mut Vec<Row>, state: &State) {
    let unresolved = |d: &Option<Dispatch>| {
        d.as_ref()
            .is_some_and(|d| d.status == DispatchStatus::Unresolved)
    };
    let messages = state.items.iter().filter(|i| unresolved(&i.dispatch));
    let decisions = state
        .requests
        .iter()
        .filter(|r| r.decision.as_ref().is_some_and(|d| unresolved(&d.dispatch)));
    let count = messages.count() + decisions.count();
    if count > 0 {
        page.say(
            out,
            Style::Alert,
            &format!("! Dispatches unresolved: {count}. They are not sent again."),
        );
    }
}

pub(crate) fn unsupported_rows(page: Page, out: &mut Vec<Row>, event: &Unsupported) {
    let effect = if event.skippable {
        ""
    } else {
        " · actions off"
    };
    // The count and the effect come first, so clipping cannot remove them.
    page.line(
        out,
        Style::Alert,
        &format!(
            "! unsupported event ×{}{effect} {}",
            event.count,
            text::quoted(&event.kind, NAME_WIDTH)
        ),
    );
}

/// Banners for the states a person must not mistake for normal. Unsupported
/// events are listed separately, by [`unsupported_rows`].
pub(crate) fn state_banners(
    page: Page,
    here: &Here,
    state: &State,
    sync: &Sync,
    can: Can,
) -> Vec<Row> {
    let mut out = Vec::new();
    if can.stopped {
        page.say(&mut out, Style::Alert, STOPPED);
    } else {
        sync_banner(page, &mut out, sync, received(state));
    }
    run_banners(page, &mut out, here, state, *sync == Sync::Live, can);
    unresolved_banner(page, &mut out, state);
    out
}

pub(crate) fn banners(page: Page, here: &Here, state: &State, sync: &Sync, can: Can) -> Vec<Row> {
    let mut out = state_banners(page, here, state, sync, can);
    // A kind that blocks actions is never the one left out.
    let mut kinds: Vec<&Unsupported> = state.unsupported.iter().collect();
    kinds.sort_by_key(|u| u.skippable);
    for event in kinds.iter().take(UNSUPPORTED_SHOWN) {
        unsupported_rows(page, &mut out, event);
    }
    if kinds.len() > UNSUPPORTED_SHOWN {
        let more = kinds.len() - UNSUPPORTED_SHOWN;
        page.say(
            &mut out,
            Style::Alert,
            &format!("! {more} more kinds of unsupported event."),
        );
    }
    out
}

/// What a tool does or asks to do. With `exact`, every byte is shown, and where
/// a terminal could reorder some of them, shown again in the order stored.
pub(crate) fn operation_rows(
    page: Page,
    out: &mut Vec<Row>,
    operation: &Operation,
    exact: bool,
    folder: Option<&Path>,
) {
    if !exact {
        return operation_as(page, out, operation, Shown::ToRead, folder);
    }
    operation_as(page, out, operation, Shown::Exactly, folder);
    if may_be_reordered(operation) {
        let why = "! Some terminals reorder these letters. In the order that runs:";
        page.say(out, Style::Alert, why);
        operation_as(page, out, operation, Shown::InStoredOrder, folder);
    }
}

/// Whether any part of `operation` holds a character that a terminal may move.
pub(crate) fn may_be_reordered(operation: &Operation) -> bool {
    let holds = |value: &str| value.chars().any(text::reorders);
    match operation {
        Operation::Command { command, directory } => {
            holds(command) || directory.as_deref().is_some_and(holds)
        }
        Operation::FileChange { changes } => changes.iter().any(|c| {
            holds(&c.change)
                || holds(&c.path)
                || holds(&c.diff)
                || c.moved_to.as_deref().is_some_and(holds)
        }),
        Operation::Tool { name, input } => holds(name) || holds(input),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    ToRead,
    Exactly,
    InStoredOrder,
}

fn operation_as(
    page: Page,
    out: &mut Vec<Row>,
    operation: &Operation,
    shown: Shown,
    folder: Option<&Path>,
) {
    let exact = shown != Shown::ToRead;
    let show = |out: &mut Vec<Row>, value: &str| match shown {
        Shown::ToRead => page.quote(out, "  ", &text::lines(value), false),
        Shown::Exactly => page.exact(out, &text::exact_lines(value)),
        Shown::InStoredOrder => {
            page.exact(out, &text::in_stored_order(&text::exact_lines(value)));
        }
    };
    match operation {
        Operation::Command { command, directory } => {
            page.say(out, Style::Chrome, "command:");
            show(out, command);
            if let Some(directory) = directory {
                if paths::is_folder(folder, directory) {
                    page.say(out, Style::Chrome, "in the session's folder.");
                } else {
                    page.say(out, Style::Chrome, "in directory:");
                    show(out, &paths::shown(folder, directory));
                }
            }
        }
        Operation::FileChange { changes } => {
            for change in changes {
                if exact {
                    page.say(out, Style::Chrome, "file change:");
                    show(out, &change.change);
                    page.say(out, Style::Chrome, "path:");
                } else {
                    let kind = text::quoted(&change.change, 16);
                    page.line(out, Style::Chrome, &format!("file change {kind}:"));
                }
                show(out, &paths::shown(folder, &change.path));
                if let Some(to) = &change.moved_to {
                    page.say(out, Style::Chrome, "moved to:");
                    show(out, &paths::shown(folder, to));
                }
                page.say(out, Style::Chrome, "diff:");
                show(out, &change.diff);
            }
        }
        Operation::Tool { name, input } => {
            if exact {
                page.say(out, Style::Chrome, "tool:");
                show(out, name);
                page.say(out, Style::Chrome, "input:");
            } else {
                let name = text::quoted(name, NAME_WIDTH);
                page.line(out, Style::Chrome, &format!("tool {name}:"));
            }
            show(out, input);
        }
    }
}

/// Which of the waiting requests this is, when there is more than one.
pub(crate) fn place(state: &State, id: &RequestId) -> String {
    let waiting = pending(state);
    match waiting.iter().position(|r| r.id == *id) {
        Some(at) if waiting.len() > 1 => format!(" ({} of {})", at + 1, waiting.len()),
        _ => String::new(),
    }
}

/// The revision and ID, for those who ask for details.
pub(crate) fn identity(request: &Request) -> String {
    let id = clip(request.id.as_str(), NAME_WIDTH);
    format!(" rev {} ‹{id}›", request.revision)
}

/// Whether somebody can still answer a request.
pub(crate) enum Chance<'a> {
    /// Unless this speaks against it.
    Unless(Option<&'a Reason>),
    /// It was open when the session stopped. What speaks for or against an answer is over.
    Never,
}

/// The parts of a request a person needs to read before answering it. `refused`
/// is why core would take no answer to it. `known` follows the heading.
pub(crate) fn request_rows(
    page: Page,
    request: &Request,
    state: &State,
    chance: Chance,
    known: &str,
    current: bool,
    folder: Option<&Path>,
) -> Vec<Row> {
    let (refused, is_over) = match chance {
        Chance::Unless(refused) => (refused, false),
        Chance::Never => (None, true),
    };
    let mut out = Vec::new();
    let kind = match (&request.ask, request.status) {
        (Ask::Approval { .. }, RequestStatus::Pending) if current => "approval needed",
        (Ask::Approval { .. }, _) => "approval request",
        (Ask::Question { .. }, _) => "question",
    };
    let run = state.run.as_ref();
    let changed = if request.revision > 1 {
        " (changed)"
    } else {
        ""
    };
    page.line(&mut out, Style::Chrome, &format!("{kind}{changed}{known}:"));
    let whole = is_understood(request);
    // Before the rest, which reads as if it were all.
    if !whole {
        let words = if refused == Some(&Reason::UnsupportedRequest) {
            "! This version of zrig does not know all of this request, so it cannot be \
             answered here. A newer version can answer it."
        } else {
            "! This version of zrig does not know all of this request."
        };
        page.say(&mut out, Style::Alert, words);
    }
    match &request.ask {
        Ask::Approval {
            operation,
            reason,
            access,
            options,
        } => {
            if let Some(reason) = reason {
                page.say(&mut out, Style::Chrome, "the provider's reason:");
                page.quote(&mut out, "", &text::lines(reason), true);
            }
            operation_rows(page, &mut out, operation, true, folder);
            if is_over {
                return out;
            }
            if request.status == RequestStatus::Pending {
                let outside = (*access == Some(Access::NeverSandboxed))
                    .then_some("! It runs OUTSIDE the sandbox, which does not limit it.");
                let sandbox = run.and_then(|r| r.sandbox.as_ref());
                // Outside the sandbox, it does not matter whether there is one.
                let words = match sandbox {
                    None => outside.or_else(|| sandbox_words(sandbox)),
                    Some(_) => sandbox_words(sandbox).or(outside),
                };
                if let Some(words) = words {
                    page.say(&mut out, Style::Alert, words);
                }
            }
            // What is missing may be what the access hangs on.
            if whole {
                // The basis given may be one that the run's sandbox no longer bears out.
                let stale = refused == Some(&Reason::ExpandsAccess);
                let asked_by = asking_run(state, request);
                grant_rows(
                    page,
                    &mut out,
                    request,
                    access,
                    stale,
                    options.len(),
                    asked_by,
                );
            }
        }
        Ask::Question { questions } => {
            for (i, question) in questions.iter().enumerate() {
                let many = if question.multiple {
                    ", choose any"
                } else {
                    ""
                };
                page.say(
                    &mut out,
                    Style::Chrome,
                    &format!("question {} of {}{many}:", i + 1, questions.len()),
                );
                page.quote(&mut out, "", &text::lines(&question.prompt), true);
                if question.secret {
                    page.say(
                        &mut out,
                        Style::Alert,
                        "! It asks for a secret, which cannot be given here.",
                    );
                }
            }
        }
    }
    out
}

/// The run that asked, where the state can tell: it holds the current run only.
pub(crate) fn asking_run<'a>(state: &'a State, request: &Request) -> Option<&'a Run> {
    let run = state.run.as_ref()?;
    // What still waits is the current run's.
    let of_it = request.status == RequestStatus::Pending
        || request
            .turn
            .as_ref()
            .is_some_and(|id| state.turns.iter().any(|t| t.id == *id && t.run == run.id));
    of_it.then_some(run)
}

/// Why nothing allows an approval that comes with no basis for its access. It
/// may be that the adapter has not checked this provider version, so say that
/// where `run`, the one that asked, shows it.
fn unknown_access_rows(page: Page, out: &mut Vec<Row>, run: Option<&Run>) {
    // Someone else's name for something: clipped, and kept on one row, so that
    // no row of ours begins in the middle of it.
    let name = |text: &str| {
        let room = 24.min(page.width - 8);
        text::quoted_in(text, room, page.measure).replace(' ', "\u{a0}")
    };
    let words = match run.and_then(|r| r.provider.as_ref()) {
        Some(RunProvider { version: None, .. }) => "! zrig does not know the provider's \
             version, and cannot tell whether this widens access. The host declines it."
            .to_string(),
        Some(
            provider @ RunProvider {
                version: Some(version),
                ..
            },
        ) if !is_tested(provider) => {
            format!(
                "! zrig has not checked version {} on {}, and cannot tell whether this widens \
                 access. The host declines it.",
                name(version),
                name(&provider.host)
            )
        }
        _ => "! zrig cannot tell whether this widens access, so it cannot be allowed. The \
              host declines it."
            .to_string(),
    };
    let from = out.len();
    page.say(out, Style::Alert, &words);
    for row in &mut out[from..] {
        row.text = row.text.replace('\u{a0}', " ");
    }
}

/// Whether this version was tested on this host.
pub(crate) fn is_tested(provider: &RunProvider) -> bool {
    let tested =
        |t: &Tested| Some(&t.version) == provider.version.as_ref() && t.host == provider.host;
    provider.tested.iter().any(tested)
}

/// Why a grant the provider asked for is not on offer. What is on offer is
/// core's decision; this only says why.
fn grant_rows(
    page: Page,
    out: &mut Vec<Row>,
    request: &Request,
    access: &Option<Access>,
    stale: bool,
    asked: usize,
    asked_by: Option<&Run>,
) {
    let offered = offered(&request.ask);
    match access {
        Some(Access::Expands) => page.say(
            out,
            Style::Alert,
            "! It would give the provider MORE ACCESS than it has now, so it cannot be \
             allowed. The host declines it.",
        ),
        None => unknown_access_rows(page, out, asked_by),
        Some(Access::Other(_)) => {
            let words = if request.status == RequestStatus::Pending {
                "! This version of zrig does not know what allowing it adds to the provider's \
                 access, so it cannot be allowed here. A newer version may be able to allow it."
            } else {
                "! This version of zrig does not know what allowing it adds to the provider's \
                 access."
            };
            page.say(out, Style::Alert, words);
        }
        Some(_) if stale => page.say(
            out,
            Style::Alert,
            "! What showed that it adds no access does not hold for this run's sandbox, so it \
             cannot be allowed.",
        ),
        Some(_) => {
            if offered.len() < asked {
                page.say(
                    out,
                    Style::Chrome,
                    "Not every choice the provider gave is offered: a grant may not outlast \
                     the session.",
                );
            }
            if !offered.iter().any(|o| o.effect == Effect::Allow) {
                page.say(out, Style::Alert, "! It cannot be allowed here.");
            }
        }
    }
}

/// What an option does, in our words, so that its label cannot mislead.
pub(crate) fn effect_words(option: &ApprovalOption) -> String {
    let effect = match (option.effect, option.scope) {
        (Effect::Allow, Scope::Once) => "allow once",
        (Effect::Allow, Scope::Session) => "allow for the SESSION",
        (Effect::Allow, Scope::Persistent) => "allow and REMEMBER",
        (Effect::Deny, Scope::Once) => "deny",
        (Effect::Deny, Scope::Session) => "deny for the session",
        (Effect::Deny, Scope::Persistent) => "deny and remember",
    };
    let end = if option.ends_turn {
        ", ends the turn"
    } else {
        ""
    };
    format!("({effect}{end})")
}

/// A numbered choice. A label too long for one row continues behind the gutter.
pub(crate) fn option_rows(
    page: Page,
    out: &mut Vec<Row>,
    number: usize,
    ours: &str,
    label: &str,
    selected: bool,
) {
    let style = if selected {
        Style::Selected
    } else {
        Style::Chrome
    };
    let mark = if selected { ">" } else { " " };
    let gap = if ours.is_empty() { "" } else { " " };
    let head = format!("{mark} [{number}]{gap}{ours}");
    let label = text::inline(label);
    // A label that only repeats our words is said once.
    let ours = ours.trim_start_matches('(').trim_end_matches(')');
    if !ours.is_empty() && label.trim().eq_ignore_ascii_case(ours) {
        return page.say(out, style, &head);
    }
    let one = format!("{head} ‹{label}›");
    if width(&one, page.measure) <= page.width {
        out.push(Row { style, text: one });
    } else {
        page.say(out, style, &head);
        page.quote(out, "    ", &[label], true);
    }
}

fn dispatch_words(dispatch: Option<&Dispatch>, current: bool) -> &'static str {
    match dispatch.map(|d| d.status) {
        None => tense(
            current,
            "not yet handed to the provider",
            "had not been handed to the provider",
        ),
        Some(DispatchStatus::Pending) => tense(
            current,
            "the provider has not confirmed it",
            "the provider had not confirmed it",
        ),
        Some(DispatchStatus::Sent) => "sent; the provider does not confirm receipt",
        Some(DispatchStatus::Closed) => {
            "the provider closed the request; that does not show it used the answer"
        }
        Some(DispatchStatus::Acknowledged) => "the provider has it",
        Some(DispatchStatus::Refused) => "THE PROVIDER REFUSED IT",
        Some(DispatchStatus::Unresolved) => {
            "unresolved whether the provider has it; it is not sent again"
        }
    }
}

pub(crate) fn receipt_words(request: &Request, current: bool) -> &'static str {
    let dispatch = request.decision.as_ref().and_then(|d| d.dispatch.as_ref());
    dispatch_words(dispatch, current)
}

/// The committed answer to a request, behind the gutter.
pub(crate) fn answer_rows(page: Page, out: &mut Vec<Row>, request: &Request, answer: &Answer) {
    match answer {
        Answer::Option { option } => {
            let offered = match &request.ask {
                Ask::Approval { options, .. } => options.iter().find(|o| o.id == *option),
                Ask::Question { .. } => None,
            };
            if let Some(chosen) = offered {
                page.say(out, Style::Chrome, &format!("  {}", effect_words(chosen)));
                page.quote(out, "  ", &text::lines(&chosen.label), true);
            } else {
                page.quote(out, "  ", &[text::inline(option.as_str())], true);
            }
        }
        Answer::Answers { answers } => {
            for value in answers.iter().flat_map(|one| &one.values) {
                page.quote(out, "  ", &text::lines(value), true);
            }
        }
    }
}

/// What became of a request.
pub(crate) fn resolution_rows(
    page: Page,
    state: &State,
    me: Option<&ActorId>,
    request: &Request,
    current: bool,
) -> Vec<Row> {
    let mut out = Vec::new();
    match request.status {
        // The answer box says what to do about it.
        RequestStatus::Pending => {}
        RequestStatus::Decided => {
            if let Some(decision) = &request.decision {
                page.line(
                    &mut out,
                    Style::Chrome,
                    &format!("  answered by {}:", actor_name(state, me, &decision.by)),
                );
                answer_rows(page, &mut out, request, &decision.answer);
                page.say(
                    &mut out,
                    Style::Chrome,
                    &format!("  {}", receipt_words(request, current)),
                );
            }
        }
        RequestStatus::Withdrawn => {
            let refused = matches!(
                request.reason,
                Some(WithdrawReason::ExpandsAccess | WithdrawReason::NotAnswerable)
            );
            let what = if refused {
                "refused by the host"
            } else {
                "withdrawn without an answer"
            };
            let why = match &request.reason {
                Some(WithdrawReason::Interrupted) => ASKED_TO_STOP.to_string(),
                Some(WithdrawReason::TurnEnded) => "the turn ended".to_string(),
                Some(WithdrawReason::Provider) => "the provider closed it".to_string(),
                Some(WithdrawReason::RunEnded) => "the provider run ended".to_string(),
                Some(WithdrawReason::ExpandsAccess) => "it might widen access".to_string(),
                Some(WithdrawReason::NotAnswerable) => "no answer can be given".to_string(),
                Some(WithdrawReason::Other(other)) => text::quoted(other, NAME_WIDTH),
                None => "no reason given".to_string(),
            };
            let words = format!("  {what}: {why}");
            // Someone else's words are clipped to one row, never wrapped.
            if matches!(request.reason, Some(WithdrawReason::Other(_))) {
                page.line(&mut out, Style::Chrome, &words);
            } else {
                page.say(&mut out, Style::Chrome, &words);
            }
        }
    }
    out
}

/// Whether a tool is running, in our words.
pub(crate) fn tool_status(state: &State, item: &Item, current: bool) -> Cow<'static, str> {
    let words = match &item.outcome {
        Some(outcome) => return ending(outcome, item.stopped_by.as_ref()),
        None => {
            let turn_over = item.turn.as_ref().is_some_and(|id| {
                state
                    .turns
                    .iter()
                    .any(|t| t.id == *id && t.outcome.is_some())
            });
            // A request that names this item holds it up.
            let held = state
                .requests
                .iter()
                .find(|r| r.status == RequestStatus::Pending && r.item.as_ref() == Some(&item.id));
            match held.map(|r| &r.ask) {
                _ if turn_over => tense(
                    current,
                    "still running, turn ended",
                    "was still running, turn ended",
                ),
                Some(Ask::Approval { .. }) => {
                    tense(current, "waiting for approval", "was waiting for approval")
                }
                Some(Ask::Question { .. }) => tense(
                    current,
                    "waiting for an answer",
                    "was waiting for an answer",
                ),
                None => tense(current, "running", "was running"),
            }
        }
    };
    words.into()
}

/// How a tool ended. It never says "you", because a person who stopped something need not
/// be the one who reads this.
fn ending(outcome: &ItemOutcome, stopped_by: Option<&StoppedBy>) -> Cow<'static, str> {
    let words = match outcome {
        ItemOutcome::Completed => "completed",
        ItemOutcome::Failed => "failed",
        ItemOutcome::Cancelled => match stopped_by {
            Some(StoppedBy::Person) => "stopped by a person",
            Some(StoppedBy::TimeLimit) => "stopped at its time limit",
            None | Some(StoppedBy::Unknown | StoppedBy::Other(_)) => "stopped, cause unknown",
        },
        ItemOutcome::NotRun if stopped_by.is_some() => "not run, cancelled before it started",
        // If it was refused, the request says by whom.
        ItemOutcome::NotRun => "not run",
        ItemOutcome::Ended => "ended, result unknown",
        ItemOutcome::Unresolved => "outcome unresolved",
        ItemOutcome::Other(word) => {
            return format!("unknown outcome {}", text::quoted(word, NAME_WIDTH)).into();
        }
    };
    words.into()
}

/// The same for what somebody said. Nothing means that this is all of it.
pub(crate) fn text_status(item: &Item) -> Option<Cow<'static, str>> {
    match item.outcome.as_ref()? {
        ItemOutcome::Completed => None,
        ItemOutcome::Unresolved => Some("cut off".into()),
        outcome => Some(ending(outcome, item.stopped_by.as_ref())),
    }
}

/// Whether this is a message that was never marked as ended although its turn has ended, so
/// that no more of it will come. A tool can go on past its turn.
pub(crate) fn left_open(state: &State, item: &Item) -> bool {
    let over = |t: &Turn| Some(&t.id) == item.turn.as_ref() && t.outcome.is_some();
    item.kind != ItemKind::Tool && item.outcome.is_none() && state.turns.iter().any(over)
}

/// What is said of such a message.
pub(crate) const CUT_OFF_HERE: &str = "cut off here";

/// The name shown on a tool's line: its own, quoted, or what sort it is.
pub(crate) fn tool_name(item: &Item) -> String {
    match &item.operation {
        Some(Operation::Tool { name, .. }) => text::quoted(name, NAME_WIDTH),
        Some(Operation::Command { .. }) => "command".to_string(),
        Some(Operation::FileChange { .. }) => "file change".to_string(),
        None => "without details".to_string(),
    }
}

/// The heading of a message-like item, without any streaming mark.
pub(crate) fn item_heading(state: &State, me: Option<&ActorId>, item: &Item) -> String {
    match &item.kind {
        ItemKind::UserMessage => item
            .by
            .as_ref()
            .map_or_else(|| "user".to_string(), |by| actor_name(state, me, by)),
        ItemKind::AgentMessage => "assistant".to_string(),
        ItemKind::Reasoning => "reasoning".to_string(),
        ItemKind::Notice | ItemKind::Limit => "notice".to_string(),
        ItemKind::Tool => format!("tool {}", tool_name(item)),
        ItemKind::Other(kind) => format!("item {}", text::quoted(kind, 24)),
    }
}

/// What happened to a message on its way to the provider, where that matters.
pub(crate) fn message_dispatch(item: &Item, current: bool) -> Option<&'static str> {
    match item.dispatch.as_ref()?.status {
        DispatchStatus::Acknowledged => None,
        DispatchStatus::Pending => Some(tense(
            current,
            "the provider has not confirmed this message",
            "the provider had not confirmed this message",
        )),
        DispatchStatus::Sent => Some("sent; the provider does not confirm receipt"),
        DispatchStatus::Closed => Some("closed by the provider; receipt is not confirmed"),
        DispatchStatus::Refused => Some("THE PROVIDER REFUSED THIS MESSAGE"),
        DispatchStatus::Unresolved => Some("unresolved whether the provider got this message"),
    }
}

fn item_rows(
    page: Page,
    state: &State,
    me: Option<&ActorId>,
    item: &Item,
    details: bool,
    current: bool,
    folder: Option<&Path>,
) -> Vec<Row> {
    let mut out = Vec::new();
    let empty = |l: &[String]| l.iter().all(String::is_empty);
    // Where no card shows the command, its line here does, all of it.
    let whole = state
        .requests
        .iter()
        .any(|r| answered::refused(state, r).is_some_and(|(id, _)| *id == item.id));
    if item.kind == ItemKind::Tool {
        // The status is ours and comes first, so a name cannot displace it.
        let exit = item
            .exit_code
            .map_or_else(String::new, |c| format!(" · exit {c}"));
        page.line(
            &mut out,
            Style::Chrome,
            &format!(
                "tool [{}{exit}] {}",
                tool_status(state, item, current),
                tool_name(item)
            ),
        );
        let output = text::lines(&item.text);
        if details {
            if let Some(operation) = &item.operation {
                operation_rows(page, &mut out, operation, false, None);
            }
            if !empty(&output) {
                page.say(&mut out, Style::Chrome, "output:");
                page.quote(&mut out, "  ", &output, false);
            }
        } else {
            let first = match &item.operation {
                Some(Operation::Command { command, .. }) => command,
                Some(Operation::Tool { input, .. }) => input,
                Some(Operation::FileChange { changes }) => changes.first().map_or("", |c| &c.path),
                None => "",
            };
            let first = match &item.operation {
                Some(Operation::FileChange { .. }) => paths::shown(folder, first),
                _ => first.into(),
            };
            if whole {
                page.quote(&mut out, "  ", &text::lines(&first), false);
            } else {
                let first = clip(&text::lines(&first)[0], page.width.saturating_sub(8));
                page.quote(&mut out, "  ", &[first], false);
            }
            if let Some(Operation::FileChange { changes }) = &item.operation {
                if let Some(to) = changes.first().and_then(|c| c.moved_to.as_ref()) {
                    let to = paths::shown(folder, to);
                    let to = clip(&text::lines(&to)[0], page.width.saturating_sub(8));
                    page.say(&mut out, Style::Chrome, "moved to:");
                    page.quote(&mut out, "  ", &[to], false);
                }
                if changes.len() > 1 {
                    let words = format!("  (files changed: {})", changes.len());
                    page.say(&mut out, Style::Chrome, &words);
                }
            }
            if !empty(&output) {
                let count = output.len();
                let words = format!("  (output lines: {count}; Ctrl-O shows details)");
                page.say(&mut out, Style::Chrome, &words);
            }
        }
        return out;
    }

    let left = left_open(state, item);
    let streaming = item.outcome.is_none() && !left;
    let more = if streaming {
        tense(current, " (streaming)", " (was streaming)").to_string()
    } else if left {
        format!(" ({CUT_OFF_HERE})")
    } else {
        text_status(item).map_or_else(String::new, |words| format!(" ({words})"))
    };
    page.line(
        &mut out,
        Style::Chrome,
        &format!("{}{more}:", item_heading(state, me, item)),
    );
    let lines = if streaming {
        text::streaming_lines(&item.text).0
    } else {
        text::lines(&item.text)
    };
    if item.kind == ItemKind::Reasoning && !details {
        page.say(
            &mut out,
            Style::Chrome,
            &format!("  ({} lines; Ctrl-O shows them)", lines.len()),
        );
    } else {
        page.quote(&mut out, "", &lines, true);
    }
    if let Some(words) = message_dispatch(item, current) {
        page.say(&mut out, Style::Chrome, &format!("  ({words})"));
    }
    out
}

/// One entry of the conversation: items and requests merged by sequence.
pub(crate) enum Entry<'a> {
    Item(&'a Item),
    Request(&'a Request),
    /// The sequence from which on the provider knows the conversation.
    FreshStart(u64),
}

/// Where lines that the view keeps in the conversation belong.
pub(crate) enum Spot {
    /// Under what became of this request.
    Request(RequestId),
    /// After everything up to this sequence.
    After(u64),
}

/// Where the provider began anew, said in the conversation.
pub(crate) fn fresh_start_rows(page: Page, out: &mut Vec<Row>, state: &State) {
    let words = format!("! {}", restart::started_again(state));
    page.say(out, Style::Alert, &words);
}

pub(crate) fn timeline(state: &State) -> Vec<Entry<'_>> {
    let items = state.items.iter().map(|i| (i.sequence, Entry::Item(i)));
    let start = state.fresh_start.map(|at| (at, Entry::FreshStart(at)));
    let requests = state
        .requests
        .iter()
        .map(|r| (r.sequence, Entry::Request(r)));
    let mut entries: Vec<(u64, Entry)> = items.chain(requests).chain(start).collect();
    entries.sort_by_key(|(sequence, _)| *sequence);
    entries.into_iter().map(|(_, e)| e).collect()
}

/// The whole conversation with the lines `kept` in it, and where `focus` sits.
pub(crate) fn transcript(
    page: Page,
    client: &Client,
    details: bool,
    focus: Option<&RequestId>,
    kept: &[(Spot, Vec<Row>)],
    here: &Here,
) -> (Vec<Row>, Option<std::ops::Range<usize>>) {
    let mut rows = Vec::new();
    let mut at = None;
    let (state, me) = (client.state(), client.actor());
    let current = *client.sync() == Sync::Live;
    // Details show every path whole.
    let folder = here.folder.as_deref().filter(|_| !details);
    // What was kept after `from` and before `to`, in the order it came.
    let between = |rows: &mut Vec<Row>, from: u64, to: u64| {
        for (spot, lines) in kept {
            if matches!(spot, Spot::After(at) if (from..to).contains(at)) {
                rows.extend_from_slice(lines);
            }
        }
    };
    let mut passed = 0;
    // What zrig could not take in is said once, and in full in the details.
    let mut not_known_said = false;
    for entry in timeline(state) {
        let sequence = match &entry {
            Entry::Item(item) => item.sequence,
            Entry::Request(request) => request.sequence,
            Entry::FreshStart(at) => *at,
        };
        between(&mut rows, passed, sequence);
        passed = sequence;
        match entry {
            Entry::FreshStart(_) => fresh_start_rows(page, &mut rows, state),
            Entry::Item(item) if !details && unknown::is_notice(item) => {
                if !std::mem::replace(&mut not_known_said, true) {
                    let words = format!("{} Details: Ctrl-O", unknown::words(state));
                    page.say(&mut rows, Style::Chrome, &words);
                }
            }
            Entry::Item(item) => {
                rows.extend(item_rows(page, state, me, item, details, current, folder));
                if !details {
                    for request in &state.requests {
                        if let Some((id, words)) = short_answer(state, me, request)
                            && *id == item.id
                        {
                            page.say(&mut rows, Style::Chrome, &format!("  {words}"));
                        }
                    }
                }
            }
            Entry::Request(request) => {
                // Its sentence stands under the tool's line. Details show the card.
                let short = !details
                    && focus != Some(&request.id)
                    && short_answer(state, me, request).is_some();
                let start = rows.len();
                let refused = client.unanswerable(request);
                let mut known = place(state, &request.id);
                if details {
                    known.push_str(&identity(request));
                }
                let refused = refused.as_ref();
                if !short {
                    let chance = if was_open(client, request) {
                        Chance::Never
                    } else {
                        Chance::Unless(refused)
                    };
                    rows.extend(request_rows(
                        page, request, state, chance, &known, current, folder,
                    ));
                    if focus == Some(&request.id) {
                        at = Some(start..rows.len());
                    }
                    if was_open(client, request) {
                        unanswered_rows(page, &mut rows);
                    } else {
                        rows.extend(resolution_rows(page, state, me, request, current));
                    }
                }
                for (spot, lines) in kept {
                    if matches!(spot, Spot::Request(id) if *id == request.id) {
                        rows.extend_from_slice(lines);
                    }
                }
            }
        }
    }
    between(&mut rows, passed, u64::MAX);
    if details && !client.connecting() {
        page.say(&mut rows, Style::Chrome, &usage::line(state, current));
    }
    (rows, at)
}

#[cfg(test)]
mod cut_off_words {
    #[test]
    fn rig_cmd_003_a_cut_off_message_is_said_as_in_the_shared_table() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../fixtures/text/cut-off.json")).unwrap();
        assert_eq!(table["words"].as_str(), Some(super::CUT_OFF_HERE));
    }
}
