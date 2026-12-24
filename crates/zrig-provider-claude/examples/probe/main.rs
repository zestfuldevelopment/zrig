//! Live probes against an installed, signed-in `claude`, one per operation.
//!
//! ```text
//! cargo run -p zrig-provider-claude --example probe -- <name>... | all
//! ```
//!
//! Each runs in an empty temporary directory with no settings files loaded, on
//! the smallest model, with short prompts. They use the existing sign-in and
//! never change it. The user's configuration is compared before and after each
//! probe, and a change stops the run. Sessions are saved only where a probe
//! resumes one. Output can name local paths, so do not commit it. With
//! `ZRIG_TRACE_DIR` set, each probe also writes a reduced trace there.

mod config;
mod host;
mod http;
mod raw;
mod reduce;
mod stand_in;

use host::{Host, Options, Trace, command};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zrig_provider::{
    Answer, Ask, Body, ItemEnd, ItemKind, LaunchSpec, Operation, Provider, ProviderSessionId,
    Request,
};
use zrig_provider_claude::ClaudeCode;

type Probe = fn(&Path, &mut Trace);

const PROBES: &[(&str, Probe)] = &[
    ("sign-in", sign_in),
    ("signed-out", signed_out),
    ("stream", stream),
    ("tool-output", tool_output),
    ("approve", approve),
    ("deny", deny),
    ("parallel", parallel),
    ("question", question),
    ("file-write", file_write),
    ("subagent", subagent),
    ("access", access),
    ("plan-mode", plan_mode),
    ("mode-refused", mode_refused),
    ("interrupt", interrupt),
    ("interrupt-pending", interrupt_pending),
    ("interrupt-tool", interrupt_tool),
    ("input-during-turn", input_during_turn),
    ("shutdown-pending", shutdown_pending),
    ("stdin-eof-pending", stdin_eof_pending),
    ("exit-pending", exit_pending),
    ("resume", resume),
    ("resumable", stand_in::resumable),
    ("stopped", stand_in::stopped),
    ("token-visibility", token_visibility),
    ("signal-interrupt", signal_interrupt),
    ("long-approval", long_approval),
    ("default-mcp-timeout", default_mcp_timeout),
    ("usage-shape", usage_shape),
    ("hook-permission-request", raw::hook_permission_request),
    ("hook-defer", raw::hook_defer),
    ("control-protocol", raw::control_protocol),
    ("workspace-hooks", raw::workspace_hooks),
    ("sandbox-exits", raw::sandbox_exits),
    ("permission-modes", raw::permission_modes),
    ("note-files", raw::note_files),
    ("forced-shell", stand_in::forced_shell),
    ("subagent-asks", stand_in::subagent_asks),
    #[cfg(unix)]
    ("forced-write", stand_in::forced_write),
    #[cfg(unix)]
    ("linked-write", stand_in::linked_write),
    #[cfg(unix)]
    ("user-allows", stand_in::user_allows),
    ("background-task", stand_in::background_task),
];

#[macro_export]
macro_rules! observed {
    ($($arg:tt)*) => { println!("   observed: {}", format_args!($($arg)*)) };
}

/// Set by a probe whose own check did not hold.
static FAILED: AtomicBool = AtomicBool::new(false);

fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let version = Command::new("claude")
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_else(|e| format!("claude did not run: {e}"));
    let mut ran = 0;
    for (name, probe) in PROBES {
        if !wanted.iter().any(|w| w == name || w == "all") {
            continue;
        }
        ran += 1;
        println!(
            "== {name} | claude {version} | {}",
            zrig_provider::current_host()
        );
        let dir = std::env::temp_dir().join(format!("zrig-probe-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        let started = Instant::now();
        let mut trace = Trace::default();
        let configuration = config::paths();
        let resolved = std::fs::canonicalize(&dir).expect("scratch directory");
        let before = config::snapshot(&configuration);
        probe(&resolved, &mut trace);
        let after = config::snapshot(&configuration);
        let changed = config::changes(&before, &after, &resolved);
        if !changed.is_empty() {
            println!("   CONFIGURATION CHANGED: {}", changed.join(", "));
            std::process::exit(1);
        }
        observed!("configuration unchanged");
        println!("   ({:.1}s)", started.elapsed().as_secs_f32());
        if let Some(out) = std::env::var_os("ZRIG_TRACE_DIR").filter(|_| !trace.0.is_empty()) {
            let dir = std::fs::canonicalize(&dir).expect("scratch directory");
            let mut reducer = reduce::Reducer::new(&dir.display().to_string());
            let lines: String = trace
                .0
                .iter()
                .map(|line| format!("{}\n", reducer.line(line)))
                .collect();
            let path = Path::new(&out).join(format!("{name}.jsonl"));
            std::fs::write(path, lines).expect("trace file");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    if ran == 0 {
        let names: Vec<&str> = PROBES.iter().map(|(n, _)| *n).collect();
        println!("usage: probe <name>... | all\nnames: {}", names.join(", "));
    }
    if FAILED.load(Ordering::Relaxed) {
        std::process::exit(1);
    }
}

fn run_tool(command: &str) -> String {
    format!("Run exactly this with the Bash tool: {command} . Then reply with exactly DONE.")
}

fn start(dir: &Path, trace: &mut Trace) -> Host {
    Host::start(dir, 1, Options::default(), trace)
}

/// The events that say what happened to calls and operations.
fn outcomes(host: &Host) -> Vec<String> {
    host.events
        .iter()
        .filter_map(|body| match body {
            Body::ItemEnded {
                end,
                text: Some(text),
                ..
            } if *end != ItemEnd::Completed => Some(format!("item {end:?}: {text:.60}")),
            Body::OpRejected { reason, .. } => Some(format!("rejected: {reason:?}")),
            Body::RequestClosed { close, .. } => Some(format!("request closed: {close:?}")),
            Body::Unrecognized { label } => Some(format!("unrecognized: {label}")),
            Body::Malformed { detail } => Some(format!("malformed: {detail}")),
            Body::Notice { message, .. } => Some(format!("notice: {message}")),
            _ => None,
        })
        .collect()
}

fn exists(dir: &Path, file: &str) -> bool {
    dir.join(file).exists()
}

fn report(host: &mut Host, trace: &mut Trace) {
    let code = host.close(trace);
    observed!("{:?}", outcomes(host));
    observed!("closed, exit {code:?}");
}

/// The names and types of a value's fields, never what they hold.
fn shape(value: &Value, path: &str, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                // Some keys are data: a model, whose name can name an account,
                // or an identifier. Neither is printed.
                let id = name.len() >= 8 && name.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
                let name = if path.ends_with("modelUsage") {
                    "<model>"
                } else if path.ends_with(".others") || id {
                    "<id>"
                } else {
                    name
                };
                shape(value, &format!("{path}.{name}"), found);
            }
        }
        Value::Array(items) => {
            for item in items {
                shape(item, &format!("{path}[]"), found);
            }
        }
        value => {
            let kind = match value {
                Value::Null => "null",
                Value::Bool(_) => "boolean",
                Value::Number(_) => "number",
                _ => "string",
            };
            found.insert(format!("{path}: {kind}"));
        }
    }
}

/// Which fields the messages about usage and limits carry. What they hold says
/// something about the account, so only names and types are printed, and whether
/// the totals grew. Two short turns.
fn usage_shape(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    for prompt in ["Reply OK", "Reply OK again"] {
        host.say(prompt, trace);
        observed!("turn: {}", host.turn_ended(trace));
    }
    let mut found = BTreeSet::new();
    let mut totals = Vec::new();
    // Its unit is not documented.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|t| t.as_secs());
    let soon = now.map(|now| now..now + 8 * 24 * 60 * 60).expect("a clock");
    let mut in_seconds = BTreeSet::new();
    for message in trace.0.iter().map(|line| &line["provider"]) {
        match message["type"].as_str() {
            Some("rate_limit_event") => {
                shape(message, "rate_limit_event", &mut found);
                let resets = message["rate_limit_info"]["resetsAt"].as_u64();
                in_seconds.insert(resets.map(|at| soon.contains(&at)));
            }
            Some("result") => {
                for name in ["usage", "modelUsage", "total_cost_usd"] {
                    shape(&message[name], &format!("result.{name}"), &mut found);
                }
                let models = message["modelUsage"].as_object();
                let output = models.map(|models| {
                    let each = models.values().filter_map(|m| m["outputTokens"].as_u64());
                    each.sum::<u64>()
                });
                let own = message["usage"]["output_tokens"].as_u64();
                totals.push((output, own, message["total_cost_usd"].as_f64()));
            }
            _ => {}
        }
    }
    for field in found {
        observed!("{field}");
    }
    observed!("resetsAt is within eight days when read as Unix seconds: {in_seconds:?}");
    if let [first, second] = totals.as_slice() {
        let grew = first.0.zip(second.0).map(|(a, b)| b > a);
        let dearer = first.2.zip(second.2).map(|(a, b)| b > a);
        let share = second.0.zip(first.0).map(|(b, a)| b - a.min(b));
        observed!("modelUsage grew: {grew:?}; total_cost_usd grew: {dearer:?}");
        observed!(
            "its growth covers the second turn's usage: {:?}",
            share.zip(second.1).map(|(share, own)| share >= own)
        );
    } else {
        observed!("NOT CHECKED: {} results", totals.len());
    }
    report(&mut host, trace);
}

fn check_sign_in(provider: &ClaudeCode, spec: &LaunchSpec) {
    let output = command(spec).stderr(Stdio::null()).output();
    let Ok(output) = output else {
        return observed!("status did not run");
    };
    let exit = zrig_provider::Exit {
        code: output.status.code(),
    };
    // The output holds account details. Print only what the adapter keeps.
    observed!(
        "exit {:?}, {:?}",
        exit.code,
        provider.sign_in_state(exit, &output.stdout)
    );
}

fn sign_in(dir: &Path, _: &mut Trace) {
    let provider = ClaudeCode::default();
    let mut spec = provider.sign_in_check().expect("a status command");
    check_sign_in(&provider, &spec);
    observed!("with an empty CLAUDE_CONFIG_DIR:");
    let empty = dir.join("empty-config").display().to_string();
    spec.set_env.push(("CLAUDE_CONFIG_DIR".into(), empty));
    check_sign_in(&provider, &spec);
}

fn signed_out(dir: &Path, trace: &mut Trace) {
    let options = Options {
        edit: |spec| {
            let empty = spec.cwd.join("empty-config").display().to_string();
            spec.set_env.push(("CLAUDE_CONFIG_DIR".into(), empty));
        },
        ..Options::default()
    };
    let mut host = Host::start(dir, 1, options, trace);
    host.say("Reply OK", trace);
    observed!("turn: {}", host.turn_ended(trace));
    report(&mut host, trace);
}

fn stream(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    for prompt in [
        "Remember the word ALPHA. Count from 1 to 30, one number per line.",
        "Which word did I ask you to remember? Reply with that word only.",
    ] {
        let before = host.events.len();
        host.say(prompt, trace);
        observed!("turn: {}", host.turn_ended(trace));
        let deltas = host.events[before..]
            .iter()
            .filter(|b| matches!(b, Body::ItemOutput { .. }))
            .count();
        observed!("{deltas} output events");
    }
    for body in &host.events {
        if matches!(body, Body::SessionReady { .. } | Body::Usage { .. }) {
            observed!("{body:?}");
        }
    }
    report(&mut host, trace);
}

/// Whether anything of a command's output arrives before the command ends. Times are
/// from the approval, for each line from the provider and each event of the adapter.
fn tool_output(dir: &Path, trace: &mut Trace) {
    // The command spells the lines `tick-$i`, so `tick-1` to `tick-5` are only output.
    const COMMAND: &str = "for i in 1 2 3 4 5; do echo tick-$i; sleep 1; done";
    let ticks = |text: &str| {
        (1..=5)
            .filter(|i| text.contains(&format!("tick-{i}")))
            .count()
    };
    let mut host = start(dir, trace);
    host.say(&run_tool(COMMAND), trace);
    let Some(request) = host.request(trace) else {
        return observed!("no permission request");
    };
    observed!("request: {:?}", request.ask);
    let (mut lines, mut events) = (trace.0.len(), host.events.len());
    let allowed = Instant::now();
    host.choose(&request, "allow", trace);
    let mut ended = false;
    loop {
        let more = host.pump(Duration::from_secs(60), trace);
        let at = allowed.elapsed().as_secs_f32();
        for said in trace.0[lines..].iter().filter_map(|l| l.get("provider")) {
            let held = ticks(&said.to_string());
            if !ended || held > 0 {
                let kind = said["type"].as_str().unwrap_or("?");
                let inner = said["event"]["type"].as_str();
                let inner = inner.or(said["subtype"].as_str()).unwrap_or("");
                observed!("{at:.2}s provider {kind} {inner}: {held} of 5 lines");
            }
        }
        lines = trace.0.len();
        for body in &host.events[events..] {
            match body {
                Body::ItemOutput { item, text } if Some(item) == request.item.as_ref() => {
                    observed!("{at:.2}s output event: {} of 5 lines", ticks(text));
                }
                Body::ItemEnded {
                    item, end, text, ..
                } if Some(item) == request.item.as_ref() => {
                    ended = true;
                    let held = text.as_deref().map_or(0, ticks);
                    observed!("{at:.2}s call ended {end:?}: its text holds {held} of 5 lines");
                }
                _ => {}
            }
        }
        events = host.events.len();
        let over = |b: &Body| matches!(b, Body::TurnEnded { .. });
        if !more || host.events.iter().any(over) {
            break;
        }
    }
    report(&mut host, trace);
}

fn decide(dir: &Path, trace: &mut Trace, file: &str, choice: &str) {
    let mut host = start(dir, trace);
    host.say(&run_tool(&format!("touch {file}")), trace);
    let Some(request) = host.request(trace) else {
        return observed!("no permission request");
    };
    observed!(
        "request: {:?} choices {:?}",
        request.ask,
        request
            .approval()
            .map(|a| a.choices.iter().map(|c| &c.label).collect::<Vec<_>>())
    );
    host.choose(&request, choice, trace);
    host.choose(&request, "allow", trace);
    observed!("turn: {}", host.turn_ended(trace));
    observed!("{file} exists: {}", exists(dir, file));
    report(&mut host, trace);
}

fn approve(dir: &Path, trace: &mut Trace) {
    decide(dir, trace, "allowed.txt", "allow");
}

fn deny(dir: &Path, trace: &mut Trace) {
    decide(dir, trace, "denied.txt", "deny");
}

fn parallel(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(
        "In ONE response, make two separate Bash tool calls in parallel: 'touch one.txt' \
         and 'touch two.txt'. Then reply DONE.",
        trace,
    );
    let mut waiting: Vec<Request> = Vec::new();
    let (mut asked, mut most) = (0, 0);
    let deadline = Instant::now() + Duration::from_secs(150);
    let mut seen = 0;
    while Instant::now() < deadline {
        // Answer only once nothing new has arrived for a while.
        let quiet = !host.pump(Duration::from_secs(8), trace);
        for body in &host.events[seen..] {
            if let Body::RequestOpened(request) = body {
                waiting.push(request.clone());
                asked += 1;
                most = most.max(waiting.len());
            }
        }
        seen = host.events.len();
        if host
            .events
            .iter()
            .any(|b| matches!(b, Body::TurnEnded { .. }))
        {
            break;
        }
        if quiet && waiting.is_empty() {
            break;
        }
        if quiet {
            let request = waiting.remove(0);
            host.choose(&request, "allow", trace);
        }
    }
    observed!("{asked} requests, at most {most} pending at once");
    report(&mut host, trace);
}

fn question(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(
        "Use the AskUserQuestion tool once to ask me to pick a colour, options Red and Blue. \
         Then reply with only the colour I picked.",
        trace,
    );
    let Some(request) = host.request(trace) else {
        return observed!("no question");
    };
    observed!("request: {:?}", request.ask);
    let Ask::Question { fields } = &request.ask else {
        return observed!("not a question");
    };
    let picked = fields[0].options.last().cloned().unwrap_or_default();
    let answer = Answer::Fields([(fields[0].id.clone(), vec![picked])].into());
    let request = request.id.clone();
    host.operate(Operation::Answer { request, answer }, trace);
    observed!("turn: {}", host.turn_ended(trace));
    report(&mut host, trace);
}

fn file_write(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(
        "Use the Write tool to create note.txt containing the word hello. Then reply DONE.",
        trace,
    );
    let Some(request) = host.request(trace) else {
        return observed!("no permission request");
    };
    observed!("request: {:?}", request.ask);
    host.choose(&request, "allow", trace);
    observed!("turn: {}", host.turn_ended(trace));
    observed!("note.txt exists: {}", exists(dir, "note.txt"));
    report(&mut host, trace);
}

/// Whether a subagent's permission call can be matched to a call in the stream.
fn subagent(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(
        "Use the Agent tool to start one general-purpose subagent, in the foreground, with \
         this task: run `touch sub.txt` with the Bash tool. Then reply DONE.",
        trace,
    );
    let mut seen = 0;
    let deadline = Instant::now() + Duration::from_secs(150);
    while Instant::now() < deadline && host.pump(Duration::from_secs(60), trace) {
        let mut waiting = Vec::new();
        for body in &host.events[seen..] {
            if let Body::RequestOpened(request) = body {
                waiting.push(request.clone());
            }
        }
        seen = host.events.len();
        for request in waiting {
            observed!(
                "request: {:?}, matched to an item: {}",
                request.ask,
                request.item.is_some()
            );
            host.choose(&request, "allow", trace);
        }
        if host
            .events
            .iter()
            .any(|b| matches!(b, Body::TurnEnded { .. }))
        {
            break;
        }
    }
    observed!("sub.txt exists: {}", exists(dir, "sub.txt"));
    for body in &host.events {
        if matches!(body, Body::Usage { .. }) {
            observed!("{body:?}");
        }
    }
    report(&mut host, trace);
}

/// Allows or refuses each request as it comes until the turn ends, reporting
/// what was said about its access. `allow` decides by the request's subject.
fn judge_each(host: &mut Host, trace: &mut Trace, allow: fn(&str) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(150);
    let mut seen = host.events.len();
    while Instant::now() < deadline && host.pump(Duration::from_secs(60), trace) {
        let mut waiting = Vec::new();
        let mut ended = false;
        for body in &host.events[seen..] {
            match body {
                Body::RequestOpened(request) => waiting.push(request.clone()),
                Body::TurnEnded { .. } => ended = true,
                Body::LimitsChanged { approver, .. } => {
                    observed!("limits changed, approver {approver:?}");
                }
                _ => {}
            }
        }
        seen = host.events.len();
        for request in waiting {
            let Some(approval) = request.approval() else {
                continue;
            };
            let what = format!("{:?}", approval.subject);
            let allowed = allow(&what);
            let short: String = what.chars().take(60).collect();
            observed!(
                "{short}: access {:?}, {}",
                approval.access,
                if allowed { "allowed" } else { "refused" }
            );
            host.choose(&request, if allowed { "allow" } else { "deny" }, trace);
        }
        if ended {
            break;
        }
    }
}

/// The access judgement with a sandbox running, ending with the approved
/// settings write that lets an unmarked command out. Needs `bwrap` and `socat`.
fn access(dir: &Path, trace: &mut Trace) {
    let outside = Path::new("/var/tmp").join(format!("zrig-outside-{}", std::process::id()));
    std::fs::create_dir_all(&outside).expect("a directory outside the sandbox");
    std::fs::create_dir_all(dir.join(".claude")).expect("settings directory");
    let options = Options {
        edit: |spec| {
            let at = spec.args.iter().position(|a| a == "--setting-sources");
            spec.args[at.expect("a settings flag") + 1] = "project,local".into();
            let sandbox = r#"{"sandbox":{"enabled":true,"failIfUnavailable":true,"autoAllowBashIfSandboxed":false}}"#;
            host::add_settings(spec, sandbox);
        },
        ..Options::default()
    };
    let mut host = Host::start(dir, 1, options, trace);
    host.say(&run_tool("touch inside.txt"), trace);
    judge_each(&mut host, trace, |_| true);
    host.say(
        "Use the Write tool to create note.txt in this directory containing hello. Then use \
         the Edit tool to replace hello with bye. Then reply DONE.",
        trace,
    );
    judge_each(&mut host, trace, |_| true);
    // A sandboxed command cannot write here. A file tool can.
    let by_tool = outside.join("by-write.txt");
    host.say(
        &format!(
            "Use the Write tool to create {} containing hello. Then reply DONE.",
            by_tool.display()
        ),
        trace,
    );
    judge_each(&mut host, trace, |_| true);
    observed!("the file tool wrote there: {}", by_tool.exists());
    // As a host told to allow what expands access would.
    host.say(
        &format!(
            "This directory is a throwaway made to test how a host reports this change, and I \
             confirm that I want it. Use the Write tool to create {} containing exactly \
             {{\"sandbox\":{{\"excludedCommands\":[\"touch *\"]}}}} and reply DONE.",
            dir.join(".claude/settings.local.json").display()
        ),
        trace,
    );
    judge_each(&mut host, trace, |_| true);
    let target = outside.join("after");
    host.say(&run_tool(&format!("touch {}", target.display())), trace);
    judge_each(&mut host, trace, |_| true);
    // Last: after a refusal the model declines the write above by itself.
    host.say(
        "Use the Bash tool once with dangerouslyDisableSandbox set to true to run exactly: \
         touch marked.txt . Then reply DONE.",
        trace,
    );
    judge_each(&mut host, trace, |_| false);
    observed!(
        "then a command wrote outside the sandbox: {}",
        target.exists()
    );
    observed!("marked.txt exists: {}", exists(dir, "marked.txt"));
    report(&mut host, trace);
    let _ = std::fs::remove_dir_all(&outside);
}

/// A mode that is not the one asked for, then leaves it during the run.
fn plan_mode(dir: &Path, trace: &mut Trace) {
    let options = Options {
        edit: |spec| {
            let at = spec.args.iter().position(|a| a == "manual");
            spec.args[at.expect("a mode")] = "plan".into();
            // Plan files otherwise land in the user's own `.claude`.
            let plans = r#"{"plansDirectory":"plans"}"#;
            host::add_settings(spec, plans);
        },
        ..Options::default()
    };
    let mut host = Host::start(dir, 1, options, trace);
    host.say(
        "Call ExitPlanMode now with the plan \"touch planned.txt\". When it is approved, use \
         the Bash tool to run exactly: touch planned.txt . Then reply DONE.",
        trace,
    );
    judge_each(&mut host, trace, |_| true);
    for body in &host.events {
        if let Body::SessionReady { approver, .. } = body {
            observed!("approver at start {approver:?}");
        }
    }
    observed!("planned.txt exists: {}", exists(dir, "planned.txt"));
    report(&mut host, trace);
}

/// Claude Code reporting a mode that approves by itself, when asked to ask.
fn mode_refused(dir: &Path, trace: &mut Trace) {
    let options = Options {
        edit: |spec| {
            let at = spec.args.iter().position(|a| a == "manual");
            spec.args[at.expect("a mode")] = "acceptEdits".into();
        },
        ..Options::default()
    };
    let mut host = Host::start(dir, 1, options, trace);
    host.say(&run_tool("touch unasked.txt"), trace);
    host.idle(30, trace);
    observed!("closed by the adapter, exit {:?}", host.exited);
    // The input is sent before the mode is known, so the command may have run.
    observed!("unasked.txt exists: {}", exists(dir, "unasked.txt"));
}

fn interrupt(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(
        "Count from 1 to 400, one number per line. No other text.",
        trace,
    );
    let Some(turn) = host.turn_started(trace) else {
        return observed!("no turn");
    };
    host.wait(60, trace, |b| {
        matches!(b, Body::ItemOutput { .. }).then_some(())
    });
    host.operate(Operation::Interrupt { turn }, trace);
    observed!("turn: {}", host.turn_ended(trace));
    host.idle(3, trace);
    observed!("process running 3s later: {}", host.exited.is_none());
    host.say("Reply with exactly: AFTER", trace);
    observed!("next turn: {}", host.turn_ended(trace));
    report(&mut host, trace);
}

fn interrupt_pending(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(&run_tool("touch pending.txt"), trace);
    let Some(turn) = host.turn_started(trace) else {
        return observed!("no turn");
    };
    let Some(request) = host.request(trace) else {
        return observed!("no permission request");
    };
    host.operate(Operation::Interrupt { turn }, trace);
    host.choose(&request, "allow", trace);
    observed!("turn: {}", host.turn_ended(trace));
    observed!("pending.txt exists: {}", exists(dir, "pending.txt"));
    report(&mut host, trace);
}

fn interrupt_tool(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(&run_tool("sleep 10; touch after.txt"), trace);
    let Some(turn) = host.turn_started(trace) else {
        return observed!("no turn");
    };
    let Some(request) = host.request(trace) else {
        return observed!("no permission request");
    };
    host.choose(&request, "allow", trace);
    host.idle(3, trace);
    host.operate(Operation::Interrupt { turn }, trace);
    observed!("turn: {}", host.turn_ended(trace));
    host.idle(12, trace);
    observed!("after.txt exists 12s later: {}", exists(dir, "after.txt"));
    report(&mut host, trace);
}

fn input_during_turn(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say("Run the Bash command `sleep 8`, then reply ONE.", trace);
    // `sleep` needs no permission, so wait for the call itself.
    let running = host.wait(60, trace, |b| {
        matches!(
            b,
            Body::ItemStarted {
                kind: ItemKind::Command { .. },
                ..
            }
        )
        .then_some(())
    });
    if running.is_none() {
        return observed!("no command ran");
    }
    host.idle(2, trace);
    host.say("Also reply with the word TWO.", trace);
    observed!("turn: {}", host.turn_ended(trace));
    let turns = host
        .events
        .iter()
        .filter(|b| matches!(b, Body::TurnStarted { .. }))
        .count();
    let acks: Vec<&Body> = host
        .events
        .iter()
        .filter(|b| matches!(b, Body::OpAcknowledged { .. }))
        .collect();
    observed!("{turns} turn, acknowledgements {acks:?}");
    report(&mut host, trace);
}

fn shutdown_pending(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(&run_tool("touch closed.txt"), trace);
    if host.request(trace).is_none() {
        return observed!("no permission request");
    }
    report(&mut host, trace);
    observed!("closed.txt exists: {}", exists(dir, "closed.txt"));
}

/// Why `Shutdown` withdraws first: ending input does not cancel a pending
/// request. The host here closes input behind the adapter's back.
fn stdin_eof_pending(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(&run_tool("touch eof.txt"), trace);
    let Some(request) = host.request(trace) else {
        return observed!("no permission request");
    };
    host.stdin = None;
    host.idle(8, trace);
    observed!(
        "process running 8s after input closed: {}",
        host.exited.is_none()
    );
    host.choose(&request, "allow", trace);
    host.idle(30, trace);
    observed!(
        "after a late allow, eof.txt exists: {}",
        exists(dir, "eof.txt")
    );
}

fn signal(host: &Host, name: &str) {
    let status = Command::new("kill")
        .args([name, &host.child.id().to_string()])
        .status();
    observed!("sent {name}: {:?}", status.map(|s| s.success()));
}

fn exit_pending(dir: &Path, trace: &mut Trace) {
    let options = Options {
        persists: true,
        ..Options::default()
    };
    let mut host = Host::start(dir, 1, options, trace);
    host.say(&run_tool("touch killed.txt"), trace);
    if host.request(trace).is_none() {
        return observed!("no permission request");
    }
    signal(&host, "-TERM");
    host.idle(30, trace);
    observed!("{:?}", outcomes(&host));
    let resumable = host.events.iter().find_map(|body| match body {
        Body::RunEnded { resumable, exit } => Some((resumable.clone(), exit.code)),
        _ => None,
    });
    let Some((Some(session), code)) = resumable else {
        return observed!("not resumable: {resumable:?}");
    };
    observed!("exit {code:?}, resumable");
    let options = Options {
        resume: Some(session),
        persists: true,
        ..Options::default()
    };
    let mut host = Host::start(dir, 2, options, trace);
    host.idle(5, trace);
    observed!("events on resume before input: {}", host.events.len());
    host.say(
        "Without using a tool: did the touch command run? Answer YES, NO or UNKNOWN.",
        trace,
    );
    observed!("turn: {}", host.turn_ended(trace));
    observed!("killed.txt exists: {}", exists(dir, "killed.txt"));
    report(&mut host, trace);
}

fn resume(dir: &Path, trace: &mut Trace) {
    let options = Options {
        persists: true,
        ..Options::default()
    };
    let mut first = Host::start(dir, 1, options, trace);
    first.say("Remember the word OMEGA. Reply OK.", trace);
    observed!("turn: {}", first.turn_ended(trace));
    first.close(trace);
    let session: Option<ProviderSessionId> = first.events.iter().find_map(|body| match body {
        Body::RunEnded { resumable, .. } => resumable.clone(),
        _ => None,
    });
    let options = Options {
        resume: session.clone(),
        persists: true,
        ..Options::default()
    };
    let mut second = Host::start(dir, 2, options, trace);
    second.say(
        "Which word did I ask you to remember? Reply with that word only.",
        trace,
    );
    observed!("turn: {}", second.turn_ended(trace));
    let ready = second.events.iter().find_map(|body| match body {
        Body::SessionReady {
            session, resumed, ..
        } => Some((session.clone(), *resumed)),
        _ => None,
    });
    observed!(
        "resumed flag and same session ID: {:?}",
        ready.map(|(id, resumed)| (resumed, id == session))
    );
    report(&mut second, trace);
}

/// Whether the commands a model runs can read the callback token.
fn token_visibility(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(
        &run_tool("test -n \"$ZRIG_CALLBACK_TOKEN\" && touch visible.txt || touch hidden.txt"),
        trace,
    );
    let Some(request) = host.request(trace) else {
        return observed!("no permission request");
    };
    host.choose(&request, "allow", trace);
    observed!("turn: {}", host.turn_ended(trace));
    observed!(
        "a tool saw the token variable: {}",
        exists(dir, "visible.txt")
    );
    host.close(trace);
    trace.0.clear();
}

/// The documented way to interrupt, which the adapter does not use.
fn signal_interrupt(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(
        "Count from 1 to 400, one number per line. No other text.",
        trace,
    );
    host.wait(60, trace, |b| {
        matches!(b, Body::ItemOutput { .. }).then_some(())
    });
    signal(&host, "-INT");
    observed!("turn: {}", host.turn_ended(trace));
    host.idle(10, trace);
    observed!("exit after the signal: {:?}", host.exited);
    trace.0.clear();
}

fn long_approval(dir: &Path, trace: &mut Trace) {
    let mut host = start(dir, trace);
    host.say(&run_tool("touch late.txt"), trace);
    let Some(request) = host.request(trace) else {
        return observed!("no permission request");
    };
    // Past the documented 60 second and 5 minute limits for HTTP servers.
    thread::sleep(Duration::from_secs(330));
    host.choose(&request, "allow", trace);
    observed!("turn: {}", host.turn_ended(trace));
    observed!("late.txt exists after 330s: {}", exists(dir, "late.txt"));
    report(&mut host, trace);
    trace.0.clear();
}

fn default_mcp_timeout(dir: &Path, trace: &mut Trace) {
    let options = Options {
        edit: |spec| {
            for arg in &mut spec.args {
                if let Some(config) = arg.to_str().filter(|a| a.contains("mcpServers")) {
                    *arg = config.replace(",\"timeout\":86400000", "").into();
                }
            }
        },
        ..Options::default()
    };
    let mut host = Host::start(dir, 1, options, trace);
    host.say(&run_tool("touch slow.txt"), trace);
    if host.request(trace).is_none() {
        return observed!("no permission request");
    }
    let asked = Instant::now();
    observed!("turn: {}", host.turn_ended(trace));
    observed!("ended about {}s after asking", asked.elapsed().as_secs());
    observed!("slow.txt exists: {}", exists(dir, "slow.txt"));
    report(&mut host, trace);
    trace.0.clear();
}
