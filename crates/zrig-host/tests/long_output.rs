//! Commands print more than a session can hold (ZRIG-41).
//!
//! The host with the real session logic, one run and the real bridge. The provider says
//! what the test tells it.

#[path = "../../zrig-store/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "support/plain.rs"]
mod plain;
mod support;

use std::cell::RefCell;
use std::rc::Rc;

use common::MemDisk;
use plain::{Silent, event, session_ready};
use support::World;
use zrig_bridge::Bridge;
use zrig_host::host;
use zrig_host::run::{Act, Limits, Run, Seen};
use zrig_proto::{ItemOutcome, RunStatus, State};
use zrig_provider::{Body, Input, ItemEnd, ItemKind, Output, RunId};

const KIB: usize = 1024;

/// An eighth of the usual limits, which makes the tests quick.
fn small() -> Limits {
    let usual = Limits::default();
    Limits {
        item: usual.item / 8,
        run: usual.run / 8,
        ..usual
    }
}

/// A log of 128 KiB, whose last line is the only one that says what went wrong.
fn log(build: usize) -> String {
    let last = format!("error: build {build} failed\n");
    let mut log = String::new();
    for line in 1.. {
        let line = format!("build {build} compiles part {line} of caf\u{e9}\n");
        if log.len() + line.len() + last.len() > 128 * KIB {
            break;
        }
        log.push_str(&line);
    }
    log + &last
}

/// One turn that runs, and a view of it.
struct Scene {
    disk: MemDisk,
    world: World<MemDisk>,
    run: Run<Bridge>,
    /// What the provider says next.
    says: Rc<RefCell<Vec<Output>>>,
}

impl Scene {
    fn new() -> Self {
        let provider = Silent::default();
        let says = provider.next.clone();
        let bridge = Bridge::new(RunId(1), &provider.record);
        let run = Run::start(Box::new(provider), bridge, small(), 0);
        let disk = MemDisk::default();
        let mut world = World::open(disk.clone(), 1, host::Limits::default()).unwrap();
        attach(&mut world, "terminal");
        world.start_run(1).unwrap();
        let mut scene = Self {
            disk,
            world,
            run,
            says,
        };
        scene.hear(session_ready());
        let turn = "t".into();
        scene.hear(event(Body::TurnStarted { turn }));
        scene
    }

    fn hear(&mut self, output: Output) {
        self.says.borrow_mut().push(output);
        let some_output = Input::Stdout(b"x".to_vec());
        self.run.seen(0, Seen::Input(some_output));
        while let Some(act) = self.run.next_act() {
            let Act::Report(signal) = act else {
                panic!("{act:?}");
            };
            self.world.provider(vec![signal]).unwrap();
            self.world.pump().unwrap();
        }
    }

    fn starts(&mut self, item: &str) {
        self.hear(event(Body::ItemStarted {
            turn: "t".into(),
            item: item.into(),
            kind: ItemKind::Command {
                command: "make".into(),
                cwd: None,
            },
        }));
    }

    fn prints(&mut self, item: &str, output: &str) {
        let mut rest = output;
        while !rest.is_empty() {
            let (text, more) = rest.split_at(rest.floor_char_boundary(12_000));
            let (item, text) = (item.into(), text.to_owned());
            self.hear(event(Body::ItemOutput { item, text }));
            rest = more;
        }
    }

    fn fails(&mut self, item: &str, text: Option<&str>) {
        self.hear(event(Body::ItemEnded {
            item: item.into(),
            end: ItemEnd::Failed,
            exit_code: Some(2),
            text: text.map(str::to_owned),
        }));
    }
}

fn attach(world: &mut World<MemDisk>, name: &'static str) {
    world.admit(name).unwrap();
    world.connect(name).unwrap();
    world.pump().unwrap();
}

/// What a view that attaches now shows of the commands.
fn shown_to(
    world: &mut World<MemDisk>,
    name: &'static str,
) -> Vec<(String, Option<ItemOutcome>, Option<i64>)> {
    attach(world, name);
    let items = &world.clients[name].replica.state().items;
    let tools = items.iter().filter(|item| item.operation.is_some());
    let shown = tools.map(|item| (item.text.clone(), item.outcome.clone(), item.exit_code));
    shown.collect()
}

/// RIG-REN-001: the task goes on, and every view shows how each build ended. That is the
/// same for one that attaches afterwards, and after the host has read its log again.
#[test]
fn a_task_goes_on_after_long_build_logs_and_shows_the_end_of_each() {
    let mut scene = Scene::new();
    let logs: Vec<String> = (1..=30).map(log).collect();
    for (build, log) in logs.iter().enumerate() {
        let item = format!("build {build}");
        scene.starts(&item);
        // Providers send an output in pieces, as a whole or both.
        if build % 3 != 0 {
            scene.prints(&item, log);
        }
        scene.fails(&item, (build % 3 != 1).then_some(log));
    }

    let shown = shown_to(&mut scene.world, "phone");
    scene.world.assert_converged(&["terminal", "phone"]);
    let state: &State = scene.world.clients["phone"].replica.state();
    assert_eq!(state.run.as_ref().unwrap().status, RunStatus::Ready);
    assert_eq!(shown.len(), logs.len());
    for ((text, outcome, exit_code), log) in shown.iter().zip(&logs) {
        assert_eq!((outcome, exit_code), (&Some(ItemOutcome::Failed), &Some(2)));
        let (start, rest) = text.split_once("[At least ").unwrap();
        let (bytes, end) = rest.split_once(" bytes are left out here.]\n").unwrap();
        let bytes: usize = bytes.replace(',', "").parse().unwrap();
        assert_eq!(start.len() + bytes + end.len(), log.len());
        assert!(log.starts_with(start) && log.ends_with(end));
        assert!(end.lines().last().unwrap().starts_with("error: build "));
        // Whole lines, and nearly as much as may stay.
        assert!(start.ends_with('\n') && end.starts_with("build "));
        let near = |has: usize, most: usize| (most - 100..=most).contains(&has);
        assert!(near(start.len(), 8 * KIB), "{}", start.len());
        assert!(near(start.len() + end.len(), 32 * KIB), "{}", end.len());
    }

    let mut world = World::open(scene.disk, 2, host::Limits::default()).unwrap();
    assert_eq!(shown_to(&mut world, "later"), shown);
}

/// The host dies while a command prints. Nobody knows the end of its output any more, and
/// no view promises it.
#[test]
fn what_a_command_had_printed_when_the_host_died_stays_true() {
    let mut scene = Scene::new();
    let log = log(1);
    scene.starts("build");
    scene.prints("build", &log);

    let mut world = World::open(scene.disk, 2, host::Limits::default()).unwrap();
    let [(text, outcome, exit_code)] = &shown_to(&mut world, "later")[..] else {
        panic!("one command");
    };
    assert_eq!(*outcome, Some(ItemOutcome::Unresolved));
    assert_eq!(*exit_code, None);
    let start = text.strip_suffix("\n[More came after this. It's left out here.]");
    assert_eq!(start, Some(&log[..32 * KIB]));
}
