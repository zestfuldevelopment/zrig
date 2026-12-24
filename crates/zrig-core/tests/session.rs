//! The host's side of a session: retries, races, and what the provider is told.

use std::collections::{BTreeMap, VecDeque};
use zrig_core::proto::*;
use zrig_core::{
    Asked, Call, Input, Name, Session, Signal, Start, Step, Task, apply, controls, digest,
    tools_may_run,
};

// What the provider calls things. The driver has numbered the names.
const TURN: Name = Name(1);
const REQUEST: Name = Name(2);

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
    /// The latest version of [`REQUEST`].
    version: u64,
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
            version: 0,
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
        self.step(Input::StartRun(Start {
            label,
            ..Start::default()
        }));
        self.ready(&["interrupt", "command_approval"]);
    }

    /// Another run in place of the last one. Returns where it begins.
    fn start_again(&mut self, start: Start) -> u64 {
        let run = self.state().run.as_ref().unwrap().id + 1;
        self.signal(Signal::Ended {
            reason: RunEnd::Exited,
            exit_code: None,
            detail: None,
        });
        let continues = start.continues;
        let step = self.step(Input::StartRun(start));
        assert_eq!(step.tasks, [Task::StartRun { run, continues }]);
        assert_eq!(step.events.len(), 1);
        self.log.len() as u64
    }

    fn ready(&mut self, supported: &[&str]) -> Step {
        let supported = supported.iter().map(|name| (*name).to_owned());
        let supported = supported.map(|name| (name, Support::Supported));
        self.signal(supports(supported.collect()))
    }

    /// From the latest run.
    fn signal(&mut self, signal: Signal) -> Step {
        let run = self.state().run.as_ref().unwrap().id;
        self.step(Input::Signal { run, signal })
    }

    fn ask(&mut self, ask: Ask) -> Step {
        self.version += 1;
        self.signal(asks(self.asked(), None, ask))
    }

    /// What the provider asked last, as a task names it.
    fn asked(&self) -> Asked {
        version(self.version)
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
        self.command(name, id, say(text))
    }

    fn send(&mut self, name: &str, command: &Command) -> Step {
        self.step(sent(name, command))
    }

    /// The answer to a command that must have no effect.
    fn turns_down(&mut self, name: &str, command: &Command) -> Outcome {
        let before = self.log.len();
        let step = self.send(name, command);
        assert_eq!(step.tasks, []);
        let outcome = step.reply.unwrap().outcome;
        assert_ne!(outcome, Outcome::Accepted);
        let receipts = usize::from(matches!(outcome, Outcome::Rejected { .. }));
        assert_eq!(self.log.len(), before + receipts);
        outcome
    }
}

fn say(text: &str) -> CommandBody {
    let text = text.to_owned();
    CommandBody::Submit(Submit { text })
}

fn sent(name: &str, command: &Command) -> Input {
    Input::Command {
        actor: actor(name),
        command: command.clone(),
        digest: serde_json::to_string(command).unwrap(),
    }
}

fn actor(name: &str) -> ActorId {
    ActorId::new(name).unwrap()
}

fn turn_ended(outcome: TurnOutcome) -> Signal {
    let (turn, detail) = (TURN, None);
    Signal::TurnEnded {
        turn,
        outcome,
        detail,
    }
}

fn version(version: u64) -> Asked {
    let name = REQUEST;
    Asked { name, version }
}

fn asks(request: Asked, item: Option<Name>, ask: Ask) -> Signal {
    Signal::RequestOpened {
        request,
        turn: Some(TURN),
        item,
        ask,
    }
}

fn closed(request: Name, after_answer: bool) -> Signal {
    Signal::RequestClosed {
        request,
        after_answer,
    }
}

/// A tool that belongs to the turn.
fn tool(item: Name) -> Signal {
    Signal::ItemStarted {
        item,
        turn: Some(TURN),
        kind: ItemKind::Tool,
        text: String::new(),
        operation: None,
    }
}

fn supports(capabilities: BTreeMap<String, Support>) -> Signal {
    Signal::Ready {
        capabilities,
        sandbox: Some(Sandbox::Active),
        approver: Some(Approver::User),
        provider: None,
        continues: false,
    }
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

    // It does depend on access, though not on the rights that the first one needed.
    host.admit("phone", &[]);
    let step = host.send("phone", &first);
    assert_eq!(reply(&step), (&Outcome::Accepted, Some(recorded)));
    let actor = actor("phone");
    host.step(Input::Revoke { actor });
    let step = host.send("phone", &first);
    assert_eq!(reply(&step), (&refused(Reason::NotAdmitted), None));
}

/// RIG-CMD-001: the answer tells nothing about the first command.
#[test]
fn a_command_id_belongs_to_one_command_of_one_actor() {
    let mut host = Host::new();
    let first = host.message("phone", "cmd_1", "Build it");
    host.send("phone", &first);
    // Whoever may not send this kind of command learns no more than that.
    host.admit("laptop", &[]);

    let other_text = host.message("phone", "cmd_1", "Delete it");
    let other_actor = host.message("laptop", "cmd_1", "Build it");
    let reused = refused(Reason::IdReused);
    for (name, command) in [("phone", other_text), ("laptop", other_actor.clone())] {
        assert_eq!(host.turns_down(name, &command), reused);
    }
    // Not even when the hash does not tell the two apart.
    let Input::Command { digest, .. } = sent("phone", &first) else {
        unreachable!()
    };
    let step = host.step(Input::Command {
        actor: actor("laptop"),
        command: other_actor,
        digest,
    });
    assert_eq!(reply(&step), (&reused, None));
    assert_eq!(step.events, []);
    let step = host.send("phone", &first);
    assert_eq!(reply(&step).0, &Outcome::Accepted);
}

/// RIG-AUTH-002, RIG-EVT-005: views compare the reasons, so their order counts. This
/// command is wrong in every way, and each repair puts one thing right.
#[test]
fn the_first_reason_that_applies_is_given() {
    let mut host = Host::new();
    let mut command = Command {
        schema: SCHEMA + 1,
        session: SessionId::new("ses_2").unwrap(),
        incarnation: IncarnationId::new("inc_0").unwrap(),
        fence: EventId::new("evt-0-1").unwrap(),
        id: CommandId::new("cmd_1").unwrap(),
        body: CommandBody::Other("browse".into()),
    };
    type Repair = fn(&mut Host, &mut Command);
    let repairs: [(Reason, Repair); 7] = [
        (Reason::NotAdmitted, |host, _| _ = host.admit("tablet", &[])),
        (Reason::Malformed, |_, command| command.schema = SCHEMA),
        (Reason::UnknownCommand, |_, command| {
            command.body = say("Go on");
        }),
        (Reason::WrongSession, |host, command| {
            command.session = host.log[0].session.clone();
        }),
        (Reason::WrongIncarnation, |host, command| {
            command.incarnation = host.incarnation.clone();
        }),
        (Reason::Fenced, |host, command| {
            command.fence = host.view.actors[2].fence.clone();
        }),
        (Reason::NotPermitted, |host, _| {
            host.admit("tablet", &["submit"]);
        }),
    ];
    for (reason, repair) in repairs {
        assert_eq!(host.turns_down("tablet", &command), refused(reason));
        repair(&mut host, &mut command);
    }
    let step = host.send("tablet", &command);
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
            let request = host.asked();
            assert_eq!(calls(&step), [&Call::Answer { request, answer }]);

            let late = rejected(Reason::AlreadyDecided);
            assert_eq!(host.turns_down(loser, &lost), late);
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
    for (ask, reason) in [
        (approval(None), Reason::ExpandsAccess),
        (approval(Some(Access::Expands)), Reason::ExpandsAccess),
        // The run has a sandbox, so this says nothing.
        (approval(Some(Access::NoSandbox)), Reason::ExpandsAccess),
        (
            offering(Some(Access::NoMarker), lasting),
            Reason::NotAnswerable,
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
        let withdrawn = view.requests[0].reason.as_ref().unwrap();
        assert_eq!(withdrawn.as_str(), reason.as_str());
        assert_eq!(seen, [reason]);
        let (run, request) = (1, host.asked());
        let decline = Task::Decline {
            run,
            request,
            option: OptionId::new("deny").unwrap(),
        };
        assert_eq!(step.tasks, [decline, Task::Withdraw { run, request }]);

        // A client that sends the grant anyway gets nothing.
        let grant = host.choice("phone", "cmd_1", "allow");
        let withdrawn = rejected(Reason::Withdrawn);
        assert_eq!(host.turns_down("phone", &grant), withdrawn);
    }
}

/// RIG-AUTH-003: a host that does not know the reason declines by itself. A newer one knows
/// it and may wait for a person. In a view that does not know it, they can still say no.
#[test]
fn a_reason_that_is_new_to_a_view_leaves_only_the_denial() {
    let deny = option("deny", Effect::Deny, Scope::Once);
    let always = option("deny_always", Effect::Deny, Scope::Persistent);
    let allow = option("allow", Effect::Allow, Scope::Once);
    for (options, left) in [
        (
            vec![allow.clone(), deny, always],
            vec!["deny", "deny_always"],
        ),
        (vec![allow], vec![]),
    ] {
        let mut host = Host::new();
        host.signal(Signal::TurnStarted { turn: TURN });
        let mut view = host.view.clone();
        let step = host.ask(offering(Some("harmless".into()), options));
        let refused = host.view.requests[0].reason.as_ref();
        assert_eq!(refused, Some(&WithdrawReason::ExpandsAccess));

        // What a view shows while a newer host waits.
        let opened = &host.log[host.log.len() - step.events.len()];
        assert_eq!(opened.kind, "request.opened");
        apply(&mut view, opened);
        let request = &view.requests[0];
        let offered = zrig_core::offered(&request.ask);
        let offered: Vec<_> = offered.iter().map(|option| option.id.as_str()).collect();
        assert_eq!(offered, left);
        let expected = if left.is_empty() {
            Err(Reason::ExpandsAccess)
        } else {
            Ok(())
        };
        let phone = actor("phone");
        let answerable = zrig_core::check_decide(&view, &phone, &request.id, 1);
        assert_eq!(answerable, expected);
        let can = |action: &Action| matches!(action, Action::Decide { .. });
        let actions = controls(&view, &phone).actions;
        assert_eq!(actions.iter().any(can), expected.is_ok());
    }
}

/// RIG-AUTH-003: while the turn goes on, the host refuses with a denial that holds
/// once. It never saves a rule that nobody chose. The withdrawal is for an adapter that
/// does not take the denial.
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
            host.signal(turn_ended(TurnOutcome::Completed));
        }
        let step = host.ask(offering(None, options));
        let (run, request) = (1, host.asked());
        let decline = expected.map(|option| Task::Decline {
            run,
            request,
            option: OptionId::new(option).unwrap(),
        });
        let withdraw = Task::Withdraw { run, request };
        let expected: Vec<_> = decline.into_iter().chain([withdraw]).collect();
        assert_eq!(step.tasks, expected);
        let request = &host.view.requests[0];
        assert_eq!(request.status, RequestStatus::Withdrawn);
        assert_eq!(request.decision, None);
    }
}

/// RIG-AUTH-003: a refused attempt leaves the request open.
#[test]
fn a_decision_needs_what_was_shown_and_an_offered_answer() {
    let mut host = Host::asking();
    for (id, option, shown, reason) in [
        ("cmd_1", "allow", false, Reason::OperationChanged),
        ("cmd_2", "yes", false, Reason::OperationChanged),
        ("cmd_3", "yes", true, Reason::InvalidAnswer),
        ("cmd_4", "allow_always", true, Reason::InvalidAnswer),
    ] {
        let mut command = host.choice("phone", id, option);
        if let CommandBody::Decide(decide) = &mut command.body
            && !shown
        {
            decide.digest = digest(&approval(None));
        }
        assert_eq!(host.turns_down("phone", &command), rejected(reason));
    }
    let good = host.choice("phone", "cmd_5", "allow");
    let step = host.send("phone", &good);
    assert_eq!(reply(&step).0, &Outcome::Accepted);
    assert_eq!(calls(&step).len(), 1);
}

/// RIG-CMD-002: an answer covers each question once, with values that it takes.
#[test]
fn an_answer_has_to_fit_the_questions() {
    let red = ("color", &["red"][..]);
    let make = ("tools", &["make"][..]);
    for (answers, fits) in [
        (&[red, make][..], true),
        (
            &[("tools", &["make", "my own"]), ("color", &["blue"])],
            true,
        ),
        (&[red], false),
        (&[red, red], false),
        (&[red, make, ("size", &["big"])], false),
        (&[("color", &["green"]), make], false),
        (&[("color", &["red", "blue"]), make], false),
        (&[("color", &[]), make], false),
        (&[red, ("tools", &[])], false),
        (&[red, ("tools", &["make", "make"])], false),
        (&[red, ("tools", &[" "])], false),
        (&[red, ("tools", &["make", " "])], false),
    ] {
        let mut host = Host::asking();
        let ask = Ask::Question {
            questions: vec![
                question("color", &["red", "blue"]),
                Question {
                    free_text: true,
                    multiple: true,
                    ..question("tools", &["make", "cargo"])
                },
            ],
        };
        host.ask(ask);
        let answers = answers.iter().map(|(question, values)| QuestionAnswer {
            question: (*question).to_owned(),
            values: values.iter().map(|value| (*value).to_owned()).collect(),
        });
        let mut command = host.choice("phone", "cmd_1", "red");
        let invalid = rejected(Reason::InvalidAnswer);
        assert_eq!(host.turns_down("phone", &command), invalid);
        command.id = CommandId::new("cmd_2").unwrap();
        if let CommandBody::Decide(decide) = &mut command.body {
            let answers = answers.collect();
            decide.answer = Answer::Answers { answers };
        }
        let accepted = *reply(&host.send("phone", &command)).0 == Outcome::Accepted;
        assert_eq!(accepted, fits, "{command:?}");
    }
}

/// RIG-PRIV-004: a secret answer would be in the log. The others have no answer.
#[test]
fn a_question_that_nobody_can_answer_is_withdrawn() {
    let color = question("color", &["red"]);
    let secret = Question {
        secret: true,
        ..color.clone()
    };
    for questions in [
        vec![color.clone(), secret],
        vec![question("color", &[])],
        vec![color.clone(), color],
        Vec::new(),
    ] {
        let mut host = Host::new();
        let step = host.ask(Ask::Question { questions });
        let (run, request) = (1, host.asked());
        assert_eq!(step.tasks, [Task::Withdraw { run, request }]);
        let reason = host.view.requests[0].reason.as_ref();
        assert_eq!(reason, Some(&WithdrawReason::NotAnswerable));
    }
}

fn question(id: &str, options: &[&str]) -> Question {
    Question {
        id: id.to_owned(),
        prompt: "Which?".to_owned(),
        options: options.iter().map(|option| (*option).to_owned()).collect(),
        free_text: false,
        multiple: false,
        secret: false,
    }
}

/// RIG-EVT-005: a fence counts before a receipt, and only for its actor.
#[test]
fn a_command_from_before_a_fence_is_refused_even_if_it_was_recorded() {
    let mut host = Host::new();
    let recorded = host.message("phone", "cmd_1", "Build it");
    let unseen = host.message("phone", "cmd_2", "Test it");
    let other = host.message("laptop", "cmd_3", "Ship it");
    host.send("phone", &recorded);
    let actor = actor("phone");
    host.commit(&[ActorFenced { actor }.into()]);

    for command in [recorded, unseen] {
        let fenced = refused(Reason::Fenced);
        assert_eq!(host.turns_down("phone", &command), fenced);
    }
    let new = host.message("phone", "cmd_4", "Test it");
    for (name, command) in [("laptop", other), ("phone", new)] {
        let busy = rejected(Reason::Busy);
        assert_eq!(host.turns_down(name, &command), busy);
    }
}

/// RIG-EVT-005: the host puts `history.lost` in front of the first commit. Nobody has
/// access until it admits them again, and what they sent before never counts.
#[test]
fn a_command_from_a_lost_history_has_no_effect() {
    let mut host = Host::asking();
    let recorded = host.choice("phone", "cmd_1", "allow");
    host.send("phone", &recorded);
    let unseen = host.choice("laptop", "cmd_2", "deny");

    host.incarnation = IncarnationId::new("inc_2").unwrap();
    let step = host
        .session
        .decide(Input::Restarted, &mut || unreachable!());
    let lost = EventBody::from(HistoryLost {});
    host.commit(&[&[lost], &step.events[..]].concat());
    assert_eq!(host.view.actors, []);

    for (name, command) in [("phone", recorded), ("laptop", unseen)] {
        let unknown = refused(Reason::NotAdmitted);
        assert_eq!(host.turns_down(name, &command), unknown);
        host.admit(name, &["decide"]);
        let old = refused(Reason::WrongIncarnation);
        assert_eq!(host.turns_down(name, &command), old);
    }
}

/// RIG-EVT-005: nothing in an older copy of the log shows what it lacks, and the run
/// number comes again. A command about the lost run must not find another target.
#[test]
fn a_restored_copy_never_gives_an_old_id_to_something_new() {
    let asking = |host: &mut Host| {
        host.start_run();
        host.signal(Signal::TurnStarted { turn: TURN });
        host.ask(approval(Some(Access::NoMarker)));
        let turn = host.view.turns.last().unwrap().id.clone();
        let stop = CommandBody::Interrupt(Interrupt { turn });
        [
            host.command("phone", "cmd_1", stop),
            host.choice("phone", "cmd_2", "allow"),
        ]
    };
    let mut host = Host::new();
    host.restart();
    let mut copy = host.clone();
    let [stop, allow] = asking(&mut host);

    copy.restart();
    asking(&mut copy);
    assert_eq!(host.view.run, copy.view.run);
    for (command, reason) in [(stop, Reason::UnknownTurn), (allow, Reason::UnknownRequest)] {
        assert_eq!(copy.turns_down("phone", &command), rejected(reason));
    }
}

/// RIG-EVT-003, RIG-AUTH-002: such as a log from a newer host.
#[test]
fn a_log_with_an_unusable_event_takes_only_revocations() {
    let mut host = Host::asking();
    let recorded = host.choice("phone", "cmd_1", "allow");
    let new = host.message("laptop", "cmd_2", "Go on");
    host.send("phone", &recorded);
    let mut event = serde_json::to_value(host.log.last().unwrap()).unwrap();
    event["kind"] = "budget.set".into();
    let mut session = host.session;
    session.apply(&serde_json::from_value(event).unwrap());
    let decide = |input| session.decide(input, &mut || unreachable!());

    let step = decide(sent("phone", &recorded));
    assert_eq!(reply(&step).0, &Outcome::Accepted);
    let step = decide(sent("laptop", &new));
    assert_eq!(reply(&step).0, &refused(Reason::UnsupportedEvent));
    assert_eq!(step.events, []);
    let label = "Tablet".to_owned();
    for input in [
        Input::Created,
        Input::Restarted,
        Input::StartRun(Start {
            label: label.clone(),
            ..Start::default()
        }),
        Input::Admit {
            actor: actor("tablet"),
            label,
            can: Vec::new(),
        },
        Input::Signal {
            run: 1,
            signal: Signal::TurnStarted { turn: Name(9) },
        },
    ] {
        assert_eq!(decide(input), Step::default());
    }
    let actor = actor("phone");
    let revoked = ActorRevoked {
        actor: actor.clone(),
    };
    assert_eq!(decide(Input::Revoke { actor }).events, [revoked.into()]);
}

/// RIG-AUTH-002: a repeated input changes nothing, and a revocation is final.
#[test]
fn access_is_written_only_when_it_changes() {
    let mut host = Host::new();
    let all = ["submit", "decide", "interrupt"];
    assert_eq!(host.admit("phone", &all).events, []);
    assert_eq!(host.admit("phone", &["submit"]).events.len(), 1);
    assert_eq!(host.view.actors[0].can, [CommandKind::Submit]);
    let label = "My phone".to_owned();
    let renamed = Input::Admit {
        actor: actor("phone"),
        label: label.clone(),
        can: vec![CommandKind::Submit],
    };
    assert_eq!(host.step(renamed.clone()).events.len(), 1);
    assert_eq!(host.step(renamed).events, []);
    assert_eq!(host.view.actors[0].label, label);

    let revoke = |name| Input::Revoke { actor: actor(name) };
    assert_eq!(host.step(revoke("tablet")).events, []);
    assert_eq!(host.step(revoke("phone")).events.len(), 1);
    assert_eq!(host.step(revoke("phone")).events, []);
    assert_eq!(host.admit("phone", &all).events, []);
    assert_eq!(host.step(Input::Created).events, []);
}

/// RIG-PRV-004: support for approvals that is no longer certain counts as lost, because
/// `unknown` would not block a decision. An interrupt can still be tried, unless the
/// provider is known not to support it.
#[test]
fn support_that_is_no_longer_certain_blocks_decisions_and_no_interrupt() {
    let of = |support: &[(&str, Support)]| {
        let support = support.iter().cloned();
        support
            .map(|(name, support)| (name.to_owned(), support))
            .collect()
    };
    let mut host = Host::new();
    use Support::{Supported, Unknown, Unsupported};
    for (says, interrupt) in [
        (of(&[("interrupt", Unknown)]), Some(Unknown)),
        (
            of(&[("interrupt", Supported), ("größe", Supported)]),
            Some(Supported),
        ),
        (of(&[]), None),
        (of(&[("interrupt", Unsupported)]), Some(Unsupported)),
    ] {
        let step = host.signal(supports(says));
        assert_eq!(step.events.len(), 1);
        let shown = &host.view.run.as_ref().unwrap().capabilities;
        assert_eq!(shown.get("command_approval"), Some(&Unsupported));
        assert_eq!(shown.get("interrupt"), interrupt.as_ref());
        assert_eq!(shown.len(), 1 + usize::from(interrupt.is_some()));
    }
    // What is known not to work stays so until the adapter says something certain.
    for says in [of(&[("interrupt", Unknown)]), of(&[])] {
        assert_eq!(host.signal(supports(says)).events, []);
    }
    // The same report again is no news.
    let run = host.view.run.clone().unwrap();
    let step = host.signal(supports(run.capabilities));
    assert_eq!(step.events, []);
}

/// RIG-PRV-004: each report replaces all that the one before said. So the first is
/// written even if it says nothing, and a later one if anything in it is new.
#[test]
fn a_report_about_the_run_is_written_when_it_is_news() {
    let mut host = Host::new();
    host.restart();
    let label = "Fake provider".to_owned();
    host.step(Input::StartRun(Start {
        label,
        ..Start::default()
    }));

    let provider = RunProvider {
        version: Some("1.2".to_owned()),
        host: "linux-aarch64".to_owned(),
        tested: Vec::new(),
    };
    for (sandbox, approver, provider) in [
        (None, None, None),
        (Some(Sandbox::Inactive), None, None),
        (Some(Sandbox::Inactive), Some(Approver::User), None),
        (
            Some(Sandbox::Inactive),
            Some(Approver::User),
            Some(provider),
        ),
    ] {
        let report = Signal::Ready {
            capabilities: BTreeMap::new(),
            sandbox: sandbox.clone(),
            approver: approver.clone(),
            provider: provider.clone(),
            continues: false,
        };
        assert_eq!(host.signal(report.clone()).events.len(), 1);
        assert_eq!(host.signal(report).events, []);
        let run = host.view.run.as_ref().unwrap();
        assert_eq!(run.status, RunStatus::Ready);
        assert_eq!((&run.sandbox, &run.approver), (&sandbox, &approver));
        assert_eq!(run.provider, provider);
    }
}

/// RIG-SES-003, RIG-REN-001: the log keeps the conversation over every run, and a provider
/// that begins anew knows none of it. So a view can tell from where on it does.
#[test]
fn a_view_can_tell_what_the_provider_knows() {
    let mut host = Host::new();
    let goes_on = |confirmed| Signal::Ready {
        capabilities: BTreeMap::new(),
        sandbox: None,
        approver: None,
        provider: None,
        continues: confirmed,
    };
    let shown = |host: &Host| {
        let run = host.view.run.as_ref().unwrap();
        (host.view.fresh_start, run.continues)
    };
    let asked = |since, confirmed| Some(Continues { since, confirmed });
    let goes_on_with_it = || Start {
        continues: true,
        ..Start::default()
    };

    // As long as there is only a notice above, nobody can miss anything.
    assert_eq!(shown(&host), (None, None));
    let text = "The provider is signed out.".to_owned();
    host.signal(Signal::Notice { text });
    host.start_again(Start::default());
    assert_eq!(shown(&host), (None, None));
    host.signal(goes_on(false));
    host.send("phone", &host.message("phone", "cmd_1", "Call it Kiwi"));

    // The host asks for the same session. That it goes on is for the provider to say.
    let second = host.start_again(goes_on_with_it());
    assert_eq!(shown(&host), (None, asked(second, false)));
    // Each report replaces the one before.
    for confirmed in [false, true, false, true] {
        let step = host.signal(goes_on(confirmed));
        let [EventBody::RunReady(ready)] = &step.events[..] else {
            panic!("{:?}", step.events);
        };
        assert_eq!(ready.continues, confirmed);
        assert_eq!(host.signal(goes_on(confirmed)), Step::default());
        assert_eq!(shown(&host), (None, asked(second, confirmed)));
    }
    host.send(
        "phone",
        &host.message("phone", "cmd_2", "What is its name?"),
    );

    // Then somebody starts it anew, and after that it goes on again. What was above the
    // new start stays unknown, also for a view that comes later.
    let anew = host.start_again(Start::default());
    assert_eq!(shown(&host), (Some(anew), None));
    let last = host.start_again(goes_on_with_it());
    assert_eq!(shown(&host), (Some(anew), asked(last, false)));
    host.signal(goes_on(true));
    assert_eq!(shown(&host), (Some(anew), asked(last, true)));
    host.restart();
    assert_eq!(shown(&host), (Some(anew), asked(last, true)));

    // Two new starts in a row, with nothing in between.
    let again = host.start_again(Start::default());
    assert_eq!(shown(&host), (Some(again), None));
    let again = host.start_again(Start::default());
    assert_eq!(shown(&host), (Some(again), None));
}

/// RIG-SES-003: a session that was saved before its state had the place opens. The place
/// is not known then until the next start, which a host asks for as soon as it is open.
#[test]
fn a_session_saved_without_the_place_opens_and_learns_it_at_the_next_start() {
    let mut host = Host::new();
    host.send("phone", &host.message("phone", "cmd_1", "Call it Kiwi"));
    let anew = host.start_again(Start::default());
    assert_eq!(host.view.fresh_start, Some(anew));

    let mut saved = serde_json::to_value(&host.session).unwrap();
    let state = saved["state"].as_object_mut().unwrap();
    assert_eq!(state.remove("fresh_start"), Some(anew.into()));
    host.session = serde_json::from_value(saved).unwrap();
    host.view.fresh_start = None;
    assert_eq!(&host.view, host.state());

    let anew = host.start_again(Start::default());
    assert_eq!(host.view.fresh_start, Some(anew));
}

/// RIG-SES-003: a request can be all that there is above, and people have seen it.
#[test]
fn a_question_without_a_message_counts_as_conversation() {
    let mut host = Host::new();
    host.signal(Signal::RequestOpened {
        request: version(1),
        turn: None,
        item: None,
        ask: approval(Some(Access::NoMarker)),
    });
    assert_eq!(host.view.items, []);
    let anew = host.start_again(Start::default());
    assert_eq!(host.view.fresh_start, Some(anew));
}

/// RIG-SES-003: the host asked for a new session. An adapter that calls it the old one is
/// wrong, and the log would contradict itself.
#[test]
fn a_provider_cannot_confirm_what_nobody_asked_for() {
    let mut host = Host::new();
    let mut claims = supports(BTreeMap::new());
    if let Signal::Ready { continues, .. } = &mut claims {
        *continues = true;
    }
    let step = host.signal(claims.clone());
    let [EventBody::RunReady(ready)] = &step.events[..] else {
        panic!("{:?}", step.events);
    };
    assert!(!ready.continues);
    assert_eq!(host.signal(claims), Step::default());
    assert_eq!(host.view.run.as_ref().unwrap().continues, None);
}

/// RIG-SES-003, RIG-AUTH-003, RIG-REN-002: the folder and the mode are there to be read.
/// They show as they were given, whatever is in them, until another run begins. No
/// command and no report changes them, and nothing is judged by them.
#[test]
fn a_folder_and_a_mode_are_only_shown() {
    let long = "~/".to_owned() + &"x".repeat(10_000);
    let odd = "~/a b/\"c\" 'd'/\u{202e}\u{627}\u{644}\u{7}\n\u{1b}[31m; rm -rf /".to_owned();
    let story: [fn(&mut Host) -> Step; 9] = [
        |host| host.ready(&["interrupt", "command_approval"]),
        |host| host.send("phone", &host.message("phone", "cmd_1", "go")),
        |host| host.signal(Signal::TurnStarted { turn: TURN }),
        |host| host.ask(approval(Some(Access::NoMarker))),
        |host| host.send("phone", &host.choice("phone", "cmd_2", "allow")),
        |host| host.ask(approval(Some(Access::Expands))),
        |host| host.ask(approval(None)),
        |host| {
            let turn = host.view.turns[0].id.clone();
            let stop = CommandBody::Interrupt(Interrupt { turn });
            host.send("phone", &host.command("phone", "cmd_3", stop))
        },
        |host| host.signal(turn_ended(TurnOutcome::Interrupted)),
    ];
    let mut without = None;
    for (directory, mode) in [
        (None, None),
        (Some(String::new()), Some("edits")),
        (None, Some("reads_and_edits")),
        (Some(odd), Some("sandbox")),
        (Some(long), Some("something new")),
    ] {
        let mode = mode.map(RunMode::from);
        let mut host = Host::new();
        host.start_again(Start {
            directory: directory.clone(),
            mode: mode.clone(),
            ..Start::default()
        });
        let told = story.map(|next| {
            let step = next(&mut host);
            let mut view = host.view.clone();
            let run = view.run.as_mut().unwrap();
            assert_eq!(run.directory.take(), directory);
            assert_eq!(run.mode.take(), mode);
            (step, view)
        });
        assert_eq!(*without.get_or_insert(told.clone()), told);

        host.start_again(Start::default());
        let run = host.view.run.unwrap();
        assert_eq!((run.directory, run.mode), (None, None));
    }
}

/// RIG-OBS-001, RIG-PRV-004: people are told once that a start takes long, and it shows
/// for as long as the start does. Until the run is ready, nobody can send anything. The
/// host's time can run out at any moment, also when it no longer matters.
#[test]
fn a_slow_start_shows_until_the_run_is_ready_or_has_ended() {
    let mut host = Host::new();
    let ended = || Signal::Ended {
        reason: RunEnd::Exited,
        exit_code: None,
        detail: None,
    };
    let shown = |host: &Host| host.view.run.as_ref().unwrap().delayed;
    for (count, ends) in ["ready", "ended", "host restarted"].iter().enumerate() {
        // The last run was ready and never late, or it was late and is over.
        assert_eq!(host.signal(Signal::Delayed), Step::default());
        host.signal(ended());
        assert_eq!(host.signal(Signal::Delayed), Step::default());
        assert!(!shown(&host));

        let label = "Fake provider".to_owned();
        host.step(Input::StartRun(Start {
            label,
            ..Start::default()
        }));
        assert!(!shown(&host));
        let run = host.state().run.as_ref().unwrap().id;
        let step = host.signal(Signal::Delayed);
        assert_eq!(step.events, [RunDelayed { run }.into()]);
        assert_eq!(step.tasks, []);
        assert!(shown(&host));
        assert_eq!(host.signal(Signal::Delayed), Step::default());
        let message = host.message("phone", &format!("cmd_{count}"), "Hello");
        let outcome = host.turns_down("phone", &message);
        assert_eq!(outcome, rejected(Reason::NotReady));
        assert!(shown(&host));

        match *ends {
            "ready" => host.ready(&["interrupt"]),
            "ended" => host.signal(ended()),
            _ => host.restart(),
        };
        assert!(!shown(&host), "{ends}");
    }
}

/// RIG-EVT-005: no run survives the host, and nobody knows how it went on.
#[test]
fn a_restart_is_logged_and_ends_the_run_as_lost() {
    let mut host = Host::new();
    let lost = RunEnded {
        run: 1,
        reason: RunEnd::Lost,
        exit_code: None,
        detail: None,
    };
    let restarted = EventBody::from(SessionRestarted {});
    assert_eq!(host.restart().events, [restarted.clone(), lost.into()]);
    assert_eq!(host.restart().events, [restarted]);
}

/// RIG-CMD-003, RIG-CMD-004: a message goes out once, and news about it counts until
/// it is final. This provider neither asks nor confirms.
#[test]
fn a_message_shows_what_became_of_it() {
    let mut host = Host::new();
    host.ready(&[]);
    let send = |host: &mut Host, id: &str| {
        let message = host.message("phone", id, "Go on");
        let step = host.send("phone", &message);
        let dispatch = step.tasks.first().map(|task| match task {
            Task::Dispatch { dispatch, .. } => dispatch.clone(),
            _ => unreachable!(),
        });
        dispatch.ok_or_else(|| reply(&step).0.clone())
    };
    let news = |host: &mut Host, dispatch: &DispatchId, status, turn| {
        let step = host.signal(Signal::Dispatch {
            dispatch: dispatch.clone(),
            status,
            detail: None,
            turn,
        });
        step.events.len()
    };
    let shown = |host: &Host, index: usize| {
        let item = &host.view.items[index];
        let status = item.dispatch.as_ref().unwrap().status;
        (status, item.turn.clone())
    };
    let busy = Err(rejected(Reason::Busy));

    let first = send(&mut host, "cmd_1").unwrap();
    assert_eq!(shown(&host, 0), (DispatchStatus::Pending, None));
    assert_eq!(send(&mut host, "cmd_2"), busy);
    assert_eq!(news(&mut host, &first, DispatchStatus::Sent, None), 1);
    assert_eq!(news(&mut host, &first, DispatchStatus::Sent, None), 0);

    // The provider starts a turn with the message, in the same commit.
    let second = send(&mut host, "cmd_3").unwrap();
    let taken = DispatchStatus::Acknowledged;
    assert_eq!(news(&mut host, &second, taken, Some(TURN)), 2);
    let turn = host.view.turns[0].id.clone();
    assert_eq!(shown(&host, 1), (taken, Some(turn)));
    assert_eq!(
        news(&mut host, &second, DispatchStatus::Unresolved, None),
        0
    );
    let unknown = DispatchId::new("dsp_1").unwrap();
    assert_eq!(news(&mut host, &unknown, taken, Some(Name(7))), 0);
    assert_eq!(send(&mut host, "cmd_4"), busy);

    host.restart();
    assert_eq!(shown(&host, 0).0, DispatchStatus::Unresolved);
    assert_eq!(shown(&host, 1).0, taken);
    assert_eq!(send(&mut host, "cmd_5"), Err(rejected(Reason::NotReady)));
}

/// A provider need not follow its own order. Nothing that it says gets lost.
#[test]
fn output_that_comes_late_or_belongs_nowhere_is_still_shown() {
    let mut host = Host::new();
    let output = |item, text: &str| Signal::ItemOutput {
        item,
        text: text.to_owned(),
    };
    let ended = |item, text: Option<&str>, exit_code| Signal::ItemEnded {
        item,
        outcome: ItemOutcome::Completed,
        stopped_by: None,
        text: text.map(str::to_owned),
        exit_code,
    };
    let tool = tool(Name(5));
    host.signal(tool.clone());
    let ends = turn_ended(TurnOutcome::Interrupted);
    host.signal(ends.clone());
    // The tool outlives its turn.
    host.signal(output(Name(5), "one "));
    host.signal(output(Name(5), "two"));
    host.signal(ended(Name(5), Some("one two"), Some(i64::MAX)));
    host.signal(output(Name(5), "three"));
    host.signal(output(Name(6), "four"));
    host.signal(ended(Name(6), Some("five"), None));
    host.signal(Signal::Notice {
        text: "six".to_owned(),
    });

    let items = host.view.items.iter();
    let shown: Vec<_> = items
        .map(|item| (item.kind.as_str(), item.text.as_str()))
        .collect();
    let notices = ["three", "four", "five", "six"].map(|text| ("notice", text));
    assert_eq!(shown[0], ("tool", "one two"));
    assert_eq!(shown[1..], notices);
    // No reader takes the number.
    assert_eq!(host.view.items[0].exit_code, None);

    // Said again, or with nothing in it, it is no news.
    for signal in [
        tool,
        ends,
        output(Name(5), ""),
        ended(Name(5), Some("one two"), None),
        ended(Name(6), None, None),
        Signal::Notice {
            text: String::new(),
        },
        Signal::TurnStarted { turn: TURN },
        closed(REQUEST, false),
    ] {
        assert_eq!(host.signal(signal), Step::default());
    }
}

/// RIG-COST-001, RIG-COST-002: a report has the total of its turn so far, so the same again
/// changes nothing. One that comes after the end of its turn still counts.
#[test]
fn a_report_of_usage_is_written_when_it_is_news() {
    let mut host = Host::new();
    let used = |output| Usage {
        output_tokens: Some(output),
        ..Usage::default()
    };
    let report = |usage| Signal::Usage { turn: TURN, usage };
    let shown = |host: &Host| host.view.turns[0].usage;

    // It is only a number, so it starts no turn. Nothing would end that one.
    assert_eq!(host.signal(report(used(5))), Step::default());
    host.signal(Signal::TurnStarted { turn: TURN });
    assert_eq!(shown(&host), None);
    let partial = Usage {
        partial: true,
        ..used(5)
    };
    for usage in [used(0), used(5), partial] {
        assert_eq!(host.signal(report(usage)).events.len(), 1);
        assert_eq!(host.signal(report(usage)), Step::default());
        assert_eq!(shown(&host), Some(usage));
    }
    host.signal(turn_ended(TurnOutcome::Completed));
    host.signal(report(used(9)));
    assert_eq!(shown(&host), Some(used(9)));

    // The next run uses the same names, and the old one says nothing more.
    host.start_again(Start::default());
    assert_eq!(host.signal(report(used(1))), Step::default());
    let late = Input::Signal {
        run: 1,
        signal: report(used(20)),
    };
    assert_eq!(host.step(late), Step::default());
    assert_eq!(shown(&host), Some(used(9)));
}

/// RIG-COST-001, RIG-EVT-003: a view refuses a frame with a number above the largest, so a
/// host that wrote one would lose every view. It writes the largest and says that it is at
/// least that much. A time is left out.
#[test]
fn a_number_that_no_reader_takes_is_never_written() {
    let mut host = Host::new();
    host.signal(Signal::TurnStarted { turn: TURN });
    let mut shown = |numbers: [u64; 4]| {
        let [input, cached, output, cost] = numbers.map(Some);
        let usage = Usage {
            input_tokens: input,
            cached_input_tokens: cached,
            output_tokens: output,
            estimated_cost_usd_micros: cost,
            partial: false,
        };
        host.signal(Signal::Usage { turn: TURN, usage });
        let written = host.view.turns[0].usage.unwrap();
        let numbers = [
            written.input_tokens,
            written.cached_input_tokens,
            written.output_tokens,
            written.estimated_cost_usd_micros,
        ];
        (numbers.map(Option::unwrap), written.partial)
    };
    assert_eq!(shown([MAX_INTEGER; 4]), ([MAX_INTEGER; 4], false));
    for index in 0..4 {
        for too_large in [MAX_INTEGER + 1, u64::MAX] {
            let (mut numbers, mut largest) = ([7; 4], [7; 4]);
            numbers[index] = too_large;
            largest[index] = MAX_INTEGER;
            assert_eq!(shown(numbers), (largest, true));
        }
    }

    let times = [None, Some(MAX_INTEGER), Some(MAX_INTEGER + 1)].map(|resets_at| {
        let text = "A limit is reached.".to_owned();
        host.signal(Signal::Limit { text, resets_at });
        host.view.items.last().unwrap().resets_at
    });
    assert_eq!(times, [None, Some(MAX_INTEGER), None]);
}

/// RIG-COST-001: a limit is an entry at its place. Work may go on, so it blocks nothing. It
/// is no part of the conversation, so a provider that begins anew misses nothing.
#[test]
fn a_reached_limit_is_only_shown() {
    let mut host = Host::new();
    let phone = actor("phone");
    let before = controls(&host.view, &phone);
    host.signal(Signal::Limit {
        text: "A limit is reached.".to_owned(),
        resets_at: Some(1_798_135_200),
    });
    let [item] = &host.view.items[..] else {
        panic!("{:?}", host.view.items);
    };
    assert_eq!(item.kind, ItemKind::Limit);
    assert_eq!(item.text, "A limit is reached.");
    assert_eq!(item.resets_at, Some(1_798_135_200));
    assert_eq!(item.outcome, Some(ItemOutcome::Completed));
    assert_eq!(controls(&host.view, &phone), before);
    host.start_again(Start::default());
    assert_eq!(host.view.fresh_start, None);
}

/// A tool shows what it belongs to, its whole output and how it ended.
#[test]
fn a_tool_shows_its_turn_and_all_of_its_output() {
    let mut host = Host::new();
    let (streams, says_it_at_the_end) = (Name(5), Name(6));
    host.signal(tool(streams));
    host.signal(tool(says_it_at_the_end));
    let output = |text: &str| Signal::ItemOutput {
        item: streams,
        text: text.to_owned(),
    };
    host.signal(output("one "));
    assert_eq!(host.signal(output("")).events, []);
    host.signal(output("two"));

    let largest = i64::try_from(MAX_INTEGER).unwrap();
    let turn = host.view.turns[0].id.clone();
    for (index, item, text, exit_code, shown, code) in [
        (0, streams, None, largest, "one two", Some(largest)),
        // No reader takes the number.
        (
            1,
            says_it_at_the_end,
            Some("all"),
            -largest - 1,
            "all",
            None,
        ),
    ] {
        host.signal(Signal::ItemEnded {
            item,
            outcome: ItemOutcome::Failed,
            stopped_by: None,
            text: text.map(str::to_owned),
            exit_code: Some(exit_code),
        });
        let item = &host.view.items[index];
        assert_eq!((item.text.as_str(), item.exit_code), (shown, code));
        assert_eq!(item.outcome, Some(ItemOutcome::Failed));
        assert_eq!(item.turn.as_ref(), Some(&turn));
    }
}

/// RIG-CMD-003: what the provider says about the end of a tool goes into the log as it
/// is, also after an interrupt. A second end changes nothing.
#[test]
fn a_tool_ends_as_the_provider_says() {
    let words = [
        (ItemOutcome::Completed, None, false),
        (ItemOutcome::Failed, None, false),
        (ItemOutcome::Cancelled, None, false),
        (ItemOutcome::Cancelled, Some(StoppedBy::Unknown), false),
        (ItemOutcome::Cancelled, Some(StoppedBy::Person), false),
        (ItemOutcome::Cancelled, Some(StoppedBy::TimeLimit), false),
        (ItemOutcome::NotRun, None, false),
        (ItemOutcome::NotRun, Some(StoppedBy::Unknown), false),
        (ItemOutcome::Ended, None, false),
        (ItemOutcome::Unresolved, None, true),
    ];
    for (outcome, stopped_by, may_run) in words {
        let mut host = Host::asking();
        host.signal(tool(TOOL));
        let turn = host.view.turns[0].id.clone();
        let stop = CommandBody::Interrupt(Interrupt { turn: turn.clone() });
        host.send("phone", &host.command("phone", "cmd_1", stop));
        host.signal(turn_ended(TurnOutcome::Interrupted));
        assert_eq!(host.view.items[0].outcome, None);
        assert!(tools_may_run(&host.view, &turn));

        let ends = |outcome, stopped_by| Signal::ItemEnded {
            item: TOOL,
            outcome,
            stopped_by,
            text: None,
            exit_code: None,
        };
        let step = host.signal(ends(outcome.clone(), stopped_by.clone()));
        let [EventBody::ItemEnded(ended)] = &step.events[..] else {
            panic!("{:?}", step.events)
        };
        assert_eq!((&ended.outcome, &ended.stopped_by), (&outcome, &stopped_by));
        let shown = |host: &Host| {
            let item = &host.view.items[0];
            (item.outcome.clone(), item.stopped_by.clone())
        };
        assert_eq!(shown(&host), (Some(outcome.clone()), stopped_by.clone()));
        assert_eq!(tools_may_run(&host.view, &turn), may_run, "{outcome}");

        for again in [ItemOutcome::Completed, ItemOutcome::Cancelled] {
            let again = host.signal(ends(again, Some(StoppedBy::Person)));
            assert_eq!(again, Step::default());
        }
        assert_eq!(shown(&host), (Some(outcome), stopped_by));
    }
}

/// RIG-CMD-003, RIG-PRV-004: a person can try to stop a turn of any provider, unless it is
/// known not to support that. It does not matter that nobody has checked it.
#[test]
fn only_a_clear_no_blocks_an_interrupt() {
    for (support, expected) in [
        (None, Outcome::Accepted),
        (Some(Support::Unknown), Outcome::Accepted),
        (Some(Support::Supported), Outcome::Accepted),
        (Some(Support::Unsupported), rejected(Reason::Unsupported)),
    ] {
        let mut host = Host::new();
        host.start_again(Start::default());
        let support = support.map(|support| ("interrupt".to_owned(), support));
        host.signal(supports(support.into_iter().collect()));
        host.signal(Signal::TurnStarted { turn: TURN });
        let turn = host.view.turns.last().unwrap().id.clone();
        let stop = CommandBody::Interrupt(Interrupt { turn });
        let stop = host.command("phone", "cmd_1", stop);
        let step = host.send("phone", &stop);
        assert_eq!(reply(&step).0, &expected);
        let sent = calls(&step).len();
        assert_eq!(sent, usize::from(expected == Outcome::Accepted));
    }
}

/// RIG-CMD-006: the attempt to stop stays visible, and so does what the tool still
/// does. Nobody knows whether a tool that was cut off has had its effect.
#[test]
fn a_refused_interrupt_hides_nothing() {
    let mut host = Host::asking();
    host.signal(tool(Name(5)));
    let turn = host.view.turns[0].id.clone();
    for (id, status, text) in [
        ("cmd_1", DispatchStatus::Refused, "one "),
        ("cmd_2", DispatchStatus::Acknowledged, "two"),
    ] {
        let turn = turn.clone();
        let stop = CommandBody::Interrupt(Interrupt { turn });
        let stop = host.command("phone", id, stop);
        let step = host.send("phone", &stop);
        let Task::Dispatch { dispatch, .. } = &step.tasks[0] else {
            unreachable!()
        };
        host.signal(Signal::Dispatch {
            dispatch: dispatch.clone(),
            status,
            detail: None,
            turn: None,
        });
        host.signal(Signal::ItemOutput {
            item: Name(5),
            text: text.to_owned(),
        });
    }
    host.signal(turn_ended(TurnOutcome::Interrupted));
    host.signal(Signal::ItemEnded {
        item: Name(5),
        outcome: ItemOutcome::Unresolved,
        stopped_by: None,
        text: None,
        exit_code: None,
    });

    let interrupts = host.view.turns[0].interrupts.iter();
    let attempts = interrupts.map(|attempt| attempt.dispatch.as_ref().unwrap().status);
    let (refused, taken) = (DispatchStatus::Refused, DispatchStatus::Acknowledged);
    assert_eq!(attempts.collect::<Vec<_>>(), [refused, taken]);
    let item = &host.view.items[0];
    assert_eq!(item.text, "one two");
    assert_eq!(item.outcome, Some(ItemOutcome::Unresolved));
    let reason = host.view.requests[0].reason.as_ref();
    assert_eq!(reason, Some(&WithdrawReason::Interrupted));
}

/// RIG-AUTH-003: the host says what a new version is. It can look like the last one, or
/// differ only in what it belongs to. One that the session has heard of is no news.
#[test]
fn every_version_of_a_request_is_a_revision() {
    let mut host = Host::asking();
    let (turn, item) = (Some(TURN), Some(Name(5)));
    let ask = || approval(Some(Access::NoMarker));
    for (number, turn, item, shown) in [
        (1, turn, item, (1, true, false)),
        (2, turn, item, (2, true, true)),
        (3, turn, item, (3, true, true)),
        (2, None, None, (3, true, true)),
        (4, None, item, (4, false, true)),
    ] {
        host.signal(Signal::RequestOpened {
            request: version(number),
            turn,
            item,
            ask: ask(),
        });
        assert_eq!(host.view.requests.len(), 1);
        let request = &host.view.requests[0];
        let (turn, item) = (request.turn.is_some(), request.item.is_some());
        assert_eq!((request.revision, turn, item), shown);
    }

    let answered = |mut host: Host| {
        let allow = host.choice("phone", "cmd_1", "allow");
        let step = host.send("phone", &allow);
        let [Call::Answer { request, .. }] = calls(&step)[..] else {
            panic!("no answer")
        };
        *request
    };
    assert_eq!(answered(host.clone()), version(4));
    // Had the host left one out, an answer would fit nothing that the provider asks now.
    host.signal(asks(version(6), None, ask()));
    assert_eq!(answered(host), version(5));
}

/// RIG-CMD-002, RIG-AUTH-003: two tools can ask for the same thing at the same time.
#[test]
fn an_answer_goes_to_the_request_that_it_names() {
    let mut host = Host::asking();
    let first = host.choice("phone", "cmd_1", "allow");
    let other = Asked {
        name: Name(3),
        version: 1,
    };
    host.signal(asks(other, None, approval(Some(Access::NoMarker))));
    let second = host.choice("phone", "cmd_2", "deny");
    for (command, request, option) in [(first, host.asked(), "allow"), (second, other, "deny")] {
        let step = host.send("phone", &command);
        let option = OptionId::new(option).unwrap();
        let answer = Answer::Option { option };
        assert_eq!(calls(&step), [&Call::Answer { request, answer }]);
    }
}

/// RIG-CMD-003: what the provider made of an answer shows up beside the decision.
#[test]
fn a_decision_shows_what_became_of_it() {
    let mut host = Host::asking();
    let allow = host.choice("phone", "cmd_1", "allow");
    let step = host.send("phone", &allow);
    let Task::Dispatch { dispatch, .. } = &step.tasks[0] else {
        unreachable!()
    };
    // Whoever closes the request without an answer reports the dispatch itself.
    assert_eq!(host.signal(closed(REQUEST, false)).events, []);
    let detail = Some("Nobody waits for this".to_owned());
    let step = host.signal(Signal::Dispatch {
        dispatch: dispatch.clone(),
        status: DispatchStatus::Refused,
        detail: detail.clone(),
        // Only a message can start a turn.
        turn: Some(Name(9)),
    });
    assert_eq!(step.events.len(), 1);
    let decision = host.view.requests[0].decision.as_ref().unwrap();
    let shown = decision.dispatch.as_ref().unwrap();
    assert_eq!(shown.status, DispatchStatus::Refused);
    assert_eq!(shown.detail, detail);
}

/// RIG-CMD-006: an adapter can refuse an answer although the provider waits for one, as
/// when the tool has just ended. Nobody can give another, so the host ends the request.
#[test]
fn an_answer_that_is_refused_leaves_no_provider_waiting() {
    let news = |status, dispatch: &Task| {
        let Task::Dispatch { dispatch, .. } = dispatch else {
            unreachable!()
        };
        Signal::Dispatch {
            dispatch: dispatch.clone(),
            status,
            detail: None,
            turn: None,
        }
    };
    use DispatchStatus::*;
    for choice in ["allow", "deny"] {
        let mut host = Host::asking();
        let (run, request) = (1, host.asked());
        let choice = host.choice("phone", "cmd_1", choice);
        let answer = host.send("phone", &choice).tasks.remove(0);
        // Whatever else is said about the answer, the provider may have it.
        for status in [Sent, Unresolved] {
            assert_eq!(host.signal(news(status, &answer)).tasks, []);
        }
        let step = host.signal(news(Refused, &answer));
        assert_eq!(step.tasks, [Task::Withdraw { run, request }]);
        assert_eq!(host.signal(news(Refused, &answer)), Step::default());
        let request = &host.view.requests[0];
        assert_eq!(request.status, RequestStatus::Decided);
    }

    // No request waits for a message or an interrupt.
    let idle = Host::new();
    let message = idle.message("phone", "cmd_1", "Go on");
    let asking = Host::asking();
    let turn = asking.view.turns[0].id.clone();
    let stop = CommandBody::Interrupt(Interrupt { turn });
    let stop = asking.command("phone", "cmd_1", stop);
    for (mut host, command) in [(idle, message), (asking, stop)] {
        let dispatch = host.send("phone", &command).tasks.remove(0);
        let step = host.signal(news(Refused, &dispatch));
        assert_eq!((step.events.len(), step.tasks), (1, vec![]));
    }
}

/// RIG-CMD-006: only its own end closes a request that belongs to no turn.
#[test]
fn a_request_without_a_turn_outlives_turns_and_interrupts() {
    let mut host = Host::asking();
    let asked = host.asked();
    let (request, item) = (Name(u64::MAX), Name(8));
    host.signal(Signal::RequestOpened {
        request: Asked {
            name: request,
            version: u64::MAX,
        },
        turn: None,
        item: Some(item),
        ask: approval(Some(Access::NoMarker)),
    });
    let allow = host.choice("phone", "cmd_1", "allow");
    let turn = host.view.turns[0].id.clone();
    let stop = host.command(
        "laptop",
        "cmd_2",
        CommandBody::Interrupt(Interrupt { turn }),
    );
    let step = host.send("laptop", &stop);
    let withdraw = Task::Withdraw {
        run: 1,
        request: asked,
    };
    assert_eq!(step.tasks[1..], [withdraw]);
    // The provider confirms what the log already says.
    assert_eq!(host.signal(closed(REQUEST, false)).events, []);
    host.signal(turn_ended(TurnOutcome::Interrupted));

    let step = host.send("phone", &allow);
    assert_eq!(reply(&step).0, &Outcome::Accepted);
    let closed = closed(request, true);
    assert_eq!(host.signal(closed.clone()).events.len(), 1);
    assert_eq!(host.signal(closed).events, []);
    let decision = host.view.requests[1].decision.as_ref().unwrap();
    let dispatch = decision.dispatch.as_ref().unwrap();
    assert_eq!(dispatch.status, DispatchStatus::Closed);

    // The tool that it is about can start after the question.
    host.signal(tool(item));
    let item = &host.view.items[0].id;
    assert_eq!(host.view.requests[1].item.as_ref(), Some(item));
}

/// What an old run still says does not touch the next one, which uses the same names.
/// Nor is the next one asked what the old one was waiting for.
#[test]
fn a_run_that_has_ended_says_nothing_more() {
    let mut host = Host::asking();
    let allow = host.choice("phone", "cmd_1", "allow");
    let starting = |host: &mut Host| {
        let label = "Another".to_owned();
        host.step(Input::StartRun(Start {
            label,
            ..Start::default()
        }))
        .tasks
    };
    assert_eq!(starting(&mut host), []);
    host.signal(Signal::Ended {
        reason: RunEnd::Exited,
        exit_code: Some(1),
        detail: None,
    });
    let ends = turn_ended(TurnOutcome::Completed);
    assert_eq!(host.signal(ends.clone()), Step::default());
    assert_eq!(
        starting(&mut host),
        [Task::StartRun {
            run: 2,
            continues: false
        }]
    );
    host.signal(Signal::TurnStarted { turn: TURN });
    let late = Input::Signal {
        run: 1,
        signal: ends,
    };
    assert_eq!(host.step(late), Step::default());
    let outcomes = host.view.turns.iter().map(|turn| turn.outcome);
    assert_eq!(
        outcomes.collect::<Vec<_>>(),
        [Some(TurnOutcome::Lost), None]
    );
    let withdrawn = rejected(Reason::Withdrawn);
    assert_eq!(host.turns_down("phone", &allow), withdrawn);
}

/// What can happen to the request of [`Host::asking`] and around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Move {
    /// The phone allows and the laptop denies what both showed at the start, or the
    /// laptop stops the turn. Each is one command. A second time it is a retry.
    Allow,
    Deny,
    Stop,
    /// The phone allows what it shows now.
    AllowNow,
    /// The phone loses its access.
    Revoke,

    /// The provider asks something else under the same name, or the same as before for
    /// another tool call. Either is a new version.
    Changes,
    AsksAgain,
    /// The same, but what it asks gives it more access than before, or no longer does.
    Widens,
    Closes,
    /// The tool that the request may be about ends.
    ToolEnds,
    TurnEnds,
    RefusesStop,
    /// The phone's owner tries to stop the turn, however often somebody has before.
    StopNow,
    /// The host's time is over for every attempt so far, also for one that is refused or
    /// was late before.
    StopsAreLate,
    /// The provider no longer says what it supports.
    LosesSupport,
    /// It says that nobody can interrupt it.
    CannotStop,
    RunEnds,
    /// Whatever the provider says from now on is on its way until it arrives.
    Slows,
    Arrives,

    Restart,
}

use Move::*;

const MOVES: [Move; 20] = [
    Allow,
    Deny,
    Stop,
    AllowNow,
    Revoke,
    Changes,
    AsksAgain,
    Widens,
    Closes,
    ToolEnds,
    TurnEnds,
    RefusesStop,
    StopNow,
    StopsAreLate,
    LosesSupport,
    CannotStop,
    RunEnds,
    Slows,
    Arrives,
    Restart,
];

const TOOL: Name = Name(5);

/// The host with a provider that asks one thing at a time.
#[derive(Clone)]
struct Race {
    host: Host,
    at_the_start: [Command; 3],
    runs: bool,
    /// What the provider asked last, and whether it waits for the answer. It never
    /// stops waiting by itself.
    asked: Asked,
    item: Option<Name>,
    ask: Ask,
    waits: bool,
    /// Its adapter takes an answer only while the turn and the tool go on, and only of a
    /// kind that it supports. The provider waits all the same.
    tool_ended: bool,
    turn_ended: bool,
    supports: bool,
    slow: bool,
    /// What the provider has said and the host has not heard yet.
    on_its_way: VecDeque<Signal>,
    /// How the tool ended, once the host has heard it.
    tool_outcome: Option<ItemOutcome>,
    /// The same for the turn, and whether the provider is not known to lack an interrupt.
    turn_is_over: bool,
    stoppable: bool,
    /// Every attempt to stop the turn, and what the host has heard about it.
    attempts: Vec<Attempt>,
    /// How often a person has tried again.
    tries: usize,
    /// Every recorded answer and its sequence.
    answers: Vec<(CommandId, Outcome, u64)>,
}

#[derive(Clone)]
struct Attempt {
    dispatch: DispatchId,
    refused: bool,
    late: bool,
}

impl Race {
    fn new() -> Self {
        let mut host = Host::asking();
        host.signal(tool(TOOL));
        let turn = host.view.turns[0].id.clone();
        let stop = CommandBody::Interrupt(Interrupt { turn });
        Self {
            at_the_start: [
                host.choice("phone", "allow", "allow"),
                host.choice("laptop", "deny", "deny"),
                host.command("laptop", "stop", stop),
            ],
            runs: true,
            asked: host.asked(),
            item: None,
            ask: approval(Some(Access::NoMarker)),
            waits: true,
            tool_ended: false,
            turn_ended: false,
            supports: true,
            slow: false,
            on_its_way: VecDeque::new(),
            tool_outcome: None,
            turn_is_over: false,
            stoppable: true,
            attempts: Vec::new(),
            tries: 0,
            answers: Vec::new(),
            host,
        }
    }

    fn is_possible(&self, next: Move) -> bool {
        match next {
            Changes | AsksAgain | Widens | RefusesStop => self.runs,
            LosesSupport | CannotStop | RunEnds => self.runs,
            Closes => self.waits,
            ToolEnds => self.runs && !self.tool_ended,
            TurnEnds => self.runs && !self.turn_ended,
            Slows => self.runs && !self.slow,
            Arrives => self.slow,
            _ => true,
        }
    }

    /// Plays one move and checks every promise. Returns the answer to a command.
    fn play(&mut self, next: Move) -> Option<Outcome> {
        let mut outcome = None;
        match next {
            Allow => outcome = Some(self.send("phone", self.at_the_start[0].clone())),
            Deny => outcome = Some(self.send("laptop", self.at_the_start[1].clone())),
            Stop => outcome = Some(self.send("laptop", self.at_the_start[2].clone())),
            AllowNow => {
                let request = self.host.view.requests.last().unwrap();
                let id = format!("now-{}-{}", self.host.view.requests.len(), request.revision);
                outcome = Some(self.send("phone", self.host.choice("phone", &id, "allow")));
            }
            Revoke => {
                let actor = actor("phone");
                assert_eq!(self.host.step(Input::Revoke { actor }).tasks, []);
            }
            Changes | AsksAgain | Widens => {
                self.asked.version += 1;
                let Ask::Approval { reason, access, .. } = &mut self.ask else {
                    unreachable!()
                };
                match next {
                    Changes => *reason = Some(format!("Attempt {}", self.asked.version)),
                    AsksAgain => self.item = self.item.xor(Some(TOOL)),
                    _ if *access == Some(Access::Expands) => *access = Some(Access::NoMarker),
                    _ => *access = Some(Access::Expands),
                }
                self.waits = true;
                self.says(asks(self.asked, self.item, self.ask.clone()));
            }
            Closes => {
                self.waits = false;
                self.says(closed(REQUEST, false));
            }
            ToolEnds => {
                self.tool_ended = true;
                self.says(Signal::ItemEnded {
                    item: TOOL,
                    outcome: ItemOutcome::Completed,
                    stopped_by: None,
                    text: None,
                    exit_code: None,
                });
            }
            TurnEnds => {
                self.turn_ended = true;
                self.says(turn_ended(TurnOutcome::Completed));
            }
            RefusesStop => {
                let interrupts = self.host.view.turns[0].interrupts.iter();
                let sent = interrupts.filter_map(|interrupt| interrupt.dispatch.clone());
                for dispatch in sent.collect::<Vec<_>>() {
                    self.says(refuses(dispatch.id));
                }
            }
            StopNow => {
                self.tries += 1;
                let turn = self.host.view.turns[0].id.clone();
                let stop = CommandBody::Interrupt(Interrupt { turn });
                let id = format!("stop-now-{}", self.tries);
                outcome = Some(self.send("phone", self.host.command("phone", &id, stop)));
            }
            StopsAreLate => {
                for index in 0..self.attempts.len() {
                    let attempt = &mut self.attempts[index];
                    // It is said once, and only of a turn that may still end by it.
                    let is_news = !attempt.refused && !attempt.late && !self.turn_is_over;
                    attempt.late |= is_news;
                    let dispatch = attempt.dispatch.clone();
                    let step = self.host.signal(Signal::InterruptDelayed { dispatch });
                    assert_eq!(
                        (step.events.len(), step.tasks),
                        (usize::from(is_news), vec![])
                    );
                }
            }
            LosesSupport => {
                self.supports = false;
                self.says(supports(BTreeMap::new()));
            }
            CannotStop => {
                let approvals = self.supports.then_some(Support::Supported);
                let approvals = approvals.map(|support| ("command_approval", support));
                let says = [("interrupt", Support::Unsupported)].into_iter();
                let says = says
                    .chain(approvals)
                    .map(|(name, it)| (name.to_owned(), it));
                self.says(supports(says.collect()));
            }
            RunEnds => {
                (self.runs, self.waits) = (false, false);
                self.says(Signal::Ended {
                    reason: RunEnd::Exited,
                    exit_code: Some(0),
                    detail: None,
                });
            }
            Slows => self.slow = true,
            Arrives => {
                self.slow = false;
                self.arrive();
            }
            Restart => {
                (self.runs, self.waits, self.slow) = (false, false, false);
                self.turn_is_over = true;
                self.on_its_way.clear();
                assert_eq!(self.host.restart().tasks, []);
            }
        }

        // RIG-CMD-006: a person can decide exactly what the provider waits for.
        if self.on_its_way.is_empty() {
            let pending = self.host.view.requests.iter();
            let mut pending = pending.filter(|r| r.status == RequestStatus::Pending);
            let shown = pending.next();
            assert_eq!(shown.is_some(), self.waits);
            assert!(shown.is_none_or(|request| self.asks_this(request)));
            assert_eq!(pending.next(), None);
        }

        // RIG-CMD-003: only the provider says how its tool ended, and an interrupt does
        // not. Once the run is over, nobody will.
        let view = &self.host.view;
        let over = view.run.as_ref().unwrap().status == RunStatus::Ended;
        let unresolved = over.then_some(ItemOutcome::Unresolved);
        let expected = self.tool_outcome.clone().or(unresolved);
        assert_eq!(view.items[0].outcome, expected);
        let may_run = tools_may_run(view, &view.turns[0].id);
        assert_eq!(may_run, self.tool_outcome.is_none());

        // RIG-CMD-003: a person can always try to stop a turn that goes on, unless the
        // provider cannot or the last attempt may still do it in time.
        let turn = view.turns[0].id.clone();
        let offered = controls(view, &actor("laptop")).actions;
        let offered = offered.contains(&Action::Interrupt { turn });
        let again = self.attempts.iter().all(|a| a.refused || a.late);
        assert_eq!(offered, again && self.stoppable && !self.turn_is_over);
        outcome
    }

    fn asks_this(&self, request: &Request) -> bool {
        request.ask == self.ask && request.item.is_some() == self.item.is_some()
    }

    fn says(&mut self, signal: Signal) {
        self.on_its_way.push_back(signal);
        if !self.slow {
            self.arrive();
        }
    }

    fn arrive(&mut self) {
        while let Some(signal) = self.on_its_way.pop_front() {
            match &signal {
                Signal::ItemEnded { outcome, .. } => self.tool_outcome = Some(outcome.clone()),
                Signal::TurnEnded { .. } | Signal::Ended { .. } => self.turn_is_over = true,
                // That is certain, and stays when it says no more about it.
                Signal::Ready { capabilities, .. } => {
                    let says = capabilities.get("interrupt");
                    self.stoppable &= says != Some(&Support::Unsupported);
                }
                Signal::Dispatch { dispatch, .. } => {
                    let mut attempts = self.attempts.iter_mut();
                    if let Some(attempt) = attempts.find(|a| a.dispatch == *dispatch) {
                        attempt.refused = true;
                    }
                }
                _ => {}
            }
            let step = self.host.signal(signal);
            self.tell(&step);
        }
    }

    fn send(&mut self, name: &str, command: Command) -> Outcome {
        let before = self.host.clone();
        let shown = controls(&before.view, &actor(name));
        let step = self.host.send(name, &command);
        let (outcome, recorded) = reply(&step);
        let earlier = self.answers.iter().find(|(id, ..)| *id == command.id);
        let admitted = !before
            .view
            .actors
            .iter()
            .any(|a| a.id == actor(name) && a.revoked);

        // RIG-AUTH-002: whoever lost access has no effect and learns nothing.
        // RIG-CMD-001, RIG-CMD-004: a retry has no effect and gets the same answer.
        if !admitted || earlier.is_some() {
            let expected = match earlier {
                Some((_, outcome, sequence)) if admitted => (outcome, Some(*sequence)),
                _ => (&refused(Reason::NotAdmitted), None),
            };
            assert_eq!((outcome, recorded), expected);
            assert_eq!(step.tasks, []);
            assert_eq!(self.host.log, before.log);
            return outcome.clone();
        }

        // The host accepts what the view offered, and nothing else.
        let action = match &command.body {
            CommandBody::Decide(decide) => Action::Decide {
                request: decide.request.clone(),
                revision: decide.revision,
            },
            CommandBody::Interrupt(interrupt) => Action::Interrupt {
                turn: interrupt.turn.clone(),
            },
            _ => unreachable!(),
        };
        let blocked = shown.blocked.iter().find(|b| b.action == action);
        let accepted = shown.actions.contains(&action);
        assert_eq!(*outcome == Outcome::Accepted, accepted);
        if let Some(blocked) = blocked {
            assert_eq!(*outcome, rejected(blocked.reason.clone()));
        }

        // The receipt ends the commit. Its effect comes first and is dispatched once.
        assert_eq!(recorded, None);
        let written = &self.host.log[before.log.len()..];
        let kinds: Vec<&str> = written.iter().map(|event| event.kind.as_str()).collect();
        assert_eq!(kinds.last(), Some(&"command.recorded"));
        assert_eq!(kinds.contains(&"dispatch.intended"), accepted);
        assert_eq!(kinds.len(), if accepted { 3 } else { 1 });
        assert_eq!(calls(&step).len(), usize::from(accepted));
        let sequence = self.host.log.len() as u64;
        let answer = (command.id.clone(), outcome.clone(), sequence);
        self.answers.push(answer);

        self.tell(&step);
        outcome.clone()
    }

    /// The provider does what it is told, in this order.
    fn tell(&mut self, step: &Step) {
        let mut stopping = false;
        // A withdrawal that comes after a denial or a refused answer makes sure. The
        // provider may have stopped waiting by then.
        let refused = |event: &EventBody| match event {
            EventBody::DispatchUpdated(e) => e.status == DispatchStatus::Refused,
            _ => false,
        };
        let denies = |task: &Task| matches!(task, Task::Decline { .. });
        let makes_sure = step.events.iter().any(refused) || step.tasks.iter().any(denies);
        for task in &step.tasks {
            match task {
                Task::Dispatch { dispatch, call, .. } => match call {
                    Call::Interrupt { turn } => {
                        assert_eq!(*turn, TURN);
                        stopping = true;
                        self.attempts.push(Attempt {
                            dispatch: dispatch.clone(),
                            refused: false,
                            late: false,
                        });
                    }
                    Call::Answer { request, .. } => {
                        if !self.takes_answer(*request) {
                            self.says(refuses(dispatch.clone()));
                        }
                    }
                    Call::Submit { .. } => unreachable!(),
                },
                Task::Decline { request, .. } => {
                    self.takes_answer(*request);
                }
                Task::Withdraw { request, .. } => {
                    // A turn that is to stop must not go on with a refused tool first.
                    let interrupt = matches!(step.tasks[0], Task::Dispatch { .. });
                    assert_eq!(stopping, interrupt);
                    let fits = self.takes(*request);
                    assert!(fits || makes_sure || !self.on_its_way.is_empty());
                }
                Task::StartRun { .. } => unreachable!(),
            }
        }
    }

    /// Whether the adapter takes an answer to this. If it does not, the provider goes on
    /// waiting.
    fn takes_answer(&mut self, request: Asked) -> bool {
        let tool_ended = self.tool_ended && self.item == Some(TOOL);
        if !self.supports || self.turn_ended || tool_ended {
            return false;
        }
        let fits = self.takes(request);
        // It has crossed with news about the request.
        assert!(fits || !self.on_its_way.is_empty());
        fits
    }

    /// RIG-AUTH-003: the provider stops waiting only for what it asks at this moment.
    fn takes(&mut self, request: Asked) -> bool {
        let fits = self.waits && request == self.asked;
        if fits {
            assert!(self.asks_this(self.host.view.requests.last().unwrap()));
            self.waits = false;
        }
        fits
    }
}

fn refuses(dispatch: DispatchId) -> Signal {
    Signal::Dispatch {
        dispatch,
        status: DispatchStatus::Refused,
        detail: None,
        turn: None,
    }
}

/// The table "Races" of the contract, and what follows from it.
/// RIG-CMD-002, RIG-CMD-005, RIG-CMD-006, RIG-AUTH-002
#[test]
fn whatever_commits_first_counts() {
    let accepted = Outcome::Accepted;
    for (moves, last) in [
        (&[Stop, Allow][..], rejected(Reason::Withdrawn)),
        (&[Allow, Stop], accepted.clone()),
        (&[Allow, Stop, Allow], accepted.clone()),
        (&[Stop, RefusesStop, AllowNow], rejected(Reason::Withdrawn)),
        (&[Stop, Changes, AllowNow], rejected(Reason::Withdrawn)),
        (&[Stop, RefusesStop, Changes, AllowNow], accepted.clone()),
        // One attempt has to fail or take long before another one makes sense. A turn
        // that is to stop takes no decisions, however long it takes.
        (&[Stop, StopNow], rejected(Reason::AlreadyRequested)),
        (&[Stop, RefusesStop, StopNow], accepted.clone()),
        (&[Stop, StopsAreLate, StopNow], accepted.clone()),
        (
            &[Stop, StopsAreLate, StopNow, StopNow],
            rejected(Reason::AlreadyRequested),
        ),
        (
            &[Stop, StopsAreLate, Changes, AllowNow],
            rejected(Reason::Withdrawn),
        ),
        (
            &[Stop, StopsAreLate, TurnEnds, StopNow],
            rejected(Reason::TurnEnded),
        ),
        // It may still stop, so a person can try.
        (
            &[Stop, StopsAreLate, LosesSupport, StopNow],
            accepted.clone(),
        ),
        (
            &[Stop, StopsAreLate, CannotStop, StopNow],
            rejected(Reason::Unsupported),
        ),
        (
            &[CannotStop, LosesSupport, Stop],
            rejected(Reason::Unsupported),
        ),
        // The phone was not connected when the provider changed its request.
        (&[Changes, Allow], rejected(Reason::StaleRevision)),
        (&[AsksAgain, Allow], rejected(Reason::StaleRevision)),
        (
            &[Changes, AllowNow, Allow],
            rejected(Reason::AlreadyDecided),
        ),
        (&[Changes, Allow, AllowNow], accepted.clone()),
        // The change came too late for the first answer. That is another request.
        (&[Allow, Changes, Deny], rejected(Reason::AlreadyDecided)),
        (&[Allow, Changes, AllowNow], accepted.clone()),
        // The same, but the host answers before it hears about the change.
        (
            &[Slows, Changes, Allow, Arrives, AllowNow],
            accepted.clone(),
        ),
        (
            &[Slows, Changes, Stop, Arrives, AllowNow],
            rejected(Reason::Withdrawn),
        ),
        (&[Closes, Allow], rejected(Reason::Withdrawn)),
        (&[TurnEnds, Allow], rejected(Reason::Withdrawn)),
        (&[TurnEnds, Stop], rejected(Reason::TurnEnded)),
        (&[TurnEnds, Changes, AllowNow], rejected(Reason::Withdrawn)),
        (&[LosesSupport, Allow], rejected(Reason::Unsupported)),
        (&[LosesSupport, Stop], accepted.clone()),
        (&[CannotStop, Allow], accepted.clone()),
        (&[CannotStop, Stop], rejected(Reason::Unsupported)),
        (&[RunEnds, Allow], rejected(Reason::Withdrawn)),
        (&[Restart, Allow], rejected(Reason::Withdrawn)),
        (&[Restart, Stop], rejected(Reason::TurnEnded)),
        (&[Allow, Restart, Allow], accepted.clone()),
        (&[Revoke, Allow], refused(Reason::NotAdmitted)),
        (&[Allow, Revoke, Allow], refused(Reason::NotAdmitted)),
        (&[Allow, Revoke, Deny], rejected(Reason::AlreadyDecided)),
        (&[Revoke, Deny], accepted.clone()),
        (&[Allow, Allow], accepted),
    ] {
        let mut race = Race::new();
        let outcomes: Vec<_> = moves.iter().map(|next| race.play(*next)).collect();
        assert_eq!(outcomes.last(), Some(&Some(last)), "{moves:?}");
    }
}

/// RIG-AUTH-003: the provider asks another version, and the answer to the first one is
/// already on its way. However alike the two look, the decision stands, the provider does
/// not get it, and a person can answer the new version.
#[test]
fn an_answer_never_reaches_a_later_version() {
    for changes in [&[Changes][..], &[AsksAgain], &[AsksAgain, AsksAgain]] {
        let mut race = Race::new();
        race.play(Slows);
        for change in changes {
            race.play(*change);
        }
        assert_eq!(race.play(Allow), Some(Outcome::Accepted));
        assert!(race.waits);
        race.play(Arrives);

        let [first, second] = &race.host.view.requests[..] else {
            panic!("one request for each decision")
        };
        let dispatch = first.decision.as_ref().unwrap().dispatch.as_ref();
        assert_eq!(dispatch.unwrap().status, DispatchStatus::Refused);
        assert_eq!(second.status, RequestStatus::Pending);
        assert_eq!(race.play(AllowNow), Some(Outcome::Accepted));
        assert!(!race.waits);
    }
}

/// Names the moves that led to a failure.
struct Path(Vec<Move>);

impl Drop for Path {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("after {:?}", self.0);
        }
    }
}

/// RIG-CMD-001, RIG-CMD-002, RIG-CMD-004, RIG-CMD-005, RIG-CMD-006, RIG-AUTH-002,
/// RIG-AUTH-003: the promises in [`Race`] hold in every order.
#[test]
fn every_order_of_moves_keeps_the_promises() {
    fn explore(race: &Race, path: &mut Path, more: usize) -> usize {
        let mut orders = 0;
        for next in MOVES.into_iter().filter(|next| race.is_possible(*next)) {
            let mut race = race.clone();
            path.0.push(next);
            race.play(next);
            orders += 1 + if more > 1 {
                explore(&race, path, more - 1)
            } else {
                0
            };
            path.0.pop();
        }
        orders
    }
    let moves = std::env::var("ZRIG_MOVES").map_or(4, |moves| moves.parse().unwrap());
    let orders = explore(&Race::new(), &mut Path(Vec::new()), moves);
    println!("{orders} orders of up to {moves} moves");
}
