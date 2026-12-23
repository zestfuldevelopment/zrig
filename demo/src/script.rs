//! What the scripted provider does: the demo host's own turn for the first two
//! messages, then the short turns that the later steps need, in the order in
//! which those steps send their messages.

use std::time::Duration;
use zrig_provider_fake::process::{About, Act, Ask, AskItem, Plan, Step};

/// How often a step about conflicting answers needs a request.
pub const CASES: usize = 5;
/// What the question turns ask.
pub const QUESTION: &str = "Which port should the server use?";

pub fn plan(pace: Duration) -> Plan {
    let mut plan = zrig_host::demo::plan(pace);
    let pace = u64::try_from(pace.as_micros()).unwrap_or(u64::MAX);
    let step = |act| Step { delay: pace, act };
    let ask = |about, command: &str, expands, item| {
        vec![
            step(Act::Text("One thing needs your answer.".into())),
            step(Act::Ask(Ask {
                about,
                command: command.into(),
                expands,
                item,
                during: vec![],
                outlives: None,
                again: None,
            })),
            step(Act::Text("That was the last step.".into())),
        ]
    };
    let approval = ask(About::Command, "make install", Some(false), AskItem::Open);
    let question = ask(About::Question, QUESTION, None, AskItem::None);
    // For the revocation: the request is asked while commands still run, so
    // that more happens after it whether or not anyone answers.
    let run = |command: &str, takes| {
        step(Act::Run {
            command: command.into(),
            takes: takes * pace,
        })
    };
    let mut busy = vec![run("make test", 8), run("make lint", 5)];
    busy.extend(approval.clone());
    let work = plan.turns.swap_remove(0);
    plan.turns = [
        vec![work.clone(), work.clone()],
        vec![approval; CASES],
        vec![question; CASES],
        vec![busy],
    ]
    .concat();
    plan
}
