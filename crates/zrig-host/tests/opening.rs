//! A provider that does not finish opening the session (ZRIG-57).
//!
//! The host with the real session logic, one run, the real bridge and the scripted
//! provider. The test owns the clock, so nothing here waits.

#[path = "../../zrig-store/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "support/plain.rs"]
mod plain;
mod support;

use common::MemDisk;
use plain::{Holding, Silent, event, session_ready};
use support::{World, submit};
use zrig_bridge::Bridge;
use zrig_core::{Asked, Call, Name, Session, Signal, Task};
use zrig_host::host::{self, Input};
use zrig_host::logic;
use zrig_host::run::{Act, Limits, Run, Seen};
use zrig_proto::{
    Answer, Dispatch, DispatchId, DispatchStatus, Outcome, Reason, RunEnd, RunStatus, State,
};
use zrig_provider::{
    ApprovalPosture, Approver, Ask, Body, Capability, OpenSession, Output, Provider, Request,
    RunId, Sandbox, Support,
};
use zrig_provider_fake::OnInterrupt;
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{NEVER, Plan, Process, Step};

const SECOND: u64 = 1_000;
const HOUR: u64 = 3_600 * SECOND;

const FAKE: Fake = Fake {
    confirms: true,
    can_interrupt: Support::Supported,
    can_resume: true,
};

/// Opens the session after this many milliseconds.
fn opens_after(time: u64) -> Plan {
    Plan {
        session: Some("s".into()),
        sandbox: Sandbox::Active,
        approver: Approver::User,
        confirms: true,
        on_interrupt: OnInterrupt::Ignore,
        start_after: time * 1_000,
        exit_after: 0,
        resumes_instead: None,
        blank_receipt: None,
        turns: vec![vec![Step {
            delay: 1,
            act: zrig_provider_fake::process::Act::Text("done".into()),
        }]],
    }
}

fn never_opens() -> Plan {
    Plan {
        start_after: NEVER,
        ..opens_after(0)
    }
}

fn open_session() -> OpenSession {
    OpenSession {
        cwd: "/work".into(),
        resume: None,
        approvals: ApprovalPosture::AskFirst,
        trusted_workspace: false,
    }
}

fn started() -> Run<Bridge> {
    let bridge = Bridge::new(RunId(1), &FAKE.capabilities());
    let connection = FAKE.connect(RunId(1), &open_session());
    Run::start(connection, bridge, Limits::default(), 0)
}

/// One view of a session, with the provider of its first run.
struct Scene {
    world: World<MemDisk, Session>,
    run: Run<Bridge>,
    process: Process,
    /// Everything that was handed to the program.
    written: Vec<Vec<u8>>,
    /// In milliseconds since the program was started.
    now: u64,
    /// Whether its exit was passed on.
    exited: bool,
}

impl Scene {
    fn new(plan: Plan) -> Self {
        Self::with(plan, started())
    }

    fn with(plan: Plan, run: Run<Bridge>) -> Self {
        let mut world = World::open_with(MemDisk::default(), 1, host::Limits::default()).unwrap();
        world.admit("terminal").unwrap();
        world.connect("terminal").unwrap();
        world.start_run(1).unwrap();
        world.pump().unwrap();
        assert_eq!(
            world.effects,
            [Task::StartRun {
                run: 1,
                continues: false
            }]
        );
        world.effects.clear();
        let spec = FAKE.launch(&open_session(), None).unwrap();
        let mut scene = Self {
            world,
            run,
            written: vec![],
            process: Process::launch(plan, &spec, 0),
            now: 0,
            exited: false,
        };
        scene.settle();
        scene
    }

    /// Does what the run and the session ask for, until neither wants more.
    fn settle(&mut self) {
        loop {
            let tasks = std::mem::take(&mut self.world.effects);
            let idle = tasks.is_empty();
            for task in tasks {
                self.run.task(self.now, task);
            }
            let Some(act) = self.run.next_act() else {
                if idle {
                    return;
                }
                continue;
            };
            let micros = self.now * 1_000;
            match act {
                Act::Write(bytes) => {
                    self.process.write(micros, &bytes);
                    self.written.push(bytes);
                    self.run.seen(self.now, Seen::Written);
                }
                Act::CloseInput => self.process.close_input(micros),
                Act::Kill => self.process.kill(micros),
                Act::Reply { .. } => panic!("it has no callback"),
                Act::Report(signal) => {
                    let signal = logic::Run::Signal { run: 1, signal };
                    self.world.input(Input::Provider(signal)).unwrap();
                    self.world.pump().unwrap();
                    self.check();
                }
            }
        }
    }

    /// Passes on what the program did up to now.
    fn listen(&mut self) {
        let bytes = self.process.read(self.now * 1_000);
        if !bytes.is_empty() {
            let bytes = zrig_provider::Input::Stdout(bytes);
            self.run.seen(self.now, Seen::Input(bytes));
        }
        if let Some(exit) = self.process.exit().filter(|_| !self.exited) {
            self.exited = true;
            let exit = zrig_provider::Input::Exited(exit);
            self.run.seen(self.now, Seen::Input(exit));
        }
        self.settle();
    }

    /// Lets time pass, and stops at every moment when something is due.
    fn wait_until(&mut self, end: u64) {
        loop {
            self.listen();
            let program = self.process.next_wake().map(|at| at.div_ceil(1_000));
            let due = self.run.wake().into_iter().chain(program).min();
            let next = due.map_or(end, |at| at.clamp(self.now, end));
            let last = next == end && due.is_none_or(|at| at > end);
            self.now = next;
            self.run.tick(next);
            self.listen();
            if last {
                return;
            }
        }
    }

    fn say(&mut self, id: &str) {
        let command = self.world.command("terminal", id, submit("hello"));
        let frame = zrig_proto::ClientFrame::Command(command);
        self.world.send("terminal", &frame).unwrap();
        self.world.pump().unwrap();
        self.settle();
    }

    fn state(&self) -> &State {
        self.world.clients["terminal"].replica.state()
    }

    fn status(&self) -> RunStatus {
        self.state().run.as_ref().unwrap().status
    }

    /// What became of the only message, if the session has it.
    fn dispatch(&self) -> Option<&Dispatch> {
        self.state().items.iter().find_map(|i| i.dispatch.as_ref())
    }

    /// RIG-CMD-004: nobody is told that a message may have arrived which the program
    /// was never given.
    fn check(&self) {
        let status = self.dispatch().map(|dispatch| dispatch.status);
        if self.written.is_empty() {
            assert!(
                matches!(
                    status,
                    None | Some(DispatchStatus::Pending | DispatchStatus::Refused)
                ),
                "it was never handed over, but it is {status:?} after {} ms",
                self.now
            );
        }
    }

    /// The person is told that the message was not sent, now or when they sent it.
    fn assert_not_sent(&self) {
        assert!(self.process.received().is_empty());
        if let Some(dispatch) = self.dispatch() {
            assert_eq!(dispatch.status, DispatchStatus::Refused);
            return;
        }
        let results = self.world.clients["terminal"].results();
        let outcomes: Vec<_> = results.iter().map(|result| &result.outcome).collect();
        let reason = Reason::NotReady;
        assert_eq!(outcomes, [&Outcome::Rejected { reason }]);
    }
}

/// RIG-SES-001: a run that nobody can talk to yet does not look usable.
#[test]
fn a_run_is_starting_until_the_provider_has_opened_the_session() {
    let mut scene = Scene::new(opens_after(10 * SECOND));
    assert_eq!(scene.status(), RunStatus::Starting);
    scene.wait_until(10 * SECOND - 1);
    assert_eq!(scene.status(), RunStatus::Starting);
    scene.wait_until(10 * SECOND);
    assert_eq!(scene.status(), RunStatus::Ready);
    let run = scene.state().run.as_ref().unwrap();
    assert_eq!(run.approver, Some(zrig_proto::Approver::User));
}

/// RIG-SES-001: a slow computer may still finish, so time alone changes nothing.
#[test]
fn a_provider_that_opens_after_an_hour_is_ready_then_and_not_before() {
    let mut scene = Scene::new(opens_after(HOUR));
    scene.wait_until(HOUR - 1);
    assert_eq!(scene.status(), RunStatus::Starting);
    assert_eq!(scene.process.exit(), None, "nothing stops it");
    scene.wait_until(HOUR);
    assert_eq!(scene.status(), RunStatus::Ready);
    scene.say("m1");
    scene.wait_until(HOUR + SECOND);
    assert_eq!(scene.process.received().len(), 1);
    let status = scene.dispatch().unwrap().status;
    assert_eq!(status, DispatchStatus::Acknowledged);
}

/// RIG-CMD-004: `check` looks at the message after every commit.
#[test]
fn a_message_that_was_never_handed_over_is_not_called_unresolved() {
    let mut scene = Scene::new(never_opens());
    scene.say("m1");
    scene.wait_until(HOUR);
    scene.check();
}

/// RIG-CMD-004: once the program is gone, it is certain that it never had it.
#[test]
fn a_message_that_was_never_handed_over_is_not_sent_when_the_provider_ends() {
    for asked in [true, false] {
        // Before the time for an answer is over, and so without the fault above.
        let mut scene = Scene::new(never_opens());
        scene.say("m1");
        scene.wait_until(SECOND);
        if asked {
            scene.run.stop(scene.now);
        } else {
            scene.process.kill(scene.now * 1_000);
        }
        scene.wait_until(10 * SECOND);
        assert!(scene.run.has_ended());
        assert!(scene.process.exit().is_some(), "nothing is left behind");
        let run = scene.state().run.as_ref().unwrap();
        assert_eq!(run.reason, Some(RunEnd::Exited));
        scene.assert_not_sent();
    }
}

/// RIG-CMD-004: the session logic gives no message to a run that is starting. The run
/// itself must not get this wrong either. The time for an answer starts when the
/// provider has opened, so someone who is told to look again never sends it twice.
#[test]
fn a_held_message_is_sent_once_and_its_time_starts_when_the_provider_opens() {
    let mut scene = Scene::new(opens_after(HOUR));
    let dispatch = DispatchId::new("d1").unwrap();
    let call = Call::Submit {
        text: "hello".into(),
    };
    let task = Task::Dispatch {
        run: 1,
        dispatch,
        call,
    };
    scene.run.task(0, task);
    scene.run.tick(HOUR);
    // Only that the start takes long, and nothing about the message.
    assert_eq!(scene.run.next_act(), Some(Act::Report(Signal::Delayed)));
    assert_eq!(scene.run.next_act(), None);
    assert_eq!(scene.run.wake(), None);
    // It opens, and is given the message. It has all the time that it always has.
    scene.now = HOUR;
    let bytes = zrig_provider::Input::Stdout(scene.process.read(HOUR * 1_000));
    scene.run.seen(HOUR, Seen::Input(bytes));
    let acts: Vec<Act> = std::iter::from_fn(|| scene.run.next_act()).collect();
    assert!(
        matches!(acts[..], [Act::Report(Signal::Ready { .. }), Act::Write(_)]),
        "{acts:?}"
    );
    assert_eq!(scene.run.wake(), Some(HOUR + Limits::default().news));
}

fn some_input() -> Seen {
    Seen::Input(zrig_provider::Input::Stdout(b"x".to_vec()))
}

/// RIG-CMD-004, RIG-CMD-001: someone who sees nothing happen sends the message again.
/// The provider opens after that and must not get both.
#[test]
fn a_message_that_is_sent_again_while_the_provider_opens_arrives_once() {
    let connection = Silent::default();
    let script = connection.next.clone();
    let bridge = Bridge::new(RunId(1), &connection.record);
    let run = Run::start(Holding::new(connection), bridge, Limits::default(), 0);
    let mut scene = Scene::with(never_opens(), run);
    scene.say("m1");
    scene.wait_until(31 * SECOND);
    scene.say("m2");
    scene.wait_until(40 * SECOND);
    script.borrow_mut().push(session_ready());
    scene.run.seen(scene.now, some_input());
    scene.settle();
    assert_eq!(scene.status(), RunStatus::Ready);
    // Both were refused, so the person knows to send it now.
    scene.say("m3");
    assert_eq!(scene.written.len(), 1, "{:?}", scene.written);
}

/// RIG-CMD-001, RIG-CMD-004: a turn makes the run ready, although the adapter still
/// holds messages. So the time for an answer must not start with that.
#[test]
fn a_message_after_an_early_turn_waits_for_the_session_and_arrives_once() {
    let connection = Silent::default();
    let script = connection.next.clone();
    let bridge = Bridge::new(RunId(1), &connection.record);
    let run = Run::start(Holding::new(connection), bridge, Limits::default(), 0);
    let mut scene = Scene::with(never_opens(), run);
    let turn = || "t1".into();
    let end = zrig_provider::TurnEnd::Completed;
    for body in [
        Body::TurnStarted { turn: turn() },
        Body::TurnEnded { turn: turn(), end },
    ] {
        script.borrow_mut().push(event(body));
        scene.run.seen(scene.now, some_input());
        scene.settle();
        assert_eq!(scene.status(), RunStatus::Ready);
        assert_eq!(scene.run.wake(), None, "it is not starting any more");
    }
    scene.say("m1");
    // An adapter with a bug, that speaks for another run, opens nothing.
    let mut other = session_ready();
    if let Output::Event(event) = &mut other {
        event.run = RunId(2);
    }
    script.borrow_mut().push(other);
    scene.run.seen(scene.now, some_input());
    assert_eq!(scene.run.wake(), None);
    scene.wait_until(HOUR);
    assert_eq!(scene.dispatch().unwrap().status, DispatchStatus::Pending);
    assert!(scene.run.is_holding());
    // The first one still waits, so another one is refused.
    scene.say("m2");
    script.borrow_mut().push(session_ready());
    scene.run.seen(scene.now, some_input());
    scene.settle();
    assert_eq!(scene.written.len(), 1, "{:?}", scene.written);
    assert_eq!(scene.dispatch().unwrap().status, DispatchStatus::Sent);
    assert!(!scene.run.is_holding());
}

/// RIG-SES-001: the bridge makes a `Ready` of anything that changes what it knows.
#[test]
fn what_an_adapter_says_before_the_session_is_open_does_not_make_the_run_ready() {
    let connection = Silent::default();
    let script = connection.next.clone();
    let bridge = Bridge::new(RunId(1), &connection.record);
    let mut run = Run::start(Holding::new(connection), bridge, Limits::default(), 0);
    let support = [(Capability::Interrupt, Support::Unsupported)].into();
    script
        .borrow_mut()
        .push(event(Body::CapabilitiesChanged { support }));
    run.seen(1, some_input());
    assert_eq!(run.next_act(), None);
    script.borrow_mut().push(session_ready());
    run.seen(2, some_input());
    let act = run.next_act();
    assert!(
        matches!(act, Some(Act::Report(Signal::Ready { .. }))),
        "{act:?}"
    );
}

/// RIG-SES-001: an adapter that cannot do what was asked closes the input itself.
#[test]
fn a_run_whose_adapter_gives_up_at_once_is_never_ready() {
    let fake = Fake {
        can_resume: false,
        ..FAKE
    };
    let open = OpenSession {
        resume: Some("other".into()),
        ..open_session()
    };
    let bridge = Bridge::new(RunId(1), &fake.capabilities());
    let connection = fake.connect(RunId(1), &open);
    let mut run = Run::start(connection, bridge, Limits::default(), 0);
    let acts: Vec<Act> = std::iter::from_fn(|| run.next_act()).collect();
    assert!(
        matches!(
            acts[..],
            [Act::Report(Signal::Notice { .. }), Act::CloseInput]
        ),
        "{acts:?}"
    );
}

/// RIG-SES-001: the end keeps its reason, and the run was never ready.
#[test]
fn a_run_that_ends_while_it_opens_was_never_ready() {
    let mut scene = Scene::new(never_opens());
    scene.wait_until(SECOND);
    scene.process.kill(SECOND * 1_000);
    scene.wait_until(2 * SECOND);
    assert_eq!(scene.status(), RunStatus::Ended);
    let events = scene.world.clients["terminal"].events();
    assert!(events.iter().any(|event| event.kind == "run.ended"));
    assert!(events.iter().all(|event| event.kind != "run.ready"));
}

/// How often the session was told that the start takes long, and when a view shows it.
fn told(scene: &Scene) -> (usize, bool) {
    let events = scene.world.clients["terminal"].events();
    let told = events.iter().filter(|event| event.kind == "run.delayed");
    (told.count(), scene.state().run.as_ref().unwrap().delayed)
}

/// RIG-OBS-001: the person sees it after the limit, once, and nothing else happens.
#[test]
fn a_provider_that_never_opens_is_shown_as_slow_after_the_limit() {
    let limit = Limits::default().open;
    let mut scene = Scene::new(never_opens());
    assert_eq!(scene.run.wake(), Some(limit), "nothing else wakes the host");
    scene.wait_until(limit - 1);
    assert_eq!(told(&scene), (0, false));
    scene.wait_until(limit);
    assert_eq!(told(&scene), (1, true));
    assert_eq!(scene.run.wake(), None, "a time that has passed would spin");
    scene.wait_until(HOUR);
    assert_eq!(told(&scene), (1, true));
    assert_eq!(scene.status(), RunStatus::Starting);
    assert_eq!(scene.process.exit(), None);
    assert!(scene.world.effects.is_empty(), "nothing is started again");
}

/// RIG-OBS-001: also for a view that comes later, from the state.
#[test]
fn the_notice_goes_away_when_the_provider_opens_or_ends() {
    for opens in [true, false] {
        let limit = Limits::default().open;
        let mut scene = Scene::new(if opens {
            opens_after(2 * limit)
        } else {
            never_opens()
        });
        scene.wait_until(limit);
        scene.world.admit("phone").unwrap();
        scene.world.connect("phone").unwrap();
        scene.world.pump().unwrap();
        let phone = |scene: &Scene| {
            let state = scene.world.clients["phone"].replica.state();
            state.run.as_ref().unwrap().delayed
        };
        assert!(phone(&scene));
        if !opens {
            scene.run.stop(scene.now);
        }
        scene.wait_until(2 * limit);
        assert_eq!(told(&scene), (1, false));
        assert!(!phone(&scene));
        let ready = scene.status() == RunStatus::Ready;
        assert_eq!(ready, opens);
        assert_eq!(scene.process.exit().is_some(), !opens);
    }
}

/// RIG-OBS-001: no word about a slow start once it is over, however it ended.
#[test]
fn nothing_is_said_when_the_limit_passes_after_the_start_is_over() {
    let limit = Limits::default().open;
    let mut opened = Scene::new(opens_after(limit - 1));
    opened.wait_until(limit - 1);
    assert_eq!(opened.run.wake(), None);
    opened.wait_until(HOUR);
    assert_eq!(told(&opened), (0, false));

    // Asked to stop, but it takes until after the limit to exit.
    let mut slow_to_exit = never_opens();
    slow_to_exit.exit_after = 2 * SECOND * 1_000;
    let mut stopped = Scene::new(slow_to_exit);
    stopped.wait_until(limit - SECOND);
    stopped.run.stop(stopped.now);
    stopped.wait_until(HOUR);
    assert_eq!(told(&stopped), (0, false));
    assert_eq!(stopped.status(), RunStatus::Ended);

    let mut exited = Scene::new(never_opens());
    exited.wait_until(SECOND);
    exited.process.kill(SECOND * 1_000);
    exited.wait_until(2 * SECOND);
    assert!(exited.run.has_ended());
    assert_eq!(exited.run.wake(), None);
    exited.wait_until(HOUR);
    assert_eq!(told(&exited), (0, false));
}

/// RIG-CMD-003, RIG-CMD-004: after an early turn a person can answer and interrupt. The
/// adapter keeps neither until the session opens, so the time for news starts at once.
/// Here the provider has stopped reading, so nothing that it is told arrives.
#[test]
fn an_answer_or_an_interrupt_does_not_wait_for_the_session() {
    let answer = Call::Answer {
        request: Asked {
            name: Name(0),
            version: 1,
        },
        answer: Answer::Answers { answers: vec![] },
    };
    let interrupt = Call::Interrupt { turn: Name(0) };
    for call in [answer, interrupt] {
        for opens in [true, false] {
            let context = format!("{call:?}, open: {opens}");
            let connection = Silent {
                waits: true,
                ..Silent::default()
            };
            let script = connection.next.clone();
            let bridge = Bridge::new(RunId(1), &connection.record);
            let mut run = Run::start(Box::new(connection), bridge, Limits::default(), 0);
            if opens {
                script.borrow_mut().push(session_ready());
            }
            let turn = || "t1".into();
            script.borrow_mut().extend([
                event(Body::TurnStarted { turn: turn() }),
                event(Body::RequestOpened(Request {
                    id: "q".into(),
                    turn: Some(turn()),
                    item: None,
                    reason: None,
                    ask: Ask::Question { fields: vec![] },
                })),
            ]);
            run.seen(SECOND, some_input());
            while run.next_act().is_some() {}

            let dispatch = DispatchId::new("d1").unwrap();
            let task = Task::Dispatch {
                run: 1,
                dispatch: dispatch.clone(),
                call: call.clone(),
            };
            run.task(SECOND, task);
            let handed_over: Vec<_> = std::iter::from_fn(|| run.next_act()).collect();
            assert!(matches!(handed_over[..], [Act::Write(_)]), "{context}");
            assert!(!run.is_holding(), "{context}");
            if let Call::Interrupt { .. } = call {
                let late = SECOND + Limits::default().interrupt;
                assert_eq!(run.wake(), Some(late), "{context}");
                run.tick(late);
                let dispatch = dispatch.clone();
                let told = Act::Report(Signal::InterruptDelayed { dispatch });
                assert_eq!(run.next_act(), Some(told), "{context}");
            }
            let late = SECOND + Limits::default().news;
            assert_eq!(run.wake(), Some(late), "{context}");
            run.tick(late);
            let Some(Act::Report(Signal::Dispatch { status, .. })) = run.next_act() else {
                panic!("nobody is told: {context}");
            };
            assert_eq!(status, DispatchStatus::Unresolved, "{context}");
        }
    }
}
