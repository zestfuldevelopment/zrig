//! A turn is interrupted, and the provider says so late, never, after the host
//! has given up waiting, or after the turn has ended (RIG-CMD-003).
//!
//! No case depends on how fast the machine is: the provider goes on with its turn
//! and acknowledges the interrupt when it is told to, once both views show what has
//! to come first.

use super::{Stage, running};
use std::path::{Path, PathBuf};
use std::time::Duration;
use zrig_core::Sync;
use zrig_core::proto::{CommandBody, DispatchStatus, Interrupt, State, TurnOutcome};
use zrig_provider_fake::process::Told;

/// The time between the things that the provider does in these cases.
const PACE: Duration = Duration::from_millis(400);
/// How long the host waits for news of what it sent, if it is to give up.
const SHORT: Duration = Duration::from_millis(1000);
/// The same, if it must not give up. Longer than the views wait for anything.
const LONG: Duration = Duration::from_secs(600);

/// What a view shows of the interrupt, and how the turn has ended.
type Shown = (&'static str, Option<TurnOutcome>);

struct Case {
    name: &'static str,
    news: Duration,
    /// Everything that both views show, one after the other, and what the provider
    /// is told once both show it.
    shows: &'static [(Shown, Option<Told>)],
}

const COMPLETED: Option<TurnOutcome> = Some(TurnOutcome::Completed);
const INTERRUPTED: Option<TurnOutcome> = Some(TurnOutcome::Interrupted);

const CASES: [Case; 4] = [
    Case {
        name: "acknowledged after a delay",
        news: LONG,
        shows: &[
            (("requested", None), Some(Told::Confirm)),
            (("acknowledged", None), None),
            (("acknowledged", INTERRUPTED), None),
        ],
    },
    Case {
        name: "never acknowledged",
        news: SHORT,
        shows: &[
            (("requested", None), None),
            (("unresolved", None), Some(Told::GoOn)),
            (("unresolved", COMPLETED), None),
        ],
    },
    Case {
        name: "acknowledged after the host had given up",
        news: SHORT,
        shows: &[
            (("requested", None), None),
            (("unresolved", None), Some(Told::Confirm)),
            (("acknowledged", None), None),
            (("acknowledged", INTERRUPTED), None),
        ],
    },
    Case {
        name: "after the turn had ended",
        news: LONG,
        shows: &[
            (("requested", None), Some(Told::GoOn)),
            (("requested", COMPLETED), Some(Told::Confirm)),
            (("acknowledged", COMPLETED), None),
        ],
    },
];

/// The file whose presence tells the provider this.
fn file(record: &Path, told: Told) -> PathBuf {
    record.with_extension(match told {
        Told::Confirm => "confirm",
        Told::GoOn => "go-on",
    })
}

/// What the provider with this record is told, each thing once.
pub(super) fn heard(record: &Path) -> impl FnMut() -> Option<Told> + use<> {
    let mut left: Vec<_> = [Told::Confirm, Told::GoOn]
        .map(|told| (file(record, told), told))
        .into();
    move || {
        let at = left.iter().position(|(file, _)| file.exists())?;
        Some(left.remove(at).1)
    }
}

impl Stage {
    pub fn interrupt(&mut self) -> Result<String, String> {
        let mut told = Vec::new();
        for case in &CASES {
            let said = |why| format!("{}: {why}", case.name);
            let mut stage =
                Stage::open_interrupted(&self.launch.program, PACE, case.news).map_err(said)?;
            stage.interrupted(case).map_err(said)?;
            // It counts the provider's record again once nothing can be added.
            stage.close().map_err(said)?;
            let mut words: Vec<&str> = case.shows.iter().map(|((word, _), _)| *word).collect();
            words.dedup();
            told.push(format!("{} ({})", case.name, words.join(", ")));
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
        // Only what has reached the provider can be acknowledged late.
        self.counted()?;

        let mut before = None;
        for (expected, told) in case.shows {
            let phone = self.phone.as_mut().ok_or("no phone")?;
            for (who, view) in [("the terminal", &mut self.terminal), ("the phone", phone)] {
                // Looked at before each event that the view takes, so none is missed.
                let what = format!("{expected:?} after {before:?}");
                view.until(&what, |replica| shown(replica.state()) != before)?;
                let now = shown(view.state());
                if now != Some(*expected) {
                    return Err(format!("{who} showed {now:?} and not {what}"));
                }
            }
            before = Some(*expected);
            if let Some(told) = told {
                std::fs::write(file(&self.record, *told), "").map_err(|e| e.to_string())?;
            }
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
        let phone = self.phone.as_ref().ok_or("no phone")?;
        if self.terminal.state() != phone.state() {
            return Err("the two hold different state".into());
        }
        if shown(phone.state()) != before {
            let now = shown(phone.state());
            return Err(format!("both showed {now:?} after {before:?}"));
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
