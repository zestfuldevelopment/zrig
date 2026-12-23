//! Runs the session logic of `zrig-core` in the host.

use serde_json::value::{RawValue, to_raw_value};
use zrig_core::{Input, Session, Signal, Task};
use zrig_proto::{Event, State};

use crate::host::{Cause, Decision, Ids, Logic, Reply};

/// What the driver of the provider reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Run {
    /// Asks for a run. The answer is `Task::StartRun`, unless one is live.
    Start {
        label: String,
    },
    Signal {
        run: u64,
        signal: Signal,
    },
}

impl Logic for Session {
    type Provider = Run;
    type Effect = Task;

    fn new() -> Self {
        Session::new()
    }

    fn load(saved: &RawValue) -> Result<Self, String> {
        // The parser's own message can quote content.
        serde_json::from_str(saved.get())
            .map_err(|error| format!("{:?} error in the saved session", error.classify()))
    }

    fn save(&self) -> Result<Box<RawValue>, String> {
        to_raw_value(self).map_err(|error| error.to_string())
    }

    fn decide(&self, cause: Cause<Run>, ids: &mut Ids) -> Decision<Task> {
        let input = match cause {
            Cause::Created => Input::Created,
            Cause::Restarted { .. } => Input::Restarted,
            Cause::Admit { actor, label, can } => Input::Admit { actor, label, can },
            Cause::Revoke { actor } => Input::Revoke { actor },
            Cause::Command {
                actor,
                command,
                digest,
            } => Input::Command {
                actor,
                command,
                digest,
            },
            Cause::Provider(Run::Start { label }) => Input::StartRun { label },
            Cause::Provider(Run::Signal { run, signal }) => Input::Signal { run, signal },
            Cause::Tick => return Decision::default(),
        };
        let step = Session::decide(self, input, &mut || ids.text());
        Decision {
            events: step.events,
            effects: step.tasks,
            reply: step.reply.map(|reply| Reply {
                outcome: reply.outcome,
                recorded: reply.recorded,
            }),
        }
    }

    fn apply(&mut self, event: &Event) {
        Session::apply(self, event);
    }

    fn state(&self) -> &State {
        Session::state(self)
    }
}
