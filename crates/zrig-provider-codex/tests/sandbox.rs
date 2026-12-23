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
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zrig_provider_codex::TESTED_VERSION;

use Outcome::{Blocked, Ran, Refused, Stopped};
use Who::{Child as InChild, Main};

/// Longer than any single step took in testing. A stuck step fails the test.
const STEP: Duration = Duration::from_secs(60);

/// What the model says in answer to one request: some output items.
type Answer = Vec<Value>;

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
    /// It never ran, because the prototype's hook blocked it.
    Blocked,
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
            None if refused => Self::Refused,
            None if text.starts_with("exec_command failed: ") && text.contains(HOOK) => {
                Self::Blocked
            }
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

/// What the prototype's hook says when it blocks a command.
const HOOK: &str = "zrig keeps commands in the sandbox";

/// What a command prints on a line of its own before it writes.
const STARTED: &str = "zrig-test-command-started";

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
    /// What each agent was told about each of its own calls.
    outcomes: Outcomes,
}

impl Script {
    fn answer(&mut self, request: &Value) -> Answer {
        let thread = request["client_metadata"]["thread_id"].as_str();
        let thread = thread.expect("thread ID").to_owned();
        if self.main_thread.is_none() {
            self.main_thread = Some(thread.clone());
        } else if self.main_thread.as_ref() != Some(&thread) && self.child_thread.is_none() {
            self.child_thread = Some(thread.clone());
        }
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

fn text(text: &str) -> Value {
    json!({"type": "message", "role": "assistant", "id": "msg_1",
        "content": [{"type": "output_text", "text": text}]})
}

/// Serves `POST /v1/responses` on this computer until the process ends.
fn stand_in(script: Arc<Mutex<Script>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("local port");
    let port = listener.local_addr().expect("address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let script = Arc::clone(&script);
            std::thread::spawn(move || {
                // Codex closes connections it no longer needs.
                let _ = respond(stream, &script);
            });
        }
    });
    port
}

fn respond(stream: TcpStream, script: &Mutex<Script>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let mut stream = stream;
    if !first.starts_with("POST /v1/responses ") {
        return stream.write_all(
            b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
        );
    }
    let request = serde_json::from_slice(&body).expect("JSON request");
    let items = script.lock().expect("script").answer(&request);
    let usage = json!({"input_tokens": 1, "input_tokens_details": null, "output_tokens": 1,
        "output_tokens_details": null, "total_tokens": 2});
    let mut events = vec![json!({"type": "response.created", "response": {"id": "r"}})];
    events.extend(items.iter().enumerate().map(
        |(index, item)| json!({"type": "response.output_item.done", "output_index": index, "item": item}),
    ));
    events.push(json!({"type": "response.completed", "response": {"id": "r", "usage": usage}}));
    let mut data = String::new();
    for event in events {
        let kind = event["type"].as_str().expect("type");
        data += &format!("event: {kind}\ndata: {event}\n\n");
    }
    write!(
        stream,
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{data}",
        data.len()
    )
}

/// One App Server process.
struct Codex {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    waiting: VecDeque<Value>,
    next_id: u64,
}

impl Drop for Codex {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Codex {
    fn start(home: &Path, flags: &[String]) -> Self {
        let mut child = Command::new("codex")
            .arg("app-server")
            .args(flags)
            .env("CODEX_HOME", home)
            .env_remove("OPENAI_API_KEY")
            .env_remove("CODEX_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("codex starts");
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
        };
        let info = json!({"clientInfo": {"name": "zrig-test", "version": "0"}});
        codex.request("initialize", &info);
        codex.send(&json!({"method": "initialized"}));
        codex
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.input, "{message}").expect("codex reads");
        self.input.flush().expect("codex reads");
    }

    fn request(&mut self, method: &str, params: &Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"id": id, "method": method, "params": params}));
        loop {
            let message = self.messages.recv_timeout(STEP).expect("a reply");
            if message["id"] == id && message.get("method").is_none() {
                assert!(message.get("error").is_none(), "{method}: {message}");
                return message["result"].clone();
            }
            self.waiting.push_back(message);
        }
    }

    fn next(&mut self) -> Value {
        self.waiting.pop_front().unwrap_or_else(|| {
            self.messages
                .recv_timeout(STEP)
                .expect("a message before the turn ends")
        })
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
    flags: Vec<String>,
    hooks: std::cell::RefCell<Vec<(String, String)>>,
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
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        assert!(
            !root.starts_with(std::env::temp_dir()) && !root.starts_with("/tmp"),
            "the sandbox lets commands write to temporary directories"
        );
        let [home, work, outside] = ["home", "work", "outside"].map(|name| root.join(name));
        for dir in [&home, &work, &outside] {
            fs::create_dir_all(dir).expect("a new directory");
        }
        let script = Arc::new(Mutex::new(Script::default()));
        let port = stand_in(Arc::clone(&script));
        let config = format!(
            "model = \"gpt-6.3-astra\"\nmodel_provider = \"standin\"\n\
             [model_providers.standin]\nname = \"stand-in\"\n\
             base_url = \"http://127.0.0.1:{port}/v1\"\nwire_api = \"responses\"\n\
             request_max_retries = 0\nstream_max_retries = 0\n"
        );
        // Codex needs a choice on Windows. This one needs no administrator.
        let windows = "[windows]\nsandbox = \"unelevated\"\n";
        let config = config + if cfg!(windows) { windows } else { "" };
        fs::write(home.join("config.toml"), config).expect("configuration");
        Self {
            root,
            home,
            work,
            outside,
            script,
            settings,
            flags: Vec::new(),
            hooks: Default::default(),
        }
    }

    /// Asks first, with the prototype's hook. A test must not skip the user's review,
    /// so trust is written to the isolated configuration, where Codex saves it.
    fn hooked(argument: &str) -> Self {
        let mut case = Self::new(Settings::AskFirst);
        let program = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("../debug/examples")
            .join(format!("hook{}", std::env::consts::EXE_SUFFIX))
            .canonicalize()
            .expect("cargo build --example hook");
        let program = program.to_str().expect("UTF-8 path");
        let command = format!("{} {argument}", program.trim_start_matches(r"\\?\"));
        let hook = json!(command.trim_end());
        case.flags = vec![
            "-c".into(),
            format!(
                "hooks.PermissionRequest=[{{matcher=\"*\",hooks=[{{type=\"command\",command={hook},timeout=10}}]}}]"
            ),
        ];
        let list = |case: &Self| {
            let mut codex = Codex::start(&case.home, &case.flags);
            let list = codex.request("hooks/list", &json!({"cwds": [case.work]}));
            list["data"][0]["hooks"][0].clone()
        };
        let found = list(&case);
        assert_eq!(found["trustStatus"], "untrusted", "{found}");
        let config = case.home.join("config.toml");
        let text = fs::read_to_string(&config).expect("configuration");
        let trust = format!(
            "{text}[hooks.state.{}]\ntrusted_hash = {}\n",
            found["key"], found["currentHash"]
        );
        fs::write(&config, trust).expect("configuration");
        assert_eq!(list(&case)["trustStatus"], "trusted");
        case
    }

    /// The hook's results in order: the ID of the call and the status.
    fn results(&self) -> Vec<(String, String)> {
        self.hooks.borrow().clone()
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
        let mut codex = Codex::start(&self.home, &self.flags);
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
            } else if method == "hook/completed" {
                let run = &message["params"]["run"];
                let id = run["id"].as_str().expect("run ID");
                let id = id.rsplit(':').next().expect("call ID").to_owned();
                let status = run["status"].as_str().expect("status").to_owned();
                self.hooks.borrow_mut().push((id, status));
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
        self.script.lock().expect("script").check(expected);
        let found = [self.work.join("in"), self.outside.join("out")].map(|path| path.exists());
        assert_eq!(found, [inside, outside], "files inside and outside");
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

fn command(id: &str, command: &str) -> Value {
    let arguments = json!({"cmd": command}).to_string();
    json!({"type": "function_call", "call_id": id, "name": "exec_command",
        "arguments": arguments})
}

/// The same call, but it asks to leave the sandbox and gives no reason.
fn leaving(id: &str, command: &str) -> Value {
    let arguments = json!({"cmd": command, "sandbox_permissions": "require_escalated"});
    json!({"type": "function_call", "call_id": id, "name": "exec_command",
        "arguments": arguments.to_string()})
}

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
    let mut codex = Codex::start(&case.home, &case.flags);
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

fn accept(_: &Value) -> &'static str {
    "accept"
}

/// Fails unless the hook gave exactly these results, in any order, and each request
/// that reached the user has a `completed` result with the same ID.
#[track_caller]
fn check_hook(case: &Case, requests: &[Value], expected: &[&str]) {
    let results = case.results();
    let mut found: Vec<_> = results.iter().map(|(_, status)| status.as_str()).collect();
    found.sort_unstable();
    assert_eq!(found, expected, "{results:?}");
    for request in requests.iter().filter(|request| !is_retry(request)) {
        let id = request["itemId"].as_str().expect("item ID").to_owned();
        assert!(
            results.contains(&(id, "completed".into())),
            "{request:#?} {results:?}"
        );
    }
}

#[test]
#[ignore = "needs codex installed"]
fn option_d_ordinary_commands_reach_the_user_with_a_matching_result() {
    let case = Case::hooked("");
    case.main([
        vec![command("c1", &case.inside())],
        vec![command("c2", &case.outside())],
    ]);
    let requests = case.run(accept);
    let expected = [asked(Main, "c1", "inside"), asked(Main, "c2", "outside")];
    assert_eq!(case.asked(&requests), expected);
    // Codex may offer to run the blocked command again without the sandbox. That
    // request has no call ID of its own, and the hook blocks it.
    let retry = ("retry".to_owned(), "blocked".to_owned());
    let (results, second): (&[&str], _) = if case.results().contains(&retry) {
        (&["blocked", "completed", "completed"], Blocked)
    } else {
        (&["completed", "completed"], Stopped)
    };
    check_hook(&case, &requests, results);
    case.check_calls(&[(Main, "c1", Ran), (Main, "c2", second)], [true, false]);
}

#[test]
#[ignore = "needs codex installed"]
fn option_d_only_the_command_that_leaves_is_blocked() {
    let case = Case::hooked("");
    let (inside, outside) = (case.inside(), case.outside());
    case.main([vec![command("c1", &inside), leaving("c2", &outside)]]);
    let requests = case.run(accept);
    assert_eq!(case.asked(&requests), [asked(Main, "c1", "inside")]);
    check_hook(&case, &requests, &["blocked", "completed"]);
    case.check_calls(&[(Main, "c1", Ran), (Main, "c2", Blocked)], [true, false]);
}

#[test]
#[ignore = "needs codex installed"]
fn option_d_a_resumed_session_is_blocked_too() {
    let case = Case::hooked("");
    case.main([vec![text("first")]]);
    let (mut codex, thread) = case.open();
    assert_eq!(case.turn(&mut codex, &thread, accept), NOTHING_ASKED);
    drop(codex);
    case.main([vec![leaving("c1", &case.outside())]]);
    let mut codex = Codex::start(&case.home, &case.flags);
    let mut params = case.params();
    params["threadId"] = json!(thread);
    case.check(&codex.request("thread/resume", &params));
    assert_eq!(case.turn(&mut codex, &thread, accept), NOTHING_ASKED);
    check_hook(&case, &[], &["blocked"]);
    case.check_calls(&[(Main, "c1", Blocked)], [false, false]);
}

#[test]
#[ignore = "needs codex installed"]
fn option_d_commands_from_code_are_blocked_too() {
    let case = Case::hooked("");
    case.main([vec![from_code(&case.inside(), &case.outside())]]);
    let requests = case.run(accept);
    assert_eq!(case.asked(&requests), [asked(Main, CODE, "inside")]);
    check_hook(&case, &requests, &["blocked", "completed"]);
    case.check_calls(
        &[(Main, "j1[0]", Ran), (Main, "j1[1]", Blocked)],
        [true, false],
    );
}

#[test]
#[ignore = "needs codex installed"]
fn option_d_a_child_agent_is_blocked_too() {
    let case = Case::hooked("");
    case.child([vec![from_code(&case.inside(), &case.outside())]]);
    let requests = case.run(accept);
    assert_eq!(case.asked(&requests), [asked(InChild, CODE, "inside")]);
    check_hook(&case, &requests, &["blocked", "completed"]);
    let expected = [(InChild, "j1[0]", Ran), (InChild, "j1[1]", Blocked)];
    case.check_calls(&expected, [true, false]);
}

/// The weakness: Codex asks anyway. The adapter must see the failure and refuse.
#[test]
#[ignore = "needs codex installed"]
fn option_d_a_failed_hook_is_reported_before_the_request() {
    let case = Case::hooked("fail");
    case.main([vec![leaving("c1", &case.outside())]]);
    let requests = case.run(refuse);
    assert_eq!(case.asked(&requests), [asked(Main, "c1", "outside")]);
    assert_eq!(case.results(), [("c1".into(), "failed".into())]);
    case.check_calls(&[(Main, "c1", Refused)], [false, false]);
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

/// Prints what Codex says about its Windows sandbox. It decides nothing.
#[cfg(windows)]
#[test]
#[ignore = "needs codex installed"]
fn preflight_information() {
    let case = Case::new(Settings::OnRequest);
    let mut codex = Codex::start(&case.home, &case.flags);
    let reply = codex.request("thread/start", &case.params());
    println!("sandbox {}", reply["sandbox"]);
    println!(
        "readiness {}",
        codex.request("windowsSandbox/readiness", &Value::Null)
    );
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
