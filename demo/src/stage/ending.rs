//! A request is open, and two things happen to it one after the other: its turn
//! ends, the turn is interrupted, the provider exits, or a client answers
//! (RIG-CMD-006).

use super::{Stage, command, conflict, decide, pending};
use std::path::PathBuf;
use std::time::Duration;
use zrig_core::proto::{
    CommandBody, Interrupt, Outcome, Reason, RequestStatus, RunStatus, State, TurnOutcome,
    WithdrawReason,
};
use zrig_core::{Replica, Sync};

/// The time between the things that the provider does in these cases.
const PACE: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Happens {
    Answer,
    TurnEnd,
    Interrupt,
    Exit,
}

/// What the scripted provider does of its own accord in a case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Provider {
    /// Waits for the answer, and takes an interrupt.
    Waits,
    /// The same, but once answered it does not end the turn by itself. So the interrupt
    /// or the exit comes first however slow the machine is.
    Holds,
    /// Ends the turn a while after it asked, with the request still open.
    EndsTurn,
    /// Waits for the answer, and takes no notice of an interrupt.
    Deaf,
}

/// Which comes first, which second, and how that is told.
const CASES: [(Happens, Happens, &str); 8] = [
    (
        Happens::TurnEnd,
        Happens::Answer,
        "the turn ends, then an answer",
    ),
    (
        Happens::Answer,
        Happens::TurnEnd,
        "an answer, then the turn ends",
    ),
    (
        Happens::Interrupt,
        Happens::Answer,
        "an interrupt, then an answer",
    ),
    (
        Happens::Answer,
        Happens::Interrupt,
        "an answer, then an interrupt",
    ),
    (
        Happens::Exit,
        Happens::Answer,
        "the provider exits, then an answer",
    ),
    (
        Happens::Answer,
        Happens::Exit,
        "an answer, then the provider exits",
    ),
    (
        Happens::TurnEnd,
        Happens::Interrupt,
        "the turn ends, then an interrupt",
    ),
    (
        Happens::Interrupt,
        Happens::TurnEnd,
        "an interrupt, then the turn ends",
    ),
];

/// The file whose presence makes the provider exit.
pub(super) fn exit_file(record: &std::path::Path) -> PathBuf {
    record.with_extension("exit")
}

impl Stage {
    pub fn endings(&mut self) -> Result<String, String> {
        for (first, second, name) in CASES {
            let said = |why| format!("{name}: {why}");
            let provider = match (first, second) {
                (Happens::TurnEnd, _) => Provider::EndsTurn,
                (Happens::Interrupt, Happens::TurnEnd) => Provider::Deaf,
                (Happens::Answer, Happens::Interrupt | Happens::Exit) => Provider::Holds,
                _ => Provider::Waits,
            };
            let mut stage =
                Stage::open_ending(&self.launch.program, PACE, provider).map_err(said)?;
            stage.ending(first, second).map_err(said)?;
            // It counts the provider's record again once nothing can be added.
            stage.close().map_err(said)?;
        }
        let names: Vec<&str> = CASES.iter().map(|case| case.2).collect();
        Ok(format!(
            "with a request open, on a session of its own each time: {}. Where the answer came \
             second, the request was withdrawn with the reason recorded, the answer rejected and \
             the provider got none. Where it came first, there is one decision, and the opposite \
             answer sent afterwards was rejected as already decided. An interrupt after the turn \
             had ended was rejected",
            names.join("; ")
        ))
    }

    fn ending(&mut self, first: Happens, second: Happens) -> Result<(), String> {
        self.attach()?;
        self.ask_for_work()?;
        let open =
            |replica: &Replica| *replica.sync() == Sync::Live && pending(replica.state()).is_some();
        self.terminal.until("a request", open)?;
        let head = self.terminal.cursor();
        let phone = self.phone.as_mut().ok_or("no phone")?;
        phone.until("the same request", |replica| {
            open(replica) && replica.cursor().is_some_and(|c| c.sequence >= head)
        })?;
        let request = pending(phone.state()).ok_or("no request")?.clone();
        let turn = phone.state().turns.last().ok_or("no turn")?.id.clone();
        let interrupt = CommandBody::Interrupt(Interrupt { turn });

        // Both made now, while the request is open, and sent only when due.
        let allow = phone.prepare(decide(&request, conflict::allowed(&request, true)?))?;
        let deny = decide(&request, conflict::allowed(&request, false)?);
        let deny = self.terminal.prepare(deny)?;
        let late_interrupt = self.terminal.prepare(interrupt.clone())?;

        for (place, what) in [first, second].into_iter().enumerate() {
            match what {
                // Sent below, after what comes first has been recorded.
                Happens::Answer if place == 1 => {}
                Happens::Answer => {
                    let phone = self.phone.as_mut().ok_or("no phone")?;
                    phone.deliver(&allow)?;
                    let answered = phone.answered(&allow)?;
                    if answered != Some(Outcome::Accepted) {
                        return Err(format!("the answer got {answered:?}"));
                    }
                    self.sent.answers += 1;
                    self.sent.runs += 1;
                    // The provider has taken the answer and gone on.
                    self.both("the next command", |state| {
                        command(state, "make lint").is_some()
                    })?;
                }
                Happens::Interrupt if first == Happens::TurnEnd => {
                    self.terminal.deliver(&late_interrupt)?;
                    let answered = self.terminal.answered(&late_interrupt)?;
                    let rejected = Some(Outcome::Rejected {
                        reason: Reason::TurnEnded,
                    });
                    if answered != rejected {
                        return Err(format!("the interrupt got {answered:?}"));
                    }
                }
                Happens::Interrupt => {
                    self.terminal.send(interrupt.clone())?;
                    self.sent.interrupts += 1;
                    self.both("the interrupt", |state| {
                        state.turns.last().is_some_and(|t| !t.interrupts.is_empty())
                    })?;
                }
                Happens::TurnEnd => {
                    self.both("the end of the turn", |state| {
                        state.turns.last().is_some_and(|t| t.outcome.is_some())
                    })?;
                }
                Happens::Exit => {
                    std::fs::write(exit_file(&self.record), "").map_err(|e| e.to_string())?;
                    self.both("the end of the run", |state| {
                        state
                            .run
                            .as_ref()
                            .is_some_and(|run| run.status == RunStatus::Ended)
                    })?;
                }
            }
        }
        self.both("the end of the turn", |state| {
            state.turns.last().is_some_and(|t| t.outcome.is_some())
        })?;

        let (status, reason, answer, refused) = match first {
            Happens::Answer => (RequestStatus::Decided, None, &deny, Reason::AlreadyDecided),
            other => {
                let reason = match other {
                    Happens::TurnEnd => WithdrawReason::TurnEnded,
                    Happens::Interrupt => WithdrawReason::Interrupted,
                    _ => WithdrawReason::RunEnded,
                };
                (
                    RequestStatus::Withdrawn,
                    Some(reason),
                    &allow,
                    Reason::Withdrawn,
                )
            }
        };
        let answered = if first == Happens::Answer {
            self.terminal.deliver(answer)?;
            self.terminal.answered(answer)?
        } else {
            let phone = self.phone.as_mut().ok_or("no phone")?;
            phone.deliver(answer)?;
            phone.answered(answer)?
        };
        if answered != Some(Outcome::Rejected { reason: refused }) {
            return Err(format!("the answer sent afterwards got {answered:?}"));
        }

        let head = self.terminal.cursor();
        let phone = self.phone.as_mut().ok_or("no phone")?;
        let head = head.max(phone.cursor());
        for view in [&mut self.terminal, phone] {
            view.until("the same place", |replica| {
                replica.cursor().is_some_and(|c| c.sequence >= head)
            })?;
        }
        let state = self.terminal.state();
        if state != self.phone.as_ref().ok_or("no phone")?.state() {
            return Err("the two hold different state".into());
        }
        let now = state.requests.iter().find(|r| r.id == request.id);
        let now = now.ok_or("the request is gone")?;
        let by = now.decision.as_ref().map(|decision| decision.by.as_str());
        let decided = (first == Happens::Answer).then_some(super::PHONE);
        if now.status != status || now.reason != reason || by != decided {
            return Err(format!(
                "the request is {:?}, {:?}, decided by {by:?}",
                now.status, now.reason
            ));
        }
        let id = serde_json::to_value(&request.id).map_err(|e| e.to_string())?;
        let refused = serde_json::to_value(&answer.id).map_err(|e| e.to_string())?;
        let logged = |kind: &str, member: &str, value: &serde_json::Value| {
            let events = self.terminal.had.events.iter();
            events
                .filter(|event| event["kind"] == kind && event["body"][member] == *value)
                .count()
        };
        // Exactly one decision, or a withdrawal and no decision.
        let decisions = logged("request.decided", "request", &id);
        if decisions != usize::from(first == Happens::Answer) {
            return Err(format!("the log holds {decisions} decisions"));
        }
        if first == Happens::Answer && logged("request.withdrawn", "request", &id) != 0 {
            return Err("the log withdraws a request that was decided".into());
        }
        if logged("dispatch.intended", "command", &refused) != 0 {
            return Err("the log holds a dispatch of the rejected answer".into());
        }
        let outcome = state.turns.last().and_then(|turn| turn.outcome);
        let expected = match (first, second) {
            (Happens::Exit, _) | (_, Happens::Exit) => TurnOutcome::Lost,
            (Happens::TurnEnd, _) | (_, Happens::TurnEnd) => TurnOutcome::Completed,
            _ => TurnOutcome::Interrupted,
        };
        if outcome != Some(expected) {
            return Err(format!("the turn ended as {outcome:?}"));
        }
        self.counted()
    }

    /// Waits until each client's state is `so`.
    fn both(&mut self, what: &str, so: impl Fn(&State) -> bool) -> Result<(), String> {
        let phone = self.phone.as_mut().ok_or("no phone")?;
        for view in [&mut self.terminal, phone] {
            view.until(what, |replica| so(replica.state()))?;
        }
        Ok(())
    }
}
