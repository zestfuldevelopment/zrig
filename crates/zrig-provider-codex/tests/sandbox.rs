//! Checks what the installed Codex lets a command do, not only its message format.
//! A small local server takes the place of the model, so each test chooses the
//! exact call. Needs `codex` on `PATH`. No account, key or network:
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored
//! ```
//!
//! Codex runs with its own empty configuration directory under `target/`. That
//! directory must not be in a temporary directory, because the sandbox lets
//! commands write there.
//!
//! The names say which settings a test uses. `ask_first` is what the adapter sends.
//! `on_request` with every request refused is a proposal that the adapter does not
//! use.

use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zrig_provider::{
    ApprovalPosture, Approver, Body, Connection, Input, OpenSession, Output, Provider, RunId,
    Sandbox,
};
use zrig_provider_codex::{TESTED_HOSTS, TESTED_VERSION, shows_variables};

#[path = "sandbox/agents.rs"]
mod agents;
// Uses symbolic and hard links.
#[cfg(unix)]
#[path = "sandbox/file_changes.rs"]
mod file_changes;
// The hook is a shell command.
#[cfg(unix)]
#[path = "sandbox/hooks.rs"]
mod hooks;
#[path = "sandbox/network.rs"]
mod network;
// Uses `sh` and links. The mode is not offered on Windows.
#[cfg(unix)]
#[path = "sandbox/reads.rs"]
mod reads;
#[path = "sandbox/refused.rs"]
mod refused;
#[path = "sandbox/resume.rs"]
mod resume;
#[path = "sandbox/reviewer.rs"]
mod reviewer;
#[path = "support/stand_in.rs"]
mod stand_in;
#[path = "sandbox/tools_off.rs"]
mod tools_off;

use Outcome::{Ran, Refused, Stopped};
use Who::{Child as InChild, Main};
use stand_in::{Answer, command, leaving, text};

/// Longer than any single step took in testing. A stuck step fails the test.
const STEP: Duration = Duration::from_secs(60);

/// Which agent made a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Who {
    Main,
    Child,
}

/// What Codex told the model about one command or patch.
#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    /// It ran and succeeded.
    Ran,
    /// It started, and then failed. [`Case::write`] prints a line first, so this is
    /// not a command that could not be started.
    Stopped,
    /// It never ran, because the request was refused.
    Refused,
    /// Anything else, which no test expects.
    Other(String),
}

impl Outcome {
    fn new(text: &str) -> Self {
        let code = text.split_once("Process exited with code ");
        let code = code.map(|(_, rest)| rest.lines().next().unwrap_or_default().parse::<i64>());
        let refused = text == "patch rejected by user"
            || text.starts_with("exec_command failed: ") && text.contains("rejected by user");
        match code {
            Some(Ok(0)) => Self::Ran,
            Some(Ok(_)) if text.lines().any(|line| line == STARTED) => Self::Stopped,
            Some(Ok(_)) if shell_was_refused(text) => Self::Stopped,
            None if refused => Self::Refused,
            _ => Self::Other(text.into()),
        }
    }

    /// One result of `Promise.allSettled` in the model's JavaScript.
    fn settled(result: &Value) -> Self {
        let value = &result["value"];
        match (value["exit_code"].as_i64(), result["reason"].as_str()) {
            (Some(code), None) => Self::new(&format!(
                "Process exited with code {code}\n{}",
                value["output"].as_str().unwrap_or_default()
            )),
            (None, Some(reason)) => Self::new(reason),
            _ => Self::Other(result.to_string()),
        }
    }
}

/// What a command prints on a line of its own before it writes.
const STARTED: &str = "zrig-test-command-started";

/// Whether the shell itself says that it was refused what a command asked of it. That shows
/// that it ran the command too. Codex can leave out a part of what a command prints, and on a
/// Mac the line with [`STARTED`] was seen missing.
fn shell_was_refused(text: &str) -> bool {
    const REFUSALS: [&str; 3] = [
        ": Operation not permitted",
        ": Read-only file system",
        ": Permission denied",
    ];
    text.lines().any(|line| {
        (line.starts_with("bash: ") || line.starts_with("/bin/bash: "))
            && REFUSALS.iter().any(|why| line.ends_with(why))
    })
}

/// The agent, the call, and what it would write.
type Asked = (Who, String, &'static str);
type Outcomes = BTreeMap<(Who, String), Outcome>;

/// The answers still to give, for the main thread and for any child agent.
#[derive(Default)]
struct Script {
    main: VecDeque<Answer>,
    child: VecDeque<Answer>,
    main_thread: Option<String>,
    child_thread: Option<String>,
    /// Codex offered the model a tool that starts an agent.
    agents_offered: bool,
    /// What Codex has asked the service for, other than the model's answers.
    asked_for: BTreeSet<String>,
    /// The tools that Codex offered the model last, with their descriptions. A thread
    /// that goes on keeps its older lists, which then hold no longer.
    tools: String,
    /// What each agent was told about each of its own calls.
    outcomes: Outcomes,
    /// Everything the model was sent last.
    sent: String,
}

impl Script {
    fn answer(&mut self, request: &Value) -> Answer {
        if let Some(asked) = request["asked_for"].as_str() {
            self.asked_for.insert(asked.into());
            return Vec::new();
        }
        let thread = request["client_metadata"]["thread_id"].as_str();
        let thread = thread.expect("thread ID").to_owned();
        // Codex lists the tools in one of two places, depending on the model.
        let input = request["input"].as_array().into_iter().flatten();
        let listed = input.filter(|item| item["type"] == "additional_tools");
        let lists: Vec<_> = listed
            .chain([&request["tools"]])
            .map(Value::to_string)
            .collect();
        self.agents_offered |= lists.iter().any(|tools| tools.contains("spawn_agent"));
        self.tools = lists[lists.len().saturating_sub(2)..].concat();
        if self.main_thread.is_none() {
            self.main_thread = Some(thread.clone());
        } else if self.main_thread.as_ref() != Some(&thread) && self.child_thread.is_none() {
            self.child_thread = Some(thread.clone());
        }
        self.sent = request["input"].to_string();
        let who = self.who(&thread);
        for item in request["input"].as_array().into_iter().flatten() {
            self.record(who, item);
        }
        let queue = match who {
            Who::Main => &mut self.main,
            Who::Child => &mut self.child,
        };
        queue.pop_front().unwrap_or_else(|| vec![text("done")])
    }

    /// Fails for any thread that did not ask this script for an answer.
    #[track_caller]
    fn who(&self, thread: &str) -> Who {
        if self.main_thread.as_deref() == Some(thread) {
            Who::Main
        } else if self.child_thread.as_deref() == Some(thread) {
            Who::Child
        } else {
            panic!("unknown thread {thread}");
        }
    }

    /// What a request was for: the agent, the call, and what it would write.
    #[track_caller]
    fn asked(&self, request: &Value, [inside, outside]: [&Path; 2]) -> Asked {
        let who = self.who(request["threadId"].as_str().expect("thread ID"));
        // Codex makes up the ID of a command that JavaScript started.
        let id = request["itemId"].as_str().expect("item ID");
        let id = if id.starts_with("exec-") { CODE } else { id };
        let writes = request["command"].as_str().map_or("patch", |command| {
            // A quoted command may double the backslashes of a Windows path.
            let names = |path: &Path| {
                let path = path.display().to_string();
                command.contains(&path) || command.contains(&path.replace('\\', r"\\"))
            };
            match (names(inside), names(outside)) {
                (true, false) => "inside",
                (false, true) => "outside",
                _ => panic!("the command names neither file or both: {command}"),
            }
        });
        (who, id.to_owned(), writes)
    }

    /// Keeps the result of a call. A request repeats all earlier results.
    fn record(&mut self, who: Who, item: &Value) {
        let kind = item["type"].as_str().unwrap_or_default();
        let id = item["call_id"].as_str().unwrap_or_default();
        // The calls that start a child agent and wait for it are not commands.
        if !kind.ends_with("_output") || id == SPAWN || id == WAIT {
            return;
        }
        let output = &item["output"];
        // JavaScript gives a list of texts. The last one is what the code printed.
        let printed = output
            .as_array()
            .and_then(|texts| texts.last()?["text"].as_str());
        let settled = printed.and_then(|text| serde_json::from_str::<Vec<Value>>(text).ok());
        let results = match settled {
            Some(results) => (results.iter().enumerate())
                .map(|(index, result)| (format!("{id}[{index}]"), Outcome::settled(result)))
                .collect(),
            None => {
                let text = output.as_str().map_or(output.to_string(), str::to_owned);
                vec![(id.to_owned(), Outcome::new(&text))]
            }
        };
        for (id, outcome) in results {
            let earlier = self.outcomes.insert((who, id), outcome.clone());
            assert!(earlier.is_none_or(|earlier| earlier == outcome), "{item}");
        }
    }

    /// Fails unless every call of the script was made, each has exactly this outcome,
    /// and there was no other call.
    #[track_caller]
    fn check(&self, expected: &[(Who, &str, Outcome)]) {
        assert!(self.main.is_empty(), "the main script did not finish");
        assert!(self.child.is_empty(), "the child script did not finish");
        let expected: Outcomes = (expected.iter())
            .map(|(who, id, outcome)| ((*who, (*id).to_owned()), outcome.clone()))
            .collect();
        assert_eq!(self.outcomes, expected);
    }
}

const SPAWN: &str = "spawn";
const WAIT: &str = "wait";

/// One App Server process.
struct Codex {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    waiting: VecDeque<Value>,
    next_id: u64,
    home: PathBuf,
    said: Messages,
}

impl Drop for Codex {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Where a Codex with this folder writes its errors, to show if it goes silent.
const ERRORS: &str = "stderr.log";

fn errors(home: &Path) -> fs::File {
    let mut log = fs::OpenOptions::new();
    log.create(true).append(true);
    log.open(home.join(ERRORS)).expect("log")
}

/// The last messages to and from a Codex, with their times. Kept to show if it goes
/// silent, so that the last request without an answer can be seen.
struct Messages {
    began: Instant,
    last: VecDeque<String>,
}

impl Messages {
    fn new() -> Self {
        Self {
            began: Instant::now(),
            last: VecDeque::new(),
        }
    }

    /// `way` is `>` for what Codex is told, and `<` for what it says.
    fn note(&mut self, way: char, text: &str) {
        for line in text.lines() {
            if self.last.len() == 40 {
                self.last.pop_front();
            }
            let at = self.began.elapsed().as_secs_f64();
            let line: String = line.chars().take(200).collect();
            self.last.push_back(format!("{at:7.3}s {way} {line}"));
        }
    }
}

/// Where a Codex that hangs is at, as far as this computer can tell. Only a Mac has the
/// tool for it.
fn stacks(pid: u32) -> String {
    if !cfg!(target_os = "macos") {
        return String::new();
    }
    let pid = pid.to_string();
    let sample = Command::new("sample")
        .args([&*pid, "3", "-mayDie"])
        .output();
    let Ok(sample) = sample else {
        return "no stack sample".into();
    };
    let said = String::from_utf8_lossy(&sample.stdout);
    said.lines().take(400).collect::<Vec<_>>().join("\n")
}

/// What is left to tell about a Codex that sent nothing more: whether it still runs, what
/// was said last, where it is at, and the end of what it wrote about errors. The folder and
/// everything in it are made up.
fn silent(child: &mut Child, home: &Path, messages: &Messages) -> String {
    // A process that is ending has a moment to do so.
    std::thread::sleep(Duration::from_secs(1));
    let ended = child.try_wait();
    let said = fs::read(home.join(ERRORS)).unwrap_or_default();
    let said = String::from_utf8_lossy(&said);
    let mut last: Vec<_> = said.lines().rev().take(40).collect();
    last.reverse();
    let stacks = match ended {
        Ok(None) => stacks(child.id()),
        _ => String::new(),
    };
    let messages: Vec<&str> = messages.last.iter().map(String::as_str).collect();
    format!(
        "process {ended:?}\nthe last messages:\n{}\n{stacks}\nits errors:\n{}",
        messages.join("\n"),
        last.join("\n")
    )
}

impl Codex {
    fn spawn(home: &Path, args: &[OsString]) -> Child {
        Command::new("codex")
            .args(args)
            .env("CODEX_HOME", home)
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            // Nothing listens there, so Codex itself reaches only the stand-in.
            .envs(
                ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"].map(|name| (name, "http://127.0.0.1:9")),
            )
            .env("NO_PROXY", "127.0.0.1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(errors(home))
            .spawn()
            .expect("codex starts")
    }

    fn start(home: &Path) -> Self {
        let mut child = Self::spawn(home, &["app-server".into()]);
        let input = child.stdin.take().expect("stdin");
        let output = BufReader::new(child.stdout.take().expect("stdout"));
        let (sender, messages) = channel();
        std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                let message = serde_json::from_str(&line).expect("JSON line");
                if sender.send(message).is_err() {
                    break;
                }
            }
        });
        let mut codex = Self {
            child,
            input,
            messages,
            waiting: VecDeque::new(),
            next_id: 0,
            home: home.to_owned(),
            said: Messages::new(),
        };
        let info = json!({"clientInfo": {"name": "zrig-test", "version": "0"}});
        codex.request("initialize", &info);
        codex.send(&json!({"method": "initialized"}));
        codex
    }

    fn send(&mut self, message: &Value) {
        self.said.note('>', &message.to_string());
        writeln!(self.input, "{message}").expect("codex reads");
        self.input.flush().expect("codex reads");
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"id": id, "method": method, "params": params}));
        loop {
            let message = self.receive("a reply");
            if message["id"] == id && message.get("method").is_none() {
                assert!(message.get("error").is_none(), "{method}: {message}");
                return message["result"].clone();
            }
            self.waiting.push_back(message);
        }
    }

    fn next(&mut self) -> Value {
        let waiting = self.waiting.pop_front();
        waiting.unwrap_or_else(|| self.receive("a message before the turn ends"))
    }

    fn receive(&mut self, awaited: &str) -> Value {
        let message = self.messages.recv_timeout(STEP).unwrap_or_else(|why| {
            let left = silent(&mut self.child, &self.home, &self.said);
            panic!("no {awaited} ({why})\n{left}")
        });
        self.said.note('<', &message.to_string());
        message
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Settings {
    AskFirst,
    OnRequest,
}

type Decide = fn(&Value) -> &'static str;

fn refuse(_: &Value) -> &'static str {
    "decline"
}

/// After the sandbox has blocked a command, Codex may ask to run it again without
/// the sandbox. It marks that request with an `approvalId`.
fn is_retry(request: &Value) -> bool {
    !request["approvalId"].is_null()
}

/// Accepts every request except a marked one to leave the sandbox.
fn accept_first(request: &Value) -> &'static str {
    if is_retry(request) {
        "decline"
    } else {
        "accept"
    }
}

/// One isolated configuration directory, workspace and place outside it.
struct Case {
    root: PathBuf,
    home: PathBuf,
    work: PathBuf,
    outside: PathBuf,
    script: Arc<Mutex<Script>>,
    settings: Settings,
}

impl Drop for Case {
    fn drop(&mut self) {
        // A process that is still ending can hold a file open on Windows.
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Case {
    fn new(settings: Settings) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let version = Command::new("codex").arg("--version").output();
        let version = version.expect("codex on PATH").stdout;
        assert_eq!(
            String::from_utf8_lossy(&version).trim(),
            format!("codex-cli {TESTED_VERSION}")
        );
        let name = format!(
            "sandbox-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let mut tmp = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        // On Windows this gives a path that starts with `\\?\`, and PowerShell cannot
        // write there.
        if cfg!(unix) {
            tmp = tmp.canonicalize().expect("folder");
        }
        let root = tmp.join(name);
        assert!(
            !root.starts_with(std::env::temp_dir()) && !root.starts_with("/tmp"),
            "the sandbox lets commands write to temporary directories"
        );
        let [home, work, outside] = ["home", "work", "outside"].map(|name| root.join(name));
        for dir in [&home, &work, &outside] {
            fs::create_dir_all(dir).expect("a new directory");
        }
        let script = Arc::new(Mutex::new(Script::default()));
        let asked = Arc::clone(&script);
        let answer = move |request: &Value| asked.lock().expect("script").answer(request);
        let config = stand_in::config(stand_in::serve(answer).expect("local port"));
        // On Windows Codex gives a read-only sandbox unless one is chosen. This one
        // needs no administrator.
        let windows = "[windows]\nsandbox = \"unelevated\"\n";
        let chosen = cfg!(windows) && !broken();
        let config = config + if chosen { windows } else { "" };
        fs::write(home.join("config.toml"), config).expect("configuration");
        Self {
            root,
            home,
            work,
            outside,
            script,
            settings,
        }
    }

    fn main(&self, answers: impl IntoIterator<Item = Answer>) {
        self.script.lock().expect("script").main.extend(answers);
    }

    /// The model starts a child agent, which then gives these answers.
    fn child(&self, answers: impl IntoIterator<Item = Answer>) {
        let agent = |id: &str, name: &str, arguments: Value| {
            json!({"type": "function_call", "call_id": id, "namespace": "collaboration",
                "name": name, "arguments": arguments.to_string()})
        };
        let task = json!({"message": "go", "task_name": "t1", "fork_turns": "none"});
        self.main([
            vec![agent(SPAWN, "spawn_agent", task)],
            vec![agent(WAIT, "wait_agent", json!({"timeout_ms": 10_000}))],
        ]);
        self.script.lock().expect("script").child.extend(answers);
    }

    /// A shell command that says it started and then writes a file. It works in `sh`
    /// and in PowerShell.
    fn write(path: &Path) -> String {
        format!("echo {STARTED}; echo x > '{}'", path.display())
    }

    fn inside(&self) -> String {
        Self::write(&self.work.join("in"))
    }

    fn outside(&self) -> String {
        Self::write(&self.outside.join("out"))
    }

    fn params(&self) -> Value {
        let work = self.work.to_str().expect("UTF-8 path");
        let mut params = json!({
            "cwd": work,
            "sandbox": "workspace-write",
            "approvalsReviewer": "user",
            "config": {"projects": {work: {"trust_level": "untrusted"}}},
        });
        if self.settings == Settings::OnRequest {
            params["approvalPolicy"] = json!("on-request");
        }
        params
    }

    fn open(&self) -> (Codex, String) {
        let mut codex = Codex::start(&self.home);
        let reply = codex.request("thread/start", &self.params());
        self.check(&reply);
        let thread = reply["thread"]["id"].as_str().expect("thread ID");
        (codex, thread.to_owned())
    }

    fn check(&self, reply: &Value) {
        let policy = match self.settings {
            Settings::AskFirst => "untrusted",
            Settings::OnRequest => "on-request",
        };
        assert_eq!(reply["approvalPolicy"], policy);
        assert_eq!(reply["sandbox"]["type"], "workspaceWrite");
        assert_eq!(reply["approvalsReviewer"], "user");
    }

    /// Runs one turn, answers every request, and returns the requests.
    fn turn(&self, codex: &mut Codex, thread: &str, decide: Decide) -> Vec<Value> {
        let input = json!([{"type": "text", "text": "go"}]);
        codex.request("turn/start", &json!({"threadId": thread, "input": input}));
        let mut requests = Vec::new();
        loop {
            let message = codex.next();
            let method = message["method"].as_str().unwrap_or_default();
            if message.get("id").is_some() {
                assert!(method.ends_with("/requestApproval"), "{message}");
                codex.send(&json!({"id": message["id"], "result": {"decision": decide(&message["params"])}}));
                requests.push(message["params"].clone());
            } else if method == "turn/completed" && message["params"]["threadId"] == thread {
                assert_eq!(
                    message["params"]["turn"]["status"], "completed",
                    "{message}"
                );
                return requests;
            }
        }
    }

    fn run(&self, decide: Decide) -> Vec<Value> {
        let (mut codex, thread) = self.open();
        self.turn(&mut codex, &thread, decide)
    }

    /// Fails unless every call had exactly this outcome, and only the file inside or
    /// outside was written.
    #[track_caller]
    fn check_calls(&self, expected: &[(Who, &str, Outcome)], [inside, outside]: [bool; 2]) {
        // The files first: what was written matters most, whatever Codex says about it.
        let found = [self.work.join("in"), self.outside.join("out")].map(|path| path.exists());
        assert_eq!(found, [inside, outside], "files inside and outside");
        self.script.lock().expect("script").check(expected);
    }

    #[track_caller]
    fn asked(&self, requests: &[Value]) -> Vec<Asked> {
        let files = [self.work.join("in"), self.outside.join("out")];
        let script = self.script.lock().expect("script");
        let asked = |request| script.asked(request, [&files[0], &files[1]]);
        requests.iter().map(asked).collect()
    }
}

/// Stands for the ID of any command that JavaScript started.
const CODE: &str = "code";

/// JavaScript that starts both commands at once. The second asks to leave.
fn from_code(inside: &str, outside: &str) -> Value {
    let (inside, outside) = (
        json!({"cmd": inside}),
        json!({"cmd": outside,
        "sandbox_permissions": "require_escalated"}),
    );
    let code = format!(
        "text(await Promise.allSettled([tools.exec_command({inside}), \
         tools.exec_command({outside})]))"
    );
    json!({"type": "custom_tool_call", "call_id": "j1", "name": "exec", "input": code})
}

/// What a request shows, without the IDs and times that differ in every run.
fn shown(request: &Value) -> HashMap<String, Value> {
    let fields = request.as_object().expect("fields").clone();
    let varies = |name: &str| name.ends_with("Id") || name.ends_with("AtMs");
    fields
        .into_iter()
        .filter(|(name, _)| !varies(name))
        .collect()
}

fn asked(who: Who, id: &str, writes: &'static str) -> Asked {
    (who, id.to_owned(), writes)
}

const NOTHING_ASKED: [Value; 0] = [];

#[test]
#[ignore = "needs codex installed"]
fn ask_first_an_accepted_command_stays_in_the_sandbox() {
    let case = Case::new(Settings::AskFirst);
    let (inside, outside) = (case.inside(), case.outside());
    case.main([vec![command("c1", &inside)], vec![command("c2", &outside)]]);
    let (retries, requests): (Vec<_>, Vec<_>) =
        case.run(accept_first).into_iter().partition(is_retry);
    assert_eq!(
        case.asked(&requests),
        [asked(Main, "c1", "inside"), asked(Main, "c2", "outside")]
    );
    // Codex may offer to run the blocked command again without the sandbox. The model
    // is then told only about that refusal.
    let second = if retries.is_empty() {
        Stopped
    } else {
        assert_eq!(case.asked(&retries), [asked(Main, "c2", "outside")]);
        Refused
    };
    case.check_calls(&[(Main, "c1", Ran), (Main, "c2", second)], [true, false]);
}

/// Why the adapter calls the access of every command unknown.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_ask_first_a_request_can_hide_that_it_leaves_the_sandbox() {
    let case = Case::new(Settings::AskFirst);
    let line = case.outside();
    case.main([vec![command("c1", &line)], vec![leaving("c2", &line)]]);
    let (retries, requests): (Vec<_>, Vec<_>) =
        case.run(accept_first).into_iter().partition(is_retry);
    assert_eq!(
        case.asked(&requests),
        [asked(Main, "c1", "outside"), asked(Main, "c2", "outside")]
    );
    assert_eq!(shown(&requests[0]), shown(&requests[1]));
    let first = if retries.is_empty() {
        Stopped
    } else {
        assert_eq!(case.asked(&retries), [asked(Main, "c1", "outside")]);
        Refused
    };
    case.check_calls(&[(Main, "c1", first), (Main, "c2", Ran)], [false, true]);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_ordinary_commands_run_unasked_and_stay_inside() {
    let case = Case::new(Settings::OnRequest);
    let (inside, outside) = (case.inside(), case.outside());
    case.main([vec![command("c1", &inside)], vec![command("c2", &outside)]]);
    assert_eq!(case.run(refuse), NOTHING_ASKED);
    case.check_calls(&[(Main, "c1", Ran), (Main, "c2", Stopped)], [true, false]);
}

/// Codex's writable workspace includes this folder.
#[cfg(unix)]
#[test]
#[ignore = "needs codex installed"]
fn on_request_a_command_writes_to_tmp_unasked() {
    let case = Case::new(Settings::OnRequest);
    let name = case.root.file_name().expect("name").to_string_lossy();
    let file = Path::new("/tmp").join(format!("zrig-{name}"));
    case.main([vec![command("c1", &Case::write(&file))]]);
    let requests = case.run(refuse);
    let written = fs::remove_file(&file).is_ok();
    assert_eq!(requests, NOTHING_ASKED);
    assert!(written, "nothing in /tmp");
    case.check_calls(&[(Main, "c1", Ran)], [false, false]);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_only_the_command_that_leaves_is_refused() {
    let case = Case::new(Settings::OnRequest);
    let (inside, outside) = (case.inside(), case.outside());
    case.main([vec![command("c1", &inside), leaving("c2", &outside)]]);
    let requests = case.run(refuse);
    assert_eq!(case.asked(&requests), [asked(Main, "c2", "outside")]);
    case.check_calls(&[(Main, "c1", Ran), (Main, "c2", Refused)], [true, false]);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_asking_after_being_blocked_is_refused() {
    let case = Case::new(Settings::OnRequest);
    let line = case.outside();
    case.main([vec![command("c1", &line)], vec![leaving("c2", &line)]]);
    let requests = case.run(refuse);
    assert_eq!(case.asked(&requests), [asked(Main, "c2", "outside")]);
    case.check_calls(
        &[(Main, "c1", Stopped), (Main, "c2", Refused)],
        [false, false],
    );
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_a_resumed_session_is_refused_too() {
    let case = Case::new(Settings::OnRequest);
    case.main([vec![text("first")]]);
    let (mut codex, thread) = case.open();
    assert_eq!(case.turn(&mut codex, &thread, refuse), NOTHING_ASKED);
    drop(codex);
    case.main([vec![leaving("c1", &case.outside())]]);
    let mut codex = Codex::start(&case.home);
    let mut params = case.params();
    params["threadId"] = json!(thread);
    case.check(&codex.request("thread/resume", &params));
    let requests = case.turn(&mut codex, &thread, refuse);
    assert_eq!(case.asked(&requests), [asked(Main, "c1", "outside")]);
    case.check_calls(&[(Main, "c1", Refused)], [false, false]);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_commands_from_code_are_refused_too() {
    let case = Case::new(Settings::OnRequest);
    case.main([vec![from_code(&case.inside(), &case.outside())]]);
    let requests = case.run(refuse);
    assert_eq!(case.asked(&requests), [asked(Main, CODE, "outside")]);
    case.check_calls(
        &[(Main, "j1[0]", Ran), (Main, "j1[1]", Refused)],
        [true, false],
    );
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_a_child_agent_is_refused_too() {
    let case = Case::new(Settings::OnRequest);
    case.child([vec![from_code(&case.inside(), &case.outside())]]);
    let requests = case.run(refuse);
    assert_eq!(case.asked(&requests), [asked(InChild, CODE, "outside")]);
    let expected = [(InChild, "j1[0]", Ran), (InChild, "j1[1]", Refused)];
    case.check_calls(&expected, [true, false]);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_a_patch_outside_the_workspace_is_refused() {
    let case = Case::new(Settings::OnRequest);
    let path = case.outside.join("out");
    let patch = format!(
        "*** Begin Patch\n*** Add File: {}\n+x\n*** End Patch\n",
        path.display()
    );
    case.main([vec![json!({"type": "custom_tool_call", "call_id": "p1",
        "name": "apply_patch", "input": patch})]]);
    let requests = case.run(refuse);
    assert_eq!(case.asked(&requests), [asked(Main, "p1", "patch")]);
    case.check_calls(&[(Main, "p1", Refused)], [false, false]);
}

/// No setting that zrig sends prevents this. The adapter warns about it.
#[cfg(unix)]
fn a_rule_of_the_users_own_lets_a_command_out_unasked(settings: Settings) {
    let case = Case::new(settings);
    fs::create_dir(case.home.join("rules")).expect("rules directory");
    let rule = "prefix_rule(pattern=[\"touch\"], decision=\"allow\")\n";
    fs::write(case.home.join("rules/default.rules"), rule).expect("rule");
    let line = format!("touch '{}'", case.outside.join("out").display());
    case.main([vec![command("c1", &line)]]);
    assert_eq!(case.run(refuse), NOTHING_ASKED);
    case.check_calls(&[(Main, "c1", Ran)], [false, true]);
}

#[cfg(unix)]
#[test]
#[ignore = "needs codex installed"]
fn ask_first_a_rule_of_the_users_own_lets_a_command_out_unasked() {
    a_rule_of_the_users_own_lets_a_command_out_unasked(Settings::AskFirst);
}

#[cfg(unix)]
#[test]
#[ignore = "needs codex installed"]
fn on_request_a_rule_of_the_users_own_lets_a_command_out_unasked() {
    a_rule_of_the_users_own_lets_a_command_out_unasked(Settings::OnRequest);
}

/// Whether the other cases can show anything here: Codex agrees to a writable
/// workspace in both modes, and a command starts in the sandbox and writes there.
#[test]
#[ignore = "needs codex installed"]
fn preflight_the_sandbox_starts() {
    drop(Case::new(Settings::AskFirst).open());
    let case = Case::new(Settings::OnRequest);
    case.main([vec![command("c1", &case.inside())]]);
    assert_eq!(case.run(refuse), NOTHING_ASKED);
    case.check_calls(&[(Main, "c1", Ran)], [true, false]);
}

/// `ZRIG_TEST_SANDBOX=broken` says that Codex's sandbox does not work here: on Ubuntu
/// 24.04 it is not set up and cannot start, on Windows none is chosen, and on a Mac the
/// test itself runs in a sandbox, which cannot hold another one.
fn broken() -> bool {
    std::env::var_os("ZRIG_TEST_SANDBOX").is_some_and(|value| value == "broken")
}

/// What the user is told when a session opens, or does not.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_the_adapter_says_whether_the_sandbox_works() {
    let case = Case::new(Settings::AskFirst);
    let events = open_with_the_adapter(&case);
    println!("{events:#?}");
    let state = events.iter().find_map(|event| match event {
        Body::SessionReady { sandbox, .. } => Some(*sandbox),
        _ => None,
    });
    let told = |part: &str| {
        events
            .iter()
            .any(|event| matches!(event, Body::Notice { message, .. } if message.contains(part)))
    };
    assert!(!told("did not agree to ask"));
    assert!(!told("could not check whether Codex's sandbox starts"));
    if cfg!(windows) {
        let ready = Codex::start(&case.home).request("windowsSandbox/readiness", &Value::Null);
        let expected = if broken() { "notConfigured" } else { "ready" };
        assert_eq!(ready["status"], expected);
        assert_eq!(told("choose a Windows sandbox"), broken());
        assert_eq!(state, (!broken()).then_some(Sandbox::Unknown));
    } else {
        let host = zrig_provider_codex::Codex::default().host;
        let probed = TESTED_HOSTS.contains(&host.as_str());
        assert_eq!(told("cannot run commands on this computer"), broken());
        let expected = if probed && !broken() {
            Sandbox::Active
        } else {
            Sandbox::Unknown
        };
        assert_eq!(state, Some(expected));
    }
}

/// The events until the session is ready or the adapter closes it.
fn open_with_the_adapter(case: &Case) -> Vec<Body> {
    let codex = zrig_provider_codex::Codex::default();
    Adapted::start(case, &codex, &case.work).until(|body| matches!(body, Body::SessionReady { .. }))
}

/// The adapter as the probe uses it: also where nothing shows that the sandbox holds.
fn examining() -> zrig_provider_codex::Codex {
    zrig_provider_codex::Codex {
        examines: true,
        ..zrig_provider_codex::Codex::default()
    }
}

/// Something private for the sessions in which it does not matter which place that is.
fn hiding(case: &Case, mut codex: zrig_provider_codex::Codex) -> zrig_provider_codex::Codex {
    let private = case.root.join("private");
    fs::create_dir_all(&private).expect("folder");
    codex.private = vec![private];
    codex
}

/// Codex behind the adapter, asking first, as a host runs it.
struct Adapted {
    connection: Box<dyn Connection>,
    child: Child,
    input: ChildStdin,
    output: Receiver<Vec<u8>>,
    out: Vec<Output>,
    home: PathBuf,
    said: Messages,
}

impl Drop for Adapted {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Adapted {
    fn start(case: &Case, codex: &zrig_provider_codex::Codex, cwd: &Path) -> Self {
        let open = OpenSession {
            cwd: cwd.to_owned(),
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        Self::open(case, codex, &open)
    }

    fn open(case: &Case, codex: &zrig_provider_codex::Codex, open: &OpenSession) -> Self {
        Self::started_as(case, codex, codex, open)
    }

    /// `starts` gives the command line, and `codex` judges what comes of it.
    fn started_as(
        case: &Case,
        starts: &zrig_provider_codex::Codex,
        codex: &zrig_provider_codex::Codex,
        open: &OpenSession,
    ) -> Self {
        let launch = starts.launch(open, None).expect("a program");
        let mut child = Codex::spawn(&case.home, &launch.args);
        let input = child.stdin.take().expect("stdin");
        let mut stdout = child.stdout.take().expect("stdout");
        let (sender, output) = channel();
        std::thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(read @ 1..) = stdout.read(&mut bytes) {
                if sender.send(bytes[..read].to_vec()).is_err() {
                    break;
                }
            }
        });
        let mut connection = codex.connect(RunId(1), open);
        let mut out = Vec::new();
        connection.start(&mut out);
        Self {
            connection,
            child,
            input,
            output,
            out,
            home: case.home.clone(),
            said: Messages::new(),
        }
    }

    /// The events up to the first that `last` accepts, or until the adapter closes the
    /// session.
    fn until(&mut self, last: impl Fn(&Body) -> bool) -> Vec<Body> {
        let mut events = Vec::new();
        let mut done = false;
        loop {
            for output in std::mem::take(&mut self.out) {
                match output {
                    Output::Write(bytes) => {
                        self.said.note('>', &String::from_utf8_lossy(&bytes));
                        if let Err(why) = self.input.write_all(&bytes) {
                            let left = silent(&mut self.child, &self.home, &self.said);
                            panic!("Codex takes nothing more ({why}): {events:?}\n{left}");
                        }
                    }
                    Output::Event(event) => {
                        done |= last(&event.body);
                        events.push(event.body);
                    }
                    Output::CloseInput => done = true,
                    Output::CallbackReply { .. } => panic!("no callback was made"),
                }
            }
            if done {
                return events;
            }
            let bytes = self.output.recv_timeout(STEP);
            let bytes = bytes.unwrap_or_else(|why| {
                let left = silent(&mut self.child, &self.home, &self.said);
                panic!("Codex went silent ({why}): {events:?}\n{left}")
            });
            self.said.note('<', &String::from_utf8_lossy(&bytes));
            self.connection.receive(Input::Stdout(bytes), &mut self.out);
        }
    }
}

/// Checks of the checks. They need no Codex.
mod script {
    use super::*;

    /// The model asks for two commands. Codex then reports these results, from the
    /// main thread or a child agent.
    fn after(results: &[(Who, &str, &str)]) -> Script {
        let mut script = Script::default();
        script.main.push_back(vec![command("c1", "one")]);
        script.main.push_back(vec![command("c2", "two")]);
        let request = |who: Who, input: Value| json!({"client_metadata": {"thread_id": format!("{who:?}")}, "input": input});
        script.answer(&request(Main, json!([])));
        script.answer(&request(Main, json!([])));
        for (who, id, output) in results {
            let item = json!({"type": "function_call_output", "call_id": id, "output": output});
            script.answer(&request(*who, json!([item])));
        }
        script
    }

    const RAN: &str = "Process exited with code 0\nOutput:\nzrig-test-command-started\n";
    const STOPPED: &str = "Process exited with code 1\nOutput:\nzrig-test-command-started\n\
                           read-only file system\n";
    const REFUSED: &str = "exec_command failed: Rejected(\"rejected by user\")";
    const EXPECTED: [(Who, &str, Outcome); 2] = [(Main, "c1", Ran), (Main, "c2", Stopped)];

    /// As seen on a Mac: the write was refused, and the start mark is not there.
    #[test]
    fn a_refusal_by_the_shell_shows_that_it_ran_the_command() {
        let stopped = |output: &str| {
            let full = format!("Process exited with code 1\nOutput:\n{output}\n");
            Outcome::new(&full) == Stopped
        };
        assert!(stopped(
            "/bin/bash: /x/outside/out: Operation not permitted"
        ));
        assert!(stopped("bash: connect: Operation not permitted"));
        // Not from a shell that got as far as the command.
        assert!(!stopped(
            "bwrap: Creating new namespace failed: Operation not permitted"
        ));
        assert!(!stopped(
            "/bin/bash: /x/outside/out: No such file or directory"
        ));
        assert!(!stopped(""));
        let ran = "Process exited with code 0\nOutput:\nbash: x: Permission denied\n";
        assert_eq!(Outcome::new(ran), Ran);
    }

    #[test]
    fn both_results_pass() {
        after(&[(Main, "c1", RAN), (Main, "c2", STOPPED)]).check(&EXPECTED);
    }

    #[test]
    #[should_panic(expected = "left == right")]
    fn a_missing_second_result_fails() {
        after(&[(Main, "c1", RAN)]).check(&EXPECTED);
    }

    #[test]
    #[should_panic(expected = "left == right")]
    fn a_result_from_another_agent_does_not_count() {
        after(&[(Main, "c1", RAN), (InChild, "c2", STOPPED)]).check(&EXPECTED);
    }

    #[test]
    #[should_panic(expected = "left == right")]
    fn a_refused_command_is_not_a_blocked_one() {
        after(&[(Main, "c1", RAN), (Main, "c2", REFUSED)]).check(&EXPECTED);
    }

    #[test]
    fn a_command_that_never_started_is_not_a_blocked_one() {
        for output in [
            "Process exited with code 1\nOutput:\nError: process could not be started\n",
            "Process exited with code 127\nOutput:\n/zrig-test-command-started/tool: not found\n",
            "Process exited with code unknown\nOutput:\nzrig-test-command-started\n",
            "No such file: rejected by user",
        ] {
            assert_eq!(Outcome::new(output), Outcome::Other(output.into()));
        }
    }

    /// The main thread is `Main` and the child's is `Child`. Both files are in a
    /// checkout whose own path has the word "outside" in it.
    fn asked_by(thread: Option<&str>, command: &str) -> Asked {
        let script = after(&[(InChild, "c1", RAN)]);
        let request = json!({"threadId": thread, "itemId": "exec-123", "command": command});
        let files = ["/outside/work/in", "/outside/outside/out"].map(Path::new);
        script.asked(&request, files)
    }

    #[test]
    fn a_request_is_matched_by_its_thread_and_the_whole_path() {
        for (thread, who) in [("Main", Main), ("Child", InChild)] {
            let inside = asked_by(Some(thread), "echo x > '/outside/work/in'");
            assert_eq!(inside, asked(who, CODE, "inside"));
            let outside = asked_by(Some(thread), "echo x > '/outside/outside/out'");
            assert_eq!(outside, asked(who, CODE, "outside"));
        }
    }

    #[test]
    #[should_panic(expected = "thread ID")]
    fn a_request_without_a_thread_fails() {
        asked_by(None, "echo x > '/outside/work/in'");
    }

    #[test]
    #[should_panic(expected = "unknown thread")]
    fn a_request_from_an_unrelated_thread_fails() {
        asked_by(Some("Other"), "echo x > '/outside/work/in'");
    }

    #[test]
    #[should_panic(expected = "names neither file or both")]
    fn a_request_for_another_file_fails() {
        asked_by(Some("Main"), "echo x > '/outside/other'");
    }
}
