//! RIG-CMD-004 on the real session logic, host and store: a dispatch that a crash
//! leaves in doubt is unresolved, and none is ever sent again.
//!
//! The provider counts what reaches it. What was recorded is read from the files
//! and replayed here. The host is not asked about either.

use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use zrig_core::proto::*;
use zrig_core::{Asked, Call, Name, Session, Signal, Start, Task};
use zrig_host::host::{ConnId, Host, Ids, Input, Limits};
use zrig_host::logic::Run;
use zrig_sim::dir::Dir;
use zrig_sim::rng::Rng;
use zrig_store::Disk;

const TURN: Name = Name(1);
const REQUEST: Name = Name(2);

// ---- files that stop working at a chosen call ----

#[derive(Default)]
struct Files {
    dir: Dir,
    calls: u64,
    /// The process is killed at this call. A write is then half done.
    stop_at: Option<u64>,
}

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Files>>);

fn missing() -> io::Error {
    io::ErrorKind::NotFound.into()
}

impl Shared {
    fn call<T>(&self, act: impl FnOnce(&mut Dir, bool) -> io::Result<T>) -> io::Result<T> {
        let files = &mut *self.0.borrow_mut();
        files.calls += 1;
        let killed = io::Error::other("killed");
        match files.stop_at {
            Some(at) if files.calls > at => Err(killed),
            Some(at) if files.calls == at => {
                let _ = act(&mut files.dir, true);
                Err(killed)
            }
            _ => act(&mut files.dir, false),
        }
    }
}

impl Disk for Shared {
    fn list(&mut self) -> io::Result<Vec<String>> {
        self.call(|dir, _| Ok(dir.list()))
    }

    fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        self.call(|dir, _| Ok(dir.file(name).ok_or_else(missing)?.read().to_vec()))
    }

    fn write(&mut self, name: &str, offset: u64, bytes: &[u8]) -> io::Result<()> {
        self.call(|dir, torn| {
            let len = if torn { bytes.len() / 2 } else { bytes.len() };
            dir.create(name).write(offset as usize, &bytes[..len]);
            Ok(())
        })
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        self.call(|dir, torn| {
            let file = dir.file_mut(name).ok_or_else(missing)?;
            if !torn {
                file.truncate(len as usize);
            }
            Ok(())
        })
    }

    fn sync(&mut self, name: &str) -> io::Result<()> {
        self.call(|dir, torn| {
            let file = dir.file_mut(name).ok_or_else(missing)?;
            if !torn {
                file.sync();
            }
            Ok(())
        })
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.call(|dir, torn| {
            (torn || dir.rename(from, to))
                .then_some(())
                .ok_or_else(missing)
        })
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.call(|dir, torn| (torn || dir.remove(name)).then_some(()).ok_or_else(missing))
    }

    fn sync_dir(&mut self) -> io::Result<()> {
        self.call(|dir, torn| {
            if !torn {
                dir.sync_names();
            }
            Ok(())
        })
    }
}

// ---- one session ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Submit,
    Decide,
    Interrupt,
}

const KINDS: [Kind; 3] = [Kind::Submit, Kind::Decide, Kind::Interrupt];

struct World {
    files: Shared,
    limits: Limits,
    host: Option<Host<Session, Shared>>,
    starts: u64,
    conns: u64,
    /// Every dispatch that reached the provider, over all its runs.
    sent: Vec<DispatchId>,
}

impl World {
    /// The provider waits for a message, or works on a turn and asks for something.
    fn new(limits: Limits, kind: Kind) -> Self {
        let mut world = Self {
            files: Shared::default(),
            limits,
            host: None,
            starts: 0,
            conns: 0,
            sent: vec![],
        };
        world.open();
        world.give(Input::Admit {
            actor: phone(),
            label: "Phone".into(),
            can: vec![
                CommandKind::Submit,
                CommandKind::Decide,
                CommandKind::Interrupt,
            ],
            key: None,
        });
        world.start_run();
        if kind != Kind::Submit {
            world.signal(Signal::TurnStarted { turn: TURN });
            world.signal(Signal::RequestOpened {
                request: Asked {
                    name: REQUEST,
                    version: 1,
                },
                turn: Some(TURN),
                item: None,
                ask: approval(),
            });
        }
        assert_eq!(world.tasks(), []);
        world
    }

    fn open(&mut self) {
        self.starts += 1;
        let mut source = Rng::new(self.starts);
        let ids = Ids::new(move || {
            let (a, b) = (source.draw(), source.draw());
            (u128::from(a) << 64 | u128::from(b)).to_be_bytes()
        });
        let host = Host::open(self.files.clone(), ids, self.limits, self.starts);
        self.host = Some(host.expect("the files are intact"));
    }

    fn host(&mut self) -> &mut Host<Session, Shared> {
        self.host.as_mut().expect("the host runs")
    }

    fn give(&mut self, input: Input<Run>) {
        self.host().input(0, input).expect("it can be staged");
        self.host().commit().expect("the files work");
    }

    fn signal(&mut self, signal: Signal) {
        let run = self.state().run.expect("a run").id;
        self.give(Input::Provider(Run::Signal { run, signal }));
    }

    fn start_run(&mut self) {
        let label = "Fake".into();
        self.give(Input::Provider(Run::Start(Start {
            label,
            ..Start::default()
        })));
        assert!(matches!(self.tasks()[..], [Task::StartRun { .. }]));
        let supported = ["interrupt", "command_approval"];
        let supported = supported.map(|name| (name.to_owned(), Support::Supported));
        self.signal(Signal::Ready {
            capabilities: supported.into(),
            sandbox: Some(Sandbox::Active),
            approver: Some(Approver::User),
            provider: None,
            continues: false,
        });
    }

    fn tasks(&mut self) -> Vec<Task> {
        std::iter::from_fn(|| self.host().next_effect()).collect()
    }

    /// Hands over everything that waits, and lets it reach the provider.
    fn send(&mut self) {
        for task in self.tasks() {
            if let Task::Dispatch { dispatch, .. } = task {
                self.sent.push(dispatch);
            }
        }
    }

    /// The process ends. With `power`, so does what was not synced.
    fn crash(&mut self, power: Option<u64>) {
        self.host = None;
        let files = &mut *self.files.0.borrow_mut();
        files.stop_at = None;
        if let Some(seed) = power {
            files.dir.power_loss(&mut Rng::new(seed));
        }
    }

    /// What the files say, without the host.
    fn state(&self) -> State {
        #[derive(serde::Deserialize)]
        struct Saved {
            logic: Logic,
        }
        #[derive(serde::Deserialize)]
        struct Logic {
            state: State,
        }
        #[derive(serde::Deserialize)]
        struct Record {
            events: Vec<Event>,
        }
        let files = zrig_store::read(&mut Shared(Rc::new(RefCell::new(Files {
            dir: self.files.0.borrow().dir.copy(),
            ..Files::default()
        }))));
        let files = files.expect("the files can be read");
        let mut state = files.snapshot.map_or_else(State::default, |snapshot| {
            let saved: Saved = serde_json::from_slice(&snapshot.payload).expect("a snapshot");
            saved.logic.state
        });
        for record in files.records {
            let record: Record = serde_json::from_slice(&record.payload).expect("a record");
            for event in &record.events {
                zrig_core::apply(&mut state, event);
            }
        }
        assert_eq!(state.unsupported, []);
        state
    }

    /// What became of the one dispatch for a command of this kind.
    fn status(&self, kind: Kind) -> Option<DispatchStatus> {
        let state = self.state();
        let mut found = match kind {
            Kind::Submit => state.items.iter().find_map(|i| i.dispatch.clone()),
            Kind::Decide => {
                let mut decisions = state.requests.iter().filter_map(|r| r.decision.clone());
                decisions.find_map(|d| d.dispatch)
            }
            Kind::Interrupt => {
                let mut interrupts = state.turns.iter().flat_map(|t| &t.interrupts);
                interrupts.find_map(|i| i.dispatch.clone())
            }
        };
        found.take().map(|dispatch| dispatch.status)
    }

    // The phone

    fn connect(&mut self) -> ConnId {
        self.conns += 1;
        let conn = ConnId(self.conns);
        self.give(Input::Connected {
            conn,
            actor: phone(),
        });
        let hello = Hello {
            schemas: vec![SCHEMA],
            client: "test".into(),
        };
        self.frame(conn, &ClientFrame::Hello(hello));
        conn
    }

    fn frame(&mut self, conn: ConnId, frame: &ClientFrame) {
        let body = serde_json::to_vec(frame).expect("a frame has string keys");
        self.host()
            .input(0, Input::Frame { conn, body })
            .expect("it can be staged");
    }

    fn frames(&mut self, conn: ConnId) -> Vec<HostFrame> {
        let frames = std::iter::from_fn(|| self.host().next_frame(conn));
        frames
            .map(|body| serde_json::from_slice(&body).expect("a frame"))
            .collect()
    }

    /// The command as the phone makes it from what it is shown.
    fn command(&mut self, kind: Kind) -> Command {
        let session = self.host().session().clone();
        let conn = self.connect();
        self.frame(
            conn,
            &ClientFrame::Attach(Attach {
                session: session.clone(),
                attach: 1,
                after: None,
            }),
        );
        let frames = self.frames(conn);
        let attached = frames.iter().find_map(|frame| match frame {
            HostFrame::Attached(attached) => Some(attached.incarnation.clone()),
            _ => None,
        });
        let state = self.state();
        let body = match kind {
            Kind::Submit => CommandBody::Submit(Submit {
                text: "Build it".into(),
            }),
            Kind::Decide => CommandBody::Decide(Decide {
                request: state.requests[0].id.clone(),
                revision: state.requests[0].revision,
                digest: state.requests[0].digest.clone(),
                answer: Answer::Option {
                    option: OptionId::new("allow").expect("valid"),
                },
            }),
            Kind::Interrupt => CommandBody::Interrupt(Interrupt {
                turn: state.turns[0].id.clone(),
            }),
        };
        Command {
            schema: SCHEMA,
            session,
            incarnation: attached.expect("the phone is attached"),
            fence: state.actors[0].fence.clone(),
            id: CommandId::new("cmd_1").expect("valid"),
            body,
        }
    }

    /// Sends the command again, as a phone does that got no answer.
    fn retry(&mut self, command: &Command) -> Outcome {
        let conn = self.connect();
        self.frame(conn, &ClientFrame::Command(command.clone()));
        self.host().commit().expect("the files work");
        let frames = self.frames(conn);
        let result = frames.into_iter().find_map(|frame| match frame {
            HostFrame::Result(result) if result.command == command.id => Some(result.outcome),
            _ => None,
        });
        result.expect("every command gets a result")
    }
}

fn phone() -> ActorId {
    ActorId::new("phone").expect("valid")
}

fn approval() -> Ask {
    let option = |id: &str, effect| ApprovalOption {
        id: OptionId::new(id).expect("valid"),
        label: id.into(),
        effect,
        scope: Scope::Once,
        ends_turn: false,
    };
    Ask::Approval {
        operation: Operation::Command {
            command: "make install".into(),
            directory: None,
        },
        reason: None,
        access: Some(Access::NeverSandboxed),
        options: vec![option("allow", Effect::Allow), option("deny", Effect::Deny)],
    }
}

/// Defaults, and a snapshot after every record, so that recovery reads that instead.
fn both_limits() -> [Limits; 2] {
    let often = Limits {
        records_per_snapshot: 1,
        ..Limits::default()
    };
    [Limits::default(), often]
}

/// How far the command came before the process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    /// The intent is durable, and nothing was handed over.
    BeforeSending,
    /// The driver has the task and did not get to sending it.
    HandedOver,
    /// The provider has it, and the host knows nothing.
    AfterSending,
    /// The provider confirmed it and the host was told, but it is not durable.
    BeforeRecording,
}

/// What must be true after every stop: nothing is sent again, not by the restart, a
/// new run or a retry, and nobody is told that it arrived. It is shown as `status`.
fn recovers(
    world: &mut World,
    kind: Kind,
    command: &Command,
    sends: usize,
    status: DispatchStatus,
    case: &str,
) {
    assert_eq!(world.sent.len(), sends, "{case}: before the restart");
    world.open();
    world.send();
    assert_eq!(world.status(kind), Some(status), "{case}");
    world.start_run();
    world.send();
    assert_eq!(world.retry(command), Outcome::Accepted, "{case}");
    world.send();
    assert_eq!(world.sent.len(), sends, "{case}: sent again");
    assert_eq!(world.status(kind), Some(status), "{case}: later");
}

/// RIG-CMD-004, RIG-CMD-005: the two windows that the requirement names, and the two
/// next to them. 0 sends or 1 at the provider, and unresolved either way.
#[test]
fn a_dispatch_that_a_crash_leaves_in_doubt_is_unresolved_and_never_sent_again() {
    let stops = [
        (Stop::BeforeSending, 0),
        (Stop::HandedOver, 0),
        (Stop::AfterSending, 1),
        (Stop::BeforeRecording, 1),
    ];
    for limits in both_limits() {
        for kind in KINDS {
            for (stop, sends) in stops {
                for power in [None, Some(1), Some(2), Some(3)] {
                    let often = limits.records_per_snapshot == 1;
                    let case = format!("{kind:?}, {stop:?}, power {power:?}, snapshots {often}");
                    let mut world = World::new(limits, kind);
                    let command = world.command(kind);
                    let conn = world.connect();
                    world.frame(conn, &ClientFrame::Command(command.clone()));
                    world.host().commit().expect("the files work");
                    assert_eq!(
                        world.status(kind),
                        Some(DispatchStatus::Pending),
                        "{case}: the intent"
                    );
                    match stop {
                        Stop::BeforeSending => {}
                        Stop::HandedOver => {
                            let tasks = world.tasks();
                            let calls = tasks.iter().filter_map(|task| match task {
                                Task::Dispatch { call, .. } => Some(call),
                                _ => None,
                            });
                            let calls: Vec<_> = calls.collect();
                            assert!(
                                matches!(
                                    (kind, &calls[..]),
                                    (Kind::Submit, [Call::Submit { .. }])
                                        | (Kind::Decide, [Call::Answer { .. }])
                                        | (Kind::Interrupt, [Call::Interrupt { .. }])
                                ),
                                "{case}: {calls:?}"
                            );
                        }
                        Stop::AfterSending => world.send(),
                        Stop::BeforeRecording => {
                            world.send();
                            let run = world.state().run.expect("a run").id;
                            let signal = Signal::Dispatch {
                                dispatch: world.sent[0].clone(),
                                status: DispatchStatus::Acknowledged,
                                detail: None,
                                turn: None,
                            };
                            let news = Input::Provider(Run::Signal { run, signal });
                            world.host().input(0, news).expect("it can be staged");
                        }
                    }
                    world.crash(power);
                    let status = DispatchStatus::Unresolved;
                    recovers(&mut world, kind, &command, sends, status, &case);
                }
            }
        }
    }
}

/// RIG-CMD-004: only what the crash cut off is in doubt. An answer or an interrupt stays
/// `sent` if its turn had ended before. If it was never recorded as sent, nobody knows
/// whether it went out, so it is unresolved even then. A message has no turn until it is
/// confirmed.
#[test]
fn what_was_sent_for_a_turn_that_had_ended_stays_sent_after_a_crash() {
    use DispatchStatus::{Pending, Sent, Unresolved};
    // On record before the crash: its status, and whether the turn had ended.
    let cases = [
        (Sent, true, Sent),
        (Sent, false, Unresolved),
        (Pending, true, Unresolved),
    ];
    for limits in both_limits() {
        for kind in [Kind::Decide, Kind::Interrupt] {
            for (before, ended, after) in cases {
                for power in [None, Some(1), Some(2), Some(3)] {
                    let often = limits.records_per_snapshot == 1;
                    let case = format!(
                        "{kind:?}, {before:?}, ended {ended}, power {power:?}, snapshots {often}"
                    );
                    let mut world = World::new(limits, kind);
                    let command = world.command(kind);
                    assert_eq!(world.retry(&command), Outcome::Accepted, "{case}");
                    if before == Sent {
                        world.send();
                        world.signal(Signal::Dispatch {
                            dispatch: world.sent[0].clone(),
                            status: Sent,
                            detail: None,
                            turn: None,
                        });
                    }
                    if ended {
                        world.signal(Signal::TurnEnded {
                            turn: TURN,
                            outcome: TurnOutcome::Completed,
                            detail: None,
                        });
                    }
                    assert_eq!(world.status(kind), Some(before), "{case}: before");
                    world.crash(power);
                    let sends = usize::from(before == Sent);
                    recovers(&mut world, kind, &command, sends, after, &case);
                }
            }
        }
    }
}

/// RIG-CMD-004, RIG-EVT-004: the process is killed at each call to the disk while the
/// command is committed. Either nothing was recorded and the retry is a new command,
/// or the intent was recorded and is never sent.
#[test]
fn a_crash_at_any_call_to_the_disk_sends_a_command_at_most_once() {
    let mut seen = [0; 2];
    for limits in both_limits() {
        for kind in KINDS {
            for power in [None, Some(1), Some(2), Some(3)] {
                for step in 1.. {
                    let case = format!("{kind:?}, call {step}, power {power:?}");
                    let mut world = World::new(limits, kind);
                    let command = world.command(kind);
                    let conn = world.connect();
                    {
                        let files = &mut *world.files.0.borrow_mut();
                        files.stop_at = Some(files.calls + step);
                    }
                    world.frame(conn, &ClientFrame::Command(command.clone()));
                    if world.host().commit().is_ok() {
                        assert!(step > 2, "{case}: a commit writes and syncs");
                        break;
                    }
                    // Nothing leaves a host whose commit failed.
                    world.send();
                    assert_eq!(world.frames(conn), [], "{case}");
                    world.crash(power);
                    assert_eq!(world.sent, [], "{case}");
                    if world.status(kind).is_some() {
                        seen[1] += 1;
                        let status = DispatchStatus::Unresolved;
                        recovers(&mut world, kind, &command, 0, status, &case);
                        continue;
                    }
                    seen[0] += 1;
                    world.open();
                    world.start_run();
                    let outcome = world.retry(&command);
                    world.send();
                    // The turn and its request ended with the run. A message is as
                    // good as new.
                    let sends = usize::from(kind == Kind::Submit);
                    assert_eq!(outcome == Outcome::Accepted, sends == 1, "{case}");
                    assert_eq!(world.sent.len(), sends, "{case}");
                }
            }
        }
    }
    assert!(seen[0] > 0 && seen[1] > 0, "{seen:?}");
}

/// RIG-CMD-004: news that did become durable is not taken back by a crash.
#[test]
fn a_recorded_delivery_stays_recorded() {
    for limits in both_limits() {
        for kind in KINDS {
            let mut world = World::new(limits, kind);
            let command = world.command(kind);
            assert_eq!(world.retry(&command), Outcome::Accepted);
            world.send();
            world.signal(Signal::Dispatch {
                dispatch: world.sent[0].clone(),
                status: DispatchStatus::Acknowledged,
                detail: None,
                turn: None,
            });
            world.crash(Some(1));
            world.open();
            world.start_run();
            world.send();
            assert_eq!(world.retry(&command), Outcome::Accepted);
            world.send();
            assert_eq!(world.status(kind), Some(DispatchStatus::Acknowledged));
            assert_eq!(world.sent.len(), 1, "{kind:?}");
        }
    }
}
