//! Which approvals a person may give. RIG-CMD-002, RIG-AUTH-003.

use std::collections::BTreeMap;
use zrig_core::proto::*;
use zrig_core::{Call, Input, Released, Session, Signal, Stamp, controls, digest, offered};

fn option(id: &str, effect: Effect, scope: Scope) -> ApprovalOption {
    ApprovalOption {
        id: OptionId::new(id).unwrap(),
        label: id.to_owned(),
        effect,
        scope,
        ends_turn: false,
    }
}

fn ask(expands_access: Option<bool>, options: Vec<ApprovalOption>) -> Ask {
    Ask::Approval {
        operation: Operation::Command {
            command: "make install".to_owned(),
            directory: None,
        },
        reason: None,
        expands_access,
        options,
    }
}

fn usual() -> Vec<ApprovalOption> {
    vec![
        option("allow_once", Effect::Allow, Scope::Once),
        option("allow_session", Effect::Allow, Scope::Session),
        option("allow_always", Effect::Allow, Scope::Persistent),
        option("deny", Effect::Deny, Scope::Once),
    ]
}

/// A host with one ready run, one phone and one active turn.
struct Host {
    session: Session,
    steps: u128,
}

impl Host {
    fn new() -> Self {
        let stamp = Stamp { at: 1, nonce: 1 };
        let id = SessionId::new("ses_1").unwrap();
        let (session, _) = Session::create(id, IncarnationId::new("inc_1").unwrap(), stamp, None);
        let mut host = Self { session, steps: 1 };
        host.step(Input::Admit {
            actor: phone(),
            label: "Phone".to_owned(),
            can: vec![CommandKind::Decide],
        });
        host.step(Input::StartRun {
            label: "Fake provider".to_owned(),
        });
        host.provider(Signal::Ready {
            capabilities: BTreeMap::new(),
        });
        host.provider(Signal::TurnStarted {
            turn: "t1".to_owned(),
        });
        host
    }

    fn step(&mut self, input: Input) -> Released {
        self.steps += 1;
        let stamp = Stamp {
            at: 1,
            nonce: self.steps,
        };
        let step = self.session.step(stamp, input);
        let durable = step.needs();
        step.release(durable).unwrap()
    }

    fn provider(&mut self, signal: Signal) -> Released {
        self.step(Input::Provider { run: 1, signal })
    }

    fn open(&mut self, ask: Ask) -> Released {
        self.provider(Signal::RequestOpened {
            request: "r1".to_owned(),
            turn: Some("t1".to_owned()),
            item: None,
            ask,
        })
    }

    fn choose(&mut self, id: &str, option: &str) -> Released {
        let request = self.session.state().requests.last().unwrap();
        let command = Command {
            schema: SCHEMA,
            session: self.session.id().clone(),
            incarnation: self.session.cursor().incarnation.clone(),
            id: CommandId::new(id).unwrap(),
            body: CommandBody::Decide(Decide {
                request: request.id.clone(),
                revision: request.revision,
                digest: request.digest.clone(),
                answer: Answer::Option {
                    option: OptionId::new(option).unwrap(),
                },
            }),
        };
        let actor = phone();
        self.step(Input::Command { actor, command })
    }
}

fn phone() -> ActorId {
    ActorId::new("act_phone").unwrap()
}

fn outcome(released: &Released) -> Outcome {
    let mut effects = released.effects.iter();
    effects
        .find_map(|effect| match effect {
            zrig_core::Effect::Reply(result) => Some(result.outcome.clone()),
            _ => None,
        })
        .unwrap()
}

fn answers_sent(released: &Released) -> usize {
    let sent = |effect: &&zrig_core::Effect| {
        matches!(
            effect,
            zrig_core::Effect::Dispatch {
                call: Call::Answer { .. },
                ..
            }
        )
    };
    released.effects.iter().filter(sent).count()
}

/// Nobody is ever offered the grant, not even between two events of the commit
/// that refuses it. The log says why, and the provider is told.
#[test]
fn a_request_that_may_expand_access_is_declined_by_the_host() {
    let persistent = vec![
        option("allow_always", Effect::Allow, Scope::Persistent),
        option("deny", Effect::Deny, Scope::Once),
    ];
    for (ask, blocked, withdrawn) in [
        (
            ask(Some(true), usual()),
            Reason::ExpandsAccess,
            WithdrawReason::ExpandsAccess,
        ),
        (
            ask(None, usual()),
            Reason::ExpandsAccess,
            WithdrawReason::ExpandsAccess,
        ),
        (
            ask(Some(false), persistent),
            Reason::NotAnswerable,
            WithdrawReason::NotAnswerable,
        ),
    ] {
        let mut host = Host::new();
        let mut view = host.session.state().clone();
        let released = host.open(ask);

        let mut seen = Vec::new();
        for event in &released.events {
            zrig_core::apply(&mut view, event);
            let controls = controls(&view, &phone());
            assert!(controls.actions.is_empty(), "{controls:?}");
            seen.extend(
                controls
                    .blocked
                    .into_iter()
                    .filter_map(|b| matches!(b.action, Action::Decide { .. }).then_some(b.reason)),
            );
        }
        assert_eq!(seen, [blocked]);
        assert_eq!(&view, host.session.state());
        assert_eq!(view.requests[0].status, RequestStatus::Withdrawn);
        assert_eq!(view.requests[0].reason, Some(withdrawn));
        assert_eq!(
            released.effects,
            [zrig_core::Effect::Decline {
                run: 1,
                request: "r1".to_owned(),
                option: OptionId::new("deny").unwrap(),
            }]
        );

        // A client that sends the grant anyway gets nothing.
        let released = host.choose("cmd_1", "allow_once");
        assert_eq!(
            outcome(&released),
            Outcome::Rejected {
                reason: Reason::Withdrawn
            }
        );
        assert_eq!(answers_sent(&released), 0);
    }
}

/// While the turn goes on, the host refuses with a denial that holds once.
/// Otherwise it withdraws. It never saves a rule that nobody chose.
#[test]
fn a_refusal_is_a_denial_unless_the_turn_is_over() {
    let deny = option("deny", Effect::Deny, Scope::Once);
    let stop = ApprovalOption {
        ends_turn: true,
        ..option("deny_and_stop", Effect::Deny, Scope::Once)
    };
    let always = option("deny_always", Effect::Deny, Scope::Persistent);
    let allow = option("allow_once", Effect::Allow, Scope::Once);

    for (options, turn_over, expected) in [
        (
            vec![allow.clone(), stop.clone(), deny.clone()],
            false,
            Some("deny"),
        ),
        (vec![allow.clone(), stop], false, Some("deny_and_stop")),
        (vec![allow.clone(), always], false, None),
        (vec![allow.clone()], false, None),
        (vec![allow, deny], true, None),
    ] {
        let mut host = Host::new();
        if turn_over {
            host.provider(Signal::TurnEnded {
                turn: "t1".to_owned(),
                outcome: TurnOutcome::Completed,
                detail: None,
            });
        }
        let (run, request) = (1, "r1".to_owned());
        let expected = match expected {
            Some(option) => zrig_core::Effect::Decline {
                run,
                request,
                option: OptionId::new(option).unwrap(),
            },
            None => zrig_core::Effect::Withdraw { run, request },
        };
        assert_eq!(host.open(ask(None, options)).effects, [expected]);
        let request = &host.session.state().requests[0];
        assert_eq!(request.status, RequestStatus::Withdrawn);
        assert_eq!(request.decision, None);
    }
}

/// On an ordinary request only the lasting grant is missing.
#[test]
fn a_lasting_grant_is_neither_offered_nor_accepted() {
    let ask = ask(Some(false), usual());
    let ids: Vec<&str> = offered(&ask).iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["allow_once", "allow_session", "deny"]);

    let mut host = Host::new();
    assert_eq!(host.open(ask).effects, []);
    let released = host.choose("cmd_1", "allow_always");
    assert_eq!(
        outcome(&released),
        Outcome::Rejected {
            reason: Reason::InvalidAnswer
        }
    );
    assert_eq!(answers_sent(&released), 0);

    // The refused attempt leaves the request open.
    let released = host.choose("cmd_2", "allow_once");
    assert_eq!(outcome(&released), Outcome::Accepted);
    assert_eq!(answers_sent(&released), 1);
}

/// RIG-AUTH-003: a decision repeats the digest, so it has to change with
/// anything the person agreed to.
#[test]
fn the_digest_covers_access_and_options() {
    let first = digest(&ask(Some(false), usual()));
    assert_ne!(first, digest(&ask(Some(true), usual())));
    assert_ne!(first, digest(&ask(None, usual())));
    assert_ne!(first, digest(&ask(Some(false), usual()[..1].to_vec())));
    assert_eq!(first, digest(&ask(Some(false), usual())));
}
