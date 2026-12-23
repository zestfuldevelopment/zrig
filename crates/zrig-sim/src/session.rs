//! The real session logic of `zrig-core`, as the host drives it.

use serde_json::value::{RawValue, to_raw_value};
use zrig_core::proto::{Event, State};
use zrig_core::{Input, Session, Signal, Step, Task};
use zrig_host::host::{Cause, Decision, Ids, Logic, Reply};

/// Nothing is added to what [`Session`] decides, so a finding is about that or
/// about the host.
pub struct Real(Session);

/// What the driver tells the logic about the provider.
pub enum News {
    StartRun { label: String },
    Signal { run: u64, signal: Signal },
}

impl Logic for Real {
    type Provider = News;
    type Effect = Task;

    fn new() -> Self {
        Self(Session::new())
    }

    fn load(saved: &RawValue) -> Result<Self, String> {
        let session = serde_json::from_str(saved.get()).map_err(|e| e.to_string())?;
        Ok(Self(session))
    }

    fn save(&self) -> Result<Box<RawValue>, String> {
        to_raw_value(&self.0).map_err(|e| e.to_string())
    }

    fn state(&self) -> &State {
        self.0.state()
    }

    fn apply(&mut self, event: &Event) {
        self.0.apply(event);
    }

    fn decide(&self, cause: Cause<News>, ids: &mut Ids) -> Decision<Task> {
        let input = match cause {
            Cause::Created => Input::Created,
            // The host itself writes that events were lost.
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
            Cause::Provider(News::StartRun { label }) => Input::StartRun { label },
            Cause::Provider(News::Signal { run, signal }) => Input::Signal { run, signal },
            Cause::Tick => return Decision::default(),
        };
        let Step {
            events,
            tasks,
            reply,
        } = self.0.decide(input, &mut || ids.text());
        Decision {
            events,
            effects: tasks,
            reply: reply.map(|r| Reply {
                outcome: r.outcome,
                recorded: r.recorded,
            }),
        }
    }
}
