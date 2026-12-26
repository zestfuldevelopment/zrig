//! A running host with a real provider process. The adapter and the bridge are
//! simple stand-ins. The session logic is the real one.

#[path = "support/plain.rs"]
mod plain;
#[path = "support/programs.rs"]
mod programs;
mod support;

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

#[cfg(unix)]
use plain::COMMAND;
use plain::{BUG, HELD as KEPT, Holding, OPEN, Silent, TURN, Words};

use support::running::{Remote, random_ids};
use support::within;
use tokio::time::{Instant, sleep, timeout};
use zrig_bridge::Bridge;
use zrig_client::connect::Target;
use zrig_core::{Replica, Session, Sync};
use zrig_host::host::{Host, Limits, stored_events};
use zrig_host::process::{Hosted, Setup};
use zrig_host::run;
use zrig_proto::*;
use zrig_provider::{
    ApprovalPosture, Approver, Body, Callback, CapabilityRecord, Connection, LaunchSpec,
    OpenSession, Provider, ProviderSessionId, RunId,
};
use zrig_store::FsDisk;

const SOON: Duration = Duration::from_secs(20);

/// How long a provider takes to start. Its run is ready before that, and on a slow
/// machine this shows. A test must not depend on the order.
const LATE: Duration = Duration::from_millis(300);

/// Not a test of its own. The others start copies of this program as the provider.
#[test]
#[ignore = "helper process"]
fn a_provider() {
    let does = std::env::var("ZRIG_TEST_DOES").unwrap();
    let heard = PathBuf::from(std::env::var_os("ZRIG_TEST_HEARD").unwrap());
    let note = |text: &str| {
        let mut file = std::fs::OpenOptions::new();
        let mut file = file.create(true).append(true).open(&heard).unwrap();
        file.write_all(format!("{text}\n").as_bytes()).unwrap();
    };
    // Before anything else, so that the host has no time to get ready for it.
    if does == "hasty quitter" {
        start_beating(false, "beat");
    }
    std::thread::sleep(LATE);
    note("start");
    let endless = || -> ! {
        loop {
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    match does.as_str() {
        "hang" | "never opens" => endless(),
        // Until the test lets it go on.
        "opens late" => {
            println!("{TURN}");
            while !heard.with_file_name("open").exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            println!("{OPEN}");
        }
        "environment" => {
            // Cargo sets the first one for every test. The second one was named.
            for name in ["CARGO_MANIFEST_DIR", "PATH"] {
                let has = std::env::var_os(name).is_some();
                note(&format!("{name} {has}"));
            }
        }
        // More than a pipe holds, and then it is gone.
        "burst" => {
            let text = format!("{}the end\n", "x".repeat(BURST));
            let mut stdout = std::io::stdout().lock();
            stdout.write_all(text.as_bytes()).unwrap();
            stdout.flush().unwrap();
            std::process::exit(0);
        }
        "flood" => {
            std::thread::spawn(|| {
                let line = "x".repeat(1_000);
                loop {
                    println!("{line}");
                }
            });
        }
        // Its child goes on without it, and has the same output pipe.
        "parent" => {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(HELPER).env("ZRIG_TEST_DOES", "beat");
            // It never ends by itself.
            child.spawn().unwrap().wait().unwrap();
        }
        // The same, but the child ends after a while, wherever nobody stops it.
        "holder" => {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(HELPER).env("ZRIG_TEST_DOES", "hold");
            child.spawn().unwrap().wait().unwrap();
        }
        "hold" => {
            note("holds");
            std::thread::sleep(HELD);
            std::process::exit(0);
        }
        // Leaves once its child is there. The child then has the last word.
        #[cfg(unix)]
        "leaver" => {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            let parent = std::process::id().to_string();
            child.args(HELPER).env("ZRIG_TEST_DOES", "left");
            child.env("ZRIG_TEST_PARENT", parent).spawn().unwrap();
            while !std::fs::read_to_string(&heard).unwrap().contains("ready") {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::process::exit(0);
        }
        #[cfg(unix)]
        "left" => {
            note("ready");
            let parent = std::env::var("ZRIG_TEST_PARENT").unwrap();
            while std::os::unix::process::parent_id().to_string() == parent {
                std::thread::sleep(Duration::from_millis(5));
            }
            // Time for the host to see the exit. It waits a second for the rest.
            std::thread::sleep(Duration::from_millis(100));
            println!("the end");
            std::process::exit(0);
        }
        // Leaves by itself once its child is there. The child never ends by itself. It has
        // the output pipe or not.
        "quitter" | "quiet quitter" | "hasty quitter" => {
            if does != "hasty quitter" {
                start_beating(does == "quiet quitter", "beat");
            }
            while !std::fs::read_to_string(&heard).unwrap().contains("beat") {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::process::exit(0);
        }
        // What it starts is in a session of its own, so no group ties it to the provider. In
        // the last case nobody is left either who has started it.
        #[cfg(unix)]
        "distant quitter"
        | "distant parent"
        | "distant grandparent"
        | "unmarked quitter"
        | "unseen quitter"
        | "server's quitter"
        | "server's parent" => {
            start_beating(
                true,
                match does.as_str() {
                    "distant grandparent" => "go between",
                    "unmarked quitter" => "forget",
                    "server's quitter" | "server's parent" => "serve",
                    _ => "beat far away",
                },
            );
            while !std::fs::read_to_string(&heard).unwrap().contains("beat") {
                std::thread::sleep(Duration::from_millis(5));
            }
            // zrig looks when a command starts. Once this provider is gone, what it has
            // started has other parents.
            if !matches!(does.as_str(), "unmarked quitter" | "unseen quitter") {
                println!("{COMMAND}");
                while !std::fs::read_to_string(&heard).unwrap().contains("looked") {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            if does.ends_with("quitter") {
                println!("over");
                std::process::exit(0);
            }
            note(&format!("pid {}", std::process::id()));
            endless();
        }
        #[cfg(unix)]
        // A command starts a server, and somebody opens a terminal in it and works there.
        #[cfg(target_os = "linux")]
        "terminal server" => {
            start_beating(true, "serve a terminal");
            while !std::fs::read_to_string(&heard).unwrap().contains("beat") {
                std::thread::sleep(Duration::from_millis(5));
            }
            println!("{COMMAND}");
            while !std::fs::read_to_string(&heard).unwrap().contains("looked") {
                std::thread::sleep(Duration::from_millis(5));
            }
            note(&format!("pid {}", std::process::id()));
            endless();
        }
        // The command, with a session of its own. It starts a server, which gives out a
        // terminal.
        #[cfg(target_os = "linux")]
        "serve a terminal" => {
            rustix::process::setsid().unwrap();
            note(&format!("command {}", std::process::id()));
            let mut server = std::process::Command::new(std::env::current_exe().unwrap());
            server.args(HELPER).env("ZRIG_TEST_DOES", "hold a terminal");
            server.stdin(Stdio::null()).status().unwrap();
        }
        // The server: it makes a terminal and holds its other end while the pane runs.
        #[cfg(target_os = "linux")]
        "hold a terminal" => {
            use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
            let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
            let terminal = openpt(flags).unwrap();
            grantpt(&terminal).unwrap();
            unlockpt(&terminal).unwrap();
            let name = ptsname(&terminal, Vec::new()).unwrap();
            let mut pane = std::process::Command::new(std::env::current_exe().unwrap());
            pane.args(HELPER)
                .env("ZRIG_TEST_DOES", "work in a terminal");
            pane.env("ZRIG_TEST_TERMINAL", name.to_str().unwrap());
            pane.stdin(Stdio::null()).stdout(Stdio::null());
            pane.stderr(Stdio::null()).status().unwrap();
        }
        // The pane: it leads a session that has the terminal, and somebody works in it.
        #[cfg(target_os = "linux")]
        "work in a terminal" => {
            rustix::process::setsid().unwrap();
            // The first terminal that the leader of a session opens becomes its own.
            let name = std::env::var_os("ZRIG_TEST_TERMINAL").unwrap();
            let mut terminal = std::fs::OpenOptions::new();
            let _terminal = terminal.read(true).write(true).open(name).unwrap();
            std::fs::File::open("/dev/tty").expect("it has the terminal");
            note(&format!("pane {}", std::process::id()));
            loop {
                note("beat");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        "go between" => {
            start_beating(true, "beat far away");
            std::process::exit(0);
        }
        // It starts a command and says nothing of it, so nothing makes the host look. Then
        // it ends when its input closes, or ignores that.
        #[cfg(unix)]
        "unreported parent" | "unreported deaf parent" => {
            start_beating(true, "beat far away");
            while !std::fs::read_to_string(&heard).unwrap().contains("beat") {
                std::thread::sleep(Duration::from_millis(5));
            }
            if does.contains("deaf") {
                endless();
            }
        }
        // What it starts closes down with it, and needs a moment for that.
        "slow quitter" => {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(HELPER).env("ZRIG_TEST_DOES", "close slowly");
            drop(child.stdout(Stdio::null()).spawn().unwrap());
            while !std::fs::read_to_string(&heard).unwrap().contains("ready") {
                std::thread::sleep(Duration::from_millis(5));
            }
            note("gone");
            std::process::exit(0);
        }
        "close slowly" => {
            note("ready");
            while !std::fs::read_to_string(&heard).unwrap().contains("gone") {
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(400));
            note("closed down");
            std::process::exit(0);
        }
        // As Codex starts an MCP server: in a group of its own, and with a fixed list of
        // variables. This one ignores that its input closes.
        #[cfg(unix)]
        "serve" => {
            use std::os::unix::process::CommandExt;
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(HELPER).env("ZRIG_TEST_DOES", "beat");
            drop(
                child
                    .env_remove("ZRIG_RUN")
                    .process_group(0)
                    .spawn()
                    .unwrap(),
            );
            std::process::exit(0);
        }
        // It has no sign of the run any more, only the provider's own.
        #[cfg(unix)]
        "forget" => {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args(HELPER).env("ZRIG_TEST_DOES", "beat far away");
            child.env_remove("ZRIG_RUN").env("ZRIG_TEST_SIGN", &heard);
            drop(child.spawn().unwrap());
            std::process::exit(0);
        }
        #[cfg(unix)]
        "beat far away" => {
            rustix::process::setsid().unwrap();
            note(&format!("far {}", std::process::id()));
            loop {
                note("beat");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        "beat" => loop {
            note("beat");
            std::thread::sleep(Duration::from_millis(20));
        },
        _ => {}
    }
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        // Without the dispatch ID in front.
        let text = line.split_once(' ').unwrap().1;
        note(text);
        if does == "exit" {
            std::process::exit(3);
        }
        println!("echo {text}");
    }
    std::process::exit(0);
}

/// Starts a child that never ends by itself, with this process's output pipe or without
/// it. Nobody waits for it.
fn start_beating(quiet: bool, how: &str) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child.args(HELPER).env("ZRIG_TEST_DOES", how);
    if quiet {
        child.stdin(Stdio::null()).stdout(Stdio::null());
    }
    drop(child.spawn().unwrap());
}

/// Much longer than a stop may take.
const HELD: Duration = Duration::from_secs(40);
const BURST: usize = 200_000;

/// Whether a tracer watches this run, as in a build whose programs are recorded. Reading
/// and ending processes then takes many times as long.
fn is_traced() -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mut tracer = status
        .lines()
        .filter_map(|it| it.strip_prefix("TracerPid:"));
    tracer.any(|it| it.trim() != "0")
}

const HELPER: [&str; 4] = ["--ignored", "--exact", "--nocapture", "a_provider"];

/// Closes its input, says so, and goes on.
const DEAF: &str = "exec 0<&-; export ZRIG_TEST_DOES=hold; exec \"$0\" \"$@\"";

struct Plain {
    does: &'static str,
    program: PathBuf,
    heard: PathBuf,
}

impl Provider for Plain {
    fn capabilities(&self) -> CapabilityRecord {
        Silent::default().record
    }
    fn can_run(&self, approvals: ApprovalPosture) -> bool {
        match self.does {
            "reads by itself" => approvals == ApprovalPosture::AskToEdit,
            // One that promises too much.
            "asks nobody" => true,
            // As an adapter that knows only the oldest one.
            _ => approvals == ApprovalPosture::AskFirst,
        }
    }
    fn needs_callback(&self) -> bool {
        self.does == "callback"
    }
    fn launch(&self, open: &OpenSession, _: Option<&Callback>) -> Option<LaunchSpec> {
        let heard = self.heard.to_str().unwrap().to_owned();
        let args = match self.does {
            // For a shell, because Rust cannot close its input without unsafe code.
            "deaf" | "asks, then deaf" => {
                let this = std::env::current_exe().unwrap();
                let shell = ["-c", DEAF, this.to_str().unwrap()];
                shell.into_iter().chain(HELPER).map(Into::into).collect()
            }
            _ => HELPER.map(Into::into).to_vec(),
        };
        Some(LaunchSpec {
            program: self.program.clone().into(),
            args,
            cwd: open.cwd.clone(),
            pass_env: ["PATH", "SystemRoot"].map(Into::into).to_vec(),
            set_env: vec![
                ("ZRIG_TEST_DOES".into(), self.does.into()),
                ("ZRIG_TEST_HEARD".into(), heard),
            ],
        })
    }
    fn sign(&self, session: &ProviderSessionId) -> Option<(String, String)> {
        assert_eq!(session.to_string(), "its own name");
        Some(("ZRIG_TEST_SIGN".into(), self.heard.to_str().unwrap().into()))
    }
    fn connect(&self, _: RunId, _: &OpenSession) -> Box<dyn Connection> {
        if self.does == "opens late" {
            return Holding::new(Silent {
                tells: true,
                ..Silent::default()
            });
        }
        if self.does == "asks, then deaf" {
            // What it does with the first thing that the program says.
            let ready = zrig_provider::Body::SessionReady {
                session: None,
                resumed: false,
                provider_version: None,
                sandbox: zrig_provider::Sandbox::Inactive,
                approver: zrig_provider::Approver::User,
            };
            let choice = zrig_provider::Choice {
                id: "allow".into(),
                label: "Allow".into(),
                allows: true,
                scope: zrig_provider::Scope::Once,
                ends_turn: false,
            };
            let approval = zrig_provider::Approval {
                subject: zrig_provider::Subject::OtherTool {
                    name: "tool".into(),
                    input: String::new(),
                },
                access: zrig_provider::Access::Within(zrig_provider::Basis::NoSandbox),
                choices: vec![choice],
            };
            let request = zrig_provider::Request {
                id: "a".into(),
                turn: None,
                item: None,
                reason: None,
                ask: zrig_provider::Ask::Approval(approval),
            };
            let silent = Silent {
                closes_answers: true,
                ..Silent::default()
            };
            let says = [ready, zrig_provider::Body::RequestOpened(request)];
            silent.next.borrow_mut().extend(says.map(plain::event));
            return Box::new(silent);
        }
        if self.does == "unmarked quitter" {
            let named = Silent::default();
            named
                .next
                .borrow_mut()
                .push(plain::event(Body::SessionReady {
                    session: Some("its own name".into()),
                    resumed: false,
                    provider_version: None,
                    sandbox: zrig_provider::Sandbox::Active,
                    approver: Approver::User,
                }));
            return Box::new(named);
        }
        Box::new(Silent {
            loud: true,
            tells: self.does.starts_with("distant")
                || self.does.starts_with("server's")
                || self.does == "terminal server",
            waits: self.does == "never opens",
            sticks: self.does == "stuck",
            ..Silent::default()
        })
    }
}

struct Test {
    root: tempfile::TempDir,
    hosted: Hosted,
    session: SessionId,
}

impl Test {
    async fn start(does: &'static str) -> Self {
        Self::start_as(does, std::env::current_exe().unwrap()).await
    }

    async fn start_as(does: &'static str, program: PathBuf) -> Self {
        let root = tempfile::tempdir().unwrap();
        Self::start_in(root, does, program, |_, _| Words).await
    }

    async fn start_in<B: run::Bridge + 'static>(
        root: tempfile::TempDir,
        does: &'static str,
        program: PathBuf,
        bridge: fn(RunId, &CapabilityRecord) -> B,
    ) -> Self {
        let directory = root.path().join("s");
        let project = root.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let disk = FsDisk::open(&directory).unwrap();
        let host: Host<Session, _> =
            Host::open(disk, random_ids(), Limits::default(), 1000).unwrap();
        let session = host.session().clone();
        let setup = Setup {
            provider: Plain {
                does,
                program,
                heard: root.path().join("heard"),
            },
            bridge,
            open: OpenSession {
                cwd: project,
                resume: (does == "resumes").then(|| "its session".into()),
                approvals: match does {
                    "asks nobody" => ApprovalPosture::ProviderDefault,
                    "reads by itself" | "must not read" => ApprovalPosture::AskToEdit,
                    _ => ApprovalPosture::AskFirst,
                },
                trusted_workspace: false,
            },
            label: "Test provider".into(),
            directory: (does == "resumes").then(|| "~/its folder".into()),
            // Short only where the provider never answers. Any other one may take its
            // time to start on a slow machine.
            limits: match does {
                "hang" | "parent" | "holder" | "stuck" => run::Limits {
                    news: 300,
                    exit: 300,
                    ..Default::default()
                },
                "never opens" => run::Limits {
                    open: 300,
                    exit: 300,
                    ..Default::default()
                },
                "deaf" | "asks, then deaf" => run::Limits {
                    exit: 300,
                    ..Default::default()
                },
                _ => run::Limits::default(),
            },
        };
        let hosted = Hosted::start(host, &directory, false, setup).await.unwrap();
        Self {
            root,
            hosted,
            session,
        }
    }

    fn directory(&self) -> PathBuf {
        self.root.path().join("s")
    }

    fn view(&self) -> Remote {
        let target = Target::local(&self.directory()).unwrap();
        Remote::attach(target, self.session.clone())
    }

    /// Lets the provider go on once zrig has heard of its command, and with that had a
    /// look at what hangs on it.
    #[cfg(unix)]
    async fn looked(&self) {
        let mut view = self.view();
        view.until("the command", |replica, _| {
            let items = &replica.state().items;
            items.iter().any(|item| item.text == COMMAND)
        })
        .await;
        // The look is over long before this. Under a tracer it took up to 0.9 s, not 20 ms.
        sleep(Duration::from_millis(if is_traced() { 3000 } else { 200 })).await;
        let heard = self.root.path().join("heard");
        let mut file = std::fs::OpenOptions::new();
        let mut file = file.append(true).open(heard).unwrap();
        file.write_all(b"looked\n").unwrap();
    }

    fn heard(&self) -> Vec<String> {
        let heard = std::fs::read_to_string(self.root.path().join("heard"));
        heard
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// What the host says of the end to whoever asks for the next run.
    async fn leaves_something(&self) -> bool {
        let runs = self.hosted.runs();
        let over = async {
            loop {
                if let Some(over) = runs.over() {
                    return over.left;
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, over).await.expect("the run ends")
    }

    /// Stops it, and returns what is on record.
    async fn stop(self) -> (State, Vec<String>) {
        let heard = self.root.path().join("heard");
        let directory = self.directory();
        timeout(SOON, self.hosted.stop()).await.unwrap().unwrap();
        let heard = std::fs::read_to_string(heard).unwrap_or_default();
        (
            stored(&directory),
            heard.lines().map(str::to_owned).collect(),
        )
    }
}

fn stored(directory: &Path) -> State {
    let mut state = State::default();
    let mut disk = FsDisk::open(directory).unwrap();
    for event in stored_events(&mut disk).unwrap() {
        zrig_core::apply(&mut state, &event);
    }
    state
}

fn says(state: &State, text: &str) -> bool {
    state.items.iter().any(|item| item.text.contains(text))
}

fn sent(state: &State) -> Vec<(String, DispatchStatus)> {
    let messages = state.items.iter();
    let messages = messages.filter_map(|item| {
        let text = item.text.chars().take(10).collect();
        Some((text, item.dispatch.as_ref()?.status))
    });
    messages.collect()
}

fn is_ready(state: &State, run: u64) -> bool {
    let live = state.run.as_ref();
    live.is_some_and(|live| live.id == run && live.status == RunStatus::Ready)
}

fn has_ended(state: &State, run: u64) -> bool {
    let live = state.run.as_ref();
    live.is_some_and(|live| live.id == run && live.status == RunStatus::Ended)
}

/// RIG-SES-001, with a process.
#[tokio::test]
async fn two_views_share_one_provider_process() {
    let test = Test::start("echo").await;
    let (mut one, mut two) = (test.view(), test.view());
    for view in [&mut one, &mut two] {
        view.until("a run", |replica, _| is_ready(replica.state(), 1))
            .await;
    }
    // Asking again starts nothing.
    test.hosted.start_run();
    one.submit("c1", "hello");
    for view in [&mut one, &mut two] {
        view.until("the answer", |replica, _| {
            says(replica.state(), "echo hello")
        })
        .await;
    }
    // The answer can be there before the host knows that its write is done.
    two.until("a message that was sent", |replica, _| {
        sent(replica.state()) == [("hello".to_owned(), DispatchStatus::Sent)]
    })
    .await;
    let (state, heard) = test.stop().await;
    assert_eq!(heard, ["start", "hello"]);
    // It never confirmed the message.
    let unresolved = DispatchStatus::Unresolved;
    assert_eq!(sent(&state), [("hello".to_owned(), unresolved)]);
    // The end of the run was recorded before the host stopped.
    let run = state.run.unwrap();
    assert_eq!((run.id, run.status), (1, RunStatus::Ended));
    assert_eq!((run.reason, run.exit_code), (Some(RunEnd::Exited), Some(0)));
}

/// However long it takes, and whatever else ends in the meantime. On Unix the host hears of
/// every child of its process that exits.
#[tokio::test]
async fn a_provider_that_is_still_running_is_left_alone() {
    let test = Test::start("echo").await;
    let mut view = test.view();
    view.until("a run", |replica, _| is_ready(replica.state(), 1))
        .await;
    let mut other = std::process::Command::new(std::env::current_exe().unwrap());
    let other = other.arg("--list").stdout(Stdio::null()).status();
    assert!(other.unwrap().success());
    // Longer than the host waits for the last output of one that has exited.
    sleep(Duration::from_millis(1_500)).await;
    view.submit("c1", "hello");
    view.until("the answer", |replica, _| {
        says(replica.state(), "echo hello")
    })
    .await;
    let (state, heard) = test.stop().await;
    assert_eq!(heard, ["start", "hello"]);
    let run = state.run.unwrap();
    assert_eq!((run.reason, run.exit_code), (Some(RunEnd::Exited), Some(0)));
}

#[tokio::test]
async fn a_provider_that_exits_leaves_the_host_usable() {
    let test = Test::start("exit").await;
    let mut view = test.view();
    for run in [1, 2] {
        view.until("a run", |replica, _| is_ready(replica.state(), run))
            .await;
        view.submit(&format!("c{run}"), "bye");
        view.until("its end", |replica, _| has_ended(replica.state(), run))
            .await;
        let state = view.replica.as_ref().unwrap().state();
        assert_eq!(state.run.as_ref().unwrap().exit_code, Some(3));
        test.hosted.start_run();
    }
    view.until("a run", |replica, _| is_ready(replica.state(), 3))
        .await;
    let (state, heard) = test.stop().await;
    assert_eq!(heard, ["start", "bye", "start", "bye", "start"]);
    assert_eq!(sent(&state).len(), 2);
    assert!(
        sent(&state)
            .iter()
            .all(|(_, status)| *status != DispatchStatus::Pending)
    );
}

/// RIG-OBS-001: with a real process and the real clock. `tests/opening.rs` has the rest.
#[tokio::test]
async fn a_provider_that_never_opens_is_shown_as_slow_and_can_be_stopped() {
    let test = Test::start("never opens").await;
    let mut view = test.view();
    view.until("that it takes long", |replica, _| {
        let run = replica.state().run.as_ref();
        run.is_some_and(|run| run.delayed && run.status == RunStatus::Starting)
    })
    .await;
    let (state, heard) = test.stop().await;
    assert_eq!(heard, ["start"], "it was started once and got nothing");
    assert!(has_ended(&state, 1));
    assert!(!state.run.unwrap().delayed);
}

/// RIG-AUTH-003, RIG-CMD-001: the program is replaced while the provider still opens the
/// session, with or without a message that waits for that. An early turn makes the run
/// ready, or else the message would be refused. The person knows about the new program
/// before the provider gets the message.
#[tokio::test]
async fn a_program_that_is_replaced_before_the_session_opens_is_known_before_a_message_goes_out() {
    for waits in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("provider.exe");
        let this = std::env::current_exe().unwrap();
        if std::fs::hard_link(&this, &program).is_err() {
            programs::copy(&this, &program);
        }
        let test = Test::start_in(root, "opens late", program.clone(), Bridge::new).await;
        let mut view = test.view();
        view.until("the early turn", |replica, _| is_ready(replica.state(), 1))
            .await;
        if waits {
            view.submit("c1", "hello");
            view.until("that the adapter keeps it", |replica, _| {
                says(replica.state(), KEPT)
            })
            .await;
        }
        // A program that is gone counts as another one. Windows lets it be moved away.
        std::fs::rename(&program, program.with_extension("old")).unwrap();
        std::fs::write(test.root.path().join("open"), "").unwrap();
        if !waits {
            view.until("an open session", |replica, _| {
                let run = replica.state().run.as_ref();
                run.is_some_and(|run| run.sandbox == Some(Sandbox::Active))
            })
            .await;
            view.submit("c1", "hello");
        }
        view.until("that it was sent", |replica, _| {
            let sent = sent(replica.state());
            sent.iter().any(|(_, it)| *it == DispatchStatus::Sent)
        })
        .await;
        let directory = test.directory();
        // The files have to outlive it.
        let Test { root, hosted, .. } = test;
        timeout(SOON, hosted.stop()).await.unwrap().unwrap();
        let heard = std::fs::read_to_string(root.path().join("heard")).unwrap();
        assert_eq!(heard, "start\nhello\n");

        // What a view knew at that moment.
        let mut state = State::default();
        let mut disk = FsDisk::open(&directory).unwrap();
        let mut trusted = false;
        let mut was_sent = false;
        for event in stored_events(&mut disk).unwrap() {
            zrig_core::apply(&mut state, &event);
            let sandbox = state.run.as_ref().and_then(|run| run.sandbox.as_ref());
            trusted |= sandbox == Some(&Sandbox::Active);
            was_sent = sent(&state)
                .iter()
                .any(|(_, it)| *it == DispatchStatus::Sent);
            if was_sent {
                break;
            }
        }
        assert!(was_sent);
        assert!(says(&state, "program file has changed"), "waits: {waits}");
        assert_eq!(state.run.unwrap().sandbox, None, "waits: {waits}");
        assert_eq!(trusted, !waits, "the new program's sandbox never counts");
    }
}

/// It reads nothing, so a long message gets stuck on its way. RIG-CMD-004.
#[tokio::test]
async fn a_provider_that_hangs_holds_nobody_up() {
    let test = Test::start("hang").await;
    let mut view = test.view();
    view.until("a run", |replica, _| is_ready(replica.state(), 1))
        .await;
    view.submit("c1", &"long ".repeat(100_000));
    let without_an_answer = |count| {
        move |replica: &Replica, _: &[CommandResult]| {
            let sent = sent(replica.state());
            let mut unresolved = sent.iter().map(|sent| sent.1);
            sent.len() == count && unresolved.all(|status| status == DispatchStatus::Unresolved)
        }
    };
    view.until("no answer", without_an_answer(1)).await;
    // People can go on, and are told the same about the next one.
    view.submit("c2", "short");
    view.until("no answer again", without_an_answer(2)).await;
    let mut late = test.view();
    late.until("the session", |replica, _| *replica.sync() == Sync::Live)
        .await;
    let began = Instant::now();
    let (state, heard) = test.stop().await;
    // Well under `HELD` either way. Under a tracer a stop took over 5 s.
    let at_most = Duration::from_secs(if is_traced() { 20 } else { 5 });
    assert!(began.elapsed() < at_most, "{:?}", began.elapsed());
    assert_eq!(heard, ["start"]);
    assert!(has_ended(&state, 1));
    assert!(
        sent(&state)
            .iter()
            .all(|(_, status)| *status == DispatchStatus::Unresolved)
    );
}

#[tokio::test]
async fn a_provider_that_says_too_much_is_stopped_and_the_session_stays_usable() {
    let test = Test::start("flood").await;
    let mut view = test.view();
    view.until("the end", |replica, _| has_ended(replica.state(), 1))
        .await;
    // One that has nothing yet gets all of it in one frame.
    let mut late = test.view();
    late.until("the reason", |replica, _| {
        *replica.sync() == Sync::Live && says(replica.state(), "sent too much")
    })
    .await;
    let (state, _) = test.stop().await;
    let size = serde_json::to_vec(&state).unwrap().len();
    assert!(size < 16 * 1024 * 1024, "{size}");
}

#[tokio::test]
async fn a_provider_that_cannot_start_is_reported() {
    let test = Test::start_as("echo", "no-such-program".into()).await;
    let mut view = test.view();
    view.until("the end", |replica, _| has_ended(replica.state(), 1))
        .await;
    let (state, heard) = test.stop().await;
    let run = state.run.unwrap();
    assert_eq!(run.reason, Some(RunEnd::NotStarted));
    assert!(run.detail.unwrap().contains("no-such-program"));
    assert_eq!(heard, [""; 0]);
}

/// RIG-SES-003, RIG-AUTH-003: people see what the adapter was told, and that the mode is
/// not known where the user's own configuration decides.
#[tokio::test]
async fn a_run_begins_with_what_its_adapter_is_told() {
    for (does, mode, continues) in [
        ("echo", Some(RunMode::Edits), false),
        ("resumes", Some(RunMode::Edits), true),
        ("reads by itself", Some(RunMode::ReadsAndEdits), false),
        ("asks nobody", None, false),
    ] {
        let test = Test::start_as(does, "no-such-program".into()).await;
        let mut view = test.view();
        view.until("its end", |replica, _| has_ended(replica.state(), 1))
            .await;
        let run = test.stop().await.0.run.unwrap();
        assert_eq!((run.mode, run.continues.is_some()), (mode, continues));
        // As the host was told, and not the path that the provider gets.
        assert_eq!(
            run.directory.as_deref(),
            continues.then_some("~/its folder")
        );
    }
}

/// RIG-AUTH-003: only the adapter knows what a posture means for its provider.
#[tokio::test]
async fn nothing_starts_with_a_posture_that_the_adapter_does_not_name() {
    refuses("must not read", "zrig can't keep to this session's mode").await;
    let test = Test::start("reads by itself").await;
    let mut view = test.view();
    view.until("a run", |replica, _| is_ready(replica.state(), 1))
        .await;
    let (state, _) = test.stop().await;
    assert!(has_ended(&state, 1));
}

/// RIG-AUTH-003: whatever the adapter promises, a mode that no view can show never reaches a
/// provider.
#[tokio::test]
async fn a_mode_that_is_not_known_as_safe_is_refused() {
    refuses(
        "asks nobody",
        "does not know this session's mode as a safe one",
    )
    .await;
}

/// Also when somebody asks for another run.
async fn refuses(does: &'static str, why: &str) {
    let test = Test::start(does).await;
    let mut view = test.view();
    for number in [1, 2] {
        view.until("the end", |replica, _| has_ended(replica.state(), number))
            .await;
        let run = view.replica.as_ref().unwrap().state().run.clone().unwrap();
        assert_eq!(run.reason, Some(RunEnd::NotStarted), "{does}");
        let detail = run.detail.unwrap();
        assert!(detail.contains(why), "{detail}");
        test.hosted.start_run();
    }
    let (_, heard) = test.stop().await;
    assert_eq!(heard, [""; 0]);
}

/// Whatever is wrong, a person who stops the host gets the terminal back.
#[test]
fn an_adapter_that_is_stuck_does_not_keep_the_host_from_stopping() {
    // A stop that blocks its own thread would also block a limit in the runtime.
    within(Duration::from_secs(40), || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build();
        runtime.unwrap().block_on(async {
            let test = Test::start("stuck").await;
            let mut view = test.view();
            view.until("a run", |replica, _| is_ready(replica.state(), 1))
                .await;
            let (state, _) = test.stop().await;
            // Nobody could say how it ended. The next start of the host does.
            assert!(is_ready(&state, 1));
        });
    });
}

/// It has the provider's output pipe.
#[tokio::test]
async fn a_child_of_the_provider_does_not_keep_the_host_from_stopping() {
    let test = Test::start("holder").await;
    let held = timeout(SOON, async {
        while !test.heard().contains(&"holds".to_owned()) {
            sleep(Duration::from_millis(10)).await;
        }
    });
    held.await.expect("the child has started");
    let began = Instant::now();
    let (state, _) = test.stop().await;
    assert!(began.elapsed() < HELD / 2, "{:?}", began.elapsed());
    assert!(has_ended(&state, 1));
}

/// Its adapter needs something that this host does not have.
#[tokio::test]
async fn a_provider_that_calls_back_is_refused() {
    let test = Test::start("callback").await;
    let mut view = test.view();
    view.until("the end", |replica, _| has_ended(replica.state(), 1))
        .await;
    let (state, heard) = test.stop().await;
    let run = state.run.unwrap();
    assert_eq!(run.reason, Some(RunEnd::NotStarted));
    assert!(run.detail.unwrap().contains("calls back"));
    assert_eq!(heard, [""; 0]);
}

/// The host's environment can hold secrets that are not meant for a provider.
/// Part of RIG-PLAT-002.
#[tokio::test]
async fn a_provider_gets_only_the_variables_that_its_adapter_names() {
    let secret = std::env::var_os("CARGO_MANIFEST_DIR");
    assert!(secret.is_some(), "run this with cargo");
    let test = Test::start("environment").await;
    let mut view = test.view();
    view.until("a run", |replica, _| is_ready(replica.state(), 1))
        .await;
    let (_, heard) = test.stop().await;
    assert_eq!(heard, ["start", "CARGO_MANIFEST_DIR false", "PATH true"]);
}

/// The host sees the exit first, and then what a child of the provider still says.
#[cfg(unix)]
#[tokio::test]
async fn output_that_comes_after_the_exit_is_kept() {
    let test = Test::start("leaver").await;
    let mut view = test.view();
    view.until("the end", |replica, _| has_ended(replica.state(), 1))
        .await;
    let (state, _) = test.stop().await;
    assert!(says(&state, "the end"), "{:?}", state.items);
}

#[tokio::test]
async fn the_last_words_of_a_provider_are_kept() {
    let test = Test::start("burst").await;
    let mut view = test.view();
    for run in 1..=5 {
        view.until("its end", |replica, _| has_ended(replica.state(), run))
            .await;
        test.hosted.start_run();
    }
    let (state, _) = test.stop().await;
    let text: String = state.items.iter().map(|item| item.text.as_str()).collect();
    assert!(text.matches("the end").count() >= 5);
    assert!(text.matches('x').count() >= 5 * BURST);
}

/// It never takes the message, and it goes on until it is stopped. RIG-CMD-004.
#[cfg(unix)]
#[tokio::test]
async fn a_message_that_cannot_be_written_never_counts_as_sent() {
    let test = Test::start_as("deaf", "/bin/sh".into()).await;
    let mut view = test.view();
    view.until("a run", |replica, _| is_ready(replica.state(), 1))
        .await;
    let deaf = timeout(SOON, async {
        while test.heard().is_empty() {
            sleep(Duration::from_millis(10)).await;
        }
    });
    deaf.await.expect("it has closed its input");
    view.submit("c1", "hello");
    view.until("the end", |replica, _| {
        let state = replica.state();
        let status = sent(state).first().map(|sent| sent.1);
        assert_ne!(status, Some(DispatchStatus::Sent));
        has_ended(state, 1)
    })
    .await;
    let (state, _) = test.stop().await;
    let unresolved = DispatchStatus::Unresolved;
    assert_eq!(sent(&state), [("hello".to_owned(), unresolved)]);
}

/// The same for an answer: it is neither sent nor was the request closed by it.
/// RIG-CMD-004.
#[cfg(unix)]
#[tokio::test]
async fn an_answer_that_cannot_be_written_stays_unresolved() {
    let root = tempfile::tempdir().unwrap();
    let test = Test::start_in(root, "asks, then deaf", "/bin/sh".into(), |run, record| {
        Bridge::new(run, record)
    })
    .await;
    let mut view = test.view();
    let asked = |state: &State| state.requests.first().and_then(|r| r.decision.clone());
    view.until("the request", |replica, _| {
        !replica.state().requests.is_empty()
    })
    .await;
    let body = support::answer(view.replica.as_ref().unwrap(), "opt_1_1");
    view.commands.send(view.command("c1", body)).unwrap();
    view.until("the end", |replica, _| {
        let status = asked(replica.state()).and_then(|d| Some(d.dispatch?.status));
        assert!(
            !matches!(status, Some(DispatchStatus::Sent | DispatchStatus::Closed)),
            "{status:?}"
        );
        has_ended(replica.state(), 1)
    })
    .await;
    let (state, _) = test.stop().await;
    let status = asked(&state).and_then(|d| Some(d.dispatch?.status));
    assert_eq!(status, Some(DispatchStatus::Unresolved));
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Killed {
    Stopped,
    Dropped,
    AfterABug,
}

/// What zrig says if it has ended something outside the provider's session.
const ENDED_APART: &str =
    "zrig has ended programs that were still running apart from the provider.";

/// A killed provider takes its children with it.
#[tokio::test]
async fn nothing_of_a_killed_provider_goes_on() {
    let mut goes_on = Vec::new();
    for how in [Killed::Stopped, Killed::Dropped, Killed::AfterABug] {
        let test = Test::start("parent").await;
        let beats = |heard: Vec<String>| heard.iter().filter(|line| *line == "beat").count();
        let started = timeout(SOON, async {
            while beats(test.heard()) == 0 {
                sleep(Duration::from_millis(10)).await;
            }
        });
        started.await.expect("the child has started");
        if how == Killed::AfterABug {
            let mut view = test.view();
            view.until("a run", |replica, _| is_ready(replica.state(), 1))
                .await;
            view.submit("c1", BUG);
            view.until("the end", |replica, _| has_ended(replica.state(), 1))
                .await;
            let state = view.replica.as_ref().unwrap().state();
            assert_eq!(state.run.as_ref().unwrap().reason, Some(RunEnd::Lost));
        }
        let Test { root, hosted, .. } = test;
        let _running = match how {
            Killed::Stopped => {
                timeout(SOON, hosted.stop()).await.unwrap().unwrap();
                None
            }
            Killed::Dropped => {
                drop(hosted);
                None
            }
            // The host itself goes on.
            Killed::AfterABug => Some(hosted),
        };
        if !falls_silent(root.path()).await {
            goes_on.push(how);
        }
    }
    assert_eq!(goes_on, []);
}

/// RIG-LIFE-001: a command that has only just started, and that no look has seen, ends too
/// if it is zrig that ends the provider: the host looks once more before it does.
#[cfg(unix)]
#[tokio::test]
async fn what_has_only_just_started_ends_if_zrig_ends_the_provider() {
    let mut goes_on = Vec::new();
    for does in ["unreported parent", "unreported deaf parent"] {
        for how in [Killed::Stopped, Killed::Dropped, Killed::AfterABug] {
            let test = Test::start(does).await;
            let started = timeout(SOON, async {
                while !test.heard().iter().any(|line| line == "beat") {
                    sleep(Duration::from_millis(5)).await;
                }
            });
            started.await.expect("the child has started");
            if how == Killed::AfterABug {
                let mut view = test.view();
                view.until("a run", |replica, _| is_ready(replica.state(), 1))
                    .await;
                view.submit("c1", BUG);
                view.until("the end", |replica, _| has_ended(replica.state(), 1))
                    .await;
            }
            let Test { root, hosted, .. } = test;
            let _running = match how {
                Killed::Stopped => {
                    timeout(SOON, hosted.stop()).await.unwrap().unwrap();
                    None
                }
                Killed::Dropped => {
                    drop(hosted);
                    None
                }
                Killed::AfterABug => Some(hosted),
            };
            if !falls_silent(root.path()).await {
                goes_on.push((does, how));
            }
        }
    }
    assert_eq!(goes_on, []);
}

/// What a provider leaves behind when it exits by itself is stopped too.
#[tokio::test]
async fn nothing_of_a_provider_that_has_exited_goes_on() {
    let mut goes_on = Vec::new();
    for does in ["quitter", "quiet quitter", "hasty quitter"] {
        let test = Test::start(does).await;
        let mut view = test.view();
        view.until("the end", |replica, _| has_ended(replica.state(), 1))
            .await;
        let state = view.replica.as_ref().unwrap().state();
        let ended = state.run.as_ref().unwrap();
        assert_eq!(
            (ended.reason.clone(), ended.exit_code),
            (Some(RunEnd::Exited), Some(0))
        );
        // All that it leaves is in its session, and zrig says nothing of that.
        assert!(
            !format!("{state:?}").contains(ENDED_APART),
            "{does}: {state:?}"
        );
        // The host itself goes on.
        if !falls_silent(test.root.path()).await {
            goes_on.push(does);
        }
        test.stop().await;
    }
    assert_eq!(goes_on, [""; 0]);
}

/// RIG-LIFE-001, RIG-AUTH-003: also what is in a session of its own ends with the provider,
/// whether that has left, was killed from outside, or is stopped by the host. A command that
/// prints nothing has no other way to notice.
#[cfg(unix)]
#[tokio::test]
async fn nothing_that_a_provider_has_started_goes_on_far_away_from_it() {
    let mut goes_on = Vec::new();
    for (does, killed) in [
        ("distant quitter", false),
        ("distant parent", true),
        ("distant parent", false),
        ("server's quitter", false),
        ("server's parent", true),
        ("server's parent", false),
    ] {
        let test = Test::start(does).await;
        let mut view = test.view();
        test.looked().await;
        if killed {
            let provider = timeout(SOON, async {
                loop {
                    let heard = test.heard();
                    let pid = heard.iter().find_map(|line| line.strip_prefix("pid "));
                    if let Some(pid) = pid.and_then(|pid| pid.parse().ok()) {
                        break rustix::process::Pid::from_raw(pid).unwrap();
                    }
                    sleep(Duration::from_millis(5)).await;
                }
            });
            let provider = provider.await.expect("its child has started");
            rustix::process::kill_process(provider, rustix::process::Signal::KILL).unwrap();
        }
        let is_over = killed || does.ends_with("quitter");
        if is_over {
            view.until("the end", |replica, _| has_ended(replica.state(), 1))
                .await;
            // It says nothing of something that may go on.
            let state = view.replica.as_ref().unwrap().state();
            assert!(
                !format!("{state:?}").contains("may still be running"),
                "{does} {killed}: {state:?}"
            );
            // It says what it has ended outside the provider's session, by name. A server
            // has only a group of its own, in that session.
            let said = format!("{ENDED_APART} By name: ");
            assert!(
                format!("{state:?}").contains(&said) == does.starts_with("distant"),
                "{does} {killed}: {state:?}"
            );
            if !falls_silent(test.root.path()).await {
                goes_on.push((does, killed));
            }
            test.stop().await;
        } else {
            let root = test.root.path().to_owned();
            timeout(SOON, async {
                while !test.heard().iter().any(|line| line.starts_with("pid ")) {
                    sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("its child has started");
            let Test {
                hosted, root: kept, ..
            } = test;
            hosted.stop().await.unwrap();
            if !falls_silent(&root).await {
                goes_on.push((does, killed));
            }
            drop(kept);
        }
    }
    assert_eq!(goes_on, []);
}

/// The same if the adapter has a bug, and nobody drives the provider any more.
#[cfg(unix)]
#[tokio::test]
async fn nothing_goes_on_far_away_after_a_bug_in_the_adapter() {
    let test = Test::start("distant parent").await;
    let mut view = test.view();
    test.looked().await;
    let started = async {
        while !test.heard().iter().any(|line| line.starts_with("pid ")) {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, started).await.expect("its child has started");
    view.until("the run", |replica, _| replica.state().run.is_some())
        .await;
    view.submit("bug", BUG);
    view.until("the end", |replica, _| has_ended(replica.state(), 1))
        .await;
    let run = view.replica.as_ref().unwrap().state().run.as_ref();
    assert_eq!(run.unwrap().reason, Some(RunEnd::Lost));
    assert!(falls_silent(test.root.path()).await);
    test.stop().await;
}

/// RIG-LIFE-001, RIG-AUTH-003: the name of the run ends nothing. What has left the
/// provider while it ran, and what zrig never saw hanging on it, goes on, and the session
/// says so, with the program's name.
#[cfg(unix)]
#[tokio::test]
async fn what_has_left_the_provider_goes_on_and_is_named() {
    for does in ["distant grandparent", "unseen quitter"] {
        let test = Test::start(does).await;
        let mut view = test.view();
        let number = |word: &str| {
            let heard = test.heard();
            let number = heard.iter().find_map(|line| line.strip_prefix(word));
            number.and_then(|number| rustix::process::Pid::from_raw(number.parse().ok()?))
        };
        if does != "unseen quitter" {
            test.looked().await;
            let provider = timeout(SOON, async {
                loop {
                    if let Some(provider) = number("pid ") {
                        break provider;
                    }
                    sleep(Duration::from_millis(5)).await;
                }
            });
            let provider = provider.await.expect("it says its number");
            rustix::process::kill_process(provider, rustix::process::Signal::KILL).unwrap();
        }
        view.until("the end", |replica, _| has_ended(replica.state(), 1))
            .await;
        let state = format!("{:?}", view.replica.as_ref().unwrap().state());
        let far = number("far ").unwrap();
        let goes_on = rustix::process::test_kill_process(far).is_ok();
        rustix::process::kill_process(far, rustix::process::Signal::KILL).unwrap();
        assert!(goes_on, "{does}");
        let said = "may still be running. zrig did not end it. By name: ";
        assert!(state.contains(said), "{does}: {state}");
        // The same words are there for whoever asks for a stop.
        let over = test.hosted.runs().over().expect("the run is over");
        assert!(over.left_words.is_some_and(|words| words.contains(said)));
        test.stop().await;
    }
}

/// RIG-LIFE-001, RIG-AUTH-003: somebody works in a terminal of a server that a command
/// still runs. The command ends with the provider, and the server with its terminal stays.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_terminal_that_a_command_has_given_somebody_stays() {
    let test = Test::start("terminal server").await;
    let mut view = test.view();
    test.looked().await;
    let number = |word: &str| {
        let heard = test.heard();
        let number = heard.iter().find_map(|line| line.strip_prefix(word));
        number.and_then(|number| rustix::process::Pid::from_raw(number.parse().ok()?))
    };
    let numbers = timeout(SOON, async {
        loop {
            let all = ["pid ", "command ", "pane "].map(number);
            if let [Some(provider), Some(command), Some(pane)] = all {
                break (provider, command, pane);
            }
            sleep(Duration::from_millis(5)).await;
        }
    });
    let (provider, command, pane) = numbers.await.expect("all have started");
    rustix::process::kill_process(provider, rustix::process::Signal::KILL).unwrap();
    view.until("the end", |replica, _| has_ended(replica.state(), 1))
        .await;
    let state = format!("{:?}", view.replica.as_ref().unwrap().state());
    let beats = || test.heard().iter().filter(|line| *line == "beat").count();
    let before = beats();
    sleep(Duration::from_millis(500)).await;
    let goes_on = beats() > before;
    // One that has ended is still listed until somebody collects it.
    let command_ran_on = std::fs::read_to_string(format!(
        "/proc/{command}/cmdline",
        command = command.as_raw_nonzero()
    ))
    .is_ok_and(|command| !command.is_empty());
    // The terminal's processes end with the shell in it.
    let _ = rustix::process::kill_process_group(pane, rustix::process::Signal::KILL);
    assert!(goes_on, "{state}");
    assert!(!command_ran_on, "{state}");
    assert!(state.contains(ENDED_APART), "{state}");
    let said = "may still be running. zrig did not end it. By name: ";
    assert!(state.contains(said), "{state}");
    test.stop().await;
}

/// What is closing down after its provider has ended by itself gets a moment for that.
#[tokio::test]
async fn what_closes_down_with_its_provider_is_not_cut_off() {
    let test = Test::start("slow quitter").await;
    let mut view = test.view();
    view.until("the end", |replica, _| has_ended(replica.state(), 1))
        .await;
    assert!(test.heard().iter().any(|line| line == "closed down"));
    assert!(!test.leaves_something().await);
    test.stop().await;
}

/// RIG-LIFE-001: what has lost the name of the run is not ended, but the session says that
/// something may go on, if the provider's own sign is there.
#[cfg(unix)]
#[tokio::test]
async fn it_says_so_if_something_without_the_name_of_the_run_goes_on() {
    let test = Test::start("unmarked quitter").await;
    let mut view = test.view();
    view.until("the end", |replica, _| has_ended(replica.state(), 1))
        .await;
    let state = format!("{:?}", view.replica.as_ref().unwrap().state());
    let heard = test.heard();
    let far = heard.iter().find_map(|line| line.strip_prefix("far "));
    let far = rustix::process::Pid::from_raw(far.unwrap().parse().unwrap()).unwrap();
    let goes_on = rustix::process::test_kill_process(far).is_ok();
    rustix::process::kill_process(far, rustix::process::Signal::KILL).unwrap();
    assert!(goes_on);
    assert!(
        state.contains("may still be running. zrig did not end it."),
        "{state}"
    );
    assert!(test.leaves_something().await);
    test.stop().await;
}

/// Not a test of its own. The one below starts it and kills it.
#[cfg(windows)]
#[tokio::test]
#[ignore = "helper process"]
async fn a_host_that_is_killed() {
    let test = Test::start("parent").await;
    println!("\nroot {}", test.root.path().display());
    std::future::pending().await
}

/// Windows ends the provider's job with the host. Elsewhere the provider has to see that
/// its input closes.
#[cfg(windows)]
#[tokio::test]
async fn nothing_of_a_provider_goes_on_after_its_host_was_killed() {
    let mut host = std::process::Command::new(std::env::current_exe().unwrap());
    host.args([
        "--ignored",
        "--exact",
        "--nocapture",
        "a_host_that_is_killed",
    ]);
    let mut host = host.stdout(Stdio::piped()).spawn().unwrap();
    let mut lines = std::io::BufReader::new(host.stdout.take().unwrap()).lines();
    let root = lines.find_map(|line| Some(PathBuf::from(line.unwrap().strip_prefix("root ")?)));
    let root = root.unwrap();
    let beats =
        || std::fs::read_to_string(root.join("heard")).is_ok_and(|all| all.contains("beat"));
    let started = timeout(SOON, async {
        while !beats() {
            sleep(Duration::from_millis(10)).await;
        }
    });
    let started = started.await;
    host.kill().unwrap();
    host.wait().unwrap();
    started.expect("the child has started");
    let is_silent = falls_silent(&root).await;
    // The host could not do it.
    let _ = std::fs::remove_dir_all(&root);
    assert!(is_silent, "the child goes on");
}

/// Whether the child that beats has stopped, or does so soon.
async fn falls_silent(root: &Path) -> bool {
    let count = || {
        let heard = std::fs::read_to_string(root.join("heard")).unwrap();
        heard.lines().filter(|line| *line == "beat").count()
    };
    let quiet = timeout(SOON, async {
        loop {
            let before = count();
            sleep(Duration::from_millis(300)).await;
            if count() == before {
                break;
            }
        }
    });
    quiet.await.is_ok()
}
