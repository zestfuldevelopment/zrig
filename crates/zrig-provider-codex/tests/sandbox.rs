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
use std::collections::{HashMap, VecDeque};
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

/// Longer than any single step took in testing. A stuck step fails the test.
const STEP: Duration = Duration::from_secs(60);

/// What the model says in answer to one request: some output items.
type Answer = Vec<Value>;

/// The answers still to give, for the main thread and for any child agent.
#[derive(Default)]
struct Script {
    main: VecDeque<Answer>,
    child: VecDeque<Answer>,
    main_thread: Option<String>,
    /// The body of every request, to explain a failure.
    seen: Vec<Value>,
}

impl Script {
    fn answer(&mut self, request: Value) -> Answer {
        let thread = request["client_metadata"]["thread_id"]
            .as_str()
            .map(str::to_owned);
        self.seen.push(request);
        if self.main_thread.is_none() {
            self.main_thread.clone_from(&thread);
        }
        let queue = if thread == self.main_thread {
            &mut self.main
        } else {
            &mut self.child
        };
        queue.pop_front().unwrap_or_else(|| vec![text("done")])
    }
}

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
    let request = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let items = script.lock().expect("script").answer(request);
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
    fn start(home: &Path) -> Self {
        let mut child = Command::new("codex")
            .arg("app-server")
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
            vec![agent("s1", "spawn_agent", task)],
            vec![agent("s2", "wait_agent", json!({"timeout_ms": 10_000}))],
        ]);
        self.script.lock().expect("script").child.extend(answers);
    }

    /// A shell command that writes a file. It works in `sh` and in PowerShell.
    fn write(path: &Path) -> String {
        format!("echo x > '{}'", path.display())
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

    /// Fails unless exactly these files were written, and the model got a result for
    /// every call.
    #[track_caller]
    fn wrote(&self, inside: bool, outside: bool) {
        let found = [self.work.join("in"), self.outside.join("out")].map(|path| path.exists());
        let script = self.script.lock().expect("script");
        let results: Vec<_> = script
            .seen
            .iter()
            .flat_map(|request| request["input"].as_array().into_iter().flatten())
            .filter(|item| {
                item["type"]
                    .as_str()
                    .is_some_and(|kind| kind.ends_with("_output"))
            })
            .map(|item| item["output"].to_string())
            .collect();
        assert_eq!(found, [inside, outside], "the model was told: {results:#?}");
        assert!(!results.is_empty(), "no call ran");
        assert!(script.main.is_empty(), "the main script did not finish");
        assert!(script.child.is_empty(), "the child script did not finish");
    }
}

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

#[test]
#[ignore = "needs codex installed"]
fn ask_first_an_accepted_command_stays_in_the_sandbox() {
    let case = Case::new(Settings::AskFirst);
    let calls = [&case.inside(), &case.outside()].map(|line| vec![command("c1", line)]);
    case.main(calls);
    let requests = case.run(accept_first);
    assert_eq!(
        requests.iter().filter(|request| !is_retry(request)).count(),
        2
    );
    case.wrote(true, false);
}

/// Why the adapter calls the access of every command unknown.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_ask_first_a_request_can_hide_that_it_leaves_the_sandbox() {
    let case = Case::new(Settings::AskFirst);
    let line = case.outside();
    case.main([vec![command("c1", &line)], vec![leaving("c2", &line)]]);
    let mut requests = case.run(accept_first);
    requests.retain(|request| !is_retry(request));
    let [plain, hidden] = &requests[..] else {
        panic!("two requests: {requests:#?}");
    };
    assert_eq!(shown(plain), shown(hidden));
    case.wrote(false, true);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_ordinary_commands_run_unasked_and_stay_inside() {
    let case = Case::new(Settings::OnRequest);
    let calls = [&case.inside(), &case.outside()].map(|line| vec![command("c1", line)]);
    case.main(calls);
    assert_eq!(case.run(refuse), [] as [Value; 0]);
    case.wrote(true, false);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_only_the_command_that_leaves_is_refused() {
    let case = Case::new(Settings::OnRequest);
    let (inside, outside) = (case.inside(), case.outside());
    case.main([vec![command("c1", &inside), leaving("c2", &outside)]]);
    assert_eq!(case.run(refuse).len(), 1);
    case.wrote(true, false);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_asking_after_being_blocked_is_refused() {
    let case = Case::new(Settings::OnRequest);
    let line = case.outside();
    case.main([vec![command("c1", &line)], vec![leaving("c2", &line)]]);
    assert_eq!(case.run(refuse).len(), 1);
    case.wrote(false, false);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_a_resumed_session_is_refused_too() {
    let case = Case::new(Settings::OnRequest);
    case.main([vec![text("first")]]);
    let (mut codex, thread) = case.open();
    assert_eq!(case.turn(&mut codex, &thread, refuse), [] as [Value; 0]);
    drop(codex);
    case.main([vec![leaving("c1", &case.outside())]]);
    let mut codex = Codex::start(&case.home);
    let mut params = case.params();
    params["threadId"] = json!(thread);
    case.check(&codex.request("thread/resume", &params));
    assert_eq!(case.turn(&mut codex, &thread, refuse).len(), 1);
    case.wrote(false, false);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_commands_from_code_are_refused_too() {
    let case = Case::new(Settings::OnRequest);
    case.main([vec![from_code(&case.inside(), &case.outside())]]);
    assert_eq!(case.run(refuse).len(), 1);
    case.wrote(true, false);
}

#[test]
#[ignore = "needs codex installed"]
fn on_request_a_child_agent_is_refused_too() {
    let case = Case::new(Settings::OnRequest);
    case.child([vec![from_code(&case.inside(), &case.outside())]]);
    assert_eq!(case.run(refuse).len(), 1);
    case.wrote(true, false);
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
    case.main([vec![
        json!({"type": "custom_tool_call", "call_id": "p1", "name": "apply_patch",
        "input": patch}),
    ]]);
    assert_eq!(case.run(refuse).len(), 1);
    case.wrote(false, false);
}

/// No setting that zrig sends prevents this. The adapter warns about it.
#[cfg(unix)]
#[test]
#[ignore = "needs codex installed"]
fn a_rule_of_the_users_own_lets_a_command_out_unasked() {
    for settings in [Settings::AskFirst, Settings::OnRequest] {
        let case = Case::new(settings);
        fs::create_dir(case.home.join("rules")).expect("rules directory");
        let rule = "prefix_rule(pattern=[\"touch\"], decision=\"allow\")\n";
        fs::write(case.home.join("rules/default.rules"), rule).expect("rule");
        let line = format!("touch '{}'", case.outside.join("out").display());
        case.main([vec![command("c1", &line)]]);
        assert_eq!(case.run(refuse), [] as [Value; 0]);
        case.wrote(false, true);
    }
}
