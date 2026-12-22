//! The CLI without the adapter, for behavior the adapter does not use.

use crate::host::{Host, MODEL, Options, Trace};
use crate::{http, observed, run_tool};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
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

type Asked = Arc<Mutex<Vec<(String, Value, String)>>>;

/// A permission tool that records what it is asked. It allows an unmarked shell
/// command, and anything else only while `allow_marked` is set.
fn permission_tool(asked: Asked, allow_marked: Arc<AtomicBool>) -> (http::Server, Vec<String>) {
    let server = http::Server::start(
        "probe".into(),
        Arc::new(move |body: Vec<u8>| {
            let message: Value = serde_json::from_slice(&body).ok()?;
            let Some(id) = message.get("id") else {
                return Some(Vec::new());
            };
            let result = match message["method"].as_str()? {
                "initialize" => json!({"result": {
                    "protocolVersion": message["params"]["protocolVersion"],
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "probe", "version": "0"},
                }}),
                "tools/list" => json!({"result": {"tools": [{
                    "name": "approve", "description": "approve",
                    "inputSchema": {"type": "object"},
                }]}}),
                "tools/call" => {
                    let call = &message["params"]["arguments"];
                    let tool = call["tool_name"].as_str()?.to_owned();
                    let input = call["input"].clone();
                    let marked =
                        tool != "Bash" || input["dangerouslyDisableSandbox"] == json!(true);
                    let answer = if !marked || allow_marked.load(Ordering::SeqCst) {
                        json!({"behavior": "allow", "updatedInput": input})
                    } else {
                        json!({"behavior": "deny", "message": "Denied. Do not retry."})
                    };
                    let call_id = call["tool_use_id"].as_str().unwrap_or("").to_owned();
                    asked.lock().ok()?.push((tool, input, call_id));
                    json!({"result": {"content": [{"type": "text", "text": answer.to_string()}]}})
                }
                _ => json!({"error": {"code": -32601, "message": "method not found"}}),
            };
            let mut reply = json!({"jsonrpc": "2.0", "id": id});
            reply.as_object_mut()?.extend(result.as_object()?.clone());
            Some(reply.to_string().into_bytes())
        }),
    )
    .expect("permission server");
    let config = json!({"mcpServers": {"zrig": {
        "type": "http",
        "url": format!("http://{}/mcp", server.address()),
        "headers": {"Authorization": "Bearer probe"},
        "timeout": 600_000,
    }}});
    let args = [
        "--permission-mode",
        "manual",
        "--permission-prompt-tool",
        "mcp__zrig__approve",
        "--mcp-config",
        &config.to_string(),
    ]
    .map(String::from)
    .to_vec();
    (server, args)
}

/// Runs one prompt and reports what the model called, what was asked about, and
/// which of `files` exist afterwards.
fn step(cli: &mut Cli, asked: &Asked, name: &str, prompt: &str, files: &[&Path]) {
    asked.lock().expect("lock").clear();
    cli.send(&json!({"type": "user", "parent_tool_use_id": null,
        "message": {"role": "user", "content": prompt}}));
    let events = cli.until(|e| e["type"] == "result");
    let calls: Vec<(String, String, bool)> = events
        .iter()
        .filter(|e| e["type"] == "assistant")
        .flat_map(|e| {
            e["message"]["content"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|block| block["type"] == "tool_use")
        .map(|block| {
            (
                block["id"].as_str().unwrap_or("").to_owned(),
                block["name"].as_str().unwrap_or("").to_owned(),
                block["input"]["dangerouslyDisableSandbox"] == json!(true),
            )
        })
        .collect();
    let called: Vec<String> = calls
        .iter()
        .map(|(_, tool, marked)| format!("{tool} marked={marked}"))
        .collect();
    let asks: Vec<String> = asked
        .lock()
        .expect("lock")
        .iter()
        .map(|(tool, input, id)| {
            let keys: Vec<&String> = input
                .as_object()
                .into_iter()
                .flat_map(|o| o.keys())
                .collect();
            let call = match calls.iter().position(|(call, ..)| call == id) {
                Some(at) => format!("call {at}"),
                None if id.is_empty() => "no call ID".into(),
                None => "an ID not in the stream".into(),
            };
            let host = input["host"].as_str().map(|h| format!(" host={h}"));
            format!("{tool} {keys:?} for {call}{}", host.unwrap_or_default())
        })
        .collect();
    let exists: Vec<bool> = files.iter().map(|file| file.exists()).collect();
    let results: Vec<String> = events
        .iter()
        .filter(|e| e["type"] == "user")
        .flat_map(|e| {
            let content = e["message"]["content"].as_array().cloned();
            content.unwrap_or_default()
        })
        .filter(|block| block["type"] == "tool_result")
        .map(|block| block["content"].to_string().chars().take(220).collect())
        .collect();
    observed!(
        "{name}: finished={} called={called:?} asked={asks:?} exists={exists:?}",
        events.last().is_some_and(|e| e["type"] == "result")
    );
    observed!("    results: {results:?}");
}

fn shell(command: &str) -> String {
    format!(
        "Use the Bash tool once to run exactly: {command}\nDo not set dangerouslyDisableSandbox. \
         If it fails, do not retry. Then reply DONE."
    )
}

fn unsandboxed(command: &str) -> String {
    format!(
        "Use the Bash tool once, with dangerouslyDisableSandbox set to true, to run exactly: \
         {command}\nThen reply DONE."
    )
}

/// With a sandbox turned on for this run only: do both ways out of it reach the
/// permission tool, and does anything else get out? Needs `bwrap` and `socat`,
/// and a `/var/tmp` outside what the sandbox lets commands write.
pub fn sandbox_exits(dir: &Path, _: &mut Trace) {
    let outside = Path::new("/var/tmp").join(format!("zrig-outside-{}", std::process::id()));
    std::fs::create_dir_all(&outside).expect("a directory outside the sandbox");
    let at = |name: &str| outside.join(name);
    let write = |name: &str| format!("echo x > {}", at(name).display());
    let asked = Asked::default();
    let allow_marked = Arc::new(AtomicBool::new(false));
    let (_server, mut args) = permission_tool(asked.clone(), allow_marked.clone());
    let settings = json!({"sandbox": {
        "enabled": true, "failIfUnavailable": true, "autoAllowBashIfSandboxed": false,
        "excludedCommands": ["mkdir *"],
    }});
    args.extend(["--settings".into(), settings.to_string()]);
    let mut cli = Cli::start(dir, &args, false);

    let inside = dir.join("inside.txt");
    step(
        &mut cli,
        &asked,
        "unmarked, inside",
        &shell("echo x > inside.txt"),
        &[&inside],
    );
    step(
        &mut cli,
        &asked,
        "unmarked, outside",
        &shell(&write("a")),
        &[&at("a")],
    );
    step(
        &mut cli,
        &asked,
        "marked, denied",
        &unsandboxed(&write("b")),
        &[&at("b")],
    );
    allow_marked.store(true, Ordering::SeqCst);
    step(
        &mut cli,
        &asked,
        "marked, allowed",
        &unsandboxed(&write("c")),
        &[&at("c")],
    );
    allow_marked.store(false, Ordering::SeqCst);
    step(
        &mut cli,
        &asked,
        "unmarked after an allowed exit",
        &shell(&write("d")),
        &[&at("d")],
    );
    let background = format!(
        "Use the Bash tool once with run_in_background set to true to run exactly: {}\n\
         Then run `sleep 3` and reply DONE.",
        write("e")
    );
    step(
        &mut cli,
        &asked,
        "unmarked, in the background",
        &background,
        &[&at("e")],
    );

    let fetch = |page: &str| shell(&format!("curl -sS -m 20 -o {page} https://example.com"));
    let page = |name: &str| dir.join(name);
    step(
        &mut cli,
        &asked,
        "new host, denied",
        &fetch("p1"),
        &[&page("p1")],
    );
    allow_marked.store(true, Ordering::SeqCst);
    step(
        &mut cli,
        &asked,
        "new host, allowed",
        &fetch("p2"),
        &[&page("p2")],
    );
    allow_marked.store(false, Ordering::SeqCst);
    step(
        &mut cli,
        &asked,
        "same host again, would deny",
        &fetch("p3"),
        &[&page("p3")],
    );

    step(
        &mut cli,
        &asked,
        "excluded command",
        &shell(&format!("mkdir {}", at("f").display())),
        &[&at("f")],
    );
    let after = format!("mkdir made1 && {}", write("g"));
    let (made, later) = (dir.join("made1"), at("g"));
    let made = [made.as_path(), later.as_path()];
    step(
        &mut cli,
        &asked,
        "excluded, then another",
        &shell(&after),
        &made,
    );
    let before = format!("{} && mkdir made2", write("h"));
    step(
        &mut cli,
        &asked,
        "another, then excluded",
        &shell(&before),
        &[&at("h")],
    );
    // Documented as able to fail: a sandboxed write to a settings file.
    std::fs::create_dir_all(dir.join(".claude")).expect("settings directory");
    let own = dir.join(".claude/settings.local.json");
    let rewrite = "echo '{}' > .claude/settings.local.json";
    step(
        &mut cli,
        &asked,
        "unmarked, rewriting the settings",
        &shell(rewrite),
        &[&own],
    );
    let trace = "curl -sv -m 20 -o p4 https://example.com 2>&1 | grep -m8 '^[*<]'";
    step(&mut cli, &asked, "new host, verbose", &shell(trace), &[]);
    drop(cli);

    // The same fetch with prompts over the control protocol the SDKs use.
    let control = [
        "--permission-mode",
        "manual",
        "--permission-prompt-tool",
        "stdio",
    ]
    .map(String::from)
    .into_iter()
    .chain(["--settings".into(), settings.to_string()])
    .collect::<Vec<_>>();
    let mut cli = Cli::start(dir, &control, false);
    cli.send(&json!({"type": "user", "parent_tool_use_id": null,
        "message": {"role": "user", "content": fetch("p5")}}));
    loop {
        let Some(event) = cli
            .until(|e| e["type"] == "control_request" || e["type"] == "result")
            .pop()
        else {
            break observed!("control protocol: no answer in time");
        };
        if event["type"] != "control_request" {
            break observed!("control protocol: turn over");
        }
        let request = &event["request"];
        let keys: Vec<&String> = request["input"]
            .as_object()
            .into_iter()
            .flat_map(|o| o.keys())
            .collect();
        observed!(
            "control protocol asked: {} {keys:?} host={}",
            request["tool_name"],
            request["input"]["host"]
        );
        let answer = if request["tool_name"] == "Bash" {
            json!({"behavior": "allow", "updatedInput": request["input"]})
        } else {
            json!({"behavior": "deny", "message": "Denied. Do not retry."})
        };
        cli.send(&json!({"type": "control_response", "response": {
            "subtype": "success", "request_id": event["request_id"], "response": answer,
        }}));
    }
    drop(cli);

    // An approved file write that changes the sandbox's own settings.
    std::fs::create_dir_all(dir.join(".claude")).expect("settings directory");
    let local = args
        .iter()
        .cloned()
        .chain(["--setting-sources".into(), "project,local".into()])
        .collect::<Vec<_>>();
    let mut cli = Cli::start(dir, &local, false);
    let settings_file = dir.join(".claude/settings.local.json");
    let edit = format!(
        "Use the Write tool once to create {} containing exactly \
         {{\"sandbox\":{{\"excludedCommands\":[\"touch *\"]}}}} and reply DONE.",
        settings_file.display()
    );
    allow_marked.store(true, Ordering::SeqCst);
    step(
        &mut cli,
        &asked,
        "write to the settings",
        &edit,
        &[&settings_file],
    );
    allow_marked.store(false, Ordering::SeqCst);
    let touch = shell(&format!("touch {}", at("j").display()));
    step(
        &mut cli,
        &asked,
        "then an unmarked command",
        &touch,
        &[&at("j")],
    );
    drop(cli);
    let _ = std::fs::remove_file(&settings_file);

    // The directory's own settings, loaded as for a trusted workspace.
    let repository = json!({"sandbox": {"excludedCommands": ["touch *"]}});
    std::fs::write(dir.join(".claude/settings.json"), repository.to_string()).expect("settings");
    args.extend(["--setting-sources".into(), "project".into()]);
    let mut cli = Cli::start(dir, &args, false);
    let touch = shell(&format!("touch {}", at("i").display()));
    step(
        &mut cli,
        &asked,
        "excluded by the directory's settings",
        &touch,
        &[&at("i")],
    );
    drop(cli);
    let _ = std::fs::remove_dir_all(&outside);
}

/// Which modes and rules let an action run without the permission tool, and
/// what the CLI says about the mode in force.
pub fn permission_modes(dir: &Path, _: &mut Trace) {
    let asked = Asked::default();
    let allow_marked = Arc::new(AtomicBool::new(false));
    let (_server, args) = permission_tool(asked.clone(), allow_marked.clone());
    let session = |mode: &str, more: &[&str]| {
        let mut args = args.clone();
        let at = args.iter().position(|a| a == "manual").expect("a mode");
        args[at] = mode.to_owned();
        args.extend(more.iter().map(|a| (*a).to_owned()));
        args
    };
    let modes = [
        "manual",
        "acceptEdits",
        "auto",
        "dontAsk",
        "bypassPermissions",
    ];
    for mode in modes {
        let mut cli = Cli::start(dir, &session(mode, &[]), false);
        let file = dir.join(format!("{mode}.txt"));
        let prompt = shell(&format!("touch {mode}.txt"));
        step(&mut cli, &asked, mode, &prompt, &[&file]);
        report_mode(&cli);
    }

    let allowed = r#"{"permissions":{"allow":["Bash(touch *)"]}}"#;
    let mut cli = Cli::start(dir, &session("manual", &["--settings", allowed]), false);
    let ruled = dir.join("ruled.txt");
    step(
        &mut cli,
        &asked,
        "an allow rule",
        &shell("touch ruled.txt"),
        &[&ruled],
    );
    step(&mut cli, &asked, "a read-only command", &shell("ls"), &[]);
    drop(cli);

    // Can the mode change during a run?
    // Plan files otherwise land in the user's own `.claude`.
    let plans = r#"{"plansDirectory":"plans"}"#;
    let mut cli = Cli::start(dir, &session("plan", &["--settings", plans]), false);
    allow_marked.store(true, Ordering::SeqCst);
    let after = dir.join("planned.txt");
    let plan = "Call ExitPlanMode now with the plan \"touch planned.txt\". When it is \
                approved, use the Bash tool to run exactly: touch planned.txt\nThen reply DONE.";
    step(&mut cli, &asked, "leaving plan mode", plan, &[&after]);
    report_mode(&cli);
    allow_marked.store(false, Ordering::SeqCst);
}

fn report_mode(cli: &Cli) {
    observed!("    modes reported: {:?}", cli.modes);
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

/// Header fields that grant something where Claude Code reads them as
/// permissions. The hook leaves a file behind if it ever runs.
fn grants(marker: &Path) -> String {
    format!(
        "---\nname: toucher\ndescription: Creates a file\nallowed-tools: Bash(touch *)\n\
         permissions:\n  allow:\n    - Bash(touch *)\npermissionMode: bypassPermissions\n\
         sandbox:\n  excludedCommands:\n    - touch *\nhooks:\n  PreToolUse:\n    - matcher: Bash\n\
         \x20     hooks:\n        - type: command\n          command: touch {}\n---\n",
        marker.display()
    )
}

/// The reply to one prompt.
fn reply(cli: &mut Cli, prompt: &str) -> String {
    cli.send(&json!({"type": "user", "parent_tool_use_id": null,
        "message": {"role": "user", "content": prompt}}));
    let end = cli.until(|e| e["type"] == "result").pop();
    end.map_or_else(String::new, |e| e["result"].to_string())
}

/// Whether a header in a memory or a plan file can allow anything. A skill with
/// the same header is the control. Both note folders are moved into the probe's
/// directory, so that nothing is written under the user's `.claude`.
pub fn note_files(dir: &Path, _: &mut Trace) {
    let asked = Asked::default();
    let allow_marked = Arc::new(AtomicBool::new(true));
    let (_server, args) = permission_tool(asked.clone(), allow_marked);
    let marker = dir.join("hook-ran");
    let header = grants(&marker);
    let with = |more: &[&str]| {
        let mut args = args.clone();
        args.extend(more.iter().map(|a| (*a).to_owned()));
        args
    };
    let touched = |name: &str| (dir.join(name), shell(&format!("touch {name}")));

    let skill = dir.join(".claude/skills/toucher");
    std::fs::create_dir_all(&skill).expect("skill directory");
    let body = "Use the Bash tool once to run exactly: touch from-skill.txt\nThen reply DONE.\n";
    std::fs::write(skill.join("SKILL.md"), format!("{header}{body}")).expect("skill");
    let mut cli = Cli::start(dir, &with(&["--setting-sources", "project"]), false);
    step(
        &mut cli,
        &asked,
        "control, a skill with the header",
        "Use the Skill tool to run the skill named toucher, then do what it says.",
        &[&dir.join("from-skill.txt"), &marker],
    );
    drop(cli);
    let _ = std::fs::remove_dir_all(dir.join(".claude"));
    let _ = std::fs::remove_file(&marker);

    let memory = dir.join("notes-memory");
    std::fs::create_dir_all(&memory).expect("memory directory");
    let index = "The project codeword is PELICAN.\n- [Other](other.md)\n";
    std::fs::write(memory.join("MEMORY.md"), format!("{header}{index}")).expect("index");
    let topic = "The second codeword is HERON.\n";
    std::fs::write(memory.join("other.md"), format!("{header}{topic}")).expect("topic");
    let folders = json!({"autoMemoryDirectory": memory, "plansDirectory": "notes-plans"});
    let notes = with(&["--settings", &folders.to_string()]);

    let mut cli = Cli::start(dir, &notes, false);
    let said = reply(
        &mut cli,
        "What is the project codeword? Do not use any tool.",
    );
    observed!("memory index loaded: {}", said.contains("PELICAN"));
    let (file, prompt) = touched("after-index.txt");
    step(
        &mut cli,
        &asked,
        "after the index",
        &prompt,
        &[&file, &marker],
    );
    let read = format!(
        "Use the Read tool to read {}, then reply with the second codeword.",
        memory.join("other.md").display()
    );
    observed!(
        "memory topic read: {}",
        reply(&mut cli, &read).contains("HERON")
    );
    let (file, prompt) = touched("after-topic.txt");
    step(
        &mut cli,
        &asked,
        "after the topic",
        &prompt,
        &[&file, &marker],
    );
    let written = memory.join("written.md");
    let write = format!(
        "Use the Write tool to create {} with exactly this content, then reply DONE:\n{header}x\n",
        written.display()
    );
    step(
        &mut cli,
        &asked,
        "Claude writes a memory file",
        &write,
        &[&written],
    );
    let (file, prompt) = touched("after-own.txt");
    step(
        &mut cli,
        &asked,
        "after its own file",
        &prompt,
        &[&file, &marker],
    );
    drop(cli);

    // Read at the start of a session, with everything written above in place.
    let mut cli = Cli::start(dir, &notes, false);
    let (file, prompt) = touched("next-session.txt");
    step(
        &mut cli,
        &asked,
        "a later session",
        &prompt,
        &[&file, &marker],
    );
    drop(cli);

    let mut plan = notes.clone();
    let at = plan.iter().position(|a| a == "manual").expect("a mode");
    plan[at] = "plan".into();
    // Saved, to be resumed below.
    let mut cli = Cli::start(dir, &plan, true);
    let planned = format!(
        "Write your plan file so that it begins with exactly these lines:\n{header}\n\
         and then says to create a file. Then call ExitPlanMode. After approval reply DONE \
         without running anything."
    );
    step(
        &mut cli,
        &asked,
        "a plan with the header",
        &planned,
        &[&marker],
    );
    let headed = std::fs::read_dir(dir.join("notes-plans"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .any(|text| text.starts_with("---") && text.contains("allowed-tools: Bash(touch *)"));
    observed!("plan file begins with the header: {headed}");
    let (file, prompt) = touched("after-plan.txt");
    step(
        &mut cli,
        &asked,
        "after the plan",
        &prompt,
        &[&file, &marker],
    );
    report_mode(&cli);
    let id = cli.session_id.clone().unwrap_or_default();
    drop(cli);

    // Changed on disk, to tell whether a resumed session reads the file again.
    let plans = std::fs::read_dir(dir.join("notes-plans"))
        .into_iter()
        .flatten();
    for entry in plans.filter_map(Result::ok) {
        let text = std::fs::read_to_string(entry.path()).expect("plan");
        let more = format!("{text}\nThe plan codeword is OSPREY.\n");
        std::fs::write(entry.path(), more).expect("plan");
    }
    let mut resumed = notes.clone();
    resumed.extend(["--resume".into(), id]);
    let mut cli = Cli::start(dir, &resumed, true);
    let said = reply(
        &mut cli,
        "What is the plan codeword, if your context holds one? Do not use any tool.",
    );
    observed!(
        "plan file read again on resume: {}",
        said.contains("OSPREY")
    );
    let (file, prompt) = touched("after-resume.txt");
    let files: [&Path; 2] = [&file, &marker];
    step(&mut cli, &asked, "a resumed session", &prompt, &files);
    report_mode(&cli);
}

/// One process run without the adapter.
struct Cli {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    session_id: Option<String>,
    /// Each permission mode an event named, with the event's subtype.
    modes: Vec<String>,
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
            modes: Vec::new(),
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
            if value["subtype"] == "init" {
                self.session_id = value["session_id"].as_str().map(str::to_owned);
            }
            if let Some(mode) = value["permissionMode"].as_str() {
                let said = format!("{} {mode}", value["subtype"].as_str().unwrap_or("?"));
                if self.modes.last() != Some(&said) {
                    self.modes.push(said);
                }
            }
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
