//! The first demonstration without its two real views: the host with the real session
//! logic, the bridge and the scripted provider in a process of its own.

mod support;

use std::path::{Path, PathBuf};
use std::time::Duration;

use support::running::{KEY, Remote, Seen, random_ids};
use support::{actor, within};
use tokio::time::{sleep, timeout};
use zrig_bridge::Bridge;
use zrig_client::connect::Target;
use zrig_core::{Session, Signal, Sync, Task};
use zrig_host::demo::{self, Scripted};
use zrig_host::host::{Host, Input, Limits, stored_events};
use zrig_host::process::{Hosted, Setup};
use zrig_host::run;
use zrig_proto::*;
use zrig_provider::{
    ApprovalPosture, CapabilityRecord, Event, OpId, OpenSession, Operation as Does, RunId,
};
use zrig_provider_fake::process::Act;
use zrig_store::{FsDisk, StoreError};

const PACE: Duration = Duration::from_millis(60);
const HELPER: [&str; 4] = ["--ignored", "--exact", "--nocapture", "the_provider"];

/// How long a provider takes to start. Its run is ready before that, and on a slow
/// machine this shows. A test must not depend on the order.
const LATE: Duration = Duration::from_millis(300);

/// Not a test of its own. The others start copies of this program as the provider.
#[test]
#[ignore = "helper process"]
fn the_provider() {
    std::thread::sleep(LATE);
    let record = PathBuf::from(std::env::var_os("ZRIG_TEST_RECORD").unwrap());
    let mut plan = demo::plan(PACE);
    match std::env::var("ZRIG_TEST_SCRIPT").unwrap().as_str() {
        "silent" => plan.confirms = false,
        "stays busy" => {
            let mut steps = plan.turns[0].iter_mut();
            let ask = steps.find(|step| matches!(step.act, Act::Ask(_)));
            // Longer than any test takes.
            ask.unwrap().delay = 3_600_000_000;
        }
        script => assert_eq!(script, "whole"),
    }
    let code = demo::play(plan, Some(record)).unwrap();
    std::process::exit(code);
}

/// What the provider does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script {
    Whole,
    /// It confirms nothing that it gets.
    Silent,
    /// It runs its first command and never gets to the request.
    StaysBusy,
}

/// Starts the host in a directory, which can have a session already. Waits for the
/// provider's own note that it has started: the run is ready before that, and a test
/// that ends the run at once would otherwise kill the provider before it can count.
async fn start<B: run::Bridge>(
    root: &Path,
    script: Script,
    bridge: impl FnMut(RunId, &CapabilityRecord) -> B + Send + 'static,
) -> (Hosted, SessionId) {
    let directory = root.join("s");
    let disk = FsDisk::open(&directory).unwrap();
    let mut host: Host<Session, _> =
        Host::open(disk, random_ids(), Limits::default(), 1000).unwrap();
    if !host.knows(&actor("phone")) {
        let admit = Input::Admit {
            actor: actor("phone"),
            label: "Phone".into(),
            can: demo::PHONE_CAN.to_vec(),
            key: Some(KEY),
        };
        host.input(1000, admit).unwrap();
        host.commit().unwrap();
    }
    let session = host.session().clone();
    let record = root.join("record").to_str().unwrap().to_owned();
    let name = match script {
        Script::Whole => "whole",
        Script::Silent => "silent",
        Script::StaysBusy => "stays busy",
    };
    let env = vec![
        ("ZRIG_TEST_RECORD".into(), record),
        ("ZRIG_TEST_SCRIPT".into(), name.into()),
    ];
    let setup = Setup {
        provider: Scripted {
            program: std::env::current_exe().unwrap(),
            args: HELPER.map(Into::into).to_vec(),
            env,
            confirms: script != Script::Silent,
        },
        bridge,
        open: OpenSession {
            cwd: root.to_owned(),
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        },
        label: "Scripted provider".into(),
        limits: run::Limits::default(),
    };
    let before = counted(root, "started");
    let hosted = Hosted::start(host, &directory, true, setup).await.unwrap();
    let started = timeout(Duration::from_secs(10), async {
        while counted(root, "started") == before {
            sleep(Duration::from_millis(5)).await;
        }
    });
    started.await.expect("the provider has started");
    (hosted, session)
}

/// How often the provider has noted something that begins like this.
fn counted(root: &Path, what: &str) -> usize {
    let record = std::fs::read_to_string(root.join("record")).unwrap_or_default();
    record.lines().filter(|line| line.starts_with(what)).count()
}

fn is_ready(state: &State, run: u64) -> bool {
    let is = state.run.as_ref();
    is.is_some_and(|is| is.id == run && is.status == RunStatus::Ready)
}

fn item<'a>(state: &'a State, command: &str) -> Option<&'a Item> {
    state.items.iter().find(|item| {
        matches!(&item.operation, Some(Operation::Command { command: is, .. }) if is == command)
    })
}

fn decide(state: &State, wanted: Effect) -> CommandBody {
    let request = &state.requests[0];
    let Ask::Approval { options, .. } = &request.ask else {
        panic!("{request:?}");
    };
    let option = options.iter().find(|option| option.effect == wanted);
    CommandBody::Decide(Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer: Answer::Option {
            option: option.unwrap().id.clone(),
        },
    })
}

/// RIG-SES-001, RIG-SES-002, RIG-CMD-002.
#[tokio::test]
async fn a_phone_leaves_during_a_command_and_answers_after_it_has_come_back() {
    for (effect, outcome) in [
        (Effect::Allow, ItemOutcome::Completed),
        (Effect::Deny, ItemOutcome::Declined),
    ] {
        let root = tempfile::tempdir().unwrap();
        let (hosted, session) = start(root.path(), Script::Whole, Bridge::new).await;
        let loopback = Target::Loopback {
            port: hosted.server().port().unwrap(),
            device: actor("phone"),
            key: KEY,
        };

        let mut terminal = Remote::attach(
            Target::local(&root.path().join("s")).unwrap(),
            session.clone(),
        );
        let mut phone = Remote::attach(loopback.clone(), session.clone());
        for view in [&mut terminal, &mut phone] {
            view.until("a provider that is ready", |replica, _| {
                is_ready(replica.state(), 1)
            })
            .await;
        }
        terminal.submit("c1", "Please install it.");
        phone
            .until("a running command", |replica, _| {
                item(replica.state(), "make test").is_some_and(|item| item.outcome.is_none())
            })
            .await;
        let had = phone.leave();
        let left_at = had.cursor().unwrap().sequence;
        // The command ends and the next one is asked for while the phone is away.
        terminal
            .until("a request", |replica, _| {
                !replica.state().requests.is_empty()
            })
            .await;
        let head = terminal
            .replica
            .as_ref()
            .unwrap()
            .cursor()
            .unwrap()
            .sequence;

        let mut phone = Remote::resume(loopback, had);
        let seen = phone
            .watch(|seen| {
                matches!(seen, Seen::Changed(replica)
                    if *replica.sync() == Sync::Live && replica.cursor().unwrap().sequence >= head)
            })
            .await;
        // It gets each missed event once and in order, not a new copy of the state.
        let mut cursors: Vec<u64> = seen
            .iter()
            .filter_map(|seen| match seen {
                Seen::Changed(replica) => Some(replica.cursor().unwrap().sequence),
                Seen::Result(_) => None,
            })
            .collect();
        cursors.dedup();
        assert!(head > left_at + 3, "{left_at} {head}");
        assert_eq!(cursors, (left_at..=head).collect::<Vec<_>>());

        let Some(Seen::Changed(replica)) = seen.into_iter().last() else {
            panic!("it saw no change");
        };
        let answer = decide(replica.state(), effect);
        phone.replica = Some(*replica);
        phone.commands.send(phone.command("c2", answer)).unwrap();
        for view in [&mut terminal, &mut phone] {
            view.until("the end of the turn", |replica, _| {
                let turn = replica.state().turns.last();
                turn.is_some_and(|turn| turn.outcome == Some(TurnOutcome::Completed))
            })
            .await;
        }
        let [on_terminal, on_phone] =
            [&terminal, &phone].map(|view| view.replica.as_ref().unwrap().state());
        assert_eq!(on_terminal, on_phone);
        let request = &on_terminal.requests[0];
        assert_eq!(request.decision.as_ref().unwrap().by, actor("phone"));
        let installed = item(on_terminal, "make install").unwrap();
        assert_eq!(installed.outcome, Some(outcome));
        assert_eq!(on_terminal.run.as_ref().unwrap().id, 1);

        timeout(Duration::from_secs(20), hosted.stop())
            .await
            .unwrap()
            .unwrap();
        // The provider counts one start, one message and one answer.
        let count = |what| counted(root.path(), what);
        assert_eq!((count("started"), count("received ")), (1, 2));
        assert_eq!(count("ran make test"), 1);
        let ran = usize::from(effect == Effect::Allow);
        assert_eq!(count("ran make install"), ran);
    }
}

/// The phone interrupts the turn once its view shows what `when` asks for. Returns the
/// state that both views have at the end of the turn.
async fn interrupted(script: Script, when: impl Fn(&State) -> bool) -> State {
    let root = tempfile::tempdir().unwrap();
    let (hosted, session) = start(root.path(), script, Bridge::new).await;
    let loopback = Target::Loopback {
        port: hosted.server().port().unwrap(),
        device: actor("phone"),
        key: KEY,
    };
    let local = Target::local(&root.path().join("s")).unwrap();
    let mut terminal = Remote::attach(local, session.clone());
    let mut phone = Remote::attach(loopback, session);
    terminal
        .until("a run", |replica, _| is_ready(replica.state(), 1))
        .await;
    terminal.submit("c1", "Please install it.");
    phone
        .until("the moment to interrupt", |replica, _| {
            when(replica.state())
        })
        .await;
    let state = phone.replica.as_ref().unwrap().state();
    let turn = state.turns[0].id.clone();
    let interrupt = phone.command("c2", CommandBody::Interrupt(Interrupt { turn }));
    phone.commands.send(interrupt).unwrap();
    for view in [&mut terminal, &mut phone] {
        view.until("the end of the turn", |replica, _| {
            let turn = replica.state().turns.first();
            turn.is_some_and(|turn| turn.outcome == Some(TurnOutcome::Interrupted))
        })
        .await;
    }
    let state = terminal.replica.as_ref().unwrap().state().clone();
    timeout(Duration::from_secs(20), hosted.stop())
        .await
        .unwrap()
        .unwrap();
    let count = |what| counted(root.path(), what);
    assert_eq!((count("received "), count("ran make install")), (2, 0));
    state
}

/// RIG-CMD-003, for a provider that confirms the interrupt.
#[tokio::test]
async fn an_interrupt_during_a_command_ends_the_turn_before_it_asks_for_anything() {
    let running = |state: &State| item(state, "make test").is_some();
    let state = interrupted(Script::StaysBusy, running).await;
    assert_eq!(state.requests, []);
    assert!(item(&state, "make install").is_none());
}

/// RIG-CMD-003, for a provider that confirms the interrupt.
#[tokio::test]
async fn an_interrupt_during_a_request_withdraws_it() {
    let asked = |state: &State| {
        let mut requests = state.requests.iter();
        requests.any(|request| request.status == RequestStatus::Pending)
    };
    let state = interrupted(Script::Whole, asked).await;
    let [request] = &state.requests[..] else {
        panic!("{:?}", state.requests);
    };
    assert_eq!(request.status, RequestStatus::Withdrawn);
    assert_eq!(request.reason, Some(WithdrawReason::Interrupted));
    assert_eq!(request.decision, None);
}

/// Hands over the first dispatches of a run and loses all later ones, like a host that
/// crashes between recording what it will do and doing it. If `then_deaf`, it hears only
/// that the last one was sent, like a host that crashes right after that.
struct Loses {
    bridge: Bridge,
    hands_over: usize,
    then_deaf: bool,
    deaf: bool,
}

impl run::Bridge for Loses {
    fn started(&mut self) -> Vec<Signal> {
        self.bridge.started()
    }
    fn event(&mut self, event: Event, record: &CapabilityRecord) -> Vec<Signal> {
        let mut signals = self.bridge.event(event, record);
        signals.retain(|signal| !self.deaf || matches!(signal, Signal::Dispatch { .. }));
        signals
    }
    fn task(&mut self, task: Task) -> (Option<(OpId, Does)>, Vec<Signal>) {
        if matches!(task, Task::Dispatch { .. }) {
            if self.hands_over == 0 {
                return (None, Vec::new());
            }
            self.hands_over -= 1;
            self.deaf = self.then_deaf && self.hands_over == 0;
        }
        self.bridge.task(task)
    }
    fn shutdown(&mut self) -> (OpId, Does) {
        self.bridge.shutdown()
    }
}

/// What is on record. A host that was dropped still needs a moment to let go of it.
async fn stored(root: &Path) -> State {
    let mut state = State::default();
    let released = async {
        loop {
            match FsDisk::open(root.join("s")) {
                Err(StoreError::InUse(_)) => sleep(Duration::from_millis(5)).await,
                disk => return disk.unwrap(),
            }
        }
    };
    let released = timeout(Duration::from_secs(10), released).await;
    let mut disk = released.expect("the host has stopped");
    for event in stored_events(&mut disk).unwrap() {
        zrig_core::apply(&mut state, &event);
    }
    state
}

/// What became of the message, and of the answer if there was one.
fn dispatches(state: &State) -> Vec<DispatchStatus> {
    let messages = state.items.iter().filter_map(|item| item.dispatch.as_ref());
    let decisions = state.requests.iter().filter_map(|it| it.decision.as_ref());
    let answers = decisions.filter_map(|decision| decision.dispatch.as_ref());
    messages.chain(answers).map(|is| is.status).collect()
}

/// The host crashes with a message or an answer on its way. Once before it has sent it,
/// and once after that, without a word from the provider. Nobody can tell the two apart
/// afterwards, so both are unresolved and neither is sent again.
/// RIG-CMD-004.
#[tokio::test]
async fn rig_cmd_004_a_crash_around_the_send_leaves_it_unresolved_and_sends_nothing_again() {
    for (sent_before, is_sent) in [(0, false), (0, true), (1, false), (1, true)] {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let hands_over = sent_before + usize::from(is_sent);
        let (hosted, session) = start(root, Script::Silent, move |run, record| Loses {
            bridge: Bridge::new(run, record),
            hands_over,
            then_deaf: is_sent,
            deaf: false,
        })
        .await;
        let mut view = Remote::attach(Target::local(&root.join("s")).unwrap(), session.clone());
        view.until("a run", |replica, _| is_ready(replica.state(), 1))
            .await;
        view.submit("c1", "Please install it.");
        if sent_before == 1 {
            view.until("a request", |replica, _| {
                !replica.state().requests.is_empty()
            })
            .await;
            let answer = decide(view.replica.as_ref().unwrap().state(), Effect::Allow);
            view.commands.send(view.command("c2", answer)).unwrap();
        }
        // On record, and with the provider if it was sent at all.
        let on_its_way = if is_sent {
            DispatchStatus::Sent
        } else {
            DispatchStatus::Pending
        };
        view.until("the dispatch", |replica, _| {
            let dispatches = dispatches(replica.state());
            dispatches.len() == sent_before + 1 && dispatches.last() == Some(&on_its_way)
        })
        .await;
        let received = || counted(root, "received ");
        timeout(Duration::from_secs(10), async {
            while received() < hands_over {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the provider has it");
        drop(view);
        drop(hosted);
        assert_eq!(dispatches(&stored(root).await).last(), Some(&on_its_way));

        let (hosted, same) = start(root, Script::Silent, Bridge::new).await;
        assert_eq!(same, session);
        let mut view = Remote::attach(Target::local(&root.join("s")).unwrap(), session);
        view.until("the next run", |replica, _| is_ready(replica.state(), 2))
            .await;
        let state = view.replica.as_ref().unwrap().state();
        assert_eq!(
            dispatches(state),
            vec![DispatchStatus::Unresolved; sent_before + 1]
        );
        // The next message is the only one that the new run gets.
        view.submit("c3", "Go on.");
        view.until("the next message", |replica, _| {
            dispatches(replica.state()).contains(&DispatchStatus::Sent)
        })
        .await;
        hosted.stop().await.unwrap();
        assert_eq!(received(), hands_over + 1);
        assert_eq!(counted(root, "started"), 2);
    }
}

/// `zrig` can always try to start a host, and learns from this that one runs already.
#[test]
fn a_second_host_in_a_directory_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let _first = FsDisk::open(&directory).unwrap();
    let second = demo::serve(&directory, PACE, |_| panic!("it serves"));
    assert!(matches!(second, Err(demo::Error::InUse)), "{second:?}");
}

/// When the bug in an adapter shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Bug {
    Never,
    AtTheFirstMessage,
    WhenAskedToStop,
    /// With whatever the provider says after that, at the latest that it has exited.
    WhileItStops,
}

struct Panics {
    bridge: Bridge,
    bug: Bug,
    stopping: bool,
}

impl Panics {
    fn new(bridge: Bridge, bug: Bug) -> Self {
        let stopping = false;
        Self {
            bridge,
            bug,
            stopping,
        }
    }
}

impl run::Bridge for Panics {
    fn started(&mut self) -> Vec<Signal> {
        self.bridge.started()
    }
    fn event(&mut self, event: Event, record: &CapabilityRecord) -> Vec<Signal> {
        let shows = self.stopping && self.bug == Bug::WhileItStops;
        assert!(!shows, "a planted bug");
        self.bridge.event(event, record)
    }
    fn task(&mut self, task: Task) -> (Option<(OpId, Does)>, Vec<Signal>) {
        assert_ne!(self.bug, Bug::AtTheFirstMessage, "a planted bug");
        self.bridge.task(task)
    }
    fn shutdown(&mut self) -> (OpId, Does) {
        assert_ne!(self.bug, Bug::WhenAskedToStop, "a planted bug");
        self.stopping = true;
        self.bridge.shutdown()
    }
}

#[tokio::test]
async fn a_bug_in_an_adapter_ends_the_run_and_the_next_one_works() {
    let root = tempfile::tempdir().unwrap();
    let (hosted, session) = start(root.path(), Script::Whole, |run, record| {
        let first = run.0 == 1;
        let bug = if first {
            Bug::AtTheFirstMessage
        } else {
            Bug::Never
        };
        Panics::new(Bridge::new(run, record), bug)
    })
    .await;
    let mut view = Remote::attach(Target::local(&root.path().join("s")).unwrap(), session);
    view.until("a run", |replica, _| is_ready(replica.state(), 1))
        .await;
    view.submit("c1", "Hello.");
    view.until("its end", |replica, _| {
        let run = replica.state().run.as_ref();
        run.is_some_and(|run| run.id == 1 && run.status == RunStatus::Ended)
    })
    .await;
    let state = view.replica.as_ref().unwrap().state();
    assert_eq!(dispatches(state), [DispatchStatus::Unresolved]);
    let run = state.run.as_ref().unwrap();
    assert_eq!(run.reason, Some(RunEnd::Lost));
    let detail = run.detail.as_ref().unwrap();
    assert!(detail.contains("internal error"), "{detail}");

    hosted.start_run();
    view.until("the next run", |replica, _| is_ready(replica.state(), 2))
        .await;
    view.submit("c2", "Hello again.");
    view.until("a running command", |replica, _| {
        item(replica.state(), "make test").is_some()
    })
    .await;
    hosted.stop().await.unwrap();
    let count = |what| counted(root.path(), what);
    assert_eq!((count("started"), count("received ")), (2, 1));
}

/// Found in review: the host forgot that it was stopping, and waited for ever.
#[tokio::test]
async fn a_bug_in_an_adapter_does_not_keep_the_host_from_stopping() {
    let bugs = [
        Bug::AtTheFirstMessage,
        Bug::WhenAskedToStop,
        Bug::WhileItStops,
    ];
    for bug in bugs {
        let root = tempfile::tempdir().unwrap();
        let (hosted, session) = start(root.path(), Script::Whole, move |run, record| {
            Panics::new(Bridge::new(run, record), bug)
        })
        .await;
        let target = Target::local(&root.path().join("s")).unwrap();
        let mut view = Remote::attach(target, session);
        view.until("a run", |replica, _| is_ready(replica.state(), 1))
            .await;
        if bug == Bug::AtTheFirstMessage {
            view.submit("c1", "Hello.");
            view.until("its end", |replica, _| {
                let run = replica.state().run.as_ref();
                run.is_some_and(|run| run.status == RunStatus::Ended)
            })
            .await;
        }
        // The host gives up on a provider's thread after 11 seconds. This is not that.
        let stopped = timeout(Duration::from_secs(10), hosted.stop()).await;
        stopped
            .unwrap_or_else(|_| panic!("it does not stop: {bug:?}"))
            .unwrap();
        let run = stored(root.path()).await.run.unwrap();
        assert_eq!((run.id, run.status), (1, RunStatus::Ended), "{bug:?}");
        assert_eq!(run.reason, Some(RunEnd::Lost), "{bug:?}");
        assert_eq!(counted(root.path(), "started"), 1, "{bug:?}");
    }
}

/// `demo::serve_until` starts this program as the provider with arguments that a test
/// program refuses, so the run ends at once. The host must serve and stop all the same.
/// A phone keeps what it was given, so the next start in the directory must fit it.
#[test]
fn a_demo_host_stops_when_it_is_told_to_and_starts_again_as_the_same() {
    within(Duration::from_secs(40), || {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("s");
        let serve = || {
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            let mut told = None;
            let served = demo::serve_until(&directory, PACE, stopped, |phone| {
                assert!(phone.port.is_some());
                let Ok(Target::Directory { session, .. }) = Target::local(&directory) else {
                    panic!("a local client finds the session");
                };
                assert_eq!(phone.session, session);
                told = Some((phone.device_id.clone(), phone.key.0.0, session));
                stop.send(()).unwrap();
            });
            served.unwrap();
            assert!(!directory.join("endpoint.json").exists());
            told.unwrap()
        };
        let first = serve();
        assert!(serve() == first, "another key, device or session");
        FsDisk::open(&directory).unwrap();
    });
}
