//! The host's side of a session: retries, races, and what the provider is told.

use zrig_core::proto::*;
use zrig_core::{Call, Input, Name, Session, Signal, Step, Task, apply, controls, digest};

// What the provider calls things. The driver has numbered the names.
const TURN: Name = Name(1);
const ASKED: Name = Name(2);

/// A host with its log, and a view that gets nothing but the events.
#[derive(Clone)]
struct Host {
    session: Session,
    log: Vec<Event>,
    view: State,
    incarnation: IncarnationId,
    /// How often the host has started. No event ID and no other new ID repeats.
    starts: u32,
    ids: u32,
}

impl Host {
    /// A phone and a laptop, and a run that takes messages.
    fn new() -> Self {
        let mut host = Self {
            session: Session::new(),
            log: Vec::new(),
            view: State::default(),
            incarnation: IncarnationId::new("inc_1").unwrap(),
            starts: 1,
            ids: 0,
        };
        host.step(Input::Created);
        for name in ["phone", "laptop"] {
            host.admit(name, &["submit", "decide", "interrupt"]);
        }
        host.start_run();
        host
    }

    /// The provider works on a turn and asks for approval in it.
    fn asking() -> Self {
        let mut host = Self::new();
        host.signal(Signal::TurnStarted { turn: TURN });
        host.ask(approval(Some(Access::NoMarker)));
        host
    }

    fn state(&self) -> &State {
        self.session.state()
    }

    fn step(&mut self, input: Input) -> Step {
        let (starts, ids) = (self.starts, &mut self.ids);
        let step = self.session.decide(input, &mut || {
            *ids += 1;
            format!("id-{starts}-{ids}")
        });
        self.commit(&step.events);
        step
    }

    fn commit(&mut self, bodies: &[EventBody]) {
        for (index, body) in bodies.iter().enumerate() {
            let sequence = self.log.len() as u64 + 1;
            let event = Event::new(
                SessionId::new("ses_1").unwrap(),
                Cursor {
                    incarnation: self.incarnation.clone(),
                    sequence,
                },
                EventId::new(format!("evt-{}-{sequence}", self.starts)).unwrap(),
                0,
                body,
                index + 1 == bodies.len(),
            );
            self.session.apply(&event);
            apply(&mut self.view, &event);
            self.log.push(event);
        }
        assert_eq!(self.state().unsupported, [], "{bodies:?}");
        assert_eq!(&self.view, self.state());
    }

    /// The process ends and another one opens the log.
    fn restart(&mut self) -> Step {
        let mut replayed = Session::new();
        self.log.iter().for_each(|event| replayed.apply(event));
        let saved = serde_json::to_string(&self.session).unwrap();
        self.session = serde_json::from_str(&saved).unwrap();
        assert_eq!(self.session, replayed);
        self.starts += 1;
        self.step(Input::Restarted)
    }

    fn admit(&mut self, name: &str, can: &[&str]) -> Step {
        self.step(Input::Admit {
            actor: actor(name),
            label: name.to_owned(),
            can: can.iter().map(|kind| CommandKind::from(*kind)).collect(),
        })
    }

    fn start_run(&mut self) {
        let label = "Fake provider".to_owned();
        self.step(Input::StartRun { label });
        self.ready(&["interrupt", "command_approval"]);
    }

    fn ready(&mut self, supported: &[&str]) -> Step {
        let supported = supported.iter().map(|name| (*name).to_owned());
        self.signal(Signal::Ready {
            capabilities: supported.map(|name| (name, Support::Supported)).collect(),
            sandbox: Some(Sandbox::Active),
            approver: Some(Approver::User),
            provider: None,
        })
    }

    /// From the latest run.
    fn signal(&mut self, signal: Signal) -> Step {
        let run = self.state().run.as_ref().unwrap().id;
        self.step(Input::Signal { run, signal })
    }

    fn ask(&mut self, ask: Ask) -> Step {
        self.signal(Signal::RequestOpened {
            request: ASKED,
            turn: Some(TURN),
            item: None,
            ask,
        })
    }

    /// A command as `name` makes it from what the host's clients show now.
    fn command(&self, name: &str, id: &str, body: CommandBody) -> Command {
        let mut actors = self.view.actors.iter();
        Command {
            schema: SCHEMA,
            session: SessionId::new("ses_1").unwrap(),
            incarnation: self.incarnation.clone(),
            fence: actors.find(|a| a.id == actor(name)).unwrap().fence.clone(),
            id: CommandId::new(id).unwrap(),
            body,
        }
    }

    /// `name` chooses `option` for the latest request.
    fn choice(&self, name: &str, id: &str, option: &str) -> Command {
        let request = self.view.requests.last().unwrap();
        let answer = Answer::Option {
            option: OptionId::new(option).unwrap(),
        };
        let decide = Decide {
            request: request.id.clone(),
            revision: request.revision,
            digest: request.digest.clone(),
            answer,
        };
        self.command(name, id, CommandBody::Decide(decide))
    }

    fn message(&self, name: &str, id: &str, text: &str) -> Command {
        let text = text.to_owned();
        self.command(name, id, CommandBody::Submit(Submit { text }))
    }

    fn send(&mut self, name: &str, command: &Command) -> Step {
        self.step(Input::Command {
            actor: actor(name),
            command: command.clone(),
            digest: serde_json::to_string(command).unwrap(),
        })
    }
}

fn actor(name: &str) -> ActorId {
    ActorId::new(name).unwrap()
}

fn option(id: &str, effect: Effect, scope: Scope) -> ApprovalOption {
    ApprovalOption {
        id: OptionId::new(id).unwrap(),
        label: id.to_owned(),
        effect,
        scope,
        ends_turn: false,
    }
}

fn usual() -> Vec<ApprovalOption> {
    vec![
        option("allow", Effect::Allow, Scope::Once),
        option("allow_always", Effect::Allow, Scope::Persistent),
        option("deny", Effect::Deny, Scope::Once),
    ]
}

fn offering(access: Option<Access>, options: Vec<ApprovalOption>) -> Ask {
    let command = "make install".to_owned();
    Ask::Approval {
        operation: Operation::Command {
            command,
            directory: None,
        },
        reason: None,
        access,
        options,
    }
}

fn approval(access: Option<Access>) -> Ask {
    offering(access, usual())
}

/// The outcome, and where an earlier commit had recorded it.
fn reply(step: &Step) -> (&Outcome, Option<u64>) {
    let reply = step.reply.as_ref().unwrap();
    (&reply.outcome, reply.recorded)
}

fn rejected(reason: Reason) -> Outcome {
    Outcome::Rejected { reason }
}

fn refused(reason: Reason) -> Outcome {
    Outcome::Refused { reason }
}

/// What the provider is asked to do for a person.
fn calls(step: &Step) -> Vec<&Call> {
    let calls = step.tasks.iter().filter_map(|task| match task {
        Task::Dispatch { call, .. } => Some(call),
        _ => None,
    });
    calls.collect()
}

/// RIG-CMD-001, RIG-CMD-004, RIG-CMD-005: also after the host has started again.
#[test]
fn a_retry_gets_the_recorded_answer_and_dispatches_nothing() {
    let mut host = Host::new();
    let first = host.message("phone", "cmd_1", "Build it");
    let too_early = host.message("laptop", "cmd_2", "And test it");

    let step = host.send("phone", &first);
    assert_eq!(reply(&step), (&Outcome::Accepted, None));
    let text = "Build it".to_owned();
    assert_eq!(calls(&step), [&Call::Submit { text }]);
    let recorded = host.log.len() as u64;

    let step = host.send("laptop", &too_early);
    assert_eq!(reply(&step), (&rejected(Reason::Busy), None));
    assert_eq!(step.tasks, []);

    for round in 0..3 {
        if round == 2 {
            host.restart();
        }
        let before = host.log.len();
        let step = host.send("phone", &first);
        assert_eq!(reply(&step), (&Outcome::Accepted, Some(recorded)));
        assert_eq!(step.tasks, []);
        // The answer does not depend on what would be possible by now.
        let step = host.send("laptop", &too_early);
        let busy = rejected(Reason::Busy);
        assert_eq!(reply(&step), (&busy, Some(recorded + 1)));
        assert_eq!(host.log.len(), before);
    }
}

/// RIG-CMD-001: the answer tells nothing about the first command.
#[test]
fn a_command_id_belongs_to_one_command_of_one_actor() {
    let mut host = Host::new();
    let first = host.message("phone", "cmd_1", "Build it");
    host.send("phone", &first);
    // Whoever may not send this kind of command learns no more than that.
    host.admit("laptop", &[]);

    let before = host.log.clone();
    let other_text = host.message("phone", "cmd_1", "Delete it");
    let other_actor = host.message("laptop", "cmd_1", "Build it");
    for (name, command) in [("phone", other_text), ("laptop", other_actor)] {
        let step = host.send(name, &command);
        assert_eq!(reply(&step), (&refused(Reason::IdReused), None));
        assert_eq!(step.tasks, []);
    }
    assert_eq!(host.log, before);
    let step = host.send("phone", &first);
    assert_eq!(reply(&step).0, &Outcome::Accepted);
}

/// RIG-CMD-002, RIG-CMD-004: whoever comes first decides, whatever each one chose.
#[test]
fn two_clients_cannot_approve_the_same_request_twice() {
    for (first, second) in [("allow", "deny"), ("deny", "allow"), ("allow", "allow")] {
        for (winner, loser) in [("phone", "laptop"), ("laptop", "phone")] {
            let mut host = Host::asking();
            let won = host.choice(winner, "cmd_1", first);
            let lost = host.choice(loser, "cmd_2", second);

            let step = host.send(winner, &won);
            assert_eq!(reply(&step), (&Outcome::Accepted, None));
            let answer = Answer::Option {
                option: OptionId::new(first).unwrap(),
            };
            let request = ASKED;
            assert_eq!(calls(&step), [&Call::Answer { request, answer }]);

            let late = rejected(Reason::AlreadyDecided);
            let step = host.send(loser, &lost);
            assert_eq!(reply(&step), (&late, None));
            assert_eq!(step.tasks, []);
            for (name, command, outcome) in
                [(loser, &lost, late), (winner, &won, Outcome::Accepted)]
            {
                let step = host.send(name, command);
                assert_eq!(reply(&step).0, &outcome);
                assert_eq!(step.tasks, []);
            }
            let decision = host.view.requests[0].decision.as_ref().unwrap();
            assert_eq!(decision.by, actor(winner));
        }
    }
}

/// RIG-AUTH-003: nobody is ever offered the grant, not even between two events of
/// the commit that refuses it. The log says why, and the provider is told.
#[test]
fn an_approval_that_may_add_access_is_refused_by_the_host() {
    let lasting = usual().split_off(1);
    for (ask, blocked, withdrawn) in [
        (
            approval(None),
            Reason::ExpandsAccess,
            WithdrawReason::ExpandsAccess,
        ),
        (
            approval(Some(Access::Expands)),
            Reason::ExpandsAccess,
            WithdrawReason::ExpandsAccess,
        ),
        // The run has a sandbox, so this says nothing.
        (
            approval(Some(Access::NoSandbox)),
            Reason::ExpandsAccess,
            WithdrawReason::ExpandsAccess,
        ),
        (
            offering(Some(Access::NoMarker), lasting),
            Reason::NotAnswerable,
            WithdrawReason::NotAnswerable,
        ),
    ] {
        let mut host = Host::new();
        let mut view = host.view.clone();
        let step = host.ask(ask);

        let mut seen = Vec::new();
        for event in &host.log[host.log.len() - step.events.len()..] {
            apply(&mut view, event);
            let controls = controls(&view, &actor("phone"));
            let decide = |action: &Action| matches!(action, Action::Decide { .. });
            assert!(!controls.actions.iter().any(decide));
            let blocked = controls.blocked.into_iter();
            seen.extend(blocked.filter(|b| decide(&b.action)).map(|b| b.reason));
        }
        assert_eq!(seen, [blocked]);
        assert_eq!(view.requests[0].reason, Some(withdrawn));
        let decline = Task::Decline {
            run: 1,
            request: ASKED,
            option: OptionId::new("deny").unwrap(),
        };
        assert_eq!(step.tasks, [decline]);

        // A client that sends the grant anyway gets nothing.
        let grant = host.choice("phone", "cmd_1", "allow");
        let step = host.send("phone", &grant);
        assert_eq!(reply(&step).0, &rejected(Reason::Withdrawn));
        assert_eq!(step.tasks, []);
    }
}

/// RIG-AUTH-003: while the turn goes on, the host refuses with a denial that holds
/// once. It never saves a rule that nobody chose.
#[test]
fn the_host_refuses_with_a_denial_unless_the_turn_is_over() {
    let allow = option("allow", Effect::Allow, Scope::Once);
    let deny = option("deny", Effect::Deny, Scope::Once);
    let always = option("deny_always", Effect::Deny, Scope::Persistent);
    let stop = ApprovalOption {
        ends_turn: true,
        ..option("deny_and_stop", Effect::Deny, Scope::Once)
    };
    let twice = vec![deny.clone(), deny.clone()];
    for (options, turn_over, expected) in [
        (
            vec![allow.clone(), stop.clone(), deny.clone()],
            false,
            Some("deny"),
        ),
        (vec![allow.clone(), stop], false, Some("deny_and_stop")),
        (vec![allow.clone(), always], false, None),
        (vec![allow.clone()], false, None),
        (twice, false, None),
        (vec![allow, deny], true, None),
    ] {
        let mut host = Host::new();
        if turn_over {
            host.signal(Signal::TurnEnded {
                turn: TURN,
                outcome: TurnOutcome::Completed,
                detail: None,
            });
        }
        let (run, request) = (1, ASKED);
        let expected = match expected {
            Some(option) => Task::Decline {
                run,
                request,
                option: OptionId::new(option).unwrap(),
            },
            None => Task::Withdraw { run, request },
        };
        assert_eq!(host.ask(offering(None, options)).tasks, [expected]);
        let request = &host.view.requests[0];
        assert_eq!(request.status, RequestStatus::Withdrawn);
        assert_eq!(request.decision, None);
    }
}

/// RIG-AUTH-003: a refused attempt leaves the request open.
#[test]
fn a_decision_needs_what_was_shown_and_an_offered_answer() {
    let mut host = Host::asking();
    let mut other = host.choice("phone", "cmd_1", "allow");
    let CommandBody::Decide(decide) = &mut other.body else {
        unreachable!()
    };
    decide.digest = digest(&approval(None));
    let lasting = host.choice("phone", "cmd_2", "allow_always");
    let unknown = host.choice("phone", "cmd_3", "yes");
    let good = host.choice("phone", "cmd_4", "allow");
    for (command, reason) in [
        (other, Reason::OperationChanged),
        (lasting, Reason::InvalidAnswer),
        (unknown, Reason::InvalidAnswer),
    ] {
        let step = host.send("phone", &command);
        assert_eq!(reply(&step).0, &rejected(reason));
        assert_eq!(step.tasks, []);
    }
    let step = host.send("phone", &good);
    assert_eq!(reply(&step).0, &Outcome::Accepted);
    assert_eq!(calls(&step).len(), 1);
}
