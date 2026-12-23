//! A provider that does not finish opening the session (ZRIG-57).
//!
//! The host with the real session logic, one run, the real bridge and the scripted
//! provider. The test owns the clock, so nothing here waits.

#[path = "../../zrig-store/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;
mod support;

use common::MemDisk;
use support::{World, submit};
use zrig_bridge::Bridge;
use zrig_core::{Call, Session, Signal, Task};
use zrig_host::host::{self, Input};
use zrig_host::logic;
use zrig_host::run::{Act, Limits, Run, Seen};
use zrig_proto::{Dispatch, DispatchId, DispatchStatus, Outcome, Reason, RunEnd, RunStatus, State};
use zrig_provider::{ApprovalPosture, Approver, OpenSession, Provider, RunId, Sandbox};
use zrig_provider_fake::OnInterrupt;
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{Plan, Process, Step};

const SECOND: u64 = 1_000;
const HOUR: u64 = 3_600 * SECOND;

const FAKE: Fake = Fake {
    confirms: true,
    can_interrupt: true,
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
    opens_after(1_000 * HOUR)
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
    /// In milliseconds since the program was started.
    now: u64,
    /// Whether its exit was passed on.
    exited: bool,
}

impl Scene {
    fn new(plan: Plan) -> Self {
        let mut world = World::open_with(MemDisk::default(), 1, host::Limits::default()).unwrap();
        world.admit("terminal").unwrap();
        world.connect("terminal").unwrap();
        world.start_run(1).unwrap();
        world.pump().unwrap();
        assert_eq!(world.effects, [Task::StartRun { run: 1 }]);
        world.effects.clear();
        let spec = FAKE.launch(&open_session(), None).unwrap();
        let mut scene = Self {
            world,
            run: started(),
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
        if self.process.received().is_empty() {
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

/// RIG-CMD-004: also when the session has handed a message to the run by then.
#[test]
fn a_run_does_not_call_a_held_message_unresolved() {
    let mut run = started();
    let dispatch = DispatchId::new("d1").unwrap();
    let call = Call::Submit {
        text: "hello".into(),
    };
    run.task(
        0,
        Task::Dispatch {
            run: 1,
            dispatch,
            call,
        },
    );
    run.tick(HOUR);
    while let Some(act) = run.next_act() {
        assert!(!matches!(act, Act::Write(_)), "the program is not open");
        if let Act::Report(Signal::Dispatch { status, .. }) = act {
            assert_ne!(status, DispatchStatus::Unresolved);
        }
    }
}
