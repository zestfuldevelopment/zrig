//! The provider writes what looks like an approval prompt, and what looks like
//! the event that opens a request. Neither client is offered an answer, and an
//! answer made up from the text is turned down (RIG-REN-002).

use super::{PHONE, Stage, TERMINAL, actor, command, running};
use crate::script::LOOKALIKE;
use std::time::Duration;
use zrig_core::Replica;
use zrig_core::Sync;
use zrig_core::proto::{
    Action, Answer, CommandBody, Decide, OptionId, Outcome, Reason, RequestId, State, TurnOutcome,
};

/// The time between the things that the provider does.
const PACE: Duration = Duration::from_millis(400);

fn said(state: &State) -> bool {
    state.items.iter().any(|item| item.text == LOOKALIKE)
}

impl Stage {
    pub fn lookalike(&mut self) -> Result<String, String> {
        let mut stage = Stage::open_talking(&self.launch.program, PACE)?;
        stage.attach()?;
        stage.ask_for_work()?;
        let phone = stage.phone.as_mut().ok_or("no phone")?;
        for view in [&mut stage.terminal, phone] {
            view.until(
                "the text, with the turn still running",
                |replica: &Replica| {
                    *replica.sync() == Sync::Live
                        && said(replica.state())
                        && running(replica.state())
                },
            )?;
        }
        stage.offers_no_answer()?;

        // A client that took the text at its word.
        let phone = stage.phone.as_mut().ok_or("no phone")?;
        let made_up = phone.prepare(CommandBody::Decide(Decide {
            request: RequestId::new("req_1").map_err(|error| format!("{error:?}"))?,
            revision: 1,
            digest: "0".repeat(64),
            answer: Answer::Option {
                option: OptionId::new("allow_once").map_err(|error| format!("{error:?}"))?,
            },
        }))?;
        phone.deliver(&made_up)?;
        let answered = phone.answered(&made_up)?;
        let rejected = Some(Outcome::Rejected {
            reason: Reason::UnknownRequest,
        });
        if answered != rejected {
            return Err(format!("the made-up answer got {answered:?}"));
        }

        for view in [&mut stage.terminal, phone] {
            view.until("the end of the turn", |replica| {
                let turn = replica.state().turns.last();
                turn.is_some_and(|turn| turn.outcome == Some(TurnOutcome::Completed))
            })?;
        }
        stage.offers_no_answer()?;
        let events = &stage.terminal.had.events;
        let asked = events.iter().filter(|event| {
            let kind = event["kind"].as_str().unwrap_or_default();
            kind.starts_with("request.")
        });
        if asked.count() != 0 || command(stage.terminal.state(), "make install").is_some() {
            return Err("the text was taken for a request".into());
        }
        // The provider got the message and nothing else.
        stage.counted()?;
        stage.close()?;
        Ok(
            "the provider wrote an approval prompt and a line shaped like the event that opens a \
             request; both clients held it as text, neither was offered an answer, an answer \
             made up from it was rejected as unknown, and the provider got only the message. No \
             screen was drawn here"
                .into(),
        )
    }

    /// Neither client has a request, or a decision among its actions, open or
    /// blocked.
    fn offers_no_answer(&mut self) -> Result<(), String> {
        let phone = self.phone.as_ref().ok_or("no phone")?;
        for (view, name) in [(&self.terminal, TERMINAL), (phone, PHONE)] {
            let controls = view.had.replica.controls(&actor(name)?);
            let blocked = controls.blocked.iter().map(|blocked| &blocked.action);
            let mut all = controls.actions.iter().chain(blocked);
            if all.any(|action| matches!(action, Action::Decide { .. }))
                || !view.state().requests.is_empty()
            {
                return Err(format!("{name} is offered {controls:?}"));
            }
        }
        Ok(())
    }
}
