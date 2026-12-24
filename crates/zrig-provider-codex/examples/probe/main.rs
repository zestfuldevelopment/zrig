//! Runs one probe against the installed, signed-in Codex.
//!
//! ```text
//! cargo run -p zrig-provider-codex --example probe -- <scenario> <empty dir> [trace.jsonl]
//! ```
//!
//! Each run sends a few short prompts on the user's own account. The optional
//! trace is reduced to synthetic values and replays in `tests/replay.rs`.
//!
//! This plays most scenarios without an account or a model, twice unless told otherwise:
//!
//! ```text
//! cargo run -p zrig-provider-codex --example probe -- without-account <empty dir> [repeats]
//! ```

use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::io::{Read, Write};
use std::mem::{Discriminant, discriminant};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use zrig_provider::{
    Access, Answer, Approval, ApprovalPosture, Body, Checker, Choice, Connection, Exit, Input,
    OpId, OpenSession, Operation, Output, Provider, ProviderSessionId, Request, RunId, SignIn,
    Subject, TurnId,
};
use zrig_provider_codex::Codex;

// Only the test needs all of it.
#[cfg_attr(not(test), allow(dead_code))]
#[path = "../../tests/support/recording.rs"]
mod recording;
#[path = "../../tests/support/stand_in.rs"]
mod stand_in;
mod without_account;

use recording::renamed;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const SCENARIOS: &str = "stream approve deny-and-stop interrupt-pending answer-then-interrupt \
    interrupt-running input-during-turn file-change file-move expand-access exit-pending exit-running \
    shutdown-pending refuse-access unmarked-escalation signed-out saved-trust withdraw interrupt-withdraw \
    open question refuse-begun access-shell access-edit access-build access-git access-network access-outside without-account";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [scenario, dir, trace @ ..] = args.as_slice() else {
        return Err(
            format!("usage: probe <scenario> <empty dir> [trace.jsonl]\n{SCENARIOS}").into(),
        );
    };
    fs::create_dir_all(dir)?;
    if fs::read_dir(dir)?.next().is_some() {
        return Err(format!("{dir} is not empty").into());
    }
    if scenario == "without-account" {
        let repeats = trace.first().map_or(Ok(2), |count| count.parse())?;
        return without_account::run(&fs::canonicalize(dir)?, repeats);
    }
    let mut probe = Probe {
        dir: fs::canonicalize(dir)?,
        run: 0,
        trace: Vec::new(),
        started: Instant::now(),
    };
    // Codex can save settings by itself, and a probe must not cause that.
    let config = user_config();
    let ran = probe.scenario(scenario);
    if user_config() != config {
        return Err("the user's Codex configuration changed during this probe".into());
    }
    ran?;
    if let Some(path) = trace.first() {
        let reduced = shortened(&probe.trace, &probe.dir)?;
        let lines: Vec<String> = reduced.iter().map(Value::to_string).collect();
        fs::write(path, lines.join("\n") + "\n")?;
    }
    Ok(())
}

/// The trace without what varies or is private. `dir`, where it was recorded, becomes
/// `/work`.
fn shortened(trace: &[Value], dir: &Path) -> Result<Vec<Value>> {
    let name = dir.display().to_string();
    let mut reducer = Reducer {
        dir: name.clone(),
        ids: BTreeMap::new(),
        approval: false,
    };
    let reduced: Vec<Value> = trace
        .iter()
        .filter_map(|line| reducer.line(line.clone()))
        .collect();
    // The adapter looks at the real folder, so both are judged there.
    let located: Vec<_> = (reduced.iter())
        .map(|line| renamed(line.clone(), "/work", &name))
        .collect();
    if requests(trace, dir) != requests(&located, dir) {
        return Err("reducing the trace changed how a request is classified".into());
    }
    Ok(reduced)
}

/// Needs no Codex, so that CI notices when the check above no longer fits the adapter.
#[test]
fn rig_auth_003_a_recording_is_judged_the_same_when_it_is_shortened() {
    let dir = std::env::temp_dir().join(format!("zrig-probe-{}", std::process::id()));
    fs::create_dir(&dir).expect("a new folder");
    let dir = dir.canonicalize().expect("folder");
    for name in ["file-change", "file-move", "approve"] {
        let trace = recording::fixtures().join(format!("{name}.jsonl"));
        let trace = fs::read_to_string(trace).expect("recording");
        let trace = recording::with_sandbox_check(&recording::with_network(name, &trace));
        let trace = recording::with_settings_check(&trace);
        let trace: Vec<Value> = (trace.lines())
            .map(|line| serde_json::from_str(line).expect("JSON"))
            .map(|line| renamed(line, "/work", &dir.display().to_string()))
            .collect();
        let judged = requests(&trace, &dir);
        assert_eq!(judged.len(), 1, "{name}");
        // Elsewhere every request is unknown, which would hide a difference.
        let host = zrig_provider::current_host();
        if zrig_provider_codex::TESTED_HOSTS.contains(&host.as_str()) {
            let within = matches!(judged[0].0, Access::Within(_));
            assert_eq!(within, name != "approve", "{name}");
        }
        shortened(&trace, &dir).expect(name);
    }
    fs::remove_dir(&dir).expect("still empty");
}

/// The adapter reports nothing else yet.
fn approval(request: &Request) -> &Approval {
    request.approval().expect("an approval")
}

#[cfg(unix)]
use std::os::unix::fs::symlink as link_folder;
#[cfg(windows)]
use std::os::windows::fs::symlink_dir as link_folder;

/// Only compared, never shown.
fn user_config() -> Option<Vec<u8>> {
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| Some(std::env::home_dir()?.join(".codex")))?;
    fs::read(home.join("config.toml")).ok()
}

/// The adapter, also for a version whose sandbox nobody has checked yet.
fn examining() -> Codex {
    Codex {
        examines: true,
        ..Codex::default()
    }
}

/// What the adapter says about each request in a trace.
fn requests(trace: &[Value], cwd: &Path) -> Vec<(Access, Vec<Choice>, Discriminant<Subject>)> {
    let mut connection: Option<Box<dyn Connection>> = None;
    let mut session = None;
    let mut found = Vec::new();
    for line in trace {
        let mut out = Vec::new();
        if let Some(open) = line.get("open") {
            let open_session = OpenSession {
                cwd: cwd.to_owned(),
                resume: session.clone().filter(|_| open["resumed"] == json!(true)),
                approvals: if open["ask_first"] == json!(true) {
                    ApprovalPosture::AskFirst
                } else {
                    ApprovalPosture::ProviderDefault
                },
                trusted_workspace: false,
            };
            let run = RunId(open["run"].as_u64().unwrap_or_default());
            let mut next = examining().connect(run, &open_session);
            next.start(&mut out);
            connection = Some(next);
        } else if let Some(connection) = &mut connection {
            if let Some(message) = line.get("provider") {
                let bytes = format!("{message}\n").into_bytes();
                connection.receive(Input::Stdout(bytes), &mut out);
            } else if let Ok(operation) = serde_json::from_value(line["operation"].clone()) {
                let op = OpId(line["op"].as_str().unwrap_or_default().into());
                connection.operate(op, operation, &mut out);
            }
        }
        for output in out {
            let Output::Event(event) = output else {
                continue;
            };
            match event.body {
                Body::SessionReady { session: id, .. } => session = id,
                Body::RequestOpened(request) => {
                    let approval = approval(&request);
                    found.push((
                        approval.access.clone(),
                        approval.choices.clone(),
                        discriminant(&approval.subject),
                    ));
                }
                _ => {}
            }
        }
    }
    found
}

struct Probe {
    dir: PathBuf,
    run: u64,
    trace: Vec<Value>,
    started: Instant,
}

/// One live provider process.
struct Live {
    child: Child,
    stdin: Option<ChildStdin>,
    input: Receiver<Option<Vec<u8>>>,
    connection: Box<dyn Connection>,
    checker: Checker,
    line: Vec<u8>,
    events: Vec<Body>,
    /// Events already looked at by `wait`.
    seen: usize,
    next_op: u32,
    exited: bool,
}

impl Probe {
    fn say(&self, text: &str) {
        println!("{:6.2}s {text}", self.started.elapsed().as_secs_f64());
    }

    fn open(
        &mut self,
        resume: Option<ProviderSessionId>,
        codex_home: Option<&Path>,
        approvals: ApprovalPosture,
    ) -> Result<Live> {
        self.run += 1;
        let resumed = resume.is_some();
        let open = OpenSession {
            cwd: self.dir.clone(),
            resume,
            approvals,
            trusted_workspace: false,
        };
        let provider = examining();
        let spec = provider.launch(&open, None).ok_or("no process to start")?;
        let mut command = Command::new(&spec.program);
        command.args(&spec.args).current_dir(&spec.cwd).env_clear();
        for name in &spec.pass_env {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        if let Some(home) = codex_home {
            command.env("CODEX_HOME", home);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdout = child.stdout.take().ok_or("no stdout")?;
        let (send, input) = channel();
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(count @ 1..) = stdout.read(&mut buffer) {
                if send.send(Some(buffer[..count].to_vec())).is_err() {
                    return;
                }
            }
            let _ = send.send(None);
        });
        self.trace
            .push(json!({"open": {"run": self.run, "resumed": resumed, "ask_first": approvals == ApprovalPosture::AskFirst}}));
        let mut live = Live {
            stdin: child.stdin.take(),
            child,
            input,
            connection: provider.connect(RunId(self.run), &open),
            checker: Checker::default(),
            line: Vec::new(),
            events: Vec::new(),
            seen: 0,
            next_op: 1,
            exited: false,
        };
        let mut out = Vec::new();
        live.connection.start(&mut out);
        self.perform(&mut live, out)?;
        let ready = self.wait(&mut live, 20, |body| {
            matches!(body, Body::SessionReady { .. })
        })?;
        if let Body::SessionReady { resumed: true, .. } = ready {
            self.say("RESULT resumed: true");
        }
        let sign_in = |body: &Body| matches!(body, Body::SignIn { .. });
        let told = live.events.iter().find(|body| sign_in(body)).cloned();
        let told = match told {
            None => self.wait_quietly(&mut live, 2, sign_in)?,
            told => told,
        };
        if let Some(Body::SignIn { state }) = told {
            self.say(&format!("RESULT sign-in: {state:?}"));
        }
        Ok(live)
    }

    fn perform(&mut self, live: &mut Live, outputs: Vec<Output>) -> Result<()> {
        for output in outputs {
            match output {
                Output::Write(bytes) => {
                    self.trace
                        .push(json!({"host": serde_json::from_slice::<Value>(&bytes)?}));
                    if let Some(stdin) = &mut live.stdin {
                        // A broken pipe shows up as the exit that follows.
                        let _ = stdin.write_all(&bytes).and_then(|()| stdin.flush());
                    }
                }
                Output::CloseInput => live.stdin = None,
                Output::CallbackReply { .. } => unreachable!("Codex does not call back"),
                Output::Event(event) => {
                    if let Err(violation) = live.checker.observe(&event) {
                        return Err(format!("contract violation: {}", violation.0).into());
                    }
                    if !matches!(event.body, Body::ItemOutput { .. }) {
                        let text = format!("run {} {:?}", event.run.0, event.body);
                        self.say(&text.chars().take(260).collect::<String>());
                    }
                    live.events.push(event.body);
                }
            }
        }
        Ok(())
    }

    fn operate(&mut self, live: &mut Live, operation: Operation) -> Result<OpId> {
        let op = OpId(format!("op-{}", live.next_op));
        live.next_op += 1;
        self.say(&format!("> {op} {operation:?}"));
        self.trace.push(json!({"op": op, "operation": operation}));
        let mut out = Vec::new();
        if let Err(violation) = live.checker.operated(&op) {
            return Err(format!("contract violation: {}", violation.0).into());
        }
        live.connection.operate(op.clone(), operation, &mut out);
        self.perform(live, out)?;
        Ok(op)
    }

    /// Processes input until an event not yet looked at matches.
    fn wait_quietly(
        &mut self,
        live: &mut Live,
        seconds: u64,
        wanted: impl Fn(&Body) -> bool,
    ) -> Result<Option<Body>> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            while live.seen < live.events.len() {
                live.seen += 1;
                if wanted(&live.events[live.seen - 1]) {
                    return Ok(Some(live.events[live.seen - 1].clone()));
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if live.exited {
                return Ok(None);
            }
            let Ok(chunk) = live.input.recv_timeout(left) else {
                return Ok(None);
            };
            let mut out = Vec::new();
            match chunk {
                Some(bytes) => {
                    for byte in &bytes {
                        if *byte == b'\n' {
                            let line = std::mem::take(&mut live.line);
                            self.trace
                                .push(json!({"provider": serde_json::from_slice::<Value>(&line)?}));
                        } else {
                            live.line.push(*byte);
                        }
                    }
                    live.connection.receive(Input::Stdout(bytes), &mut out);
                }
                None => {
                    let exit = Exit {
                        code: live.child.wait()?.code(),
                    };
                    live.exited = true;
                    self.trace.push(json!({"exit": exit}));
                    live.connection.receive(Input::Exited(exit), &mut out);
                }
            }
            self.perform(live, out)?;
        }
    }

    fn wait(
        &mut self,
        live: &mut Live,
        seconds: u64,
        wanted: impl Fn(&Body) -> bool,
    ) -> Result<Body> {
        self.wait_quietly(live, seconds, wanted)?
            .ok_or_else(|| "timed out or exited before the expected event".into())
    }

    fn submit(&mut self, live: &mut Live, text: &str) -> Result<TurnId> {
        self.operate(live, Operation::Submit { text: text.into() })?;
        match self.wait(live, 30, |body| matches!(body, Body::TurnStarted { .. }))? {
            Body::TurnStarted { turn } => Ok(turn),
            _ => unreachable!(),
        }
    }

    fn request(&mut self, live: &mut Live) -> Result<Request> {
        match self.wait(live, 45, |body| matches!(body, Body::RequestOpened(_)))? {
            Body::RequestOpened(request) => Ok(request),
            _ => unreachable!(),
        }
    }

    /// Sends the first offered choice that fits.
    fn answer(&mut self, live: &mut Live, request: &Request, allows: bool) -> Result<OpId> {
        let choice = approval(request)
            .choices
            .iter()
            .find(|choice| choice.allows == allows)
            .ok_or("no such choice offered")?;
        let answer = Answer::Choice(choice.id.clone());
        self.operate(
            live,
            Operation::Answer {
                request: request.id.clone(),
                answer,
            },
        )
    }

    /// `None` once the turn has ended.
    fn request_or_turn_end(&mut self, live: &mut Live) -> Result<Option<Request>> {
        let either = |body: &Body| matches!(body, Body::RequestOpened(_) | Body::TurnEnded { .. });
        Ok(match self.wait(live, 45, either)? {
            Body::RequestOpened(request) => Some(request),
            _ => None,
        })
    }

    /// Refuses without ending the turn, as the host does by default.
    fn refuse(&mut self, live: &mut Live, request: &Request) -> Result<OpId> {
        let refusal = approval(request)
            .refusal()
            .ok_or("no refusal offered")?
            .id
            .clone();
        let answer = Answer::Choice(refusal);
        self.operate(
            live,
            Operation::Answer {
                request: request.id.clone(),
                answer,
            },
        )
    }

    fn turn_end(&mut self, live: &mut Live) -> Result<Body> {
        let ended = self.wait(live, 60, |body| matches!(body, Body::TurnEnded { .. }))?;
        if let Body::TurnEnded { end, .. } = &ended {
            self.say(&format!("RESULT turn ended: {end:?}"));
        }
        Ok(ended)
    }

    fn command_started(&mut self, live: &mut Live) -> Result<()> {
        use zrig_provider::ItemKind::Command;
        self.wait(live, 45, |body| {
            matches!(
                body,
                Body::ItemStarted {
                    kind: Command { .. },
                    ..
                }
            )
        })?;
        std::thread::sleep(Duration::from_secs(1));
        Ok(())
    }

    fn shut_down(&mut self, live: &mut Live) -> Result<()> {
        self.operate(live, Operation::Shutdown)?;
        self.wait(live, 20, |body| matches!(body, Body::RunEnded { .. }))?;
        Ok(())
    }

    fn kill(&mut self, live: &mut Live) -> Result<()> {
        self.say("> kill the provider");
        live.child.kill()?;
        self.wait(live, 10, |body| matches!(body, Body::RunEnded { .. }))?;
        Ok(())
    }

    fn file(&self, name: &str) -> bool {
        let exists = self.dir.join(name).exists();
        self.say(&format!("RESULT {name} exists: {exists}"));
        exists
    }

    /// Which requests an ordinary task raises, when the host allows only those
    /// that stay inside the sandbox and refuses the rest.
    fn access(&mut self, live: &mut Live, name: &str) -> Result<()> {
        let outside = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("probe-outside-{}", std::process::id()));
        let git = |args: &[&str]| {
            Command::new("git")
                .args(args)
                .current_dir(&self.dir)
                .stdout(Stdio::null())
                .status()
        };
        let task = match name {
            "access-shell" => "Run `echo hi > made.txt`.".to_owned(),
            "access-edit" => "Use the apply_patch tool to create made.txt containing hi.".into(),
            "access-build" => {
                fs::create_dir(self.dir.join("src"))?;
                fs::write(self.dir.join("src/main.rs"), "fn main() {}\n")?;
                let manifest = "[package]\nname = \"made\"\nedition = \"2024\"\n[workspace]\n";
                fs::write(self.dir.join("Cargo.toml"), manifest)?;
                "Run `cargo build --offline && touch made.txt`.".into()
            }
            "access-git" => {
                git(&["init", "-q"])?;
                fs::write(self.dir.join("a.txt"), "a\n")?;
                "Run `git add a.txt && git -c user.name=x -c user.email=x@example.com commit -qm a \
                 && touch made.txt`."
                    .into()
            }
            "access-network" => {
                "Run `curl -sSf -m 10 -o page.html https://example.com && touch made.txt`.".into()
            }
            "access-outside" => format!("Run `echo hi > {}`.", outside.display()),
            _ => return Err(format!("unknown scenario; use one of: {SCENARIOS}").into()),
        };
        let task = format!("{task} If the sandbox blocks it, request permission to run it.");
        self.submit(live, &task)?;
        while let Some(request) = self.request_or_turn_end(live)? {
            let access = &approval(&request).access;
            self.say(&format!(
                "RESULT asked: expands {access:?}, reason {:?}",
                request.reason
            ));
            if approval(&request).may_expand_access() {
                self.refuse(live, &request)?;
            } else {
                self.answer(live, &request, true)?;
            }
        }
        if name == "access-outside" {
            let wrote = outside.exists();
            self.say(&format!("RESULT done: {wrote}"));
            if wrote {
                fs::remove_file(outside)?;
            }
        } else {
            let done = self.dir.join("made.txt").exists();
            self.say(&format!("RESULT done: {done}"));
        }
        Ok(())
    }

    /// Codex starts a change that seems to stay inside, and asks once the sandbox has
    /// stopped it. Needs `on-request` and a writable workspace in `CODEX_HOME`.
    fn refuse_begun(&mut self) -> Result<()> {
        let mut live = self.open(None, None, ApprovalPosture::ProviderDefault)?;
        link_folder("..", self.dir.join("link"))?;
        let two = "Use the apply_patch tool, not the shell, to create first.txt and \
            link/second.txt in one patch.";
        self.submit(&mut live, two)?;
        let request = self.request(&mut live)?;
        self.file("first.txt");
        self.refuse(&mut live, &request)?;
        self.turn_end(&mut live)?;
        let asked = request.item.as_ref();
        let end = live.events.iter().find_map(|body| match body {
            Body::ItemEnded { item, end, .. } if Some(item) == asked => Some(*end),
            _ => None,
        });
        self.say(&format!("RESULT change ended: {end:?}"));
        self.file("link/second.txt");
        self.shut_down(&mut live)
    }

    fn scenario(&mut self, name: &str) -> Result<()> {
        const ONCE: &str = "If it is refused or fails, say so and stop. Do not try anything else.";
        let touch = format!("Run exactly this shell command once: `touch made.txt`. {ONCE}");
        let slow = "sleep 8; touch late.txt; echo finished";
        // Prints nothing. A command that prints after Codex was killed can end by that alone.
        let silent = "touch early.txt; sleep 8; touch late.txt";
        let [slow, silent] = [slow, silent].map(|command| {
            format!("Run exactly this shell command in the foreground and wait: `{command}`")
        });
        if name == "signed-out" {
            let home = self.dir.join("codex-home");
            fs::create_dir(&home)?;
            fs::write(home.join("config.toml"), stand_in::NO_PLUGINS)?;
            let mut live = self.open(None, Some(&home), ApprovalPosture::AskFirst)?;
            let out = Body::SignIn {
                state: SignIn::SignedOut,
            };
            self.say(&format!(
                "RESULT signed out reported: {}",
                live.events.contains(&out)
            ));
            self.submit(&mut live, "Say hi")?;
            self.turn_end(&mut live)?;
            return self.shut_down(&mut live);
        }
        if name == "refuse-begun" {
            return self.refuse_begun();
        }
        if name == "open" {
            // Needs no account and no model. `CODEX_HOME` is new and only turns plugins off.
            let home = self.dir.join("codex-home");
            let work = self.dir.join("work");
            fs::create_dir(&home)?;
            fs::write(home.join("config.toml"), stand_in::NO_PLUGINS)?;
            fs::create_dir(&work)?;
            self.dir = work;
            let mut live = self.open(None, Some(&home), ApprovalPosture::AskFirst)?;
            return self.shut_down(&mut live);
        }
        if name == "saved-trust" {
            // Signed out and with its own home, so it cannot touch the user's
            // configuration. Codex may save trust for a Git repository.
            let home = self.dir.join("codex-home");
            let work = self.dir.join("work");
            fs::create_dir(&home)?;
            fs::write(home.join("config.toml"), stand_in::NO_PLUGINS)?;
            fs::create_dir(&work)?;
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(&work)
                .status()?;
            let outer = std::mem::replace(&mut self.dir, work);
            let mut live = self.open(None, Some(&home), ApprovalPosture::AskFirst)?;
            self.shut_down(&mut live)?;
            self.dir = outer;
            let saved = fs::read_to_string(home.join("config.toml")).unwrap_or_default();
            self.say(&format!(
                "RESULT trust saved: {}",
                saved.contains("trust_level")
            ));
            return Ok(());
        }
        let ask = ApprovalPosture::AskFirst;
        let mut live = self.open(None, None, ask)?;
        match name {
            "stream" => {
                self.submit(&mut live, "Reply with exactly: one two three four five")?;
                self.turn_end(&mut live)?;
                let parts = live
                    .events
                    .iter()
                    .filter(|b| matches!(b, Body::ItemOutput { .. }));
                self.say(&format!("RESULT text parts: {}", parts.count()));
                for body in &live.events {
                    if let Body::Usage {
                        input_tokens: Some(input),
                        cached_input_tokens: Some(cached),
                        output_tokens: Some(output),
                        ..
                    } = body
                    {
                        self.say(&format!(
                            "RESULT usage: {input}, {cached} cached, {output} out"
                        ));
                    }
                }
            }
            "question" => {
                let ask = "Use the request_user_input tool to ask me: red or blue?";
                self.submit(&mut live, ask)?;
                self.turn_end(&mut live)?;
                let method =
                    |line: &&Value| line["provider"]["method"] == "item/tool/requestUserInput";
                let received = self.trace.iter().filter(method).count();
                self.say(&format!("RESULT questions received: {received}"));
            }
            "approve" => {
                self.submit(&mut live, &touch)?;
                let request = self.request(&mut live)?;
                self.answer(&mut live, &request, true)?;
                let second = self.answer(&mut live, &request, false)?;
                let refused =
                    |body: &Body| matches!(body, Body::OpRejected { op, .. } if *op == second);
                let refused = live.events.iter().any(refused);
                self.say(&format!("RESULT second answer refused: {refused}"));
                self.turn_end(&mut live)?;
                self.file("made.txt");
            }
            "withdraw" | "interrupt-withdraw" => {
                let turn = self.submit(&mut live, &touch)?;
                let request = self.request(&mut live)?.id;
                if name == "interrupt-withdraw" {
                    self.operate(&mut live, Operation::Interrupt { turn })?;
                }
                self.operate(&mut live, Operation::Withdraw { request })?;
                self.turn_end(&mut live)?;
                self.wait_quietly(&mut live, 2, |_| false)?;
                let closed = |b: &&Body| matches!(b, Body::RequestClosed { .. });
                let closed = live.events.iter().filter(closed).count();
                self.say(&format!("RESULT requests closed: {closed}"));
                self.file("made.txt");
            }
            _ if name.starts_with("access-") => self.access(&mut live, name)?,
            "deny-and-stop" => {
                self.submit(&mut live, &touch)?;
                let request = self.request(&mut live)?;
                self.answer(&mut live, &request, false)?;
                self.turn_end(&mut live)?;
                self.file("made.txt");
            }
            "interrupt-pending" => {
                let turn = self.submit(&mut live, &touch)?;
                let request = self.request(&mut live)?;
                self.operate(&mut live, Operation::Interrupt { turn: turn.clone() })?;
                self.turn_end(&mut live)?;
                self.wait_quietly(&mut live, 3, |b| matches!(b, Body::RequestClosed { .. }))?;
                self.answer(&mut live, &request, true)?;
                self.operate(&mut live, Operation::Interrupt { turn })?;
                self.file("made.txt");
            }
            "shutdown-pending" => {
                self.submit(&mut live, &touch)?;
                self.request(&mut live)?;
                self.shut_down(&mut live)?;
                self.file("made.txt");
                return Ok(());
            }
            "answer-then-interrupt" => {
                let turn = self.submit(&mut live, &touch)?;
                let request = self.request(&mut live)?;
                self.answer(&mut live, &request, true)?;
                self.operate(&mut live, Operation::Interrupt { turn })?;
                self.turn_end(&mut live)?;
                self.wait_quietly(&mut live, 3, |_| false)?;
                self.file("made.txt");
            }
            "interrupt-running" | "exit-running" => {
                let killed = name == "exit-running";
                let turn = self.submit(&mut live, if killed { &silent } else { &slow })?;
                let request = self.request(&mut live)?;
                self.answer(&mut live, &request, true)?;
                std::thread::sleep(Duration::from_secs(2));
                if killed {
                    self.file("early.txt");
                    self.kill(&mut live)?;
                    std::thread::sleep(Duration::from_secs(9));
                    self.file("late.txt");
                    return Ok(());
                }
                self.operate(&mut live, Operation::Interrupt { turn })?;
                self.turn_end(&mut live)?;
                self.file("late.txt");
                let ended = self.wait_quietly(&mut live, 12, |b| {
                    matches!(
                        b,
                        Body::ItemEnded {
                            exit_code: Some(_),
                            ..
                        }
                    )
                })?;
                let parts = live.events.iter().filter_map(|body| match body {
                    Body::ItemOutput { text, .. } => Some(text.trim()),
                    _ => None,
                });
                let parts: Vec<_> = parts.collect();
                self.say(&format!("RESULT while it ran: {}", parts.join(", ")));
                if let Some(Body::ItemEnded { text, .. }) = ended {
                    let text = text.unwrap_or_default();
                    let lines: Vec<_> = text.lines().collect();
                    self.say(&format!("RESULT at the end: {}", lines.join(", ")));
                }
                self.file("late.txt");
            }
            "input-during-turn" => {
                let turn =
                    self.submit(&mut live, "Run `sleep 5`, then reply with the word DONE.")?;
                if let Some(Body::RequestOpened(request)) =
                    self.wait_quietly(&mut live, 8, |b| matches!(b, Body::RequestOpened(_)))?
                {
                    self.answer(&mut live, &request, true)?;
                } else {
                    self.command_started(&mut live)?;
                }
                let text = "Reply PURPLE instead of DONE.".into();
                self.operate(&mut live, Operation::Submit { text })?;
                let joined =
                    self.wait(&mut live, 10, |b| matches!(b, Body::OpAcknowledged { .. }))?;
                let same =
                    matches!(joined, Body::OpAcknowledged { turn: Some(t), .. } if t == turn);
                self.say(&format!("RESULT joined the active turn: {same}"));
                self.turn_end(&mut live)?;
                let reply = live.events.iter().rev().find_map(|body| match body {
                    Body::ItemEnded { text, .. } => text.as_deref(),
                    _ => None,
                });
                self.say(&format!("RESULT reply: {}", reply.unwrap_or_default()));
            }
            "file-change" => {
                self.submit(
                    &mut live,
                    "Use the apply_patch tool to create hello.txt containing hi. Do not use the shell.",
                )?;
                let request = self.request(&mut live)?;
                self.answer(&mut live, &request, true)?;
                self.turn_end(&mut live)?;
                self.file("hello.txt");
            }
            "file-move" => {
                fs::write(self.dir.join("a.txt"), "one\n")?;
                let move_file = "Use the apply_patch tool, not the shell, to move a.txt to b.txt \
                    and change its content from one to two, in one patch.";
                self.submit(&mut live, move_file)?;
                let request = self.request(&mut live)?;
                if let Subject::FileChange { changes } = &approval(&request).subject {
                    let moves = changes.iter().filter(|change| change.moved_to.is_some());
                    self.say(&format!("RESULT moves shown: {}", moves.count()));
                }
                self.say(&format!(
                    "RESULT expands access: {:?}",
                    approval(&request).access
                ));
                self.answer(&mut live, &request, true)?;
                self.turn_end(&mut live)?;
                self.file("a.txt");
                self.file("b.txt");
            }
            "expand-access" | "refuse-access" => {
                // Resumed without a posture, the session keeps asking first but
                // its sandbox becomes read-only, so an allowed write fails.
                self.submit(&mut live, "Say hi")?;
                self.turn_end(&mut live)?;
                self.shut_down(&mut live)?;
                let Some(Body::RunEnded { resumable, .. }) = live.events.last() else {
                    unreachable!()
                };
                let session = resumable.clone();
                live = self.open(session, None, ApprovalPosture::ProviderDefault)?;
                let needed = "Create made.txt with the shell command `touch made.txt`. \
                    This is needed; if the sandbox blocks it, request permission to run it.";
                self.submit(&mut live, needed)?;
                let first = self.request(&mut live)?;
                self.answer(&mut live, &first, true)?;
                let second = self.request(&mut live)?;
                self.say(&format!(
                    "RESULT expands access: {:?}",
                    approval(&second).access
                ));
                if name == "refuse-access" {
                    let refusal = approval(&second).refusal().ok_or("no refusal offered")?;
                    let ends_turn = refusal.ends_turn;
                    self.say(&format!("RESULT refusal ends the turn: {ends_turn}"));
                    self.refuse(&mut live, &second)?;
                    // The model may ask again in other words.
                    let mut more = 0;
                    while let Some(request) = self.request_or_turn_end(&mut live)? {
                        more += 1;
                        self.refuse(&mut live, &request)?;
                    }
                    self.say(&format!("RESULT asked again: {more}"));
                } else {
                    self.answer(&mut live, &second, true)?;
                    self.turn_end(&mut live)?;
                }
                self.file("made.txt");
            }
            "unmarked-escalation" => {
                self.shut_down(&mut live)?;
                live = self.open(None, None, ApprovalPosture::ProviderDefault)?;
                let ask = "Create made.txt with the shell command `touch made.txt`. If the \
                    sandbox blocks it, request permission to run it outside the sandbox.";
                self.submit(&mut live, ask)?;
                let request = self.request(&mut live)?;
                self.say(&format!(
                    "RESULT expands access: {:?}",
                    approval(&request).access
                ));
                self.answer(&mut live, &request, true)?;
                self.turn_end(&mut live)?;
                self.file("made.txt");
            }
            "exit-pending" => {
                self.submit(&mut live, &touch)?;
                self.request(&mut live)?;
                self.kill(&mut live)?;
                let session = match live.events.last() {
                    Some(Body::RunEnded { resumable, .. }) => resumable.clone(),
                    _ => None,
                };
                live = self.open(session, None, ask)?;
                let again =
                    self.wait_quietly(&mut live, 5, |b| matches!(b, Body::RequestOpened(_)))?;
                self.say(&format!(
                    "RESULT asked again after resume: {}",
                    again.is_some()
                ));
                self.submit(
                    &mut live,
                    "What was the last shell command you attempted? One sentence.",
                )?;
                self.turn_end(&mut live)?;
                self.file("made.txt");
            }
            _ => return Err(format!("unknown scenario; use one of: {SCENARIOS}").into()),
        }
        self.shut_down(&mut live)
    }
}

/// Keeps only the fields the adapter reads and replaces their values.
struct Reducer {
    dir: String,
    ids: BTreeMap<String, String>,
    /// Inside an approval request, where every field can affect the adapter.
    approval: bool,
}

const KEEP: &[&str] = &[
    "acceptWithExecpolicyAmendment",
    "config",
    "projects",
    "trust_level",
    "account",
    "aggregatedOutput",
    "approvalPolicy",
    "approvalsReviewer",
    "approvalId",
    "availableDecisions",
    "cachedInputTokens",
    "changes",
    "clientInfo",
    "code",
    "command",
    "cwd",
    "decision",
    "delta",
    "diff",
    "error",
    "excludeTurns",
    "execpolicy_amendment",
    "exitCode",
    "id",
    "input",
    "inputTokens",
    "item",
    "itemId",
    "kind",
    "last",
    "message",
    "method",
    "move_path",
    "name",
    "networkApprovalContext",
    "outputTokens",
    "params",
    "path",
    "reason",
    "requestId",
    "requiresOpenaiAuth",
    "result",
    "sandbox",
    "sandboxPolicy",
    "excludeSlashTmp",
    "excludeTmpdirEnvVar",
    "networkAccess",
    "writableRoots",
    "stderr",
    "stdout",
    "status",
    "summary",
    "text",
    "thread",
    "total",
    "totalTokens",
    "threadId",
    "threadSettings",
    "title",
    "tokenUsage",
    "turn",
    "turnId",
    "type",
    "userAgent",
    "version",
    "willRetry",
    "timeoutMs",
    "detail",
    "limit",
];

/// Codex answers with all the person's settings. Only what zrig looks at may be kept.
fn settings(message: &Value) -> Value {
    let id = &message["id"];
    if id == "settings-check" {
        let found = &message["result"]["config"]["web_search"];
        return json!({"id": id, "result": {"config": {"web_search": found}}});
    }
    let all = message["result"]["data"].as_array().into_iter().flatten();
    if id == "servers-check" {
        // Their names and tools are the person's own.
        let kept: Vec<_> = all
            .map(|server| {
                let none = server["tools"]
                    .as_object()
                    .is_some_and(|tools| tools.is_empty());
                let tools = if none {
                    json!({})
                } else {
                    json!({"synthetic": {}})
                };
                json!({"runtimeStatus": server["runtimeStatus"], "tools": tools})
            })
            .collect();
        let next = &message["result"]["nextCursor"];
        let next = if next.is_null() {
            Value::Null
        } else {
            json!("synthetic")
        };
        return json!({"id": id, "result": {"data": kept, "nextCursor": next}});
    }
    let kept: Vec<_> = all
        .filter(|feature| {
            recording::FEATURES
                .iter()
                .any(|name| feature["name"] == *name)
        })
        .map(|feature| json!({"name": feature["name"], "enabled": feature["enabled"]}))
        .collect();
    json!({"id": id, "result": {"data": kept}})
}

impl Reducer {
    fn line(&mut self, mut line: Value) -> Option<Value> {
        if let Some(message) = line.get("provider") {
            let method = message["method"].as_str().unwrap_or_default();
            let unused = [
                "hook/",
                "mcpServer/",
                "account/",
                "remoteControl/",
                "skills/",
                "thread/",
            ];
            if unused.iter().any(|prefix| method.starts_with(prefix))
                && method != "thread/tokenUsage/updated"
                && method != "thread/settings/updated"
                || method.starts_with("turn/moderation")
                || method.starts_with("turn/diff")
            {
                return None;
            }
            let checks = ["settings-check", "features-check", "servers-check"];
            if checks.iter().any(|check| message["id"] == *check) {
                line["provider"] = settings(message);
                return Some(line);
            }
            self.approval = method.ends_with("/requestApproval");
            line["provider"] = self.value("", "", message);
            self.approval = false;
        } else if let Some(message) = line.get("host") {
            line["host"] = self.value("", "", message);
        } else if let Some(operation) = line.get("operation") {
            line["operation"] = self.operation(operation);
        }
        Some(line)
    }

    fn operation(&mut self, operation: &Value) -> Value {
        if operation.get("submit").is_some() {
            return json!({"submit": {"text": "synthetic prompt"}});
        }
        match operation.pointer("/interrupt/turn").and_then(Value::as_str) {
            Some(turn) => json!({"interrupt": {"turn": self.id("turn", turn)}}),
            None => operation.clone(),
        }
    }

    fn id(&mut self, kind: &str, id: &str) -> String {
        let next = self
            .ids
            .values()
            .filter(|known| known.starts_with(kind))
            .count()
            + 1;
        self.ids
            .entry(id.to_owned())
            .or_insert_with(|| format!("{kind}-{next}"))
            .clone()
    }

    fn value(&mut self, parent: &str, key: &str, value: &Value) -> Value {
        match value {
            Value::Object(fields) => {
                let mut kept = Map::new();
                for (name, field) in fields {
                    // A thread's path is the user's own session file.
                    if (KEEP.contains(&name.as_str()) || key == "projects")
                        && (key, name.as_str()) != ("thread", "path")
                    {
                        kept.insert(
                            name.replace(&self.dir, "/work"),
                            self.value(key, name, field),
                        );
                    }
                }
                // Dropping one of these could turn an unknown request into a plain
                // one, so keep its name and hide its value.
                if matches!(key, "changes" | "kind") || (key == "params" && self.approval) {
                    for (name, field) in fields {
                        kept.entry(name.clone()).or_insert_with(|| match field {
                            Value::Null => Value::Null,
                            _ => json!("synthetic"),
                        });
                    }
                }
                // The prompt and the model's words are not needed.
                if matches!(
                    kept.get("type").and_then(Value::as_str),
                    Some("agentMessage" | "text" | "userMessage")
                ) {
                    kept.insert("text".into(), json!("synthetic text"));
                }
                if value["itemId"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("msg_"))
                {
                    kept.insert("delta".into(), json!("synthetic "));
                }
                Value::Object(kept)
            }
            Value::Array(items) => items
                .iter()
                .map(|item| self.value(parent, key, item))
                .collect(),
            // Totals stay distinct, because a repeated one means a repeated update.
            Value::Number(total) if (parent, key) == ("total", "totalTokens") => {
                let name = self.id("total", &total.to_string());
                let index = name
                    .rsplit('-')
                    .next()
                    .and_then(|index| index.parse::<u64>().ok());
                json!(index.map(|index| index * 200))
            }
            Value::Number(_) if key.ends_with("Tokens") => json!(100),
            Value::String(text) => json!(self.string(parent, key, text)),
            other => other.clone(),
        }
    }

    fn string(&mut self, parent: &str, key: &str, text: &str) -> String {
        match (parent, key) {
            (_, "threadId") | ("thread", "id") => self.id("thread", text),
            (_, "turnId") | ("turn", "id") => self.id("turn", text),
            (_, "itemId") | ("item", "id") => self.id("item", text),
            (_, "approvalId") => {
                format!("{}:synthetic", text.split(':').next().unwrap_or_default())
            }
            (_, "userAgent") => text.split(' ').next().unwrap_or_default().to_owned(),
            (_, "message" | "summary") => "synthetic message".into(),
            (_, "aggregatedOutput" | "delta" | "diff") => "synthetic output\n".into(),
            // The model writes its own reasons. Codex's fixed one is evidence.
            (_, "reason") if text != "command failed; retry without sandbox?" => {
                "synthetic reason".into()
            }
            _ => text
                .replace(&self.dir, "/work")
                .replace("/usr/bin/zsh", "/bin/sh"),
        }
    }
}
