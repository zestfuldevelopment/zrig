//! A turn is interrupted, and the provider says so late, never, after the host
//! has given up waiting, or after the turn has ended (RIG-CMD-003).

use super::{Stage, running};
use std::cell::RefCell;
use std::time::Duration;
use zrig_core::proto::{CommandBody, DispatchStatus, Interrupt, State, TurnOutcome};
use zrig_core::{Replica, Sync};

/// The time between the things that the provider does in these cases.
const PACE: Duration = Duration::from_millis(400);

struct Case {
    name: &'static str,
    /// When the provider acknowledges an interrupt, if it ever does.
    acknowledges: Option<Duration>,
    /// How long the host waits for news of what it sent.
    news: Duration,
    /// What both views show one after the other.
    shows: &'static [&'static str],
    turn: TurnOutcome,
}

const CASES: [Case; 4] = [
    Case {
        name: "acknowledged after a delay",
        acknowledges: Some(Duration::from_millis(1200)),
        news: Duration::from_secs(30),
        shows: &["requested", "acknowledged"],
        turn: TurnOutcome::Interrupted,
    },
    Case {
        name: "never acknowledged",
        acknowledges: None,
        news: Duration::from_millis(1500),
        shows: &["requested", "unresolved"],
        turn: TurnOutcome::Completed,
    },
    Case {
        name: "acknowledged after the host had given up",
        acknowledges: Some(Duration::from_millis(2000)),
        news: Duration::from_millis(1000),
        shows: &["requested", "unresolved", "acknowledged"],
        turn: TurnOutcome::Interrupted,
    },
    Case {
        name: "after the turn had ended",
        acknowledges: Some(Duration::from_secs(7)),
        news: Duration::from_secs(30),
        shows: &["requested", "acknowledged"],
        turn: TurnOutcome::Completed,
    },
];

/// What a view shows of the interrupt, and how the turn has ended.
type Shown = (&'static str, Option<TurnOutcome>);

impl Stage {
    pub fn interrupt(&mut self) -> Result<String, String> {
        let mut told = Vec::new();
        for case in &CASES {
            let said = |why| format!("{}: {why}", case.name);
            let mut stage =
                Stage::open_interrupted(&self.launch.program, PACE, case.acknowledges, case.news)
                    .map_err(said)?;
            stage.interrupted(case).map_err(said)?;
            // It counts the provider's record again once nothing can be added.
            stage.close().map_err(said)?;
            told.push(format!("{} ({})", case.name, case.shows.join(", ")));
        }
        Ok(format!(
            "interrupted four times, each on a session of its own: {}. Both views showed the same \
             at each point, and the provider got one interrupt each time",
            told.join("; ")
        ))
    }

    fn interrupted(&mut self, case: &Case) -> Result<(), String> {
        self.attach()?;
        self.ask_for_work()?;
        let phone = self.phone.as_mut().ok_or("no phone")?;
        phone.until("a running command", |replica| {
            *replica.sync() == Sync::Live && running(replica.state())
        })?;
        let turn = phone.state().turns.last().ok_or("no turn")?.id.clone();
        phone.send(CommandBody::Interrupt(Interrupt { turn }))?;
        self.sent.interrupts += 1;

        let ends = case.shows.last().copied();
        let mut histories = Vec::new();
        for view in [&mut self.terminal, phone] {
            // Looked at before each event that the view takes, so none is missed.
            let history: RefCell<Vec<Shown>> = RefCell::default();
            view.until("the last of the interrupt", |replica: &Replica| {
                let Some(now) = shown(replica.state()) else {
                    return false;
                };
                let mut history = history.borrow_mut();
                if history.last() != Some(&now) {
                    history.push(now);
                }
                Some(now.0) == ends && now.1.is_some()
            })?;
            histories.push(history.into_inner());
        }
        let desk = &histories[0];
        if histories[1] != *desk {
            return Err(format!("the views showed {histories:?}"));
        }
        let mut words: Vec<&str> = desk.iter().map(|shown| shown.0).collect();
        words.dedup();
        let turn = desk.last().and_then(|shown| shown.1);
        if words != case.shows || turn != Some(case.turn) {
            return Err(format!("both showed {desk:?}"));
        }
        // The case of that name, and not one where the word came in time.
        let still_asked = desk.contains(&("requested", Some(TurnOutcome::Completed)));
        if case.turn == TurnOutcome::Completed && case.acknowledges.is_some() && !still_asked {
            return Err(format!("the turn did not end first: {desk:?}"));
        }
        let phone = self.phone.as_mut().ok_or("no phone")?;
        let head = self.terminal.cursor().max(phone.cursor());
        for view in [&mut self.terminal, phone] {
            view.until("the same place", |replica| {
                replica
                    .cursor()
                    .is_some_and(|cursor| cursor.sequence >= head)
            })?;
        }
        if self.terminal.state() != self.phone.as_ref().ok_or("no phone")?.state() {
            return Err("the two hold different state".into());
        }
        self.counted()
    }
}

fn shown(state: &State) -> Option<Shown> {
    let turn = state.turns.last()?;
    let interrupt = turn.interrupts.first()?;
    let status = interrupt.dispatch.as_ref().map(|dispatch| dispatch.status);
    let word = match status {
        None | Some(DispatchStatus::Pending | DispatchStatus::Sent) => "requested",
        Some(DispatchStatus::Acknowledged) => "acknowledged",
        Some(DispatchStatus::Unresolved) => "unresolved",
        Some(DispatchStatus::Refused) => "refused",
        Some(DispatchStatus::Closed) => "closed",
    };
    Some((word, turn.outcome))
}
