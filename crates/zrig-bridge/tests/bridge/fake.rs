//! Whole runs on the scripted provider.

use std::collections::BTreeSet;

use zrig_core::proto::*;
use zrig_provider::{Approver, Capability, Sandbox};
use zrig_provider_fake::OnInterrupt;
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{About, Act, Ask as Asks, AskItem, During, Plan, Step};

use crate::chain::Chain;
use crate::link::{Does, Host, choose, say, wants};

const FAKE: Fake = Fake {
    confirms: true,
    can_interrupt: zrig_provider::Support::Supported,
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
    let [request] = chain.host().pending()[..] else {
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
    let view = &chain.host().view;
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
    let turn = chain.host().view.turns[1].id.clone();
    let stop = CommandBody::Interrupt(Interrupt { turn });
    assert_eq!(chain.send("laptop", stop), Outcome::Accepted);
    chain.until("the interrupted turn", |host| {
        host.view.turns[1].outcome == Some(TurnOutcome::Interrupted)
    });

    chain.link.check();
    chain.shut_down();
    chain.link.check();
    let run = chain.host().view.run.as_ref().unwrap();
    assert_eq!(run.status, RunStatus::Ended);

    // RIG-CMD-001: each command reached the provider once, under the ID of its dispatch.
    let dispatches = chain
        .host()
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

/// RIG-CMD-006: what someone wanted in an earlier run reaches nobody, although the
/// provider asks for the same again.
#[test]
fn a_command_for_an_earlier_run_never_reaches_a_later_one() {
    let plan = || plan(vec![vec![Act::Ask(asks("asked"))]]);
    let start = |host| {
        let mut chain = Chain::next_run(host, FAKE, plan());
        assert_eq!(chain.send("phone", say("Go")), Outcome::Accepted);
        chain.rest();
        chain
    };
    let mut chain = start(Host::new());
    let late = [Does::Allow, Does::Deny, Does::Interrupt].map(|does| {
        let body = wants(chain.host(), does).unwrap();
        chain.link.host.command("phone", body)
    });
    chain.crash();
    chain.link.check();
    let before = chain.host().view.clone();

    let mut chain = start(chain.link.host);
    let received = chain.process.received().len();
    for late in late {
        let outcome = chain.deliver(late);
        assert!(matches!(outcome, Outcome::Rejected { .. }), "{outcome:?}");
    }
    chain.rest();
    assert_eq!(chain.process.received().len(), received);
    assert_eq!(chain.process.effects(), [] as [&str; 0]);
    chain.link.check();
    assert_eq!(chain.host().view.requests[0], before.requests[0]);
    assert_eq!(chain.host().view.turns[0], before.turns[0]);

    // This one still waits for an answer of its own.
    assert_eq!(chain.host().pending().len(), 1);
    let allow = wants(chain.host(), Does::Allow).unwrap();
    assert_eq!(chain.send("phone", allow), Outcome::Accepted);
    chain.rest();
    assert_eq!(chain.process.effects(), ["asked"]);
}

/// Everything that the scripted provider can do in a turn. What it runs after someone
/// has allowed it begins with `asked`.
fn acts() -> Vec<Act> {
    let during = |what: During| Asks {
        during: vec![(150, what)],
        ..asks("asked")
    };
    let settings = |sandbox, approver| during(During::Settings(sandbox, approver));
    let asked = [
        asks("asked"),
        Asks {
            about: About::File,
            ..asks("asked")
        },
        Asks {
            about: About::Question,
            ..asks("asked")
        },
        Asks {
            expands: Some(true),
            ..asks("asked")
        },
        Asks {
            expands: None,
            ..asks("asked")
        },
        Asks {
            item: AskItem::None,
            ..asks("asked")
        },
        Asks {
            item: AskItem::Ended,
            ..asks("asked")
        },
        Asks {
            outlives: Some(400),
            ..asks("asked")
        },
        Asks {
            again: Some("asked again".into()),
            ..asks("asked")
        },
        during(During::Replace("asked instead".into())),
        Asks {
            during: vec![
                (150, During::Replace("asked instead".into())),
                (250, During::Replace("asked last".into())),
            ],
            ..asks("asked")
        },
        during(During::Alter("asked else".into())),
        during(During::EndItem),
        settings(Sandbox::Inactive, Approver::User),
        settings(Sandbox::Unknown, Approver::Unknown),
        during(During::Lose(Capability::CommandApproval)),
        during(During::Lose(Capability::Interrupt)),
    ];
    let mut acts: Vec<Act> = asked.into_iter().map(Act::Ask).collect();
    acts.extend([
        Act::Text("Hello.".into()),
        runs("ls", 30),
        runs("sleep 1", 250),
        Act::Used(10),
        Act::Lose(Capability::Question),
        Act::RepeatLast,
        Act::Garbage(b"{".to_vec()),
        Act::Exit(3),
    ]);
    acts
}

/// Lets the provider take one step after another. Before step `at`, something happens,
/// and the session has not heard the last `behind` steps then. After that, others allow
/// what they can until the provider only waits.
fn act((fake, plan): (Fake, Plan), does: Does, at: u32, behind: u32) -> Chain {
    let mut chain = Chain::start(fake, plan);
    chain.send("phone", say("Go"));
    for step in 0..=at {
        if step + behind == at {
            chain.link.slow = true;
        }
        if step < at {
            chain.next();
        }
    }
    match (does, wants(chain.host(), does)) {
        (Does::Exit, _) => chain.shut_down(),
        (Does::Crash, _) => chain.crash(),
        (_, Some(body)) => {
            chain.send("phone", body);
        }
        (_, None) => {}
    }
    chain.arrive();
    loop {
        while let Some(body) = wants(chain.host(), Does::Allow) {
            chain.send("laptop", body);
        }
        if !chain.next() {
            return chain;
        }
    }
}

/// What the provider does in the turn: each thing before and after a request. With
/// `ZRIG_PAIRS` set, every pair of things.
fn turns() -> Vec<Vec<Act>> {
    let pairs = std::env::var_os("ZRIG_PAIRS").is_some();
    let others = match pairs {
        true => acts(),
        false => vec![Act::Ask(asks("asked"))],
    };
    let mut turns = Vec::new();
    for other in &others {
        for act in acts() {
            turns.push(vec![act.clone(), other.clone()]);
            if !pairs {
                turns.push(vec![other.clone(), act]);
            }
        }
    }
    turns
}

/// One that confirms everything, one that confirms nothing and has no sandbox, and one
/// that nobody knows much about, with receipts that say nothing.
fn providers(turn: &[Act]) -> [(Fake, Plan); 3] {
    let plan = || plan(vec![turn.to_vec(), vec![Act::Text("Done.".into())]]);
    let silent = Fake {
        confirms: false,
        ..FAKE
    };
    let open = Plan {
        confirms: false,
        sandbox: Sandbox::Inactive,
        session: None,
        ..plan()
    };
    let unclear = Plan {
        blank_receipt: Some(2),
        sandbox: Sandbox::Unknown,
        approver: Approver::Unknown,
        on_interrupt: OnInterrupt::Ignore,
        ..plan()
    };
    [(FAKE, plan()), (silent, open), (FAKE, unclear)]
}

/// RIG-AUTH-003, RIG-CMD-001, RIG-CMD-004, RIG-CMD-006: whatever the provider does,
/// whenever this happens, and however far the session is behind then.
fn at_any_moment(does: Does) {
    let mut ran = BTreeSet::new();
    let mut statuses = BTreeSet::new();
    let mut too_late = (0, 0);
    let mut count = 0;
    for provider in turns().iter().flat_map(|turn| providers(turn)) {
        for at in 0..5 {
            for behind in [0, 2].into_iter().filter(|behind| *behind <= at) {
                println!("{provider:?}: {does:?} at {at}, {behind} behind");
                let mut chain = act(provider.clone(), does, at, behind);
                chain.link.check();
                chain.shut_down();
                chain.link.check();
                allowed(&chain, &mut ran);
                for event in &chain.host().log {
                    if let EventBody::DispatchUpdated(e) = event.decode().unwrap() {
                        statuses.insert(format!("{:?}", e.status));
                    }
                }
                too_late.0 += chain.link.too_late.0;
                too_late.1 += chain.link.too_late.1;
                count += 1;
            }
        }
    }
    println!("{does:?} {count} runs, {ran:?}, {statuses:?}, {too_late:?} too late");
    // Otherwise this would not show much.
    if matches!(does, Does::Allow | Does::Deny) {
        assert!(too_late.0 > 0, "an answer crossed with something new");
        assert_eq!(statuses.len(), 5, "{statuses:?}");
    }
    assert!(
        too_late.1 > 0,
        "a denial or withdrawal crossed with something new"
    );
}

#[test]
fn someone_allows_a_request_at_any_moment() {
    at_any_moment(Does::Allow);
}

#[test]
fn someone_denies_a_request_at_any_moment() {
    at_any_moment(Does::Deny);
}

#[test]
fn someone_interrupts_at_any_moment() {
    at_any_moment(Does::Interrupt);
}

#[test]
fn someone_sends_a_message_at_any_moment() {
    at_any_moment(Does::Say);
}

#[test]
fn the_provider_is_shut_down_at_any_moment() {
    at_any_moment(Does::Exit);
}

#[test]
fn the_provider_dies_at_any_moment() {
    at_any_moment(Does::Crash);
}

/// What the provider ran is what a person had allowed, in the words that they saw, and
/// it got each thing once.
fn allowed(chain: &Chain, seen: &mut BTreeSet<String>) {
    let requests = chain.host().view.requests.iter();
    let allowed = requests.filter_map(|request| {
        let Ask::Approval {
            operation, options, ..
        } = &request.ask
        else {
            return None;
        };
        let Answer::Option { option } = &request.decision.as_ref()?.answer else {
            return None;
        };
        let chosen = options.iter().find(|o| o.id == *option)?;
        let command = match operation {
            Operation::Command { command, .. } => command.clone(),
            Operation::FileChange { changes } => changes[0].path.clone(),
            other => panic!("{other:?}"),
        };
        (chosen.effect == Effect::Allow).then_some(command)
    });
    let mut allowed: Vec<_> = allowed.collect();
    let asked = chain.process.effects().iter();
    for effect in asked.filter(|effect| effect.starts_with("asked")) {
        let index = allowed.iter().position(|allowed| allowed == effect);
        allowed.remove(index.unwrap_or_else(|| panic!("nobody has allowed {effect}")));
        seen.insert(effect.clone());
    }
    let received = chain.process.received();
    let once: BTreeSet<_> = received.iter().collect();
    assert_eq!(once.len(), received.len());
}
