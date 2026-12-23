//! The steps of the run, as ZRIG-22 plans them. `first` is the first
//! demonstration, `run` the whole M0 run without a screen, and `linked` the run
//! with a real terminal view and the iOS app.

use crate::stage::Stage;

/// What a step came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Met(String),
    NotMet(String),
    /// Something it needs is not there. The text says what.
    Blocked(String),
}

impl Outcome {
    pub fn word(&self) -> &'static str {
        match self {
            Self::Met(_) => "met",
            Self::NotMet(_) => "not met",
            Self::Blocked(_) => "blocked",
        }
    }

    pub fn observed(&self) -> &str {
        match self {
            Self::Met(text) | Self::NotMet(text) | Self::Blocked(text) => text,
        }
    }
}

/// How a step comes to its outcome.
#[derive(Clone, Copy)]
pub enum How {
    /// On the stage that the steps before it left.
    Runs(fn(&mut Stage) -> Result<String, String>),
    /// It cannot run yet. The text says what it waits for.
    Waits(&'static str),
}

pub struct Step {
    /// What the step shows, for somebody watching.
    pub shows: &'static str,
    /// The matrix rows it is evidence for.
    pub rows: &'static [&'static str],
    pub how: How,
}

/// Exit 0 only when there is something to show and every step was met.
pub fn exit_code(outcomes: &[Outcome]) -> u8 {
    if outcomes.iter().any(|o| matches!(o, Outcome::NotMet(_))) {
        1
    } else if outcomes.is_empty() || outcomes.iter().any(|o| matches!(o, Outcome::Blocked(_))) {
        2
    } else {
        0
    }
}

const NOT_WRITTEN: How = How::Waits("not written yet");

const ATTACH: Step = Step {
    shows: "A terminal and a phone attach: one provider start, one session",
    rows: &["RIG-SES-001"],
    how: How::Runs(Stage::attach),
};
const AWAY: Step = Step {
    shows: "The phone leaves while a command runs, returns and gets each missed event once",
    rows: &["RIG-EVT-002"],
    how: How::Runs(Stage::leave_and_return),
};
const SENDER_AWAY: Step = Step {
    shows: "The phone sends a message and leaves during the tool call; the terminal completes it",
    rows: &["RIG-SES-002", "RIG-EVT-002"],
    how: How::Runs(Stage::sender_leaves),
};
const ANSWER: Step = Step {
    shows: "The phone approves; the terminal sees the outcome, and both hold the same state",
    rows: &["RIG-SES-001"],
    how: How::Runs(Stage::answer),
};

/// The first demonstration, without its two real views. It is not M0.
pub const FIRST: &[Step] = &[ATTACH, AWAY, ANSWER];

/// The M0 run without a screen, in order.
pub const RUN: &[Step] = &[
    ATTACH,
    Step {
        shows: "Text that looks like an approval gives neither view a control",
        rows: &["RIG-REN-002"],
        how: NOT_WRITTEN,
    },
    SENDER_AWAY,
    ANSWER,
    Step {
        shows: "The phone's events again, twice over and out of order: the same state",
        rows: &["RIG-EVT-002"],
        how: How::Runs(Stage::redeliver),
    },
    Step {
        shows: "A decision whose reply is lost is sent again, and reaches the provider once",
        rows: &["RIG-CMD-001"],
        how: How::Runs(Stage::lost_reply),
    },
    Step {
        shows: "Opposite decisions on one approval: one result, which both see",
        rows: &["RIG-CMD-002"],
        how: How::Runs(Stage::opposite_decisions),
    },
    Step {
        shows: "The phone answers a question while the desk competes",
        rows: &["RIG-CMD-002"],
        how: How::Runs(Stage::question),
    },
    Step {
        shows: "Interrupt, acknowledged late, never, after the turn: both views agree",
        rows: &["RIG-CMD-003"],
        how: How::Runs(Stage::interrupt),
    },
    Step {
        shows: "A turn end, an interrupt and a provider exit, before and after a decision",
        rows: &["RIG-CMD-006"],
        how: How::Runs(Stage::endings),
    },
    Step {
        shows: "The host restarts, and a command sent again gets its first result",
        rows: &["RIG-CMD-005"],
        how: How::Runs(Stage::restarted),
    },
    Step {
        shows: "The phone is revoked and gets nothing more, while the desk carries on",
        rows: &["RIG-AUTH-002"],
        how: How::Runs(Stage::revoke),
    },
];

/// Has its own command, so that the run without it never stands for it.
pub const LINKED: &[Step] = &[Step {
    shows: "A terminal and the iPhone app on one session, one of them leaving and returning",
    rows: &["RIG-SES-001", "RIG-REN-001"],
    how: How::Waits("needs a terminal on a real host (ZRIG-36) and the iPhone steps (ZRIG-37)"),
}];

#[cfg(test)]
mod tests {
    use super::{How, LINKED, Outcome, RUN, exit_code};

    #[test]
    fn rig_plat_001_nothing_passes_by_being_skipped() {
        let met = Outcome::Met(String::new());
        let not = Outcome::NotMet(String::new());
        let blocked = Outcome::Blocked(String::new());
        assert_eq!(exit_code(std::slice::from_ref(&met)), 0);
        assert_eq!(exit_code(&[]), 2);
        assert_eq!(exit_code(&[met.clone(), blocked.clone()]), 2);
        assert_eq!(exit_code(&[blocked, not.clone()]), 1);
        assert_eq!(exit_code(&[not, met]), 1);
        // While a step of a command waits, the command cannot exit 0.
        for steps in [RUN, LINKED] {
            assert!(steps.iter().any(|step| matches!(step.how, How::Waits(_))));
        }
    }
}
