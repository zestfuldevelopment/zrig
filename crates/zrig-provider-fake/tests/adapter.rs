//! The faults that the fake can script, each seen through `zrig-provider`
//! (RIG-PRV-001, RIG-CMD-002).

use zrig_provider::{Ask as Asked, *};
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{
    About, Act, Ask, AskItem, During, NEVER, Plan, Process, Step, Told,
};
use zrig_provider_fake::{Micros, OnInterrupt};

const FAKE: Fake = Fake {
    confirms: true,
    can_interrupt: Support::Supported,
    can_resume: true,
};

fn plan(acts: Vec<Act>) -> Plan {
    let delay = 100;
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
        turns: vec![acts.into_iter().map(|act| Step { delay, act }).collect()],
    }
}

fn ask(command: &str) -> Ask {
    Ask {
        about: About::Command,
        command: command.into(),
        expands: Some(false),
        item: AskItem::None,
        during: vec![],
        outlives: None,
        again: None,
    }
}

/// What the fake says of a command that stays inside its sandbox.
fn inside() -> Access {
    Access::Within(Basis::ProbedCase(Probed {
        provider_version: "0".into(),
        host: "simulated".into(),
    }))
}

fn approval(request: &Request) -> &Approval {
    request.approval().expect("it is no question")
}

struct Run {
    process: Process,
    adapter: Box<dyn Connection>,
    checker: Checker,
    now: Micros,
    ops: u32,
    input_closed: bool,
    seen: Vec<Body>,
}

impl Run {
    fn launch(fake: &Fake, plan: Plan, resume: Option<&str>) -> Self {
        Self::launch_as(RunId(7), fake, plan, resume)
    }

    fn launch_as(id: RunId, fake: &Fake, plan: Plan, resume: Option<&str>) -> Self {
        let open = OpenSession {
            cwd: "/work".into(),
            resume: resume.map(ProviderSessionId::from),
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let spec = fake.launch(&open, None).expect("it has a process");
        let mut run = Self {
            process: Process::launch(plan, &spec, 0),
            adapter: fake.connect(id, &open),
            checker: Checker::default(),
            now: 0,
            ops: 0,
            input_closed: false,
            seen: vec![],
        };
        let mut out = vec![];
        run.adapter.start(&mut out);
        run.perform(out);
        run
    }

    /// A ready run with its first turn started and played for a while.
    fn play(fake: &Fake, plan: Plan, time: Micros) -> Self {
        let mut run = Self::launch(fake, plan, None);
        run.wait(20);
        run.submit();
        run.wait(time);
        run
    }

    fn perform(&mut self, out: Vec<Output>) {
        for output in out {
            match output {
                Output::Write(bytes) => {
                    assert!(!self.input_closed, "wrote after it closed the input");
                    self.process.write(self.now, &bytes);
                }
                Output::CloseInput => {
                    self.input_closed = true;
                    self.process.close_input(self.now);
                }
                Output::CallbackReply { .. } => panic!("no callback was made"),
                Output::Event(event) => {
                    self.checker.observe(&event).expect("event rules");
                    self.seen.push(event.body);
                }
            }
        }
    }

    fn operate(&mut self, operation: Operation) -> OpId {
        self.ops += 1;
        let op = OpId(format!("op{}", self.ops));
        self.checker.operated(&op).expect("a new operation");
        let mut out = vec![];
        self.adapter.operate(op.clone(), operation, &mut out);
        self.perform(out);
        op
    }

    fn submit(&mut self) -> OpId {
        self.operate(Operation::Submit { text: "go".into() })
    }

    fn wait(&mut self, time: Micros) {
        self.now += time;
        let (bytes, mut out) = (self.process.read(self.now), vec![]);
        self.adapter.receive(Input::Stdout(bytes), &mut out);
        if let Some(exit) = self.process.exit() {
            // Ignored if the run has already ended.
            self.adapter.receive(Input::Exited(exit), &mut out);
        }
        self.perform(out);
    }

    fn requests(&self) -> Vec<Request> {
        let request = |body: &Body| match body {
            Body::RequestOpened(request) => Some(request.clone()),
            _ => None,
        };
        self.seen.iter().filter_map(request).collect()
    }

    /// Answer the request as it was in the given `RequestOpened`.
    fn answer(&mut self, opened: usize, allows: bool) -> OpId {
        let request = self.requests().swap_remove(opened);
        let mut choices = approval(&request).choices.iter();
        let choice = choices.find(|c| c.allows == allows);
        let answer = Answer::Choice(choice.expect("both are offered").id.clone());
        let request = request.id;
        self.operate(Operation::Answer { request, answer })
    }

    /// Answer the question as it was in the given `RequestOpened`.
    fn reply(&mut self, opened: usize) -> OpId {
        let request = self.requests().swap_remove(opened);
        let Asked::Question { fields } = &request.ask else {
            panic!("it is no question");
        };
        let answer = Answer::Fields([(fields[0].id.clone(), vec!["yes".into()])].into());
        let request = request.id;
        self.operate(Operation::Answer { request, answer })
    }

    fn interrupt(&mut self) -> OpId {
        let turn = "7-t0".into();
        self.operate(Operation::Interrupt { turn })
    }

    fn confirmed(&self, op: &OpId) -> bool {
        self.count(|b| matches!(b, Body::OpAcknowledged { op: o, .. } if o == op)) == 1
    }

    fn ended(&self) -> Vec<TurnEnd> {
        let end = |body: &Body| match body {
            Body::TurnEnded { end, .. } => Some(end.clone()),
            _ => None,
        };
        self.seen.iter().filter_map(end).collect()
    }

    fn rejected(&self, op: &OpId) -> Option<Rejection> {
        self.seen.iter().find_map(|body| match body {
            Body::OpRejected { op: o, reason, .. } if o == op => Some(*reason),
            _ => None,
        })
    }

    fn count(&self, test: impl Fn(&Body) -> bool) -> usize {
        self.seen.iter().filter(|body| test(body)).count()
    }

    fn closed(&self, how: RequestClose) -> usize {
        self.count(|b| matches!(b, Body::RequestClosed { close, .. } if *close == how))
    }
}

#[test]
fn only_an_allowed_command_takes_effect() {
    for (allows, effects) in [(true, 1), (false, 0)] {
        let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask("make"))]), 1_000);
        assert!(run.process.effects().is_empty(), "it waits");
        run.answer(0, allows);
        run.wait(1_000);
        assert_eq!(run.process.effects().len(), effects);
        assert_eq!(run.count(|b| matches!(b, Body::TurnEnded { .. })), 1);
        assert_eq!(run.closed(RequestClose::AfterAnswer), 1);
    }
}

#[test]
fn a_refused_request_is_asked_again_in_other_words() {
    let ask = Ask {
        again: Some("sh -c make".into()),
        ..ask("make")
    };
    let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask)]), 1_000);
    run.answer(0, false);
    run.wait(1_000);
    let requests = run.requests();
    assert_eq!(requests.len(), 2);
    assert_ne!(requests[0].id, requests[1].id);
    assert!(run.process.effects().is_empty());
}

#[test]
fn an_answer_to_a_changed_request_allows_nothing() {
    let ask = Ask {
        during: vec![(500, During::Replace("rm -r build".into()))],
        ..ask("make")
    };
    let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask)]), 150);
    // It has changed at the process, and the adapter has not heard yet.
    run.now += 1_000;
    run.answer(0, true);
    run.wait(0);
    assert!(run.process.effects().is_empty());
    let requests = run.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].id, requests[1].id);
    // Now the adapter knows.
    let stale = run.answer(0, true);
    assert_eq!(run.rejected(&stale), Some(Rejection::InvalidAnswer));
    run.answer(1, true);
    run.wait(1_000);
    assert_eq!(run.process.effects(), ["rm -r build"]);
}

#[test]
fn a_command_outlives_the_interrupted_turn() {
    let run_long = Act::Run {
        command: "sleep 5 && touch file".into(),
        takes: 5_000,
    };
    let acts = vec![run_long, Act::Ask(ask("make"))];
    let mut run = Run::play(&FAKE, plan(acts), 1_000);
    run.interrupt();
    run.wait(1_000);
    let interrupted = |b: &Body| {
        let end = &TurnEnd::Interrupted;
        matches!(b, Body::TurnEnded { end: e, .. } if e == end)
    };
    assert_eq!(run.count(interrupted), 1);
    assert!(run.process.effects().is_empty());
    // The process closed the request itself, so there is nothing to withdraw.
    let request = run.requests().swap_remove(0).id;
    let late = run.operate(Operation::Withdraw { request });
    assert_eq!(run.rejected(&late), Some(Rejection::RequestNotPending));
    run.wait(5_000);
    assert_eq!(run.process.effects().len(), 1, "after the turn had ended");
    // The command, and one late message.
    assert_eq!(run.count(|b| matches!(b, Body::ItemEnded { .. })), 2);
}

/// RIG-CMD-003: a person may try it on a version that nobody has checked. Only a clear
/// no keeps it from the process.
#[test]
fn an_unchecked_interrupt_reaches_the_process() {
    for (can_interrupt, refused) in [
        (Support::Supported, None),
        (Support::Unknown, None),
        (Support::Unsupported, Some(Rejection::Unsupported)),
    ] {
        let fake = Fake {
            can_interrupt,
            ..FAKE
        };
        let mut run = Run::play(&fake, plan(vec![Act::Ask(ask("make"))]), 1_000);
        let op = run.interrupt();
        run.wait(1_000);
        assert_eq!(run.rejected(&op), refused, "{can_interrupt:?}");
        assert_eq!(run.process.received().contains(&op.0), refused.is_none());
        let ended = run.count(|b| matches!(b, Body::TurnEnded { .. }));
        assert_eq!(ended == 1, refused.is_none(), "{can_interrupt:?}");
    }
}

#[test]
fn an_ignored_interrupt_is_unresolved_when_the_run_ends() {
    let plan = Plan {
        on_interrupt: OnInterrupt::Ignore,
        ..plan(vec![Act::Ask(ask("make"))])
    };
    let mut run = Run::play(&FAKE, plan, 1_000);
    let op = run.interrupt();
    run.process.kill(run.now);
    run.wait(0);
    let unresolved = |b: &Body| matches!(b, Body::OpUnresolved { op: o } if *o == op);
    assert_eq!(run.count(unresolved), 1);
    assert_eq!(run.closed(RequestClose::RunEnded), 1);
}

/// RIG-CMD-003: the order is as told, however long each part takes.
#[test]
fn a_provider_can_be_told_when_to_go_on_and_when_to_confirm() {
    let waits = || {
        let mut plan = plan(vec![Act::Hold, Act::Text("on".into())]);
        plan.on_interrupt = OnInterrupt::Ack {
            after: NEVER,
            late: 0,
        };
        let mut run = Run::play(&FAKE, plan, 1_000);
        let op = run.interrupt();
        run.wait(1_000_000);
        assert!(run.ended().is_empty() && !run.confirmed(&op));
        (run, op)
    };
    let tell = |run: &mut Run, told| {
        run.process.tell(run.now, told);
        run.wait(1_000);
    };

    let (mut run, op) = waits();
    tell(&mut run, Told::Confirm);
    assert!(run.confirmed(&op));
    assert_eq!(run.ended(), [TurnEnd::Interrupted]);
    tell(&mut run, Told::GoOn);
    assert_eq!(run.ended().len(), 1, "that turn is over");

    let (mut run, op) = waits();
    tell(&mut run, Told::GoOn);
    assert_eq!(run.ended(), [TurnEnd::Completed]);
    assert!(!run.confirmed(&op));
    tell(&mut run, Told::Confirm);
    assert!(run.confirmed(&op));
    assert_eq!(run.ended().len(), 1);

    // Told both before there was anything to do, in the next turn.
    run.submit();
    run.wait(50);
    let op = run.operate(Operation::Interrupt {
        turn: "7-t1".into(),
    });
    run.wait(1);
    assert!(run.confirmed(&op));
    run.submit();
    run.wait(1_000);
    let ends = [TurnEnd::Completed, TurnEnd::Interrupted, TurnEnd::Completed];
    assert_eq!(run.ended(), ends);
}

#[test]
fn a_provider_without_receipts_or_session_says_so() {
    let fake = Fake {
        confirms: false,
        ..FAKE
    };
    let plan = Plan {
        confirms: false,
        session: None,
        ..plan(vec![Act::Text("hi".into())])
    };
    let mut run = Run::launch(&fake, plan, None);
    run.submit();
    assert!(run.process.received().is_empty(), "held until it is ready");
    run.wait(20);
    run.wait(1_000);
    assert_eq!(run.process.received(), ["op1"]);
    assert_eq!(run.count(|b| matches!(b, Body::OpSent { .. })), 1);
    assert_eq!(run.count(|b| matches!(b, Body::OpAcknowledged { .. })), 0);
    let nameless = |b: &Body| matches!(b, Body::SessionReady { session: None, .. });
    assert_eq!(run.count(nameless), 1);
}

#[test]
fn a_message_held_when_the_run_ends_was_never_sent() {
    let mut run = Run::launch(&FAKE, plan(vec![]), None);
    let op = run.submit();
    run.process.kill(0);
    run.wait(0);
    assert_eq!(run.rejected(&op), Some(Rejection::NotReady));
    assert!(run.process.received().is_empty());
}

#[test]
fn repeated_totals_and_lines_add_nothing() {
    let acts = vec![
        Act::Used(10),
        Act::RepeatLast,
        Act::Used(25),
        Act::Text("hi".into()),
        Act::RepeatLast,
        Act::Garbage(vec![0xff, 0]),
    ];
    let run = Run::play(&FAKE, plan(acts), 2_000);
    let used = run.seen.iter().filter_map(|body| match body {
        Body::Usage { output_tokens, .. } => *output_tokens,
        _ => None,
    });
    assert_eq!(used.collect::<Vec<_>>(), [10, 15]);
    assert_eq!(run.count(|b| matches!(b, Body::ItemStarted { .. })), 1);
    assert_eq!(run.count(|b| matches!(b, Body::Unrecognized { .. })), 1);
    assert_eq!(run.count(|b| matches!(b, Body::Malformed { .. })), 1);
}

#[test]
fn a_lost_capability_is_announced_and_refused() {
    let lost = Capability::Interrupt;
    let acts = vec![Act::Lose(lost), Act::Ask(ask("make"))];
    let mut run = Run::play(&FAKE, plan(acts), 1_000);
    let announced = |b: &Body| {
        matches!(b, Body::CapabilitiesChanged { support }
            if support[&lost] == Support::Unsupported)
    };
    assert_eq!(run.count(announced), 1);
    let op = run.interrupt();
    assert_eq!(run.rejected(&op), Some(Rejection::Unsupported));
}

#[test]
fn access_is_never_called_safe_without_a_known_sandbox() {
    // The record names the version and host that such an approval relies on.
    let record = FAKE.capabilities();
    assert!(record.holds(Limit::FileChange));
    let Access::Within(Basis::ProbedCase(probed)) = inside() else {
        panic!("it is a probed case");
    };
    assert_eq!(record.observed[0].on, probed);
    let no_sandbox = Access::Within(Basis::NoSandbox);
    for (sandbox, expands, shown) in [
        (Sandbox::Active, Some(true), Access::Expands),
        (Sandbox::Active, Some(false), inside()),
        (Sandbox::Active, None, Access::Unknown),
        (Sandbox::Unknown, Some(false), Access::Unknown),
        (Sandbox::Unknown, Some(true), Access::Expands),
        (Sandbox::Inactive, Some(true), Access::Expands),
        (Sandbox::Inactive, Some(false), no_sandbox.clone()),
        (Sandbox::Inactive, None, no_sandbox),
    ] {
        let ask = Ask {
            expands,
            ..ask("make")
        };
        let plan = Plan {
            sandbox,
            ..plan(vec![Act::Ask(ask)])
        };
        let run = Run::play(&FAKE, plan, 1_000);
        assert_eq!(approval(&run.requests()[0]).access, shown, "{sandbox:?}");
    }
}

#[test]
fn resuming_another_session_never_starts_a_new_one() {
    let cannot = Fake {
        can_resume: false,
        ..FAKE
    };
    for (fake, resume, ready) in [(FAKE, "s", 1), (FAKE, "other", 0), (cannot, "s", 0)] {
        let mut run = Run::launch(&fake, plan(vec![]), Some(resume));
        run.wait(1_000);
        let resumed = |b: &Body| matches!(b, Body::SessionReady { resumed: true, .. });
        assert_eq!(run.count(resumed), ready, "{resume}");
        assert_eq!(run.count(|b| matches!(b, Body::RunEnded { .. })), 1 - ready);
    }
}

#[test]
fn shutdown_withdraws_the_open_request_first() {
    let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask("make"))]), 1_000);
    run.operate(Operation::Shutdown);
    let late = run.answer(0, true);
    assert_eq!(run.rejected(&late), Some(Rejection::NotReady));
    run.wait(1_000);
    assert!(run.process.effects().is_empty());
    assert_eq!(run.closed(RequestClose::WithoutAnswer), 1);
}

#[test]
fn a_request_line_repeated_while_it_is_open_changes_nothing() {
    let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask("make"))]), 50);
    run.now += 1_000;
    let line = run.process.read(run.now);
    for _ in 0..2 {
        let mut out = vec![];
        run.adapter.receive(Input::Stdout(line.clone()), &mut out);
        run.perform(out);
    }
    assert_eq!(run.requests().len(), 1);
    assert_eq!(run.count(|b| matches!(b, Body::Unrecognized { .. })), 1);
}

#[test]
fn a_message_during_a_turn_is_refused_and_not_sent() {
    let mut run = Run::launch(&FAKE, plan(vec![Act::Ask(ask("make"))]), None);
    run.wait(20);
    run.submit();
    // Once before the turn is seen to start, and once during it.
    for _ in 0..2 {
        let second = run.submit();
        assert_eq!(run.rejected(&second), Some(Rejection::Unsupported));
        run.wait(1_000);
    }
    assert_eq!(run.process.received(), ["op1"]);
}

/// The process numbers its requests from 0 in every run, so an answer meant
/// for the first run must not fit the second.
#[test]
fn an_answer_from_an_earlier_run_fits_nothing_in_the_next() {
    let play = |id| {
        let acts = vec![Act::Text("hi".into()), Act::Ask(ask("make"))];
        let mut run = Run::launch_as(RunId(id), &FAKE, plan(acts), Some("s"));
        run.wait(20);
        run.submit();
        run.wait(1_000);
        run
    };
    let (first, mut second) = (play(7), play(8));
    let old = first.requests().swap_remove(0);
    let request = old.id.clone();
    let answer = Answer::Choice(approval(&old).choices[0].id.clone());
    let op = second.operate(Operation::Answer { request, answer });
    assert_eq!(second.rejected(&op), Some(Rejection::RequestNotPending));
    second.wait(1_000);
    assert!(second.process.effects().is_empty());

    let ids = |run: &Run| -> Vec<String> {
        let id = |body: &Body| match body {
            Body::TurnStarted { turn } => Some(turn.0.clone()),
            Body::ItemStarted { item, .. } => Some(item.0.clone()),
            Body::RequestOpened(request) => Some(request.id.0.clone()),
            _ => None,
        };
        run.seen.iter().filter_map(id).collect()
    };
    let (first, second) = (ids(&first), ids(&second));
    assert_eq!(first.len(), 3);
    assert!(first.iter().all(|id| !second.contains(id)));
}

const ASKS: [(About, Capability); 3] = [
    (About::Command, Capability::CommandApproval),
    (About::File, Capability::FileChangeApproval),
    (About::Question, Capability::Question),
];

#[test]
fn a_request_needs_the_capability_to_answer_it() {
    for (about, needs) in ASKS {
        assert_eq!(FAKE.capabilities().support(needs), Support::Supported);
        // Lost before it asks: nobody sees the request.
        let ask = Ask {
            about,
            ..ask("make")
        };
        let acts = vec![Act::Lose(needs), Act::Ask(ask.clone())];
        let mut run = Run::play(&FAKE, plan(acts), 1_000);
        run.wait(1_000);
        assert!(run.requests().is_empty(), "{about:?}");
        assert_eq!(run.count(|b| matches!(b, Body::Unrecognized { .. })), 1);
        assert_eq!(run.count(|b| matches!(b, Body::TurnEnded { .. })), 1);
        assert!(run.process.effects().is_empty());

        // Lost while it is open: it is withdrawn.
        let during = vec![(500, During::Lose(needs))];
        let ask = Ask { during, ..ask };
        let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask)]), 1_000);
        let late = match about {
            About::Question => run.reply(0),
            _ => run.answer(0, true),
        };
        assert_eq!(run.rejected(&late), Some(Rejection::RequestNotPending));
        run.wait(1_000);
        assert_eq!(run.closed(RequestClose::WithoutAnswer), 1, "{about:?}");
        assert_eq!(run.count(|b| matches!(b, Body::TurnEnded { .. })), 1);
        assert!(run.process.effects().is_empty());
    }
}

#[test]
fn a_late_receipt_names_the_turn_that_was_interrupted() {
    let mut plan = plan(vec![Act::Text("one".into())]);
    let long = Step {
        delay: 5_000,
        act: Act::Text("two".into()),
    };
    plan.turns.push(vec![long]);
    // The first turn ends by itself before the interrupt is confirmed.
    let mut run = Run::play(&FAKE, plan, 80);
    let interrupt = run.interrupt();
    run.wait(25);
    run.submit();
    run.wait(40);
    let started = |b: &Body| matches!(b, Body::TurnStarted { .. });
    assert_eq!(run.count(started), 2, "the second turn is active");
    let named = run.seen.iter().find_map(|body| match body {
        Body::OpAcknowledged { op, turn } if *op == interrupt => Some(turn.clone()),
        _ => None,
    });
    assert_eq!(named, Some(Some("7-t0".into())));
}

#[test]
fn a_question_cannot_be_altered() {
    let ask = Ask {
        about: About::Question,
        item: AskItem::Open,
        during: vec![(500, During::Alter("other".into()))],
        ..ask("name")
    };
    // Answered before that moment, and after.
    for time in [150, 1_000] {
        let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask.clone())]), time);
        let op = run.reply(0);
        run.wait(1_000);
        assert_eq!(run.rejected(&op), None);
        assert_eq!(run.closed(RequestClose::AfterAnswer), 1);
        assert_eq!(run.count(|b| matches!(b, Body::TurnEnded { .. })), 1);
    }
}

/// The other order of the test below. The end is on its way, and the adapter
/// cannot know. A provider that still takes the answer then acts on it.
#[test]
fn an_answer_can_pass_the_end_of_its_turn_or_item_on_the_way() {
    let outlives = Ask {
        outlives: Some(5_000),
        ..ask("make")
    };
    let ended = Ask {
        item: AskItem::Open,
        during: vec![(500, During::EndItem)],
        ..ask("make")
    };
    let turn_ended = Ask {
        during: vec![(500, During::EndTurn)],
        ..ask("make")
    };
    for (ask, interrupts) in [(outlives, true), (ended, false), (turn_ended, false)] {
        let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask)]), 150);
        if interrupts {
            run.interrupt();
        }
        // The process gets there, and nobody reads what it says.
        run.now += 1_000;
        let answer = run.answer(0, true);
        run.wait(1_000);
        assert_eq!(run.rejected(&answer), None);
        assert_eq!(run.process.effects(), ["make"]);
    }
}

/// The process would run the command, so only the adapter stands in the way.
#[test]
fn no_answer_is_taken_once_the_turn_or_item_has_ended() {
    let outlives = Ask {
        outlives: Some(5_000),
        ..ask("make")
    };
    let ended = Ask {
        item: AskItem::Open,
        during: vec![(500, During::EndItem)],
        ..ask("make")
    };
    let turn_ended = Ask {
        during: vec![(500, During::EndTurn)],
        ..ask("make")
    };
    for (ask, interrupts, turn_ends) in [
        (outlives, true, true),
        (ended, false, false),
        (turn_ended, false, true),
    ] {
        let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask)]), 1_000);
        if interrupts {
            run.interrupt();
            run.wait(100);
        }
        assert_eq!(run.count(|b| matches!(b, Body::RequestClosed { .. })), 0);
        let ends = run.count(|b| matches!(b, Body::TurnEnded { .. }));
        assert_eq!(ends, usize::from(turn_ends));
        let late = run.answer(0, true);
        assert_eq!(run.rejected(&late), Some(Rejection::RequestNotPending));
        // The host can still end it.
        let request = run.requests().swap_remove(0).id;
        let withdraw = run.operate(Operation::Withdraw { request });
        assert_eq!(run.rejected(&withdraw), None);
        run.wait(10_000);
        assert!(run.process.effects().is_empty());
        assert_eq!(run.closed(RequestClose::WithoutAnswer), 1);
    }
}

#[test]
fn a_file_change_altered_after_it_was_shown_is_refused() {
    let ask = Ask {
        about: About::File,
        item: AskItem::Open,
        during: vec![(500, During::Alter("other".into()))],
        ..ask("file")
    };
    // Answered before the adapter hears of it, and after.
    for early in [true, false] {
        let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask.clone())]), 150);
        let request = run.requests().swap_remove(0);
        let shown = &approval(&request).subject;
        assert!(matches!(shown, Subject::FileChange { changes } if changes[0].path == "file"));
        run.now += 1_000;
        if early {
            run.answer(0, true);
        }
        run.wait(0);
        let late = run.answer(0, true);
        assert_eq!(run.rejected(&late), Some(Rejection::RequestNotPending));
        run.wait(1_000);
        assert!(run.process.effects().is_empty());
        assert_eq!(run.count(|b| matches!(b, Body::RequestClosed { .. })), 1);
        assert_eq!(run.count(|b| matches!(b, Body::TurnEnded { .. })), 1);
    }
}

#[test]
fn an_approval_for_an_item_that_has_ended_is_never_shown() {
    let ask = Ask {
        item: AskItem::Ended,
        ..ask("make")
    };
    let acts = vec![Act::Ask(ask), Act::Text("next".into())];
    let mut run = Run::play(&FAKE, plan(acts), 1_000);
    run.wait(1_000);
    assert!(run.requests().is_empty());
    assert_eq!(run.count(|b| matches!(b, Body::Unrecognized { .. })), 1);
    // The process does not wait for ever.
    assert_eq!(run.count(|b| matches!(b, Body::TurnEnded { .. })), 1);
    assert!(run.process.effects().is_empty());
}

#[test]
fn a_settings_change_withdraws_an_approval_and_keeps_a_question() {
    let unknown = During::Settings(Sandbox::Unknown, Approver::Provider);
    for about in [About::Command, About::Question] {
        let first = Ask {
            about,
            during: vec![(500, unknown.clone())],
            ..ask("first")
        };
        let acts = vec![Act::Ask(first), Act::Ask(ask("second"))];
        let mut run = Run::play(&FAKE, plan(acts), 1_000);
        run.wait(1_000);
        if about == About::Question {
            assert_eq!(run.requests().len(), 1, "it still waits");
            let op = run.reply(0);
            run.wait(1_000);
            assert_eq!(run.rejected(&op), None);
            assert_eq!(run.closed(RequestClose::AfterAnswer), 1);
        } else {
            assert_eq!(run.closed(RequestClose::WithoutAnswer), 1);
            assert_eq!(
                approval(&run.requests()[0]).access,
                inside(),
                "before the change"
            );
        }
        let changed = |b: &Body| {
            matches!(
                b,
                Body::LimitsChanged {
                    approver: Approver::Provider,
                    ..
                }
            )
        };
        assert_eq!(run.count(changed), 1);
        // The process confirms the withdrawal later. That is no surprise.
        assert_eq!(run.count(|b| matches!(b, Body::Unrecognized { .. })), 0);
        let requests = run.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(approval(&requests[1]).access, Access::Unknown);
    }
}

#[test]
fn a_provider_that_resumes_another_session_gets_no_input() {
    let plan = Plan {
        resumes_instead: Some("other".into()),
        exit_after: 500,
        ..plan(vec![Act::Text("hi".into())])
    };
    let mut run = Run::launch(&FAKE, plan, Some("s"));
    let held = run.submit();
    run.wait(100);
    assert_eq!(run.rejected(&held), Some(Rejection::NotReady));
    let next = run.submit();
    assert_eq!(run.rejected(&next), Some(Rejection::NotReady));
    run.wait(1_000);
    assert!(run.process.received().is_empty());
    assert_eq!(run.count(|b| matches!(b, Body::SessionReady { .. })), 0);
    let nothing_to_resume = |b: &Body| {
        matches!(
            b,
            Body::RunEnded {
                resumable: None,
                ..
            }
        )
    };
    assert_eq!(run.count(nothing_to_resume), 1);
}

#[test]
fn a_receipt_with_only_an_id_leaves_the_outcome_unknown() {
    let plan = Plan {
        blank_receipt: Some(1),
        ..plan(vec![Act::Text("hi".into())])
    };
    let mut run = Run::play(&FAKE, plan, 1_000);
    assert_eq!(run.count(|b| matches!(b, Body::OpUnresolved { .. })), 1);
    assert_eq!(run.count(|b| matches!(b, Body::OpAcknowledged { .. })), 0);
    // The run goes on, and nothing is sent again.
    assert_eq!(run.count(|b| matches!(b, Body::TurnEnded { .. })), 1);
    run.wait(1_000);
    assert_eq!(run.process.received(), ["op1"]);
}

/// The process says that it is ready after its input was closed.
/// RIG-PRV-001: the host learns from the adapter whether the session may still open.
#[test]
fn an_adapter_says_that_it_is_opening_until_it_is_open_or_has_given_up() {
    let mut opens = Run::launch(&FAKE, plan(vec![]), None);
    assert!(opens.adapter.opening());
    opens.wait(9);
    assert!(opens.adapter.opening());
    opens.wait(1);
    assert_eq!(opens.count(|b| matches!(b, Body::SessionReady { .. })), 1);
    assert!(!opens.adapter.opening());

    let never = || Plan {
        start_after: NEVER,
        ..plan(vec![])
    };
    let mut stopped = Run::launch(&FAKE, never(), None);
    stopped.wait(1 << 40);
    assert!(stopped.adapter.opening());
    stopped.operate(Operation::Shutdown);
    assert!(!stopped.adapter.opening());

    let mut exited = Run::launch(&FAKE, never(), None);
    exited.process.kill(5);
    exited.wait(5);
    assert!(!exited.adapter.opening());

    let cannot = Fake {
        can_resume: false,
        ..FAKE
    };
    let refused = Run::launch(&cannot, never(), Some("s"));
    assert!(!refused.adapter.opening());
}

#[test]
fn a_shutdown_while_the_session_opens_sends_nothing() {
    let plan = Plan {
        start_after: 200,
        exit_after: 1_000,
        ..plan(vec![Act::Text("hi".into())])
    };
    let mut run = Run::launch(&FAKE, plan, None);
    let held = run.submit();
    run.operate(Operation::Shutdown);
    assert_eq!(run.rejected(&held), Some(Rejection::NotReady));
    run.wait(500);
    assert_eq!(run.count(|b| matches!(b, Body::SessionReady { .. })), 1);
    let next = run.submit();
    assert_eq!(run.rejected(&next), Some(Rejection::NotReady));
    run.wait(1_000);
    assert!(run.process.received().is_empty());
    assert_eq!(run.count(|b| matches!(b, Body::RunEnded { .. })), 1);
}

/// The answer fits nothing any more, and the process would wait for ever.
#[test]
fn a_settings_change_ends_a_request_that_was_replaced_after_the_answer() {
    let ask = Ask {
        during: vec![
            (500, During::Settings(Sandbox::Inactive, Approver::User)),
            (600, During::Replace("rm -r build".into())),
        ],
        ..ask("make")
    };
    let mut run = Run::play(&FAKE, plan(vec![Act::Ask(ask)]), 150);
    run.now += 1_000;
    run.answer(0, true);
    run.wait(0);
    run.wait(1_000);
    assert!(run.process.effects().is_empty());
    assert_eq!(run.requests().len(), 1);
    assert_eq!(run.count(|b| matches!(b, Body::TurnEnded { .. })), 1);
}
