//! A person stops a turn, and it may go on (ZRIG-96). They can also try it where nobody has
//! checked whether the provider stops (ZRIG-83).
//!
//! The host with the real session logic, one run and the real bridge. The provider says
//! what the test tells it. The test owns the clock, so nothing here waits.

#[path = "../../zrig-store/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "support/plain.rs"]
mod plain;
mod support;

use std::cell::RefCell;
use std::rc::Rc;

use common::MemDisk;
use plain::{Silent, event};
use support::World;
use zrig_bridge::Bridge;
use zrig_core::{Session, Task};
use zrig_host::host::{self, Input};
use zrig_host::logic;
use zrig_host::run::{Act, Limits, Run, Seen};
use zrig_proto::{
    Action, ClientFrame, Command, CommandBody, DispatchStatus, Interrupt, Outcome, Reason, State,
    Turn, TurnOutcome,
};
use zrig_provider::{
    Approver, Body, Capability, CapabilityRecord, Exit, OpId, Output, Provider, Rejection, RunId,
    Sandbox, Support, TurnEnd,
};
use zrig_provider_fake::adapter::Fake;

const SECOND: u64 = 1_000;
const HOUR: u64 = 3_600 * SECOND;
/// How long a turn may go on before people are told.
const LIMIT: u64 = 10 * SECOND;

/// It was seen to support everything, on this version and system.
fn checked() -> CapabilityRecord {
    let fake = Fake {
        confirms: true,
        can_interrupt: Support::Supported,
        can_resume: true,
    };
    fake.capabilities()
}

/// The same provider in a version that nobody has checked.
fn unchecked() -> CapabilityRecord {
    checked().narrowed("9.9.9", "test")
}

/// One turn that runs, and a view of it.
struct Scene {
    disk: MemDisk,
    world: World<MemDisk, Session>,
    run: Run<Bridge>,
    /// What the provider says next.
    says: Rc<RefCell<Vec<Output>>>,
    /// Each attempt that the provider was told, and the turn that it names.
    told: Vec<(OpId, String)>,
    /// In milliseconds since the program was started.
    now: u64,
}

impl Scene {
    fn new() -> Self {
        Self::with(Silent {
            record: checked(),
            ..Silent::default()
        })
    }

    /// With a provider that was seen to stop, and with one that nobody has checked. A view
    /// can tell which one it has (RIG-PRV-004).
    fn both() -> [Self; 2] {
        use zrig_proto::Support::{Supported, Unknown};
        [(checked(), Supported), (unchecked(), Unknown)].map(|(record, support)| {
            let scene = Self::with(Silent {
                record,
                ..Silent::default()
            });
            let run = scene.state().run.as_ref().unwrap();
            assert_eq!(run.capabilities["interrupt"], support);
            scene
        })
    }

    fn with(provider: Silent) -> Self {
        let version = provider.record.provider_version.clone();
        let says = provider.next.clone();
        let bridge = Bridge::new(RunId(1), &provider.record);
        let run = Run::start(Box::new(provider), bridge, Limits::default(), 0);
        let disk = MemDisk::default();
        let mut world = World::open(disk.clone(), 1, host::Limits::default()).unwrap();
        world.admit("terminal").unwrap();
        world.connect("terminal").unwrap();
        world.start_run(1).unwrap();
        world.pump().unwrap();
        world.effects.clear();
        let mut scene = Self {
            disk,
            world,
            run,
            says,
            told: vec![],
            now: 0,
        };
        scene.hear(Body::SessionReady {
            session: None,
            resumed: false,
            provider_version: Some(version),
            sandbox: Sandbox::Active,
            approver: Approver::User,
        });
        scene.starts("t1");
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
            match self.run.next_act() {
                Some(Act::Write(bytes)) => {
                    let line = String::from_utf8(bytes).unwrap();
                    let (op, turn) = line.trim_end().split_once(' ').unwrap();
                    self.told.push((op.into(), turn.into()));
                    self.run.seen(self.now, Seen::Written);
                }
                Some(Act::Report(signal)) => {
                    let signal = logic::Run::Signal { run: 1, signal };
                    self.world.input(Input::Provider(signal)).unwrap();
                    self.world.pump().unwrap();
                }
                Some(act) => panic!("{act:?}"),
                None if idle => return,
                None => {}
            }
        }
    }

    /// The provider says this now.
    fn hear(&mut self, body: Body) {
        self.says.borrow_mut().push(event(body));
        let some_output = zrig_provider::Input::Stdout(b"x".to_vec());
        self.run.seen(self.now, Seen::Input(some_output));
        self.settle();
    }

    fn starts(&mut self, turn: &str) {
        let turn = turn.into();
        self.hear(Body::TurnStarted { turn });
    }

    /// The provider ends its first turn like this.
    fn ends(&mut self, end: TurnEnd) {
        let turn = "t1".into();
        self.hear(Body::TurnEnded { turn, end });
    }

    /// Lets time pass, and stops at every moment when something is due.
    fn wait_until(&mut self, end: u64) {
        while let Some(due) = self.run.wake().filter(|due| *due <= end) {
            assert!(due > self.now, "a time that has passed would spin");
            self.now = due;
            self.run.tick(due);
            self.settle();
        }
        self.now = end;
    }

    /// What this view sends when its person presses Stop.
    fn makes(&self, who: &str, id: &str) -> Command {
        let turn = self.turn().id.clone();
        let stop = CommandBody::Interrupt(Interrupt { turn });
        self.world.command(who, id, stop)
    }

    /// All of them reach the host before it does anything. Returns the answers in the same
    /// order.
    fn arrive(&mut self, commands: &[(&str, Command)]) -> Vec<Outcome> {
        for (who, command) in commands {
            let frame = ClientFrame::Command(command.clone());
            self.world.send(who, &frame).unwrap();
        }
        self.world.pump().unwrap();
        self.settle();
        let answer = |(who, command): &(&str, Command)| {
            let results = self.world.clients[*who].results();
            let mut own = results.iter().filter(|r| r.command == command.id);
            own.next_back().expect("it is answered").outcome.clone()
        };
        commands.iter().map(answer).collect()
    }

    /// The person presses Stop, which has to be offered. It reaches the provider.
    fn stops(&mut self, id: &str) -> OpId {
        assert!(self.offers_stop("terminal"));
        let before = self.told.len();
        let command = self.makes("terminal", id);
        let answers = self.arrive(&[("terminal", command)]);
        assert_eq!(answers, [Outcome::Accepted]);
        assert!(!self.offers_stop("terminal"), "it has to get a chance");
        let [(op, turn)] = &self.told[before..] else {
            panic!("told {:?}", self.told);
        };
        assert_eq!(turn, "t1");
        op.clone()
    }

    fn offers_stop(&self, who: &str) -> bool {
        let client = &self.world.clients[who];
        let turn = self.turn().id.clone();
        let actions = client.replica.controls(&client.actor).actions;
        actions.contains(&Action::Interrupt { turn })
    }

    fn state(&self) -> &State {
        self.world.clients["terminal"].replica.state()
    }

    fn turn(&self) -> &Turn {
        &self.state().turns[0]
    }

    /// What became of every attempt, and whether the turn went on after it.
    fn attempts(&self) -> Vec<(DispatchStatus, bool)> {
        attempts(self.turn())
    }

    /// How often people were told that a turn goes on.
    fn told_late(&self) -> usize {
        let events = self.world.clients["terminal"].events();
        let late = events.iter().filter(|e| e.kind == "interrupt.delayed");
        late.count()
    }
}

fn attempts(turn: &Turn) -> Vec<(DispatchStatus, bool)> {
    let attempts = turn.interrupts.iter();
    let status = |dispatch: &Option<zrig_proto::Dispatch>| dispatch.as_ref().unwrap().status;
    attempts.map(|a| (status(&a.dispatch), a.delayed)).collect()
}

fn rejected(reason: Reason) -> Outcome {
    Outcome::Rejected { reason }
}

/// RIG-CMD-003: a provider that obeys is shown as stopped once it says so, not before.
#[test]
fn a_provider_that_obeys_is_shown_as_stopped() {
    for mut scene in Scene::both() {
        let op = scene.stops("s1");
        scene.wait_until(SECOND);
        assert_eq!(scene.attempts(), [(DispatchStatus::Sent, false)]);
        scene.hear(Body::OpAcknowledged { op, turn: None });
        assert_eq!(scene.attempts(), [(DispatchStatus::Acknowledged, false)]);
        assert_eq!(scene.turn().outcome, None);
        scene.ends(TurnEnd::Interrupted);
        assert_eq!(scene.turn().outcome, Some(TurnOutcome::Interrupted));

        // Nothing is due any more, also not for the next turn.
        assert_eq!(scene.run.wake(), None);
        scene.starts("t2");
        scene.wait_until(HOUR);
        assert_eq!(scene.told_late(), 0);
    }
}

/// RIG-CMD-003, RIG-OBS-001: nobody waits in vain. After ten seconds people are told once
/// that the turn goes on, and can try again. Each attempt has ten seconds of its own.
#[test]
fn a_provider_that_ignores_it_is_shown_as_still_running() {
    assert_eq!(Limits::default().interrupt, LIMIT);
    let (pending, sent) = (DispatchStatus::Pending, DispatchStatus::Sent);
    // Without receipts nobody expects an answer. With them one is missing, and after some
    // more time nobody knows whether the provider got it.
    let unresolved = DispatchStatus::Unresolved;
    for (record, expects_receipts, before, after) in [
        (checked(), false, sent, sent),
        (checked(), true, pending, unresolved),
        (unchecked(), false, sent, sent),
        (unchecked(), true, pending, unresolved),
    ] {
        let mut scene = Scene::with(Silent {
            record,
            expects_receipts,
            ..Silent::default()
        });
        scene.stops("s1");
        // Whoever presses again does not make everyone wait longer.
        scene.wait_until(5 * SECOND);
        let again = scene.makes("terminal", "again");
        let answers = scene.arrive(&[("terminal", again)]);
        assert_eq!(answers, [rejected(Reason::AlreadyRequested)]);
        scene.wait_until(LIMIT - 1);
        assert_eq!(scene.attempts(), [(before, false)]);
        assert!(!scene.offers_stop("terminal"));
        scene.wait_until(LIMIT);
        assert_eq!(scene.attempts(), [(before, true)]);
        assert_eq!(scene.turn().outcome, None);

        scene.wait_until(LIMIT + 5 * SECOND);
        scene.stops("s2");
        scene.wait_until(2 * LIMIT + 5 * SECOND - 1);
        assert_eq!(scene.attempts(), [(before, true), (before, false)]);
        scene.wait_until(2 * LIMIT + 5 * SECOND);
        assert_eq!(scene.attempts(), [(before, true), (before, true)]);

        // A view that comes later sees the same.
        scene.world.admit("phone").unwrap();
        scene.world.connect("phone").unwrap();
        scene.world.pump().unwrap();
        scene.world.assert_converged(&["terminal", "phone"]);

        scene.wait_until(HOUR);
        assert_eq!(scene.attempts(), [(after, true), (after, true)]);
        assert_eq!((scene.told.len(), scene.told_late()), (2, 2));
        assert_eq!(scene.turn().outcome, None);
        assert!(scene.offers_stop("terminal"));
        scene.ends(TurnEnd::Completed);
        assert_eq!(scene.turn().outcome, Some(TurnOutcome::Completed));
    }
}

/// RIG-CMD-003: it has said no, so nobody has to wait before the next attempt.
#[test]
fn a_provider_that_answers_with_an_error_can_be_told_again_at_once() {
    for mut scene in Scene::both() {
        let op = scene.stops("s1");
        scene.hear(Body::OpRejected {
            op,
            reason: Rejection::Provider,
            message: "Unknown method".into(),
        });
        assert_eq!(scene.attempts(), [(DispatchStatus::Refused, false)]);
        let dispatch = scene.turn().interrupts[0].dispatch.as_ref().unwrap();
        let detail = dispatch.detail.as_deref().unwrap();
        assert!(detail.contains("Unknown method"), "{detail}");
        assert_eq!(scene.turn().outcome, None);
        assert!(scene.offers_stop("terminal"));
        assert_eq!(scene.run.wake(), None);
        scene.wait_until(HOUR);
        assert_eq!(scene.told_late(), 0);
    }
}

/// RIG-CMD-003: a yes is not the end of the turn. If that does not come, people see both.
#[test]
fn a_provider_that_confirms_it_and_goes_on_is_shown_as_still_running() {
    for mut scene in Scene::both() {
        let op = scene.stops("s1");
        scene.hear(Body::OpAcknowledged { op, turn: None });
        scene.wait_until(LIMIT - 1);
        assert!(!scene.offers_stop("terminal"));
        scene.wait_until(LIMIT);
        let confirmed = DispatchStatus::Acknowledged;
        assert_eq!(scene.attempts(), [(confirmed, true)]);
        assert_eq!(scene.turn().outcome, None);

        // This time it does what it says.
        let op = scene.stops("s2");
        scene.hear(Body::OpAcknowledged { op, turn: None });
        scene.ends(TurnEnd::Interrupted);
        scene.wait_until(HOUR);
        assert_eq!(scene.attempts(), [(confirmed, true), (confirmed, false)]);
        assert_eq!(scene.turn().outcome, Some(TurnOutcome::Interrupted));
        assert_eq!(scene.told_late(), 1);
    }
}

/// RIG-CMD-002, RIG-CMD-003: a double tap and a second view make one attempt, the first
/// time and also when both see that the turn goes on.
#[test]
fn two_views_and_a_double_tap_make_one_attempt() {
    let mut scene = Scene::new();
    scene.world.admit("phone").unwrap();
    scene.world.connect("phone").unwrap();
    scene.world.pump().unwrap();
    for (round, start) in [(1, 0), (2, LIMIT)] {
        scene.wait_until(start);
        assert!(scene.offers_stop("terminal") && scene.offers_stop("phone"));
        // Each was made before the host had answered another.
        let made = [
            ("phone", "tap"),
            ("phone", "tap-again"),
            ("terminal", "key"),
        ];
        let made = made.map(|(who, id)| (who, scene.makes(who, &format!("{id}-{round}"))));
        let late = || rejected(Reason::AlreadyRequested);
        assert_eq!(scene.arrive(&made), [Outcome::Accepted, late(), late()]);
        assert_eq!(scene.told.len(), round);
        // Nor does one that comes later in these ten seconds.
        scene.wait_until(start + LIMIT - 1);
        let key = scene.makes("terminal", &format!("key-again-{round}"));
        assert_eq!(scene.arrive(&[("terminal", key)]), [late()]);
        assert_eq!(scene.told.len(), round);
    }
}

/// RIG-CMD-003: every attempt names the turn that the person saw. One that comes too late
/// stops nothing, and never the next turn.
#[test]
fn another_attempt_never_touches_the_next_turn() {
    let mut scene = Scene::new();
    scene.stops("s1");
    scene.wait_until(LIMIT);
    // Two people press again. The provider gets the first, and is done with the turn. The
    // second is still on its way to the host when the next turn starts.
    let on_its_way = scene.makes("terminal", "s3");
    scene.stops("s2");
    scene.ends(TurnEnd::Completed);
    scene.starts("t2");
    let answers = scene.arrive(&[("terminal", on_its_way)]);
    assert_eq!(answers, [rejected(Reason::TurnEnded)]);

    let named: Vec<_> = scene.told.iter().map(|(_, turn)| turn.as_str()).collect();
    assert_eq!(named, ["t1", "t1"]);
    assert_eq!(scene.run.wake(), None);
    scene.wait_until(HOUR);
    let next = &scene.state().turns[1];
    assert_eq!((attempts(next), next.outcome), (vec![], None));
    assert_eq!(scene.told_late(), 1);
}

/// RIG-CMD-003, RIG-CMD-004: a restart ends the turn. The host does not repeat the attempt,
/// whether the provider got it or not, and says no more about it.
#[test]
fn a_restart_during_an_attempt_sends_nothing() {
    for reaches_the_provider in [false, true] {
        let mut scene = Scene::new();
        let stop = scene.makes("terminal", "s1");
        let frame = ClientFrame::Command(stop);
        scene.world.send("terminal", &frame).unwrap();
        scene.world.pump().unwrap();
        if reaches_the_provider {
            scene.settle();
            scene.wait_until(LIMIT / 2);
        }
        assert_eq!(scene.told.len(), usize::from(reaches_the_provider));

        let mut world = World::open(scene.disk, 2, host::Limits::default()).unwrap();
        world.connect("terminal").unwrap();
        // The view did not hear that its command was accepted, and sends it again.
        world.send("terminal", &frame).unwrap();
        world.pump().unwrap();
        world.start_run(2).unwrap();
        world.pump().unwrap();
        world.input(Input::Tick).unwrap();
        world.pump().unwrap();
        assert_eq!(
            world.effects,
            [Task::StartRun {
                run: 2,
                continues: false
            }]
        );

        let client = &world.clients["terminal"];
        assert_eq!(client.results()[0].outcome, Outcome::Accepted);
        let turn = &client.replica.state().turns[0];
        assert_eq!(attempts(turn), [(DispatchStatus::Unresolved, false)]);
        assert_eq!(turn.outcome, Some(TurnOutcome::Lost));
        assert!(client.replica.controls(&client.actor).actions.is_empty());
    }
}

/// RIG-CMD-003: known not to stop, from the start or since something changed in the run.
#[test]
fn a_provider_that_cannot_stop_is_never_told_to() {
    let mut never = checked();
    never.withdraw(Capability::Interrupt, "it has no such call");
    for (record, now) in [(never, None), (checked(), Some(Support::Unsupported))] {
        let mut scene = Scene::with(Silent {
            record,
            ..Silent::default()
        });
        if let Some(now) = now {
            // Not even after an attempt that did not help.
            scene.stops("s1");
            scene.wait_until(LIMIT);
            assert!(scene.offers_stop("terminal"));
            let support = [(Capability::Interrupt, now)].into();
            scene.hear(Body::CapabilitiesChanged { support });
        }
        let told = scene.told.len();
        assert!(!scene.offers_stop("terminal"));
        let stop = scene.makes("terminal", "s2");
        let answers = scene.arrive(&[("terminal", stop)]);
        assert_eq!(answers, [rejected(Reason::Unsupported)]);
        assert_eq!(scene.told.len(), told);
    }
}

/// RIG-CMD-003, RIG-PRV-004: since something changed in the run, nobody knows whether the
/// provider still stops. That is no reason to keep a person from trying.
#[test]
fn a_provider_that_may_no_longer_stop_can_still_be_told_to() {
    let mut scene = Scene::with(Silent {
        record: checked(),
        ..Silent::default()
    });
    let support = [(Capability::Interrupt, Support::Unknown)].into();
    scene.hear(Body::CapabilitiesChanged { support });
    let run = scene.state().run.as_ref().unwrap();
    let shown = run.capabilities.get("interrupt");
    assert_eq!(shown, Some(&zrig_proto::Support::Unknown), "views say so");
    assert!(scene.offers_stop("terminal"));
    scene.stops("s1");
    assert_eq!(scene.told.len(), 1);
}

/// RIG-CMD-003: the provider ends the turn in the moment in which the time is over.
#[test]
fn an_end_that_comes_just_in_time_counts() {
    let mut scene = Scene::new();
    scene.stops("s1");
    scene.wait_until(LIMIT - 1);
    scene.now = LIMIT;
    scene.ends(TurnEnd::Interrupted);
    scene.run.tick(LIMIT);
    scene.settle();
    assert_eq!(scene.told_late(), 0);
    assert_eq!(scene.attempts(), [(DispatchStatus::Sent, false)]);
    assert_eq!(scene.turn().outcome, Some(TurnOutcome::Interrupted));
}

/// RIG-CMD-003: the turn ends while the attempt is on its way to the provider, which says
/// nothing about it. The time runs out, and nobody is told.
#[test]
fn an_attempt_that_crosses_the_end_of_its_turn_is_not_reported() {
    let mut scene = Scene::new();
    let stop = scene.makes("terminal", "s1");
    // The provider has ended the turn, and the session has not heard of it.
    let turn = "t1".into();
    let end = TurnEnd::Completed;
    scene
        .says
        .borrow_mut()
        .push(event(Body::TurnEnded { turn, end }));
    let some_output = zrig_provider::Input::Stdout(b"x".to_vec());
    scene.run.seen(0, Seen::Input(some_output));
    scene
        .world
        .send("terminal", &ClientFrame::Command(stop))
        .unwrap();
    scene.world.pump().unwrap();
    scene.settle();
    assert_eq!(scene.told.len(), 1);
    assert_eq!(scene.turn().outcome, Some(TurnOutcome::Completed));
    assert_eq!(scene.run.wake(), Some(LIMIT));

    scene.starts("t2");
    scene.wait_until(HOUR);
    assert_eq!((scene.told_late(), scene.run.wake()), (0, None));
    let next = &scene.state().turns[1];
    assert_eq!((attempts(next), next.outcome), (vec![], None));
}

/// RIG-CMD-003: the end of the run is the last word about its turns.
#[test]
fn nothing_is_said_about_a_turn_whose_provider_has_exited() {
    let mut scene = Scene::new();
    scene.stops("s1");
    let exited = zrig_provider::Input::Exited(Exit { code: Some(0) });
    scene.run.seen(SECOND, Seen::Input(exited));
    scene.settle();
    assert_eq!(scene.turn().outcome, Some(TurnOutcome::Lost));
    assert_eq!(scene.run.wake(), None);
    scene.wait_until(HOUR);
    assert_eq!(scene.told_late(), 0);
}
