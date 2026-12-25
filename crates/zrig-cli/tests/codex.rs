//! RIG-CMD-003, RIG-AUTH-003, RIG-PLAT-002: the real host, the Codex adapter and an
//! installed Codex, with a local server in the place of the model. No account, key or
//! model call, and a `CODEX_HOME` of its own.

#[path = "../../zrig-host/tests/support/programs.rs"]
mod programs;
#[path = "../../zrig-host/tests/support/running.rs"]
#[allow(dead_code)]
mod running;
#[path = "../../zrig-provider-codex/tests/support/stand_in.rs"]
#[allow(dead_code)]
mod stand_in;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use running::Remote;
use serde_json::{Value, json};
use zrig_client::connect::Target;
use zrig_core::Replica;
use zrig_proto::*;
use zrig_provider_codex::{TESTED_HOSTS, TESTED_VERSION};

pub fn actor(name: &str) -> ActorId {
    ActorId::new(name).unwrap()
}

pub fn submit(text: &str) -> CommandBody {
    CommandBody::Submit(Submit { text: text.into() })
}

pub fn made_from(replica: &Replica, actor: &ActorId, id: &str, body: CommandBody) -> Command {
    let mut actors = replica.state().actors.iter();
    let fence = actors.find(|known| known.id == *actor).unwrap();
    Command {
        schema: SCHEMA,
        session: replica.session().clone(),
        incarnation: replica.cursor().unwrap().incarnation.clone(),
        fence: fence.fence.clone(),
        id: CommandId::new(id).unwrap(),
        body,
    }
}

const HELLO: &str = "say hello";
const EDIT: &str = "write the file";
const WAIT: &str = "think for long";
const AGAIN: &str = "what did I ask before";
const LIST: &str = "list the files";
const KEYS: &str = "look for keys";
const SECRET: &str = "a-secret-that-is-made-up";
const LISTED: &str = "a-name-that-nobody-told-the-model.txt";
const AWAY: &str = "think while I am away";
const QUIET: &str = "run something that prints nothing";

/// In the place of the model. It holds back its answer to a prompt that starts with
/// "think" until the test lets it go.
struct Model {
    /// What Codex told it with each call: the prompts so far.
    heard: Arc<Mutex<Vec<Vec<String>>>>,
    let_go: Sender<()>,
    port: u16,
}

fn prompts(request: &Value) -> Vec<String> {
    let known = [HELLO, EDIT, WAIT, AGAIN, AWAY, LIST, KEYS, QUIET];
    let items = request["input"].as_array().map_or(&[][..], Vec::as_slice);
    let texts = items
        .iter()
        .filter(|item| item["type"] == "message" && item["role"] == "user")
        .filter_map(|item| item["content"].as_array())
        .flatten()
        .filter_map(|part| part["text"].as_str());
    // Codex adds messages of its own as the user.
    texts
        .filter(|text| known.contains(text))
        .map(str::to_owned)
        .collect()
}

impl Model {
    fn start() -> Self {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let (let_go, wait) = channel();
        let (log, wait) = (Arc::clone(&heard), Mutex::new(wait));
        let answer = move |request: &Value| {
            let prompts = prompts(request);
            let count = {
                let mut log = log.lock().unwrap();
                log.push(prompts.clone());
                log.len()
            };
            vec![answer(&prompts, request, count, &wait)]
        };
        let port = stand_in::serve(answer).unwrap();
        Self {
            heard,
            let_go,
            port,
        }
    }
}

impl Model {
    /// Waits for a call with exactly these prompts.
    async fn hears(&self, prompts: &[&str]) {
        let until = Instant::now() + Duration::from_secs(10);
        while !self.heard.lock().unwrap().iter().any(|it| it == prompts) {
            assert!(Instant::now() < until, "Codex never asked for {prompts:?}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

fn answer(prompts: &[String], request: &Value, count: usize, wait: &Mutex<Receiver<()>>) -> Value {
    // A real model gives every message its own ID.
    let say = |text: &str| {
        let mut message = stand_in::text(text);
        message["id"] = format!("msg_{count}").into();
        message
    };
    let last = request["input"].as_array().and_then(|items| items.last());
    let told = last.is_some_and(|item| {
        let kind = item["type"].as_str();
        kind.is_some_and(|kind| kind.ends_with("_output"))
    });
    match prompts.last().map(String::as_str) {
        Some(EDIT) if !told => json!({
            "type": "custom_tool_call", "call_id": "edit", "name": "apply_patch",
            "input": "*** Begin Patch\n*** Add File: hello.txt\n+hi\n*** End Patch\n",
        }),
        Some(EDIT) => say("the file is there"),
        Some(LIST) if !told => stand_in::command("list", "ls"),
        // The last one is zrig's own, through a link to where this test keeps it.
        Some(KEYS) if !told => stand_in::command(
            "keys",
            "cat ~/plain.txt; cat ~/.ssh/made-up ~/.aws/made-up; \
             cat ~/state/zrig/sessions/*/session.json",
        ),
        Some(KEYS) => {
            let said = last.map(|item| item["output"].to_string());
            let said = said.unwrap_or_default();
            // Another file has to be there, or the command has shown nothing.
            let words = [LISTED, SECRET, "reads_and_edits"].map(|words| said.contains(words));
            say(&format!("plain, key, zrig: {words:?}"))
        }
        // Only from what the command has said.
        Some(LIST) if last.is_some_and(|item| item["output"].to_string().contains(LISTED)) => {
            say("I see the file")
        }
        Some(LIST) => say("I was not allowed to"),
        Some(QUIET) if !told => stand_in::command("quiet", "./quiet"),
        Some(QUIET) => say("it has ended"),
        Some(HELLO) => say("hello from the model"),
        Some(AGAIN) => say("I know it"),
        Some(WAIT | AWAY) => {
            // An interrupted call is let go only so that its thread ends.
            let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(30));
            say("I have thought")
        }
        other => panic!("Codex asked for {other:?}"),
    }
}

/// Folders of its own, whose hosts have ended when this is dropped.
struct Place {
    root: PathBuf,
    /// Its path is short, because that of a Unix socket is limited.
    state: tempfile::TempDir,
}

impl Place {
    fn new(name: &str, model: &Model) -> Self {
        let name = format!("codex-{name}-{}", std::process::id());
        // Not in a temporary directory: Codex lets commands write there anyway.
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(root.join("codex")).unwrap();
        let mut config = stand_in::config(model.port);
        if cfg!(windows) {
            // Without a choice, Codex can only read there, and no session opens.
            config += "\n[windows]\nsandbox = \"unelevated\"\n";
        }
        fs::write(root.join("codex/config.toml"), config).unwrap();
        let state = tempfile::tempdir().unwrap();
        Self { root, state }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.root.join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// The connection that a phone makes.
    fn phone(&self, folder: &Path) -> Remote {
        let about = fs::read(self.session(folder).join("phone.json")).unwrap();
        let about: Value = serde_json::from_slice(&about).unwrap();
        let of = |name: &str| about[name].clone();
        let target = Target::Loopback {
            port: serde_json::from_value(of("port")).unwrap(),
            device: serde_json::from_value(of("device_id")).unwrap(),
            key: serde_json::from_value(of("key")).unwrap(),
        };
        Remote::attach(target, serde_json::from_value(of("session")).unwrap())
    }

    /// What it says on standard error.
    /// What `zrig` shows of a stopped session, without any other option.
    fn read(&self, folder: &Path) -> String {
        let mut zrig = Process::new(env!("CARGO_BIN_EXE_zrig"));
        zrig.current_dir(folder)
            .env("CODEX_HOME", self.root.join("codex"))
            .env("XDG_STATE_HOME", self.state.path())
            .env("LOCALAPPDATA", self.state.path());
        let done = zrig.output().unwrap();
        assert!(done.status.success(), "{done:?}");
        String::from_utf8(done.stdout).unwrap()
    }

    fn zrig(&self, folder: &Path, arguments: &[&str]) -> String {
        // A file, because on Windows a host holds the pipes of the command that started it.
        let said = self.root.join("said");
        // What a new session gets at a terminal. A script has to name it.
        let is_new = arguments
            .iter()
            .any(|it| ["--provider", "new"].contains(it))
            && !arguments.contains(&"--mode");
        let reads = is_new && reads_here();
        let mut view = Process::new(env!("CARGO_BIN_EXE_zrig"))
            .args(arguments)
            .args(["--mode", "reads_and_edits"].iter().filter(|_| reads))
            // There is no terminal here to press Enter in.
            .args(
                arguments
                    .first()
                    .is_some_and(|it| it.starts_with("--") || *it == "new")
                    .then_some("--yes"),
            )
            .current_dir(folder)
            .env("CODEX_HOME", self.root.join("codex"))
            // zrig looks for a person's keys there. Never in a real one.
            .envs(cfg!(unix).then(|| ("HOME", self.folder("home"))))
            .env("XDG_CONFIG_HOME", self.root.join("home/.config"))
            .env("GH_CONFIG_DIR", self.root.join("home/.config/gh"))
            .env("CLAUDE_CONFIG_DIR", self.root.join("home/.claude"))
            .env("XDG_STATE_HOME", self.state.path())
            .env("LOCALAPPDATA", self.state.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(fs::File::create(&said).unwrap())
            .spawn()
            .unwrap();
        // The view leaves, and the host goes on.
        let _ = view.stdin.take().unwrap().write_all(b"detach\n");
        let ended = view.wait();
        let said = fs::read_to_string(said).unwrap();
        assert!(ended.unwrap().success(), "zrig {arguments:?}: {said}");
        said
    }

    /// The process numbers of the host and of Codex.
    #[cfg(unix)]
    fn host_and_codex(&self) -> (i32, i32) {
        // The program itself, not the script that npm puts before it.
        let all = processes();
        let place_of = self.state.path().display().to_string();
        let host = all
            .iter()
            .find(|it| it.2.contains("--serve") && it.2.contains(&place_of));
        let host = host.expect("the host runs").0;
        let mut codex = host;
        while let Some(next) = all
            .iter()
            .find(|it| it.1 == codex && it.2.contains("app-server"))
        {
            codex = next.0;
        }
        assert_ne!(codex, host, "Codex runs");
        (host, codex)
    }

    /// What `zrig` prints for a command that shows no view.
    #[cfg(unix)]
    fn zrig_prints(&self, folder: &Path, arguments: &[&str]) -> String {
        let output = Process::new(env!("CARGO_BIN_EXE_zrig"))
            .args(arguments)
            .current_dir(folder)
            .env("CODEX_HOME", self.root.join("codex"))
            .env("XDG_STATE_HOME", self.state.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "zrig {arguments:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Where the session of `folder` is kept.
    fn session(&self, folder: &Path) -> PathBuf {
        let folder = folder.canonicalize().unwrap();
        let all = fs::read_dir(self.state.path().join("zrig/sessions")).unwrap();
        let mut all = all.map(|entry| entry.unwrap().path());
        let its = all.find(|directory| {
            let about = fs::read(directory.join("session.json"));
            about.is_ok_and(|about| {
                let about: Value = serde_json::from_slice(&about).unwrap();
                let its = Path::new(about["folder"].as_str().unwrap());
                // Windows has two ways to write a whole path.
                its.canonicalize().unwrap() == folder
            })
        });
        its.expect("the folder has a session")
    }

    fn target(&self, folder: &Path) -> Target {
        Target::local(&self.session(folder)).unwrap()
    }

    fn attach(&self, folder: &Path) -> Remote {
        let target = self.target(folder);
        let Target::Directory { session, .. } = &target else {
            unreachable!("a directory names a directory target");
        };
        let session = session.clone();
        Remote::attach(target, session)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let sessions = fs::read_dir(self.state.path().join("zrig/sessions"));
        for entry in sessions.into_iter().flatten().flatten() {
            let Ok(about) = fs::read(entry.path().join("session.json")) else {
                continue;
            };
            let about: Value = serde_json::from_slice(&about).unwrap();
            let _ = Process::new(env!("CARGO_BIN_EXE_zrig"))
                .arg("stop")
                .arg(about["folder"].as_str().unwrap())
                .env("XDG_STATE_HOME", self.state.path())
                .env("LOCALAPPDATA", self.state.path())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn shows(replica: &Replica, text: &str) -> bool {
    let mut items = replica.state().items.iter();
    items.any(|item| {
        item.kind == ItemKind::AgentMessage && item.text == text && item.outcome.is_some()
    })
}

/// Whether the session itself says that Codex reads by itself.
fn says_it_reads(replica: &Replica) -> bool {
    let mut items = replica.state().items.iter();
    items.any(|item| {
        item.kind == ItemKind::Notice && item.text.contains("Codex reads files and pictures")
    })
}

fn ended(replica: &Replica, turns: usize) -> Option<&TurnOutcome> {
    let all = &replica.state().turns;
    all.last().filter(|_| all.len() == turns)?.outcome.as_ref()
}

/// RIG-AUTH-003: where the check of the sandbox doesn't pass, the session says how to go on,
/// and that works. `inherit = "none"` leaves commands without `PATH`, and then Codex's sandbox
/// doesn't start on an Ubuntu that keeps namespaces to the programs it names.
#[tokio::test]
#[ignore = "needs codex installed"]
async fn rig_auth_003_a_session_that_fails_the_sandbox_check_says_how_to_go_on() {
    check_version();
    let model = Model::start();
    let place = Place::new("no-path", &model);
    let config = place.root.join("codex/config.toml");
    let own = fs::read_to_string(&config).unwrap();
    let rule = "\n[shell_environment_policy]\ninherit = \"none\"\n";
    fs::write(&config, own + rule).unwrap();
    let project = place.folder("app");
    place.zrig(&project, &["--provider", "codex"]);
    let mut view = place.attach(&project);
    view.until("ready or ended", |view, _| {
        let run = view.state().run.as_ref().map(|run| run.status);
        matches!(run, Some(RunStatus::Ready | RunStatus::Ended))
    })
    .await;
    let replica = view.replica.as_ref().unwrap();
    let ended = replica.state().run.as_ref().unwrap().status == RunStatus::Ended;
    let restricted = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";
    let restricted = fs::read_to_string(restricted).is_ok_and(|value| value.trim() == "1");
    assert_eq!(ended, restricted && reads_here(), "{:?}", replica.state());
    if !ended {
        return;
    }
    let mut items = replica.state().items.iter();
    let says = "After `zrig stop`, `zrig --mode edits` starts without it.";
    assert!(
        items.any(|item| item.kind == ItemKind::Notice && item.text.contains(says)),
        "{:?}",
        replica.state()
    );
    drop(view);
    place.zrig(&project, &["stop"]);
    place.zrig(&project, &["--mode", "edits"]);
    until_ready(&mut place.attach(&project)).await;
}

/// Whether Codex can read by itself here. The tests of the adapter say where that is true.
fn reads_here() -> bool {
    use zrig_provider::Provider;
    zrig_provider_codex::Codex::default().can_run(zrig_provider::ApprovalPosture::AskToEdit)
}

fn check_version() {
    let version = Process::new("codex").arg("--version").output();
    let version = String::from_utf8(version.expect("codex on PATH").stdout).unwrap();
    assert_eq!(version.trim(), format!("codex-cli {TESTED_VERSION}"));
}

async fn until_ready(view: &mut Remote) {
    view.until("Codex is ready", |view, _| {
        let run = view.state().run.as_ref();
        run.is_some_and(|run| run.status == RunStatus::Ready)
    })
    .await;
}

fn answer_with(view: &Remote, id: &str, effect: Effect) {
    let request = view.replica.as_ref().unwrap().state().requests[0].clone();
    let Ask::Approval { options, .. } = &request.ask else {
        panic!("{:?}", request.ask);
    };
    let mut options = options.iter();
    let option = options.find(|o| o.effect == effect && o.scope == Scope::Once);
    let decide = Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer: Answer::Option {
            option: option.expect("there is such an answer").id.clone(),
        },
    };
    let answer = view.command(id, CommandBody::Decide(decide));
    view.commands.send(answer).unwrap();
}

fn asks(replica: &Replica) -> bool {
    let last = replica.state().requests.last();
    last.is_some_and(|request| request.status == RequestStatus::Pending)
}

/// RIG-SES-003. Both folders have the same name, both sessions the same provider, and
/// both ask the same at the same time. One is worked on from here, the other by a phone.
#[tokio::test]
#[ignore = "needs codex installed"]
async fn two_projects_of_one_name_are_never_mixed_up() {
    check_version();
    if !TESTED_HOSTS.contains(&zrig_provider::current_host().as_str()) {
        eprintln!("left out: Codex's requests can only be allowed on {TESTED_HOSTS:?}");
        return;
    }
    let model = Model::start();
    let place = Place::new("two", &model);
    let folders = ["one/app", "two/app"].map(|name| place.folder(name));
    place.zrig(&folders[0], &["--provider", "codex"]);
    place.zrig(&folders[1], &["--provider", "codex", "--phone"]);
    let written = |at: usize| folders[at].join("hello.txt").exists();
    assert!(!place.session(&folders[0]).join("phone.json").exists());
    let mut views = [place.attach(&folders[0]), place.phone(&folders[1])];

    for (view, text) in views.iter_mut().zip([HELLO, AGAIN]) {
        until_ready(view).await;
        view.submit("first", text);
    }
    for (view, text) in views.iter_mut().zip(["hello from the model", "I know it"]) {
        view.until("its answer", |view, _| answered(view, 1, text))
            .await;
    }

    for view in &mut views {
        view.submit("edit", EDIT);
        view.until("the question", |view, _| asks(view)).await;
    }
    answer_with(&views[1], "allow", Effect::Allow);
    let done = |view: &Replica, _: &[CommandResult]| answered(view, 2, "the file is there");
    views[1].until("the end of the edit", done).await;
    assert_eq!([written(0), written(1)], [false, true]);
    let mut again = place.attach(&folders[0]);
    again.until("its question", |view, _| asks(view)).await;
    answer_with(&views[0], "deny", Effect::Deny);
    views[0]
        .until("the end of its turn", |view, _| ended(view, 2).is_some())
        .await;
    assert_eq!([written(0), written(1)], [false, true]);

    // Each is stopped once while the other one works.
    for stopped in [0, 1] {
        let turns = 3 + stopped;
        for view in &mut views {
            view.submit(&format!("wait-{turns}"), WAIT);
            view.until("the turn", |view, _| {
                view.state().turns.len() == turns && ended(view, turns).is_none()
            })
            .await;
        }
        // Otherwise the stop can be there first, and the call is never made.
        model.hears(&[HELLO, EDIT, WAIT, WAIT][..turns]).await;
        model.hears(&[AGAIN, EDIT, WAIT, WAIT][..turns]).await;
        let state = views[stopped].replica.as_ref().unwrap().state();
        let turn = state.turns[turns - 1].id.clone();
        let stop = CommandBody::Interrupt(Interrupt { turn });
        let stop = views[stopped].command(&format!("stop-{turns}"), stop);
        views[stopped].commands.send(stop).unwrap();
        views[stopped]
            .until("its interruption", |view, _| {
                ended(view, turns) == Some(&TurnOutcome::Interrupted)
            })
            .await;
        let other = &mut views[1 - stopped];
        assert_eq!(ended(other.replica.as_ref().unwrap(), turns), None);
        for _ in 0..2 {
            model.let_go.send(()).unwrap();
        }
        other
            .until("the end of the other turn", |view, _| {
                ended(view, turns) == Some(&TurnOutcome::Completed)
            })
            .await;
    }

    // Neither Codex has heard anything of the other project.
    let heard = model.heard.lock().unwrap().clone();
    let mixed = |it: &&Vec<String>| it.contains(&HELLO.into()) == it.contains(&AGAIN.into());
    assert_eq!(heard.iter().find(mixed), None);
}

/// An answer is complete shortly before its turn is, and until then the session takes no
/// new message.
fn answered(replica: &Replica, turns: usize, text: &str) -> bool {
    shows(replica, text) && ended(replica, turns).is_some()
}

/// RIG-AUTH-003. In a new session Codex reads by itself, and nobody is asked. zrig starts it
/// like that only where its adapter says so.
#[tokio::test]
#[ignore = "needs codex installed"]
async fn codex_reads_by_itself_in_a_new_session() {
    check_version();
    let model = Model::start();
    let place = Place::new("reads", &model);
    let project = place.state.path().join("plain");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(LISTED), "").unwrap();
    place.zrig(&project, &["--provider", "codex"]);
    let reads = reads_here();
    let about = fs::read_to_string(place.session(&project).join("session.json")).unwrap();
    assert_eq!(
        about.contains("\"mode\":\"reads_and_edits\""),
        reads,
        "{about}"
    );
    // This view comes after the start, and has not seen what `zrig` said before it.
    let mut view = place.attach(&project);
    until_ready(&mut view).await;
    view.submit("list", LIST);
    if !reads {
        view.until("the answer after the refusal", |view, _| {
            answered(view, 1, "I was not allowed to")
        })
        .await;
        assert!(!says_it_reads(view.replica.as_ref().unwrap()));
        return;
    }
    view.until("what the command has said", |view, _| {
        answered(view, 1, "I see the file")
    })
    .await;
    let replica = view.replica.as_ref().unwrap();
    assert!(says_it_reads(replica), "{:?}", replica.state().items);
    let mut last = place.attach(&project);
    last.until("the notice", |view, _| says_it_reads(view))
        .await;
    let state = replica.state();
    assert!(state.requests.is_empty(), "{:?}", state.requests);
    let mut items = state.items.iter();
    let command = items.find(|item| item.kind == ItemKind::Tool).unwrap();
    assert_eq!(command.outcome, Some(ItemOutcome::Completed));
}

/// RIG-AUTH-003. Where Codex reads by itself, it is kept out of zrig's own files, which hold
/// the other sessions and the key of a phone, and out of places for keys. Other files can be
/// read, also outside the project.
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs codex installed"]
async fn codex_can_not_read_keys_or_the_files_of_zrig() {
    check_version();
    if !reads_here() {
        return;
    }
    let model = Model::start();
    let place = Place::new("keys", &model);
    let home = place.folder("home");
    fs::create_dir(home.join(".ssh")).unwrap();
    fs::write(home.join(".ssh/made-up"), SECRET).unwrap();
    fs::write(home.join("plain.txt"), LISTED).unwrap();
    std::os::unix::fs::symlink(place.state.path(), home.join("state")).unwrap();
    let project = place.folder("app");
    // It is Codex itself, and says which process that is.
    let program = place.root.join("says");
    let words = "#!/bin/sh\necho $$ > \"$0.pid\"\nexec codex \"$@\"\n";
    programs::script(&program, words, 0o700);
    let program = program.to_str().unwrap();
    place.zrig(&project, &["--provider", "codex", "--program", program]);
    let mut view = place.attach(&project);
    until_ready(&mut view).await;
    view.submit("keys", KEYS);
    let closed = "plain, key, zrig: [true, false, false]";
    view.until("what the command has said", |view, _| {
        answered(view, 1, closed)
    })
    .await;

    // The same host starts Codex again, and by now the key is somewhere else.
    let host = place.session(&project).with_added_extension("host");
    let pid = fs::read_to_string(format!("{program}.pid")).unwrap();
    let pid = rustix::process::Pid::from_raw(pid.trim().parse().unwrap()).unwrap();
    rustix::process::kill_process(pid, rustix::process::Signal::KILL).unwrap();
    view.until("the end of Codex", |view, _| {
        let run = view.state().run.as_ref();
        run.is_some_and(|run| run.status == RunStatus::Ended)
    })
    .await;
    // The host tells zrig a little later than the views.
    let until = Instant::now() + Duration::from_secs(20);
    while !fs::read_to_string(&host).is_ok_and(|host| host.contains("\"run\":1,\"how\"")) {
        assert!(Instant::now() < until, "the host has not noted the end");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    fs::rename(home.join(".ssh"), home.join(".aws")).unwrap();
    place.zrig(&project, &["--provider", "codex"]);
    view.until("the second run", |view, _| {
        let run = view.state().run.as_ref();
        run.is_some_and(|run| run.id == 2 && run.status == RunStatus::Ready)
    })
    .await;
    view.submit("again", KEYS);
    view.until("what the command has said now", |view, _| {
        answered(view, 2, closed)
    })
    .await;
}

/// RIG-AUTH-003. In the older mode Codex asks before any command, also one that only reads.
/// zrig refuses, and the turn goes on. The folder is in no Git repository.
#[tokio::test]
#[ignore = "needs codex installed"]
async fn a_refused_command_does_not_end_the_turn() {
    check_version();
    let model = Model::start();
    let place = Place::new("list", &model);
    let project = place.state.path().join("plain");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(LISTED), "").unwrap();
    place.zrig(&project, &["--provider", "codex", "--mode", "edits"]);
    let mut view = place.attach(&project);
    until_ready(&mut view).await;
    view.submit("list", LIST);
    view.until("the answer after the refusal", |view, _| {
        answered(view, 1, "I was not allowed to")
    })
    .await;
    let state = view.replica.as_ref().unwrap().state();
    assert_eq!(
        ended(view.replica.as_ref().unwrap(), 1),
        Some(&TurnOutcome::Completed)
    );
    assert!(!says_it_reads(view.replica.as_ref().unwrap()));
    let request = &state.requests[0];
    assert_eq!(request.status, RequestStatus::Withdrawn);
    assert_eq!(request.reason, Some(WithdrawReason::ExpandsAccess));
    let mut items = state.items.iter();
    let command = items.find(|item| item.kind == ItemKind::Tool).unwrap();
    assert_eq!(command.outcome, Some(ItemOutcome::NotRun));
}

/// RIG-SES-001. A real Codex that is stopped while it asks leaves a request behind, and
/// `zrig new` says so.
#[tokio::test]
#[ignore = "needs codex installed"]
async fn starting_over_names_a_request_that_nobody_answered() {
    check_version();
    if !TESTED_HOSTS.contains(&zrig_provider::current_host().as_str()) {
        eprintln!("left out: Codex's requests can only be allowed on {TESTED_HOSTS:?}");
        return;
    }
    let model = Model::start();
    let place = Place::new("new", &model);
    let project = place.folder("app");
    let new = ["new", "--provider", "codex"];
    let said = place.zrig(&project, &new);
    assert!(!said.contains("no answer"), "{said}");
    let mut view = place.attach(&project);
    until_ready(&mut view).await;
    view.submit("edit", EDIT);
    view.until("the question", |view, _| asks(view)).await;
    view.leave();
    place.zrig(&project, &["stop"]);
    let said = place.read(&project);
    for words in [
        "zrig wasn't running this session when this was read",
        "write the file",
        "This request got no answer before the session stopped.",
    ] {
        assert!(said.contains(words), "no {words:?} in: {said}");
    }
    let said = place.zrig(&project, &new);
    assert!(
        said.contains("in session 1, a request got no answer"),
        "{said}"
    );
    assert!(said.contains("will be session 2"), "{said}");
    // The next one is not told of it again, and nothing was written.
    place.zrig(&project, &["stop"]);
    let said = place.zrig(&project, &new);
    assert!(!said.contains("no answer"), "{said}");
    assert!(!project.join("hello.txt").exists());
}

/// The whole of a task: send, read, approve an edit, interrupt, go on, leave and return.
#[tokio::test]
#[ignore = "needs codex installed"]
async fn a_person_works_with_codex_through_the_host() {
    check_version();

    let model = Model::start();
    let place = Place::new("task", &model);
    let project = place.folder("the person's größtes projekt");
    place.zrig(&project, &["--provider", "codex"]);
    let mut view = place.attach(&project);
    until_ready(&mut view).await;

    view.submit("hello", HELLO);
    view.until("its answer", |view, _| {
        answered(view, 1, "hello from the model")
    })
    .await;

    view.submit("edit", EDIT);
    if TESTED_HOSTS.contains(&zrig_provider::current_host().as_str()) {
        view.until("the question about the file", |view, _| {
            let requests = &view.state().requests;
            requests
                .last()
                .is_some_and(|r| r.status == RequestStatus::Pending)
        })
        .await;
        let file = project.join("hello.txt");
        assert!(!file.exists(), "nobody has allowed it yet");
        let request = view.replica.as_ref().unwrap().state().requests[0].clone();
        let Ask::Approval {
            operation: Operation::FileChange { changes },
            options,
            ..
        } = &request.ask
        else {
            panic!("{:?}", request.ask);
        };
        // The folder reached Codex as it is, and what is shown is where it writes.
        assert_eq!(changes.len(), 1);
        assert_eq!(Path::new(&changes[0].path), file);
        let once = options
            .iter()
            .find(|o| o.effect == Effect::Allow && o.scope == Scope::Once);
        let decide = Decide {
            request: request.id.clone(),
            revision: request.revision,
            digest: request.digest.clone(),
            answer: Answer::Option {
                option: once.expect("it can be allowed").id.clone(),
            },
        };
        let allow = view.command("allow", CommandBody::Decide(decide));
        view.commands.send(allow).unwrap();
        view.until("the end of the edit", |view, _| {
            answered(view, 2, "the file is there")
        })
        .await;
        assert_eq!(fs::read_to_string(&file).unwrap(), "hi\n");
    } else {
        // Nobody has checked here what a request may do, so nothing can be allowed.
        view.until("the refusal", |view, _| {
            answered(view, 2, "the file is there")
        })
        .await;
        assert!(!project.join("hello.txt").exists());
    }

    if TESTED_HOSTS.contains(&zrig_provider::current_host().as_str()) {
        view.submit("wait", WAIT);
        view.until("the third turn", |view, _| {
            view.state().turns.len() == 3 && ended(view, 3).is_none()
        })
        .await;
        model.hears(&[HELLO, EDIT, WAIT]).await;
        let turn = view.replica.as_ref().unwrap().state().turns[2].id.clone();
        let stop = view.command("stop", CommandBody::Interrupt(Interrupt { turn }));
        view.commands.send(stop).unwrap();
        view.until("its interruption", |view, _| {
            ended(view, 3) == Some(&TurnOutcome::Interrupted)
        })
        .await;
        model.let_go.send(()).unwrap();
        view.submit("again", AGAIN);
        view.until("the next answer", |view, _| answered(view, 4, "I know it"))
            .await;
        // Codex still knows what came before.
        let heard = model.heard.lock().unwrap().last().unwrap().clone();
        assert_eq!(heard, [HELLO, EDIT, WAIT, AGAIN]);
    }

    let turns = view.replica.as_ref().unwrap().state().turns.len() + 1;
    view.submit("away", AWAY);
    view.until("the last turn", |view, _| {
        view.state().turns.len() == turns && ended(view, turns).is_none()
    })
    .await;
    let had = view.leave();
    model.let_go.send(()).unwrap();
    let mut view = Remote::resume(place.target(&project), had);
    view.until("what came while nobody looked", |view, _| {
        shows(view, "I have thought") && ended(view, turns) == Some(&TurnOutcome::Completed)
    })
    .await;
}

/// Every process: its ID, its parent's, and its command with the environment behind it.
#[cfg(unix)]
fn processes() -> Vec<(i32, i32, String)> {
    // Each system has its own way to ask for all of that.
    let all = if cfg!(target_os = "macos") {
        "-AEww"
    } else {
        "axeww"
    };
    let listed = Process::new("ps")
        .args([all, "-o", "pid=,ppid=,command="])
        .output();
    let listed = listed.unwrap();
    assert!(listed.status.success());
    let listed = String::from_utf8_lossy(&listed.stdout);
    let mut all = Vec::new();
    for line in listed.lines() {
        let mut words = line.split_ascii_whitespace();
        let mut id = || words.next().unwrap().parse().unwrap();
        let ids = (id(), id());
        all.push((ids.0, ids.1, line.to_owned()));
    }
    all
}

#[cfg(unix)]
fn end(process: i32) {
    let id = rustix::process::Pid::from_raw(process).unwrap();
    rustix::process::kill_process(id, rustix::process::Signal::KILL).unwrap();
}

/// Longer than the host lets pass between two looks while a turn runs.
#[cfg(unix)]
const SEEN: Duration = Duration::from_secs(2);

/// Kills Codex while it runs a command that prints nothing, `after` the command has started.
/// Returns whether the command got to its end, and whether the session says that something
/// may go on.
#[cfg(unix)]
async fn codex_is_killed(name: &str, config: &str, after: Duration) -> (bool, bool) {
    let model = Model::start();
    let place = Place::new(&format!("quiet-{name}"), &model);
    let home = place.root.join("codex");
    let mut all = fs::read_to_string(home.join("config.toml")).unwrap();
    all += config;
    fs::write(home.join("config.toml"), all).unwrap();
    fs::create_dir_all(home.join("rules")).unwrap();
    let rule = "prefix_rule(pattern=[\"./quiet\"], decision=\"allow\")\n";
    fs::write(home.join("rules/default.rules"), rule).unwrap();
    let project = place.folder("app");
    let quiet = project.join("quiet");
    // What ends it has to reach what the command's shell has started, too.
    let text = "#!/bin/sh\n/usr/bin/touch early\n/bin/sh -c '/bin/sleep 10; /usr/bin/touch late'\n";
    programs::script(&quiet, text, 0o755);

    place.zrig(&project, &["--provider", "codex", "--mode", "edits"]);
    let mut view = place.attach(&project);
    until_ready(&mut view).await;
    view.submit("quiet", QUIET);
    let until = Instant::now() + Duration::from_secs(20);
    while !project.join("early").exists() {
        assert!(Instant::now() < until, "the command never started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let started = Instant::now();
    tokio::time::sleep(after).await;
    let (_, codex) = place.host_and_codex();
    end(codex);
    view.until("the end of the run", |view, _| {
        let run = view.state().run.as_ref();
        run.is_some_and(|run| run.status == RunStatus::Ended)
    })
    .await;
    let state = format!("{:?}", view.replica.as_ref().unwrap().state());
    let left = Duration::from_secs(12).saturating_sub(started.elapsed());
    tokio::time::sleep(left).await;
    let says_so = state.contains("may still be running");
    (project.join("late").exists(), says_so)
}

/// RIG-LIFE-001, RIG-AUTH-003: if Codex itself is killed, the command that it was running
/// ends too, whatever the person's settings give to commands. On a Mac it goes on unless the
/// host ends it. The host finds it by where it hangs, and not by its environment.
///
/// It can end only what it has seen there. A command that has only just started may go on,
/// and then the session says so.
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs codex installed"]
async fn no_command_goes_on_after_codex_was_killed() {
    check_version();
    let policy = |rule| format!("\n[shell_environment_policy]\n{rule}\n");
    let [core, none, only] = [
        "inherit = \"core\"",
        "inherit = \"none\"",
        "include_only = [\"PATH\"]",
    ]
    .map(policy);
    let (plain, core, none, only, at_once, at_once_only) = tokio::join!(
        codex_is_killed("plain", "", SEEN),
        codex_is_killed("core", &core, SEEN),
        codex_is_killed("none", &none, SEEN),
        codex_is_killed("only", &only, SEEN),
        codex_is_killed("at-once", "", Duration::ZERO),
        codex_is_killed("at-once-only", &only, Duration::ZERO),
    );
    println!("got to its end, and said so: {plain:?} {core:?} {none:?} {only:?}");
    println!("killed at once: {at_once:?} {at_once_only:?}");
    assert_eq!([plain, core, none, only], [(false, false); 4]);
    // It never goes on without a word.
    for (got_to_its_end, says_so) in [at_once, at_once_only] {
        assert!(!got_to_its_end || says_so);
    }
}

/// RIG-LIFE-001, RIG-AUTH-003: a server that a command has started goes on after the
/// command has ended, also after a stop. `zrig stop` says so and names it.
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs codex installed"]
async fn zrig_stop_says_what_it_has_left() {
    check_version();
    let model = Model::start();
    let place = Place::new("left", &model);
    let home = place.root.join("codex");
    fs::create_dir_all(home.join("rules")).unwrap();
    let rule = "prefix_rule(pattern=[\"./quiet\"], decision=\"allow\")\n";
    fs::write(home.join("rules/default.rules"), rule).unwrap();
    let project = place.folder("app");
    let quiet = project.join("quiet");
    // With `set -m` it has a group of its own, so Codex doesn't end it with the command.
    let server = "#!/bin/bash\nset -m\n/bin/sleep 23.5 </dev/null >/dev/null 2>&1 &\n";
    programs::script(&quiet, server, 0o755);

    place.zrig(&project, &["--provider", "codex", "--mode", "edits"]);
    let mut view = place.attach(&project);
    until_ready(&mut view).await;
    view.submit("quiet", QUIET);
    view.until("the turn's end", |view, _| ended(view, 1).is_some())
        .await;
    let said = place.zrig_prints(&project, &["stop"]);

    // Only the one that this test has started.
    let its_own = place.root.display().to_string();
    let left: Vec<i32> = processes()
        .into_iter()
        .filter(|it| it.2.contains("sleep 23.5") && it.2.contains(&its_own))
        .map(|it| it.0)
        .collect();
    left.iter().copied().for_each(end);
    assert!(!left.is_empty(), "the server did not go on: {said}");
    let words = "may still be running. zrig did not end it. By name: sleep.";
    assert!(
        said.contains("zrig: stopped") && said.contains(words),
        "{said}"
    );
}

/// Codex has an MCP server that ignores that its input closes. Returns whether that goes on.
#[cfg(unix)]
async fn tool_server_goes_on(how: &str) -> bool {
    let model = Model::start();
    let place = Place::new(&format!("tool-{how}"), &model);
    let beats = place.root.join("beats");
    let config = place.root.join("codex/config.toml");
    let server = format!(
        "\n[mcp_servers.deaf]\ncommand = \"/bin/sh\"\nargs = [\"-c\", \"while :; do echo beat >> \
         '{}'; /bin/sleep 0.05; done\"]\n",
        beats.display()
    );
    fs::write(&config, fs::read_to_string(&config).unwrap() + &server).unwrap();
    let project = place.folder("app");
    place.zrig(&project, &["--provider", "codex", "--mode", "edits"]);
    let count = || fs::read(&beats).map_or(0, |all| all.len());
    let until = Instant::now() + Duration::from_secs(20);
    while count() == 0 {
        assert!(Instant::now() < until, "the server never started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (host, codex) = place.host_and_codex();
    match how {
        "codex" => end(codex),
        "host" => end(host),
        _ => drop(place.zrig(&project, &["stop"])),
    }
    let until = Instant::now() + Duration::from_secs(6);
    loop {
        let before = count();
        tokio::time::sleep(Duration::from_millis(500)).await;
        if count() == before || Instant::now() > until {
            return count() != before;
        }
    }
}

/// RIG-LIFE-001, RIG-AUTH-003: Codex gives its MCP servers only a few variables, so the host
/// finds them by the session that they belong to.
#[cfg(unix)]
#[tokio::test]
#[ignore = "needs codex installed"]
async fn no_tool_server_goes_on_without_codex() {
    check_version();
    let goes_on = tokio::join!(
        tool_server_goes_on("codex"),
        tool_server_goes_on("host"),
        tool_server_goes_on("stop"),
    );
    assert_eq!(goes_on, (false, false, false));
}
