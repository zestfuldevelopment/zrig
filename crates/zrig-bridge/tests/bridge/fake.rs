//! Whole runs on the scripted provider.

use zrig_core::proto::*;
use zrig_provider::{Approver, Sandbox};
use zrig_provider_fake::OnInterrupt;
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{About, Act, Ask as Asks, AskItem, Plan, Step};

use crate::chain::{Chain, choose, say};

const FAKE: Fake = Fake {
    confirms: true,
    can_interrupt: true,
    can_resume: true,
};

fn plan(turns: Vec<Vec<Act>>) -> Plan {
    let delay = 100;
    let steps = |acts: Vec<Act>| acts.into_iter().map(|act| Step { delay, act }).collect();
    Plan {
        session: Some("s".into()),
        sandbox: Sandbox::Active,
        approver: Approver::User,
        confirms: true,
        on_interrupt: OnInterrupt::Ack { after: 50, late: 1 },
        start_after: 10,
        exit_after: 0,
        resumes_instead: None,
        blank_receipt: None,
        turns: turns.into_iter().map(steps).collect(),
    }
}

/// Asks about a command that stays inside the sandbox.
fn asks(command: &str) -> Asks {
    Asks {
        about: About::Command,
        command: command.into(),
        expands: Some(false),
        item: AskItem::Open,
        during: vec![],
        outlives: None,
        again: None,
    }
}

fn runs(command: &str, takes: u64) -> Act {
    let command = command.into();
    Act::Run { command, takes }
}

/// The path of the first demonstration: a message, a tool, an approval that two people
/// answer, the end of the turn, and a second turn that someone stops.
#[test]
fn a_session_runs_from_the_first_message_to_the_end_of_the_run() {
    let mut chain = Chain::start(
        FAKE,
        plan(vec![
            vec![
                Act::Text("I look first.".into()),
                runs("ls", 30),
                Act::Ask(asks("make install")),
                Act::Text("Installed.".into()),
            ],
            vec![runs("sleep 60", 5_000), Act::Text("Slept.".into())],
        ]),
    );
    assert_eq!(
        chain.send("phone", say("Install it")),
        Outcome::Accepted,
        "a message goes through before the provider has said anything"
    );

    chain.until("a request", |host| !host.pending().is_empty());
    let [request] = chain.host.pending()[..] else {
        panic!("one request at a time");
    };
    let Ask::Approval {
        operation, access, ..
    } = &request.ask
    else {
        panic!("it is no question");
    };
    let command = "make install".to_owned();
    let directory = None;
    assert_eq!(*operation, Operation::Command { command, directory });
    assert_eq!(*access, Some(Access::ProbedCase));
    let (allow, deny) = (
        choose(request, Effect::Allow),
        choose(request, Effect::Deny),
    );
    assert_eq!(chain.process.effects(), ["ls"], "nothing else has run yet");

    // RIG-CMD-002: the first one counts.
    assert_eq!(chain.send("phone", allow), Outcome::Accepted);
    let reason = Reason::AlreadyDecided;
    assert_eq!(chain.send("laptop", deny), Outcome::Rejected { reason });
    chain.until("the end of the turn", |host| {
        host.view.turns[0].outcome.is_some()
    });
    assert_eq!(chain.process.effects(), ["ls", "make install"]);
    let view = &chain.host.view;
    assert_eq!(view.turns[0].outcome, Some(TurnOutcome::Completed));
    assert_eq!(view.requests[0].status, RequestStatus::Decided);

    assert_eq!(chain.send("phone", say("Now sleep")), Outcome::Accepted);
    chain.until("the second tool", |host| {
        let mut items = host.view.items.iter();
        items.any(|item| {
            item.outcome.is_none()
                && matches!(&item.operation, Some(Operation::Command { command, .. }) if command == "sleep 60")
        })
    });
    let turn = chain.host.view.turns[1].id.clone();
    let stop = CommandBody::Interrupt(Interrupt { turn });
    assert_eq!(chain.send("laptop", stop), Outcome::Accepted);
    chain.until("the interrupted turn", |host| {
        host.view.turns[1].outcome == Some(TurnOutcome::Interrupted)
    });

    chain.shut_down();
    let run = chain.host.view.run.as_ref().unwrap();
    assert_eq!(run.status, RunStatus::Ended);

    // RIG-CMD-001: each command reached the provider once, under the ID of its dispatch.
    let dispatches = chain
        .host
        .log
        .iter()
        .filter_map(|event| match event.decode().unwrap() {
            EventBody::DispatchIntended(intended) => Some(intended.dispatch.as_str().to_owned()),
            _ => None,
        });
    let dispatches: Vec<String> = dispatches.collect();
    assert_eq!(chain.process.received(), dispatches);
    assert_eq!(dispatches.len(), 4);
}
