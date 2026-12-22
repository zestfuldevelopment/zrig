//! Live probes against an installed, signed-in `claude`, one per operation.
//!
//! ```text
//! cargo run -p zrig-provider-claude --example probe -- <name>... | all
//! ```
//!
//! Each runs in an empty temporary directory with no settings files loaded, on
//! the smallest model, with short prompts. They use the existing sign-in and
//! never change it. Output can name local paths, so do not commit it.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use zrig_provider_claude::approval::{ApprovalEvent, Decision, NotPending, Request};
use zrig_provider_claude::event::{Event, TurnEnd};
use zrig_provider_claude::http;
use zrig_provider_claude::launch::{Environment, LaunchOptions, Settings, base_environment};
use zrig_provider_claude::session::{Interrupt, Session, SessionEvent};
use zrig_provider_claude::signin;

const WAIT: Duration = Duration::from_secs(120);
const MODEL: &str = "haiku";

type Probe = fn(&Path);

const PROBES: &[(&str, Probe)] = &[
    ("sign-in", sign_in),
    ("streaming", streaming),
    ("approval", approval),
    ("parallel-approvals", parallel_approvals),
    ("question", question),
    ("interrupt-signal", interrupt_signal),
    ("interrupt-control", interrupt_control),
    ("pending-interrupt", pending_interrupt),
    ("pending-close", pending_close),
    ("pending-stdin-eof", pending_stdin_eof),
    ("pending-terminate", pending_terminate),
    ("resume", resume),
    ("long-approval", long_approval),
    ("default-mcp-timeout", default_mcp_timeout),
    ("hook-permission-request", hook_permission_request),
    ("hook-defer", hook_defer),
    ("control-protocol", control_protocol),
    ("workspace-hooks", workspace_hooks),
];

fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let names: Vec<&str> = PROBES.iter().map(|(n, _)| *n).collect();
    if wanted.is_empty() || wanted.iter().any(|w| w != "all" && !names.contains(&&**w)) {
        eprintln!("usage: probe <name>... | all\n{}", names.join("\n"));
        std::process::exit(2);
    }
    let version = Command::new("claude")
        .arg("--version")
        .output()
        .expect("claude is installed");
    for (name, probe) in PROBES {
        if wanted.iter().any(|w| w == "all" || w == name) {
            println!(
                "== {name} | claude {} | {} {}",
                String::from_utf8_lossy(&version.stdout).trim(),
                std::env::consts::OS,
                std::env::consts::ARCH
            );
            let dir =
                std::env::temp_dir().join(format!("zrig-probe-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("probe directory");
            let started = Instant::now();
            probe(&dir);
            println!("   ({:.1}s)", started.elapsed().as_secs_f32());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

macro_rules! observed {
    ($($arg:tt)*) => { println!("   observed: {}", format!($($arg)*)) };
}

fn env() -> Environment {
    let mut env = base_environment(std::env::vars_os());
    env.insert("CLAUDE_CODE_DISABLE_AUTO_MEMORY".into(), "1".into());
    env
}

fn options(dir: &Path) -> LaunchOptions {
    let mut options = LaunchOptions::new("claude", dir, env());
    options.settings = Settings::Isolated;
    options.model = Some(MODEL.into());
    options
}

fn start(options: &LaunchOptions) -> Session {
    Session::start(options).expect("claude starts")
}

fn run_tool(command: &str) -> String {
    format!("Use the Bash tool once to run exactly: {command}\nThen reply DONE. Never retry.")
}

fn until(session: &Session, wanted: impl Fn(&SessionEvent) -> bool) -> Vec<SessionEvent> {
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    while let Ok(event) = session.next_event(deadline.saturating_duration_since(Instant::now())) {
        let done = wanted(&event) || matches!(event, SessionEvent::Exited { .. });
        seen.push(event);
        if done {
            break;
        }
    }
    seen
}

fn turn(session: &Session) -> (Vec<SessionEvent>, Option<TurnEnd>) {
    let events = until(session, |e| {
        matches!(e, SessionEvent::Provider(Event::TurnEnd(_)))
    });
    let end = events.iter().find_map(|e| match e {
        SessionEvent::Provider(Event::TurnEnd(end)) => Some(end.clone()),
        _ => None,
    });
    (events, end)
}

fn describe(end: Option<&TurnEnd>) -> String {
    match end {
        Some(end) => format!(
            "{:?} stop={:?} terminal={:?} denied={} text={:?}",
            end.outcome,
            end.stop_reason,
            end.terminal_reason,
            end.denied_tool_use_ids.len(),
            end.text
        ),
        None => "no turn end".into(),
    }
}

fn next_request(session: &Session) -> Option<Request> {
    until(session, |e| {
        matches!(e, SessionEvent::Approval(ApprovalEvent::Requested(_)))
    })
    .into_iter()
    .find_map(|e| match e {
        SessionEvent::Approval(ApprovalEvent::Requested(r)) => Some(r),
        _ => None,
    })
}

fn tool_results(events: &[SessionEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            SessionEvent::Provider(Event::ToolResult {
                is_error, content, ..
            }) => Some(format!(
                "is_error={is_error} {}",
                content.to_string().chars().take(110).collect::<String>()
            )),
            _ => None,
        })
        .collect()
}

fn close(session: Session) {
    match session.close(Duration::from_secs(30)) {
        Ok(status) => observed!("closed, exit {:?}", status.code()),
        Err(error) => observed!("close failed: {error}"),
    }
}

const ALLOW: Decision = Decision::Allow {
    updated_input: None,
};

fn sign_in(dir: &Path) {
    let program = Path::new("claude");
    let show = |label: &str, env: &Environment| match signin::status(program, dir, env) {
        Ok(state) => observed!("{label}: {state:?}"),
        Err(error) => observed!("{label}: {error}"),
    };
    show("existing sign-in", &env());
    // An empty config directory: signed out, without touching the real one.
    let mut isolated = env();
    isolated.insert("CLAUDE_CONFIG_DIR".into(), dir.into());
    for name in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN",
    ] {
        isolated.remove(std::ffi::OsStr::new(name));
    }
    show("empty config dir", &isolated);
}

fn streaming(dir: &Path) {
    let mut session = start(&options(dir));
    for prompt in [
        "Remember the word ALPHA. Count from 1 to 30, one number per line.",
        "Which word did I ask you to remember? Reply with that word only.",
    ] {
        session.send_user(prompt).expect("send");
        let (events, end) = turn(&session);
        let deltas = events
            .iter()
            .filter(|e| matches!(e, SessionEvent::Provider(Event::TextDelta { .. })))
            .count();
        for event in &events {
            if let SessionEvent::Provider(Event::Init(init)) = event {
                observed!(
                    "init: version={:?} mode={:?} capabilities={}",
                    init.cli_version,
                    init.permission_mode,
                    init.capabilities.len()
                );
            }
        }
        let malformed = events
            .iter()
            .filter(|e| matches!(e, SessionEvent::Provider(Event::Malformed { .. })))
            .count();
        let text = end.and_then(|e| e.text).unwrap_or_default();
        observed!(
            "{deltas} text deltas, {malformed} malformed lines, reply ends {:?}",
            text.chars()
                .rev()
                .take(12)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>()
        );
    }
    close(session);
}

fn approval(dir: &Path) {
    let mut session = start(&options(dir));
    for (file, allow) in [("allowed.txt", true), ("denied.txt", false)] {
        session
            .send_user(&run_tool(&format!("touch {file}")))
            .expect("send");
        let Some(request) = next_request(&session) else {
            return observed!("no permission request");
        };
        observed!(
            "request: tool={} id={} input={}",
            request.tool_name,
            request.tool_use_id,
            request.input
        );
        let decision = if allow {
            ALLOW
        } else {
            Decision::Deny {
                message: "Denied by the probe.".into(),
            }
        };
        let first = session.respond(&request.tool_use_id, decision);
        let second = session.respond(&request.tool_use_id, ALLOW);
        observed!("first answer {first:?}, second answer {second:?}");
        let (events, end) = turn(&session);
        observed!("tool results: {:?}", tool_results(&events));
        observed!("turn: {}", describe(end.as_ref()));
        observed!("{file} exists: {}", dir.join(file).exists());
    }
    close(session);
}

fn parallel_approvals(dir: &Path) {
    let mut session = start(&options(dir));
    session
        .send_user(
            "In ONE response, make two separate Bash tool calls in parallel: \
             'touch one.txt' and 'touch two.txt'. Then reply DONE.",
        )
        .expect("send");
    let (mut outstanding, mut most, mut asked) = (Vec::new(), 0, 0);
    loop {
        // Answer only once nothing new has arrived for a while.
        match session.next_event(Duration::from_secs(8)) {
            Ok(SessionEvent::Approval(ApprovalEvent::Requested(r))) => {
                outstanding.push(r.tool_use_id);
                asked += 1;
                most = most.max(outstanding.len());
            }
            Ok(SessionEvent::Provider(Event::TurnEnd(_)) | SessionEvent::Exited { .. }) => break,
            Ok(_) => {}
            Err(_) if outstanding.is_empty() => break,
            Err(_) => {
                let _ = session.respond(&outstanding.remove(0), ALLOW);
            }
        }
    }
    observed!("{asked} requests, at most {most} pending at once");
    close(session);
}

fn question(dir: &Path) {
    let mut session = start(&options(dir));
    session
        .send_user(
            "Use the AskUserQuestion tool once to ask me to pick a colour, options Red and \
             Blue. Then reply with only the colour I picked.",
        )
        .expect("send");
    let Some(request) = next_request(&session) else {
        return observed!("no question");
    };
    let Some(question) = request.questions.first() else {
        return observed!("request without questions: {}", request.tool_name);
    };
    observed!(
        "question {:?} options {:?}",
        question.question,
        question.options
    );
    let answered = session.answer_questions(
        &request.tool_use_id,
        &[(
            &question.question,
            &[&question.options[question.options.len() - 1].0],
        )],
    );
    observed!("answered the last option: {answered:?}");
    observed!("turn: {}", describe(turn(&session).1.as_ref()));
    close(session);
}

fn interrupt_streaming(dir: &Path, how: Interrupt) {
    let mut session = start(&options(dir));
    session
        .send_user("Count from 1 to 400, one number per line. No other text.")
        .expect("send");
    until(&session, |e| {
        matches!(e, SessionEvent::Provider(Event::TextDelta { .. }))
    });
    if let Err(error) = session.interrupt(how) {
        return observed!("interrupt refused: {error}");
    }
    let (events, end) = turn(&session);
    for event in &events {
        match event {
            SessionEvent::Provider(Event::ControlResponse { success, .. }) => {
                observed!("acknowledged: success={success}");
            }
            SessionEvent::Provider(Event::Content { aborted: true, .. }) => {
                observed!("partial message marked aborted");
            }
            _ => {}
        }
    }
    observed!("turn: {}", describe(end.as_ref()));
    let after = session.next_event(Duration::from_secs(3));
    if let Ok(SessionEvent::Exited { code, .. }) = after {
        observed!("the process then exited with {code:?}");
    } else {
        observed!("the process is still running");
        session
            .send_user("Reply with exactly: AFTER")
            .expect("send");
        observed!("next turn: {}", describe(turn(&session).1.as_ref()));
    }
    close(session);
}

fn interrupt_signal(dir: &Path) {
    interrupt_streaming(dir, Interrupt::Signal);
}

fn interrupt_control(dir: &Path) {
    interrupt_streaming(dir, Interrupt::ControlMessage);
}

fn pending_interrupt(dir: &Path) {
    let mut session = start(&options(dir));
    session
        .send_user(&run_tool("touch pending.txt"))
        .expect("send");
    let Some(request) = next_request(&session) else {
        return observed!("no permission request");
    };
    session
        .interrupt(Interrupt::ControlMessage)
        .expect("interrupt");
    let late = session.respond(&request.tool_use_id, ALLOW);
    observed!("late allow: {late:?} (want Err({NotPending:?}))");
    let (events, end) = turn(&session);
    observed!("tool results: {:?}", tool_results(&events));
    observed!("turn: {}", describe(end.as_ref()));
    observed!("pending.txt exists: {}", dir.join("pending.txt").exists());
    close(session);
}

fn pending_close(dir: &Path) {
    let mut session = start(&options(dir));
    session
        .send_user(&run_tool("touch closed.txt"))
        .expect("send");
    if next_request(&session).is_none() {
        return observed!("no permission request");
    }
    close(session);
    observed!("closed.txt exists: {}", dir.join("closed.txt").exists());
}

/// Why `close` denies first: ending input does not cancel a pending request.
fn pending_stdin_eof(dir: &Path) {
    let release = Arc::new(Mutex::new(()));
    let held = release.lock().expect("unused lock");
    let gate = release.clone();
    let mcp = McpStub::start(dir, move |_| drop(gate.lock()));
    let mut cli = Cli::start(dir, &mcp.arguments());
    cli.user(&run_tool("touch eof.txt"));
    mcp.asked.recv_timeout(WAIT).expect("a permission request");
    cli.stdin = None;
    thread::sleep(Duration::from_secs(8));
    observed!(
        "8s after stdin closed the process is {}",
        if cli.exited() {
            "gone"
        } else {
            "still running"
        }
    );
    drop(held);
    cli.until(|e| e["type"] == "result");
    observed!(
        "after a late allow, eof.txt exists: {}",
        dir.join("eof.txt").exists()
    );
}

fn pending_terminate(dir: &Path) {
    let mut options = options(dir);
    let mcp = McpStub::start(dir, |_| thread::sleep(WAIT));
    let mut cli = Cli::start(dir, &mcp.arguments());
    cli.user(&run_tool("touch killed.txt"));
    mcp.asked.recv_timeout(WAIT).expect("a permission request");
    let session_id = cli.session_id.clone().expect("init came first");
    #[cfg(unix)]
    {
        let status = Command::new("kill")
            .args(["-TERM", &cli.child.id().to_string()])
            .status();
        observed!("sent SIGTERM: {status:?}");
    }
    #[cfg(not(unix))]
    let _ = cli.child.kill();
    for event in cli.until(|e| e["type"] == "result") {
        if event["type"] == "user" {
            observed!("last words: {}", event["message"]["content"]);
        }
    }
    observed!("exit {:?}", cli.child.wait().map(|s| s.code()));
    options.resume = Some(session_id);
    let mut session = start(&options);
    observed!(
        "on resume, before input: {:?}",
        session.next_event(Duration::from_secs(5))
    );
    session
        .send_user("Without using a tool: did the touch command run? Answer YES, NO or UNKNOWN.")
        .expect("send");
    observed!("turn: {}", describe(turn(&session).1.as_ref()));
    observed!("killed.txt exists: {}", dir.join("killed.txt").exists());
    close(session);
}

fn resume(dir: &Path) {
    let mut options = options(dir);
    let mut first = start(&options);
    first
        .send_user("Remember the word OMEGA. Reply OK.")
        .expect("send");
    let Some(id) = turn(&first).1.map(|e| e.session_id) else {
        return observed!("no first turn");
    };
    close(first);
    options.resume = Some(id.clone());
    let mut second = start(&options);
    second
        .send_user("Which word did I ask you to remember? Reply with that word only.")
        .expect("send");
    let end = turn(&second).1;
    observed!(
        "same session id: {}",
        end.as_ref().is_some_and(|e| e.session_id == id)
    );
    observed!("turn: {}", describe(end.as_ref()));
    close(second);
}

fn long_approval(dir: &Path) {
    let mut session = start(&options(dir));
    session
        .send_user(&run_tool("touch late.txt"))
        .expect("send");
    let Some(request) = next_request(&session) else {
        return observed!("no permission request");
    };
    // Past the documented 60 second and 5 minute limits for HTTP servers.
    thread::sleep(Duration::from_secs(330));
    let answer = session.respond(&request.tool_use_id, ALLOW);
    observed!("answered after 330s: {answer:?}");
    observed!("turn: {}", describe(turn(&session).1.as_ref()));
    observed!("late.txt exists: {}", dir.join("late.txt").exists());
    close(session);
}

fn default_mcp_timeout(dir: &Path) {
    let mcp = McpStub::start(dir, |_| thread::sleep(Duration::from_secs(90)));
    let mut cli = Cli::start(dir, &mcp.arguments());
    cli.user(&run_tool("touch slow.txt"));
    let asked = Instant::now();
    for event in cli.until(|e| e["type"] == "result") {
        if event["type"] == "user" {
            observed!(
                "after about {}s: {}",
                asked.elapsed().as_secs(),
                event["message"]["content"]
            );
        }
    }
    observed!("slow.txt exists: {}", dir.join("slow.txt").exists());
}

fn hook(dir: &Path, event: &str, answer: Arc<Mutex<Value>>) -> (http::Server, Vec<String>) {
    let name = event.to_owned();
    let server = http::Server::start(
        "probe".into(),
        Arc::new(move |input: Value| {
            let keys: Vec<&String> = input
                .as_object()
                .into_iter()
                .flat_map(|o| o.keys())
                .collect();
            observed!("{name} hook input has {keys:?}");
            Some(answer.lock().map(|a| a.clone()).unwrap_or_default())
        }),
    )
    .expect("hook server");
    let settings = json!({"hooks": {event: [{"matcher": "Bash", "hooks": [{
        "type": "http",
        "url": format!("http://{}/hook", server.address()),
        "headers": {"Authorization": "Bearer probe"},
        "timeout": 600,
    }]}]}});
    let path = dir.join("hook-settings.json");
    std::fs::write(&path, settings.to_string()).expect("settings file");
    let args = [
        "--permission-mode",
        "manual",
        "--settings",
        &path.to_string_lossy(),
    ]
    .map(String::from)
    .to_vec();
    (server, args)
}

fn hook_permission_request(dir: &Path) {
    let answer = json!({"hookSpecificOutput": {
        "hookEventName": "PermissionRequest", "decision": {"behavior": "allow"},
    }});
    let (_server, args) = hook(dir, "PermissionRequest", Arc::new(Mutex::new(answer)));
    let mut cli = Cli::start(dir, &args);
    cli.user(&run_tool("touch hooked.txt"));
    cli.until(|e| e["type"] == "result");
    observed!("hooked.txt exists: {}", dir.join("hooked.txt").exists());
}

fn hook_defer(dir: &Path) {
    let decide = |d: &str| json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": d}});
    let answer = Arc::new(Mutex::new(decide("defer")));
    let (_server, mut args) = hook(dir, "PreToolUse", answer.clone());
    let mut first = Cli::start(dir, &args);
    first.user(&run_tool("touch deferred.txt"));
    let Some(end) = first.until(|e| e["type"] == "result").pop() else {
        return observed!("no result");
    };
    observed!(
        "stop_reason={} deferred_tool_use={}",
        end["stop_reason"],
        end["deferred_tool_use"]["name"]
    );
    drop(first);
    *answer.lock().expect("hook lock") = decide("allow");
    args.extend([
        "--resume".into(),
        end["session_id"].as_str().unwrap_or("").into(),
    ]);
    let mut second = Cli::start(dir, &args);
    thread::sleep(Duration::from_secs(8));
    observed!(
        "8s after resume with input open, deferred.txt exists: {}",
        dir.join("deferred.txt").exists()
    );
    second.stdin = None;
    second.until(|e| e["type"] == "result");
    observed!(
        "after input closed, deferred.txt exists: {}",
        dir.join("deferred.txt").exists()
    );
}

/// The control protocol the vendor's SDKs use. Its wire format is undocumented.
fn control_protocol(dir: &Path) {
    let args = [
        "--permission-prompt-tool",
        "stdio",
        "--permission-mode",
        "manual",
    ]
    .map(String::from)
    .to_vec();
    let mut cli = Cli::start(dir, &args);
    cli.user(&run_tool("touch control.txt"));
    let Some(ask) = cli.until(|e| e["type"] == "control_request").pop() else {
        return observed!("no control_request");
    };
    let keys: Vec<&String> = ask["request"]
        .as_object()
        .into_iter()
        .flat_map(|o| o.keys())
        .collect();
    observed!(
        "control_request {} with {keys:?}",
        ask["request"]["subtype"]
    );
    cli.send(&json!({"type": "control_response", "response": {
        "subtype": "success", "request_id": ask["request_id"],
        "response": {"behavior": "allow", "updatedInput": ask["request"]["input"]},
    }}));
    cli.until(|e| e["type"] == "result");
    observed!("control.txt exists: {}", dir.join("control.txt").exists());
}

/// `claude -p` shows no trust prompt. Does a directory's hook run anyway?
fn workspace_hooks(dir: &Path) {
    std::fs::create_dir_all(dir.join(".claude")).expect("settings directory");
    let hooks = json!({"hooks": {"SessionStart": [{"hooks": [
        {"type": "command", "command": "echo ran > hook-ran.txt"},
    ]}]}});
    std::fs::write(dir.join(".claude/settings.json"), hooks.to_string()).expect("settings");
    let marker = dir.join("hook-ran.txt");
    for sources in ["project", "user", ""] {
        let _ = std::fs::remove_file(&marker);
        let status = Command::new("claude")
            .args(["-p", "Reply OK", "--model", MODEL, "--strict-mcp-config"])
            .args(["--setting-sources", sources])
            .current_dir(dir)
            .env_clear()
            .envs(env())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            // It can quote the user's own settings.
            .stderr(Stdio::null())
            .status();
        observed!(
            "--setting-sources {sources:?}: exit {:?}, directory hook ran: {}",
            status.map(|s| s.code()),
            marker.exists()
        );
    }
    // The adapter's default, including the user's own settings.
    let _ = std::fs::remove_file(&marker);
    let mut defaults = LaunchOptions::new("claude", dir, env());
    defaults.model = Some(MODEL.into());
    let mut session = start(&defaults);
    session.send_user("Reply OK").expect("send");
    observed!("adapter default: {:?}", turn(&session).1.map(|e| e.outcome));
    close(session);
    observed!("adapter default: directory hook ran: {}", marker.exists());
}

/// The CLI without the adapter, for behaviour the adapter does not use.
struct Cli {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    session_id: Option<String>,
}

impl Cli {
    fn start(dir: &Path, extra: &[String]) -> Self {
        let mut child = Command::new("claude")
            .args([
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
            ])
            .args(["--verbose", "--model", MODEL, "--setting-sources", ""])
            .arg("--strict-mcp-config")
            .args(extra)
            .current_dir(dir)
            .env_clear()
            .envs(env())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("claude starts");
        let stdout = child.stdout.take().expect("piped");
        let stdin = child.stdin.take();
        let (send, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str(&line) {
                    let _ = send.send(value);
                }
            }
        });
        Self {
            child,
            stdin,
            lines,
            session_id: None,
        }
    }

    fn send(&mut self, value: &Value) {
        let stdin = self.stdin.as_mut().expect("input is open");
        writeln!(stdin, "{value}").expect("write");
    }

    fn user(&mut self, text: &str) {
        self.send(&json!({"type": "user", "parent_tool_use_id": null,
            "message": {"role": "user", "content": text}}));
        // `init` follows the first input. Its session ID is needed to resume.
        let init = self.until(|e| e["subtype"] == "init");
        self.session_id = init
            .last()
            .and_then(|e| e["session_id"].as_str())
            .map(str::to_owned);
    }

    fn until(&mut self, wanted: impl Fn(&Value) -> bool) -> Vec<Value> {
        let deadline = Instant::now() + WAIT;
        let mut seen = Vec::new();
        while let Ok(value) = self
            .lines
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            let done = wanted(&value);
            seen.push(value);
            if done {
                break;
            }
        }
        seen
    }

    fn exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        self.stdin = None;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !self.exited() {
            thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A permission tool that allows everything once `hold` returns, configured
/// without a per-server timeout.
struct McpStub {
    _server: http::Server,
    config: PathBuf,
    asked: Receiver<()>,
}

impl McpStub {
    fn start(dir: &Path, hold: impl Fn(&Value) + Send + Sync + 'static) -> Self {
        let (asked_send, asked) = mpsc::channel();
        let server = http::Server::start(
            "probe".into(),
            Arc::new(move |m: Value| {
                let id = m.get("id")?.clone();
                let result = match m["method"].as_str() {
                    Some("initialize") => json!({
                        "protocolVersion": m["params"]["protocolVersion"],
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "probe", "version": "0"},
                    }),
                    Some("tools/list") => json!({"tools": [
                        {"name": "approve", "inputSchema": {"type": "object"}},
                    ]}),
                    Some("tools/call") => {
                        let _ = asked_send.send(());
                        hold(&m);
                        let allow = json!({"behavior": "allow"}).to_string();
                        json!({"content": [{"type": "text", "text": allow}]})
                    }
                    _ => {
                        return Some(json!({"jsonrpc": "2.0", "id": id,
                            "error": {"code": -32601, "message": "method not found"}}));
                    }
                };
                Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
            }),
        )
        .expect("permission server");
        let entry = json!({
            "type": "http",
            "url": format!("http://{}/mcp", server.address()),
            "headers": {"Authorization": "Bearer probe"},
        });
        let config = dir.join("probe-mcp.json");
        std::fs::write(&config, json!({"mcpServers": {"zrig": entry}}).to_string())
            .expect("mcp config");
        Self {
            _server: server,
            config,
            asked,
        }
    }

    fn arguments(&self) -> Vec<String> {
        [
            "--permission-mode",
            "manual",
            "--permission-prompt-tool",
            "mcp__zrig__approve",
            "--mcp-config",
            &self.config.to_string_lossy(),
        ]
        .map(String::from)
        .to_vec()
    }
}
