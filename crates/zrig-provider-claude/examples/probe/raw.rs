//! The CLI without the adapter, for behavior the adapter does not use.

use crate::host::{Host, MODEL, Options, Trace};
use crate::{http, observed, run_tool};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(120);

/// Passed on to a CLI run without the adapter.
fn env() -> impl Iterator<Item = (String, String)> {
    std::env::vars().filter(|(name, _)| name != "CLAUDECODE" && !name.starts_with("CLAUDE_CODE_"))
}

fn hook(dir: &Path, event: &str, answer: Arc<Mutex<Value>>) -> (http::Server, Vec<String>) {
    let name = event.to_owned();
    let server = http::Server::start(
        "probe".into(),
        Arc::new(move |body: Vec<u8>| {
            let input: Value = serde_json::from_slice(&body).ok()?;
            let keys: Vec<&String> = input
                .as_object()
                .into_iter()
                .flat_map(|o| o.keys())
                .collect();
            observed!("{name} hook input has {keys:?}");
            let answer = answer.lock().map(|a| a.clone()).unwrap_or_default();
            Some(answer.to_string().into_bytes())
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

pub fn hook_permission_request(dir: &Path, _: &mut Trace) {
    let answer = json!({"hookSpecificOutput": {
        "hookEventName": "PermissionRequest", "decision": {"behavior": "allow"},
    }});
    let (_server, args) = hook(dir, "PermissionRequest", Arc::new(Mutex::new(answer)));
    let mut cli = Cli::start(dir, &args, false);
    cli.user(&run_tool("touch hooked.txt"));
    cli.until(|e| e["type"] == "result");
    observed!("hooked.txt exists: {}", dir.join("hooked.txt").exists());
}

pub fn hook_defer(dir: &Path, _: &mut Trace) {
    let decide = |d: &str| json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": d}});
    let answer = Arc::new(Mutex::new(decide("defer")));
    let (_server, mut args) = hook(dir, "PreToolUse", answer.clone());
    let mut first = Cli::start(dir, &args, true);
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
    let mut second = Cli::start(dir, &args, true);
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
pub fn control_protocol(dir: &Path, _: &mut Trace) {
    let args = [
        "--permission-prompt-tool",
        "stdio",
        "--permission-mode",
        "manual",
    ]
    .map(String::from)
    .to_vec();
    let mut cli = Cli::start(dir, &args, false);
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
pub fn workspace_hooks(dir: &Path, trace: &mut Trace) {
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
            .arg("--no-session-persistence")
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
    let options = Options {
        isolated: false,
        ..Options::default()
    };
    let mut host = Host::start(dir, 1, options, trace);
    host.say("Reply OK", trace);
    observed!("adapter default: {}", host.turn_ended(trace));
    host.close(trace);
    observed!("adapter default: directory hook ran: {}", marker.exists());
    // It can name the user's own settings.
    trace.0.clear();
}

/// One process run without the adapter.
struct Cli {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    session_id: Option<String>,
}

impl Cli {
    /// `persists` saves the session, for a probe that resumes it.
    fn start(dir: &Path, extra: &[String], persists: bool) -> Self {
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
            .args((!persists).then_some("--no-session-persistence"))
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
