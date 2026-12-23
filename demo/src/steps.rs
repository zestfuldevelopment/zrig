//! The steps of the run, as ZRIG-22 plans them, and the linked run with a
//! real terminal view and the iOS app, which is a command of its own.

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

pub struct Step {
    /// What the step shows, for somebody watching.
    pub shows: &'static str,
    /// The matrix rows it is evidence for.
    pub rows: &'static [&'static str],
    pub run: fn() -> Outcome,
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

fn needs_the_host() -> Outcome {
    Outcome::Blocked(
        "needs a host that runs a provider with the session logic (ZRIG-12, ZRIG-33, ZRIG-35)"
            .into(),
    )
}

fn needs_a_recorded_log() -> Outcome {
    Outcome::Blocked(
        "needs a log recorded from a host; `zrig-demo redeliver` runs it on a log given by hand"
            .into(),
    )
}

/// Has its own command, so that the run without it never stands for it.
pub const LINKED: Step = Step {
    shows: "A terminal and the iPhone app on one session, one of them leaving and returning",
    rows: &["RIG-SES-001", "RIG-REN-001"],
    run: || {
        Outcome::Blocked(
            "needs a terminal on a real host (ZRIG-36) and the iPhone steps (ZRIG-37)".into(),
        )
    },
};

/// In order. None runs a host yet.
pub const STEPS: &[Step] = &[
    Step {
        shows: "Two clients attach: one provider start, one session, local listeners only",
        rows: &["RIG-SES-001", "RIG-PRIV-001"],
        run: needs_the_host,
    },
    Step {
        shows: "Text that looks like an approval gives neither view a control",
        rows: &["RIG-REN-002"],
        run: needs_the_host,
    },
    Step {
        shows: "The phone leaves during a tool call, returns and gets exactly what it missed",
        rows: &["RIG-SES-002", "RIG-EVT-002", "RIG-REN-001"],
        run: needs_the_host,
    },
    Step {
        shows: "The phone's events again, twice over and out of order: the same state",
        rows: &["RIG-EVT-002"],
        run: needs_a_recorded_log,
    },
    Step {
        shows: "A decision whose reply is lost is sent again, and reaches the provider once",
        rows: &["RIG-CMD-001"],
        run: needs_the_host,
    },
    Step {
        shows: "Opposite decisions on one approval: one result, which both see",
        rows: &["RIG-CMD-002"],
        run: needs_the_host,
    },
    Step {
        shows: "The phone answers a question while the desk competes",
        rows: &["RIG-CMD-002"],
        run: needs_the_host,
    },
    Step {
        shows: "Interrupt, acknowledged late, never, after the turn: both views agree",
        rows: &["RIG-CMD-003"],
        run: needs_the_host,
    },
    Step {
        shows: "A turn end, an interrupt and a provider exit, before and after a decision",
        rows: &["RIG-CMD-006"],
        run: needs_the_host,
    },
    Step {
        shows: "The host restarts, and a command sent again gets its first result",
        rows: &["RIG-CMD-005"],
        run: needs_the_host,
    },
    Step {
        shows: "The phone is revoked and gets nothing more, while the desk carries on",
        rows: &["RIG-AUTH-002"],
        run: needs_the_host,
    },
];

#[cfg(test)]
mod tests {
    use super::{LINKED, Outcome, STEPS, exit_code};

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
        let outcomes: Vec<Outcome> = STEPS.iter().map(|step| (step.run)()).collect();
        assert_ne!(exit_code(&outcomes), 0);
        assert_eq!(exit_code(&[(LINKED.run)()]), 2);
    }
}
