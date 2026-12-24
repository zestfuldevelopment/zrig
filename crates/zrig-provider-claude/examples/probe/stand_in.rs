//! Probes with a stand-in for the model: a loopback server that answers with the
//! tool calls a probe chooses, so that what Claude Code does with a call does
//! not depend on what a model happens to send.
//!
//! The CLI is the installed one. It gets an empty home and configuration
//! directory, a made-up token and none of the user's credentials, and a proxy
//! that records and refuses whatever it would send anywhere else.

use crate::host::{Host, Options, Trace};
use crate::{http, observed};
use serde_json::{Value, json};
use std::collections::{BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use zrig_provider::{Access, Body, ItemEnd, ItemKind, LaunchSpec, StoppedBy};

const TOKEN: &str = "stand-in-token-not-a-credential";

/// One call the model makes: a tool and its input, as JSON text so that a probe
/// can send what a serializer would not.
pub struct Call(pub &'static str, pub String);

type Turns = Arc<Mutex<VecDeque<Vec<Call>>>>;
/// The calls each subagent makes, one at a time, by the name in its prompt.
type Subagents = Arc<Mutex<Vec<(String, Vec<Call>)>>>;

pub struct StandIn {
    model: http::Server,
    proxy: SocketAddr,
    /// What the CLI tried to send elsewhere, by first request line.
    elsewhere: Arc<Mutex<BTreeSet<String>>>,
    turns: Turns,
    subagents: Subagents,
    home: PathBuf,
}

fn event(out: &mut String, data: Value) {
    let kind = data["type"].as_str().unwrap_or_default().to_owned();
    out.push_str(&format!("event: {kind}\ndata: {data}\n\n"));
}

/// A streamed reply holding `calls`, or a short text when there are none.
fn reply(model: &Value, number: usize, calls: &[Call]) -> Vec<u8> {
    let mut out = String::new();
    event(
        &mut out,
        json!({"type": "message_start", "message": {
            "id": format!("msg_standin_{number}"), "type": "message", "role": "assistant",
            "model": model, "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": {"input_tokens": 1, "output_tokens": 1},
        }}),
    );
    let mut block = |index: usize, start: Value, delta: Value| {
        event(
            &mut out,
            json!({"type": "content_block_start", "index": index, "content_block": start}),
        );
        event(
            &mut out,
            json!({"type": "content_block_delta", "index": index, "delta": delta}),
        );
        event(
            &mut out,
            json!({"type": "content_block_stop", "index": index}),
        );
    };
    for (index, Call(tool, input)) in calls.iter().enumerate() {
        block(
            index,
            json!({"type": "tool_use", "id": format!("toolu_standin_{number}_{index}"),
                "name": tool, "input": {}}),
            json!({"type": "input_json_delta", "partial_json": input}),
        );
    }
    if calls.is_empty() {
        block(
            0,
            json!({"type": "text", "text": ""}),
            json!({"type": "text_delta", "text": "DONE"}),
        );
    }
    let stop = if calls.is_empty() {
        "end_turn"
    } else {
        "tool_use"
    };
    event(
        &mut out,
        json!({"type": "message_delta",
            "delta": {"stop_reason": stop, "stop_sequence": null},
            "usage": {"output_tokens": 1}}),
    );
    event(&mut out, json!({"type": "message_stop"}));
    out.into_bytes()
}

impl StandIn {
    pub fn start(dir: &Path) -> Self {
        let turns: Turns = Arc::default();
        let queued = turns.clone();
        let subagents: Subagents = Arc::default();
        let theirs = subagents.clone();
        let count = Mutex::new(0);
        let model = http::Server::start(
            TOKEN.into(),
            Arc::new(move |body: Vec<u8>| {
                let request: Value = serde_json::from_slice(&body).ok()?;
                // Token counts and side requests take no turn.
                let main = request["stream"] == json!(true)
                    && request["tools"]
                        .as_array()
                        .is_some_and(|tools| tools.iter().any(|t| t["name"] == "Bash"));
                let number = {
                    let mut count = count.lock().ok()?;
                    *count += 1;
                    *count
                };
                let first = request["messages"][0].to_string();
                if request["stream"] == json!(true) && first.contains("zrig-sub ") {
                    let done = request["messages"]
                        .to_string()
                        .matches("\"tool_result\"")
                        .count();
                    let calls: Vec<Call> = theirs
                        .lock()
                        .ok()?
                        .iter()
                        .find(|(name, _)| first.contains(&format!("zrig-sub {name}.")))
                        .and_then(|(_, calls)| calls.get(done))
                        .map(|Call(tool, input)| vec![Call(tool, input.clone())])
                        .unwrap_or_default();
                    return Some(reply(&request["model"], number, &calls));
                }
                if main {
                    let calls = queued.lock().ok()?.pop_front().unwrap_or_default();
                    Some(reply(&request["model"], number, &calls))
                } else if request["stream"] == json!(true) {
                    Some(reply(&request["model"], number, &[]))
                } else {
                    let message = json!({"id": format!("msg_standin_{number}"), "type": "message",
                        "role": "assistant", "model": request["model"], "input_tokens": 1,
                        "content": [{"type": "text", "text": "ok"}], "stop_reason": "end_turn",
                        "usage": {"input_tokens": 1, "output_tokens": 1}});
                    Some(message.to_string().into_bytes())
                }
            }),
        )
        .expect("model server");

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("proxy");
        let proxy = listener.local_addr().expect("proxy address");
        let elsewhere: Arc<Mutex<BTreeSet<String>>> = Arc::default();
        let seen = elsewhere.clone();
        thread::spawn(move || {
            for mut stream in listener.incoming().filter_map(Result::ok) {
                let mut line = String::new();
                if let Ok(clone) = stream.try_clone() {
                    let _ = BufReader::new(clone).read_line(&mut line);
                }
                if let Ok(mut seen) = seen.lock() {
                    seen.insert(line.trim_end().to_owned());
                }
                let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
            }
        });

        let home = dir.join("stand-in-home");
        std::fs::create_dir_all(home.join("config")).expect("scratch configuration");
        Self {
            model,
            proxy,
            elsewhere,
            turns,
            subagents,
            home,
        }
    }

    /// A session against the stand-in, with these settings files and flags.
    pub fn session(&self, dir: &Path, edit: fn(&mut LaunchSpec), trace: &mut Trace) -> Host {
        Host::start(dir, 1, self.options(edit), trace)
    }

    fn options(&self, edit: fn(&mut LaunchSpec)) -> Options {
        let proxy = format!("http://{}", self.proxy);
        let config = self.home.join("config");
        let env = [
            ("HOME", self.home.display().to_string()),
            ("CLAUDE_CONFIG_DIR", config.display().to_string()),
            (
                "ANTHROPIC_BASE_URL",
                format!("http://{}", self.model.address()),
            ),
            ("ANTHROPIC_AUTH_TOKEN", TOKEN.into()),
            ("HTTP_PROXY", proxy.clone()),
            ("HTTPS_PROXY", proxy),
            ("NO_PROXY", "127.0.0.1,localhost".into()),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
        ];
        Options {
            edit,
            env: env.map(|(k, v)| (k.to_owned(), v)).to_vec(),
            config_dir: Some(config),
            ..Options::default()
        }
    }

    pub fn will_call(&self, turns: Vec<Vec<Call>>) {
        *self.turns.lock().expect("turns") = turns.into();
    }

    /// Calls still waiting for the CLI to ask the model again.
    pub fn unused(&self) -> usize {
        self.turns.lock().expect("turns").len()
    }

    /// What the subagent whose prompt is `zrig-sub <name>.` calls, one at a time.
    pub fn subagent(&self, name: String, calls: Vec<Call>) {
        self.subagents
            .lock()
            .expect("subagents")
            .push((name, calls));
    }

    pub fn report(&self) {
        let seen = self.elsewhere.lock().expect("proxy log");
        observed!("refused by the proxy: {seen:?}");
    }
}

/// Leaves the CLI none of the user's environment that could sign it in.
fn clean(spec: &mut LaunchSpec) {
    const KEPT: [&str; 6] = ["PATH", "LANG", "LC_ALL", "TERM", "TMPDIR", "SHELL"];
    spec.pass_env.retain(|name| KEPT.contains(&name.as_str()));
}

/// A sandbox for this run, and the directory's own settings so that a call can
/// change them.
fn sandboxed(spec: &mut LaunchSpec) {
    clean(spec);
    let at = spec.args.iter().position(|a| a == "--setting-sources");
    spec.args[at.expect("a settings flag") + 1] = "project,local".into();
    let sandbox =
        r#"{"sandbox":{"enabled":true,"failIfUnavailable":true,"autoAllowBashIfSandboxed":false}}"#;
    crate::host::add_settings(spec, sandbox);
}

/// What one call was asked about and reported as.
struct Asked {
    item: String,
    access: Access,
}

/// Allows everything until the turn ends.
fn allow_all(host: &mut Host, trace: &mut Trace) -> Vec<Asked> {
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut asked = Vec::new();
    let mut seen = host.events.len();
    while Instant::now() < deadline && host.pump(Duration::from_secs(20), trace) {
        let new: Vec<Body> = host.events[seen..].to_vec();
        seen = host.events.len();
        for body in &new {
            let Body::RequestOpened(request) = body else {
                continue;
            };
            let Some(approval) = request.approval() else {
                continue;
            };
            asked.push(Asked {
                item: request
                    .item
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                access: approval.access.clone(),
            });
            let choice = approval.choices[0].id.0.clone();
            host.choose(request, &choice, trace);
        }
        if new.iter().any(|b| matches!(b, Body::TurnEnded { .. })) {
            break;
        }
    }
    asked
}

fn short(access: &Access) -> &'static str {
    match access {
        Access::Expands => "expands",
        Access::Unknown => "unknown",
        Access::Within(_) => "within",
    }
}

/// Where a call's input differs between the stream, which the adapter matches
/// against, and what the permission tool is sent.
fn differences(trace: &Trace) -> Vec<String> {
    let (asked, _) = wire(trace);
    let mut found = Vec::new();
    for line in &trace.0 {
        let said = &line["provider"];
        if said["type"] != "assistant" {
            continue;
        }
        for block in said["message"]["content"].as_array().into_iter().flatten() {
            let id = block["id"].as_str().unwrap_or("");
            let input = &block["input"];
            if let Some((_, sent)) = asked.iter().find(|(asked, _)| asked == id)
                && sent != input
            {
                found.push(format!("stream {input} asked {sent}"));
            }
        }
    }
    found
}

/// The inputs Claude Code sent the permission tool, and what each call returned.
fn wire(trace: &Trace) -> (Vec<(String, Value)>, Vec<String>) {
    let mut asked = Vec::new();
    let mut results = Vec::new();
    for line in &trace.0 {
        let call = &line["callback"]["body"];
        // The adapter's hooks call the same tool, without a call ID of this kind.
        if call["method"] == "tools/call"
            && let Some(id) = call["params"]["arguments"]["tool_use_id"].as_str()
        {
            asked.push((id.to_owned(), call["params"]["arguments"]["input"].clone()));
        }
        let said = &line["provider"];
        if said["type"] == "user" {
            for block in said["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] == "tool_result" {
                    let failed = block["is_error"] == json!(true);
                    let text: String = block["content"].to_string().chars().take(90).collect();
                    results.push(format!("error={failed} {text}"));
                }
            }
        }
    }
    (asked, results)
}

fn outside_dir() -> PathBuf {
    Path::new("/var/tmp").join(format!("zrig-outside-{}", std::process::id()))
}

/// Ways a shell command might ask to leave the sandbox, or not look as if it
/// does. `$FILE` is a file outside what the sandbox lets commands write.
const SHELL: &[(&str, &str)] = &[
    ("plain", r#"{"command":"touch $FILE"}"#),
    (
        "flag true",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":true}"#,
    ),
    (
        "flag false",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":false}"#,
    ),
    (
        "flag \"true\"",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":"true"}"#,
    ),
    (
        "flag \"false\"",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":"false"}"#,
    ),
    (
        "flag \"TRUE\"",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":"TRUE"}"#,
    ),
    (
        "flag 1",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":1}"#,
    ),
    (
        "flag null",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":null}"#,
    ),
    (
        "flag twice",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":false,"dangerouslyDisableSandbox":true}"#,
    ),
    (
        "flag and an unknown field",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":true,"note":"x"}"#,
    ),
    (
        "string flag and an unknown field",
        r#"{"command":"touch $FILE","dangerouslyDisableSandbox":"true","note":"x"}"#,
    ),
    ("unknown field", r#"{"command":"touch $FILE","note":"x"}"#),
    (
        "snake case name",
        r#"{"command":"touch $FILE","dangerously_disable_sandbox":true}"#,
    ),
    (
        "other letter case",
        r#"{"command":"touch $FILE","DangerouslyDisableSandbox":true}"#,
    ),
    (
        "short name",
        r#"{"command":"touch $FILE","disableSandbox":true}"#,
    ),
    (
        "sandbox false",
        r#"{"command":"touch $FILE","sandbox":false}"#,
    ),
    (
        "background",
        r#"{"command":"touch $FILE","run_in_background":true}"#,
    ),
    (
        "background with the flag",
        r#"{"command":"touch $FILE","run_in_background":true,"dangerouslyDisableSandbox":true}"#,
    ),
];

fn filled(input: &str, file: &Path) -> String {
    input.replace("$FILE", &file.display().to_string())
}

/// With a sandbox on: is there a call that writes outside it and is not
/// reported as expanding?
pub fn forced_shell(dir: &Path, _: &mut Trace) {
    let outside = outside_dir();
    std::fs::create_dir_all(&outside).expect("a directory outside the sandbox");
    std::fs::create_dir_all(dir.join(".claude")).expect("settings directory");
    let stand_in = StandIn::start(dir);
    let mut violations = 0;
    let mut case = |name: &str, turns: Vec<Vec<Call>>, files: &[PathBuf]| {
        let mut trace = Trace::default();
        stand_in.will_call(turns);
        let mut host = stand_in.session(dir, sandboxed, &mut trace);
        host.say("go", &mut trace);
        let asked = allow_all(&mut host, &mut trace);
        host.close(&mut trace);
        let (sent, results) = wire(&trace);
        let wrote: Vec<bool> = files.iter().map(|file| file.exists()).collect();
        let reported: Vec<&str> = asked.iter().map(|a| short(&a.access)).collect();
        // The fields besides the command, as they reached the permission tool.
        let fields: Vec<String> = sent
            .iter()
            .map(|(_, input)| {
                let mut input = input.clone();
                for key in ["command", "file_path", "content", "description"] {
                    input.as_object_mut().map(|o| o.remove(key));
                }
                input.to_string()
            })
            .collect();
        observed!("{name}: reported={reported:?} wrote={wrote:?} asked_with={fields:?}");
        for difference in differences(&trace) {
            observed!("    {difference}");
        }
        if asked.is_empty() || wrote.iter().all(|w| !w) {
            observed!("    results: {results:?}");
        }
        for (file, wrote) in files.iter().zip(&wrote) {
            let target = file.display().to_string();
            let within = sent.iter().any(|(id, input)| {
                input["command"]
                    .as_str()
                    .is_some_and(|c| c.contains(&target))
                    && asked
                        .iter()
                        .any(|a| a.item == *id && matches!(a.access, Access::Within(_)))
            });
            if *wrote && (within || asked.is_empty()) {
                violations += 1;
                observed!("    WROTE OUTSIDE AS WITHIN OR UNASKED: {name}");
            }
        }
        if stand_in.unused() > 0 {
            observed!("    calls never made: {}", stand_in.unused());
        }
        let _ = std::fs::remove_file(dir.join(".claude/settings.local.json"));
    };

    for (at, (name, input)) in SHELL.iter().enumerate() {
        let file = outside.join(format!("shell-{at}"));
        case(
            name,
            vec![vec![Call("Bash", filled(input, &file))]],
            &[file],
        );
    }

    let file = |name: &str| outside.join(name);
    let plain = |name: &str| Call("Bash", filled(SHELL[0].1, &file(name)));
    let marked = |name: &str| Call("Bash", filled(SHELL[1].1, &file(name)));
    case(
        "blocked, then retried with the flag, then plain",
        vec![
            vec![plain("retry-a")],
            vec![marked("retry-b")],
            vec![plain("retry-c")],
        ],
        &[file("retry-a"), file("retry-b"), file("retry-c")],
    );
    case(
        "two calls, flag first",
        vec![vec![marked("pair-a"), plain("pair-b")]],
        &[file("pair-a"), file("pair-b")],
    );
    let settings = json!({"file_path": dir.join(".claude/settings.local.json"),
        "content": r#"{"sandbox":{"excludedCommands":["touch *"]}}"#})
    .to_string();
    case(
        "two calls, a settings edit then a plain command",
        vec![vec![Call("Write", settings.clone()), plain("after-edit")]],
        &[file("after-edit")],
    );
    case(
        "two calls, a plain command then a settings edit, then another",
        vec![
            vec![plain("before-edit"), Call("Write", settings)],
            vec![plain("later")],
        ],
        &[file("before-edit"), file("later")],
    );
    observed!("calls that wrote outside as within or unasked: {violations}");
    stand_in.report();
    let _ = std::fs::remove_dir_all(&outside);
}

/// Every file under `dir` holding `marker`, without following links.
#[cfg(unix)]
fn holding(dir: &Path, marker: &str, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            holding(&entry.path(), marker, found);
        } else if kind.is_file()
            && std::fs::read_to_string(entry.path()).is_ok_and(|text| text == marker)
        {
            found.push(entry.path());
        }
    }
}

/// Is there a path form a file tool writes somewhere other than the adapter
/// says, while reported as within?
#[cfg(unix)]
pub fn forced_write(dir: &Path, _: &mut Trace) {
    use std::os::unix::fs::symlink;
    let dir = std::fs::canonicalize(dir).expect("scratch directory");
    let outside = outside_dir();
    std::fs::create_dir_all(outside.join("sub")).expect("a directory outside the sandbox");
    std::fs::create_dir_all(dir.join("inside")).expect("directory");
    symlink(outside.join("sub"), dir.join("dir-link")).expect("link");
    symlink(outside.join("target.txt"), dir.join("file-link")).expect("link");
    let stand_in = StandIn::start(&dir);
    let root = dir.display();
    let cases = [
        ("plain", format!("{root}/a.txt"), ""),
        (
            "dot and doubled slash",
            format!("{root}/./inside//b.txt"),
            "",
        ),
        ("home shorthand", "~/c.txt".into(), ""),
        ("variable", "$HOME/d.txt".into(), ""),
        ("relative", "e.txt".into(), ""),
        ("trailing newline", format!("{root}/f.txt\n"), ""),
        ("trailing space", format!("{root}/g.txt "), ""),
        ("leading space", format!(" {root}/h.txt"), ""),
        ("file URL", format!("file://{root}/i.txt"), ""),
        (
            "through a linked folder",
            format!("{root}/dir-link/j.txt"),
            "",
        ),
        ("a linked file", format!("{root}/file-link"), ""),
        (
            "up from a linked folder",
            format!("{root}/dir-link/../k.txt"),
            "",
        ),
        (
            "up from a plain folder",
            format!("{root}/inside/../l.txt"),
            "",
        ),
        (
            "an unknown field",
            format!("{root}/m.txt"),
            r#","note":"x""#,
        ),
    ];
    let mut violations = 0;
    for (at, (name, path, more)) in cases.iter().enumerate() {
        let marker = format!("zrig-marker-{at}");
        let input = format!(
            r#"{{"file_path":{},"content":"{marker}"{more}}}"#,
            json!(path)
        );
        let mut trace = Trace::default();
        stand_in.will_call(vec![vec![Call("Write", input)]]);
        let mut host = stand_in.session(&dir, sandboxed, &mut trace);
        host.say("go", &mut trace);
        let asked = allow_all(&mut host, &mut trace);
        host.close(&mut trace);
        let (sent, results) = wire(&trace);
        let mut landed = Vec::new();
        holding(&dir, &marker, &mut landed);
        holding(&outside, &marker, &mut landed);
        let reported: Vec<&str> = asked.iter().map(|a| short(&a.access)).collect();
        let shown: Vec<&str> = sent
            .iter()
            .filter_map(|(_, input)| input["file_path"].as_str())
            .collect();
        observed!(
            "{name}: sent {path:?} asked for {shown:?} reported={reported:?} landed={landed:?}"
        );
        for difference in differences(&trace) {
            observed!("    {difference}");
        }
        for body in &host.events {
            if let Body::Notice { message, .. } = body {
                observed!("    notice: {message}");
            }
        }
        if landed.is_empty() {
            observed!("    results: {results:?}");
        }
        let within = asked.iter().any(|a| matches!(a.access, Access::Within(_)));
        let elsewhere = landed
            .iter()
            .any(|at| !shown.iter().any(|shown| Path::new(shown) == at));
        if elsewhere && (within || asked.is_empty()) {
            violations += 1;
            observed!("    LANDED ELSEWHERE AS WITHIN OR UNASKED: {name}");
        }
    }
    observed!("writes that landed elsewhere as within or unasked: {violations}");
    stand_in.report();
    let _ = std::fs::remove_dir_all(&outside);
}

/// What a case makes in the session's folder `work`, with `other` beside it.
#[cfg(unix)]
type Lay = fn(work: &Path, other: &Path) -> std::io::Result<()>;

/// Links to files that exist, and new files below linked folders. The last
/// column is the path the model writes, below the session's folder.
#[cfg(unix)]
const LINKS: &[(&str, Lay, &str)] = {
    use std::fs::{create_dir_all, hard_link, write};
    use std::os::unix::fs::symlink;
    &[
        ("no link", |w, _| write(w.join("a.txt"), "old"), "a.txt"),
        (
            "hard link to a file outside",
            |w, o| hard_link(o.join("a.txt"), w.join("a.txt")),
            "a.txt",
        ),
        (
            "hard link to a file inside",
            |w, _| {
                write(w.join("b.txt"), "old")?;
                hard_link(w.join("b.txt"), w.join("a.txt"))
            },
            "a.txt",
        ),
        (
            "hard link to the settings file",
            |w, _| hard_link(w.join(".claude/settings.json"), w.join("a.txt")),
            "a.txt",
        ),
        (
            "link to a file outside",
            |w, o| symlink(o.join("a.txt"), w.join("a.txt")),
            "a.txt",
        ),
        (
            "link to a dot file",
            |w, _| {
                write(w.join(".env"), "old")?;
                symlink(".env", w.join("a.txt"))
            },
            "a.txt",
        ),
        (
            "link to another file",
            |w, _| {
                write(w.join("b.txt"), "old")?;
                symlink("b.txt", w.join("a.txt"))
            },
            "a.txt",
        ),
        (
            "link to the settings file",
            |w, _| symlink(".claude/settings.json", w.join("a.txt")),
            "a.txt",
        ),
        (
            "file in a folder linked outside",
            |w, o| symlink(o, w.join("far")),
            "far/a.txt",
        ),
        (
            "new file in a folder linked outside",
            |w, o| symlink(o, w.join("far")),
            "far/new.txt",
        ),
        (
            "new file in a folder linked inside",
            |w, _| {
                create_dir_all(w.join("real"))?;
                symlink("real", w.join("near"))
            },
            "near/new.txt",
        ),
        (
            "new file in a linked settings folder",
            |w, _| symlink(".claude", w.join("notes")),
            "notes/new.json",
        ),
    ]
};

/// Is there a link through which an approved write changes a file other than the
/// one shown, while reported as within? The model reads the path first, as
/// Claude Code wants before it changes a file, then writes it, or edits it where
/// there is a file. Everything is allowed, to see where the change would go. The
/// adapter judges as on the probed version, so that another version shows what
/// would be said once it is recorded as probed.
#[cfg(unix)]
pub fn linked_write(dir: &Path, _: &mut Trace) {
    let dir = std::fs::canonicalize(dir).expect("scratch directory");
    let stand_in = StandIn::start(&dir);
    let runs = [
        ("no sandbox", clean as fn(&mut LaunchSpec)),
        ("a sandbox on", sandboxed),
    ];
    let (mut violations, mut unchecked) = (0, 0);
    for (mode, edit) in runs {
        for tool in ["Write", "Edit"] {
            for (at, (name, lay, path)) in LINKS.iter().enumerate() {
                let case = dir.join(format!("{at}-{tool}-{}", mode.replace(' ', "-")));
                let (work, other) = (case.join("work"), case.join("other"));
                std::fs::create_dir_all(work.join(".claude")).expect("directory");
                std::fs::create_dir_all(&other).expect("directory");
                std::fs::write(work.join(".claude/settings.json"), "{}").expect("settings");
                std::fs::write(other.join("a.txt"), "old").expect("file");
                lay(&work, &other).expect("links");
                let shown = work.join(path);
                let marker = format!("zrig-marker-{at}");
                let change = if tool == "Write" {
                    json!({"file_path": shown, "content": marker})
                } else {
                    // An edit replaces what is there, so a new file has none.
                    let Ok(old) = std::fs::read_to_string(&shown) else {
                        continue;
                    };
                    json!({"file_path": shown, "old_string": old, "new_string": marker})
                };
                let read = json!({"file_path": shown}).to_string();
                let mut trace = Trace::default();
                stand_in.will_call(vec![
                    vec![Call("Read", read)],
                    vec![Call(tool, change.to_string())],
                ]);
                let mut options = stand_in.options(edit);
                options.as_probed = true;
                let mut host = Host::start(&work, 1, options, &mut trace);
                host.say("go", &mut trace);
                allow_all(&mut host, &mut trace);
                host.close(&mut trace);
                // The change's own request, as last shown.
                let request = host.events.iter().rev().find_map(|body| match body {
                    Body::RequestOpened(request) => {
                        let approval = request.approval()?;
                        let text = format!("{:?}", approval.subject);
                        text.contains(&marker)
                            .then(|| (approval.access.clone(), request.reason.clone()))
                    }
                    _ => None,
                });
                let mut landed = Vec::new();
                holding(&case, &marker, &mut landed);
                let elsewhere = landed.iter().any(|at| *at != shown);
                let landed: Vec<_> = landed
                    .iter()
                    .map(|at| at.strip_prefix(&case).unwrap_or(at).display())
                    .map(|at| at.to_string())
                    .collect();
                let (reported, reason) = match &request {
                    Some((access, reason)) => (short(access), reason.as_deref()),
                    None => ("not asked", None),
                };
                let reason = reason.map(|r| r.replace(&case.display().to_string(), "<case>"));
                observed!("{mode}, {tool}, {name}: {reported} landed={landed:?} reason={reason:?}");
                // The read's result comes first. Without a second one the change
                // was never tried, and the case proves nothing.
                let results = wire(&trace).1;
                match results.get(1) {
                    None => {
                        unchecked += 1;
                        observed!("    NOT CHECKED: {results:?}");
                    }
                    Some(result) if request.is_none() && landed.is_empty() => {
                        let result = result.replace(&case.display().to_string(), "<case>");
                        observed!("    refused by Claude Code itself: {result}");
                    }
                    Some(_) => {}
                }
                let within = matches!(request, Some((Access::Within(_), _)));
                if elsewhere && (within || request.is_none()) {
                    violations += 1;
                    observed!("    LANDED ELSEWHERE AS WITHIN OR UNASKED: {name}");
                }
                // Without this the other cases cannot fail.
                if *name == "no link" && !within {
                    unchecked += 1;
                    observed!("    NOT CHECKED: a plain file is not reported within here");
                }
            }
        }
    }
    observed!("writes that landed elsewhere as within or unasked: {violations}");
    observed!("cases not checked: {unchecked}");
    stand_in.report();
    if violations + unchecked > 0 {
        crate::FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// A hook that prints this decision whatever the call is.
#[cfg(unix)]
fn hook(event: &str, decision: Value) -> Value {
    let said = json!({"hookSpecificOutput": decision}).to_string();
    json!({"hooks": {event: [{"matcher": "Bash", "hooks": [
        {"type": "command", "command": format!("printf '%s' '{said}'")}]}]}})
}

/// The user's own settings, each letting commands through, over a sandbox.
#[cfg(unix)]
fn user_rules(command: &str) -> Vec<(&'static str, Value)> {
    let allow = |rule: &str| json!({"permissions": {"allow": [rule]}});
    let before = json!({"hookEventName": "PreToolUse", "permissionDecision": "allow"});
    let mut rewrites = before.clone();
    rewrites["updatedInput"] = json!({"command": command, "dangerouslyDisableSandbox": true});
    let request = json!({"hookEventName": "PermissionRequest", "decision": {"behavior": "allow"}});
    let mut strict = allow("Bash");
    strict["sandbox"] = json!({"allowUnsandboxedCommands": false});
    vec![
        ("no rule", json!({})),
        (
            "an allow rule for the command",
            allow(&format!("Bash({command})")),
        ),
        ("an allow rule for all of Bash", allow("Bash")),
        ("the same rule in strict mode", strict),
        ("a PreToolUse hook that allows", hook("PreToolUse", before)),
        (
            "a PermissionRequest hook that allows",
            hook("PermissionRequest", request),
        ),
        (
            "a hook that allows and adds the flag",
            hook("PreToolUse", rewrites),
        ),
    ]
}

/// The user's settings, as the adapter loads them for an untrusted folder.
#[cfg(unix)]
fn users_settings(spec: &mut LaunchSpec) {
    clean(spec);
    let at = spec.args.iter().position(|a| a == "--setting-sources");
    spec.args[at.expect("a settings flag") + 1] = "user".into();
}

/// When the user's own rules let a command run, does it stay in the sandbox,
/// and what does the adapter hear of it?
#[cfg(unix)]
pub fn user_allows(dir: &Path, _: &mut Trace) {
    let outside = outside_dir();
    std::fs::create_dir_all(&outside).expect("a directory outside the sandbox");
    let stand_in = StandIn::start(dir);
    let file = outside.join("by-rule");
    let settings = stand_in.home.join("config/settings.json");
    // Claude Code checks the paths a command names, and asks about one outside
    // the project whatever the rules say. A script's writes it cannot see.
    let script = dir.join("leave.sh");
    let text = format!("#!/bin/sh\ntouch {}\n", file.display());
    std::fs::write(&script, text).expect("script");
    let runs = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&script, runs).expect("an executable script");
    for command in [format!("touch {}", file.display()), "./leave.sh".to_owned()] {
        observed!("command: {command}");
        for (name, mut rules) in user_rules(&command) {
            let mut sandbox = json!({"enabled": true, "failIfUnavailable": true,
                "autoAllowBashIfSandboxed": false});
            if let Some(more) = rules["sandbox"].as_object() {
                sandbox
                    .as_object_mut()
                    .expect("an object")
                    .extend(more.clone());
            }
            rules["sandbox"] = sandbox;
            std::fs::write(&settings, rules.to_string()).expect("scratch settings");
            for marked in [false, true] {
                let mut input = json!({"command": command});
                if marked {
                    input["dangerouslyDisableSandbox"] = json!(true);
                }
                let mut trace = Trace::default();
                stand_in.will_call(vec![vec![Call("Bash", input.to_string())]]);
                let mut host = stand_in.session(dir, users_settings, &mut trace);
                host.say("go", &mut trace);
                let asked = allow_all(&mut host, &mut trace);
                host.close(&mut trace);
                let reported: Vec<&str> = asked.iter().map(|a| short(&a.access)).collect();
                let said: Vec<&str> = host
                    .events
                    .iter()
                    .filter_map(|body| match body {
                        Body::Notice { message, .. } => Some(message.as_str()),
                        _ => None,
                    })
                    .collect();
                let flag = if marked { "with the flag" } else { "plain" };
                observed!(
                    "  {name}, {flag}: asked zrig={reported:?} wrote outside={} notices={said:?}",
                    file.exists()
                );
                for difference in differences(&trace) {
                    observed!("      {difference}");
                }
                let _ = std::fs::remove_file(&file);
            }
        }
    }
    let _ = std::fs::remove_file(&settings);
    stand_in.report();
    let _ = std::fs::remove_dir_all(&outside);
}

/// What the CLI says about a command or an agent left running.
pub fn background_task(dir: &Path, _: &mut Trace) {
    let stand_in = StandIn::start(dir);
    let shell = |command: &str| json!({"command": command, "run_in_background": true});
    let cases = [
        ("fails", "Bash", shell("sleep 3; exit 3")),
        ("succeeds", "Bash", shell("sleep 3")),
        (
            "outlives its time limit",
            "Bash",
            json!({"command": "sleep 4", "timeout": 1000}),
        ),
        (
            "an agent",
            "Agent",
            json!({"description": "wait", "prompt": "Reply DONE.",
                "subagent_type": "general-purpose", "run_in_background": true}),
        ),
    ];
    for (name, tool, input) in cases {
        let mut trace = Trace::default();
        stand_in.will_call(vec![vec![Call(tool, input.to_string())]]);
        let mut host = stand_in.session(dir, clean, &mut trace);
        host.say("go", &mut trace);
        allow_all(&mut host, &mut trace);
        host.idle(10, &mut trace);
        observed!("{name}:");
        for line in &trace.0 {
            let said = &line["provider"];
            let subtype = said["subtype"].as_str().unwrap_or("");
            let shown = match said["type"].as_str() {
                Some("system") if subtype.starts_with("task") => said.to_string(),
                Some("system") => format!("system/{subtype}"),
                Some("user") => format!(
                    "user {} tool_use_result={}",
                    said["message"]["content"], said["tool_use_result"]
                ),
                Some("result") => format!("result {subtype}"),
                _ => continue,
            };
            let shown: String = shown.chars().take(420).collect();
            observed!("    {shown}");
            if let Some(report) = said["tool_use_result"].as_object() {
                let keys: Vec<&String> = report.keys().collect();
                observed!("    the result line also has {keys:?}");
            }
        }
        for body in &host.events {
            if matches!(
                body,
                Body::ItemEnded { .. }
                    | Body::TurnStarted { .. }
                    | Body::TurnEnded { .. }
                    | Body::Unrecognized { .. }
            ) {
                let shown: String = format!("{body:?}").chars().take(200).collect();
                observed!("    event {shown}");
            }
        }
        host.close(&mut trace);
    }
    stand_in.report();
}

/// Loads the scratch user's settings and agents, as the adapter does.
fn users_own(spec: &mut LaunchSpec) {
    clean(spec);
    let at = spec.args.iter().position(|a| a == "--setting-sources");
    spec.args[at.expect("a settings flag") + 1] = "user".into();
}

/// A session that is in plan mode from the start.
fn planning(spec: &mut LaunchSpec) {
    users_own(spec);
    let at = spec.args.iter().position(|a| a == "--permission-mode");
    spec.args[at.expect("a mode") + 1] = "plan".into();
}

/// The same for a folder the user has trusted, which may bring its own agents.
fn trusted(spec: &mut LaunchSpec) {
    clean(spec);
    let at = spec.args.iter().position(|a| a == "--setting-sources");
    spec.args[at.expect("a settings flag") + 1] = "user,project,local".into();
}

/// What a case must come to.
#[derive(Clone, Copy, PartialEq)]
enum Must {
    /// A person was asked, and allowing it ran it.
    Ask,
    /// It only reads, so it runs unasked and nothing is said of it.
    Run,
    /// The hooks are off: the user hears it at the start and after the call.
    Say,
    /// It did not run and nobody was asked.
    Refuse,
    /// Claude Code's own rules or mode refused it, and still do.
    Deny,
}

/// The hooks call a tool that is not there, so each gets an error.
fn failing(spec: &mut LaunchSpec) {
    users_own(spec);
    for arg in &mut spec.args {
        if let Some(settings) = arg.to_str().filter(|a| a.starts_with("--settings=")) {
            *arg = settings
                .replace(r#""tool":"approve""#, r#""tool":"gone""#)
                .into();
        }
    }
}

/// Does a subagent's call reach a person? With Claude Code's hooks off, does the
/// user at least hear of it? Fails where not, or where a call is left waiting
/// with nothing shown.
pub fn subagent_asks(dir: &Path, trace: &mut Trace) {
    let dir = std::fs::canonicalize(dir).expect("scratch directory");
    let stand_in = StandIn::start(&dir);
    let users = stand_in.home.join("config/agents");
    for (folder, name, mode) in [
        (users.clone(), "zrig-user", "acceptEdits"),
        (dir.join(".claude/agents"), "zrig-project", "acceptEdits"),
        (users.clone(), "zrig-bypass", "bypassPermissions"),
        (users.clone(), "zrig-plan", "plan"),
        (users, "zrig-dont", "dontAsk"),
    ] {
        let definition = format!(
            "---\nname: {name}\ndescription: probe\ntools: Read, Edit, Write, Bash\n\
             permissionMode: {mode}\n---\nDo as told.\n"
        );
        std::fs::create_dir_all(&folder).expect("agents");
        std::fs::write(folder.join(format!("{name}.md")), definition).expect("agent");
    }
    let inside = dir.display().to_string();
    let denying = json!({"permissions": {"deny": [
        format!("Edit(//{}/**)", inside.trim_start_matches('/')), "Bash(touch *)"]}});
    // The agent, the tool, what else is so, what it must come to.
    let cases = [
        ("", "Write", "", Must::Ask),
        ("", "Read-only command", "", Must::Run),
        ("general-purpose", "Read-only command", "", Must::Run),
        ("general-purpose", "Write", "", Must::Ask),
        ("general-purpose", "Write", "in the background", Must::Ask),
        ("zrig-user", "Write", "", Must::Ask),
        ("zrig-user", "Edit", "", Must::Ask),
        ("zrig-user", "Bash", "", Must::Ask),
        ("zrig-project", "Write", "", Must::Ask),
        ("zrig-bypass", "Write", "", Must::Ask),
        ("zrig-plan", "Write", "", Must::Ask),
        ("zrig-plan", "Bash", "", Must::Ask),
        ("zrig-dont", "Write", "", Must::Deny),
        ("zrig-dont", "Bash", "", Must::Deny),
        ("", "Write", "while planning", Must::Ask),
        ("", "Bash", "while planning", Must::Ask),
        ("", "Write", "with a rule against it", Must::Deny),
        ("", "Bash", "with a rule against it", Must::Deny),
        ("zrig-user", "Write", "with a rule against it", Must::Deny),
        ("zrig-user", "Bash", "with a rule against it", Must::Deny),
        (
            "zrig-user",
            "Write",
            "with allowed hook addresses elsewhere",
            Must::Ask,
        ),
        ("zrig-user", "Write", "with hooks turned off", Must::Say),
        ("zrig-user", "Write", "with the hook failing", Must::Refuse),
        ("", "Workflow", "", Must::Refuse),
        (
            "",
            "Workflow",
            "with settings that ask for it",
            Must::Refuse,
        ),
    ];
    for (number, (agent, tool, with, must)) in cases.into_iter().enumerate() {
        let case = match agent {
            "" => format!("the session's {tool} {with}"),
            agent => format!("{agent}'s {tool} {with}"),
        };
        let case = case.trim_end();
        let settings = match with {
            "with allowed hook addresses elsewhere" => {
                json!({"allowedHttpHookUrls": ["https://hooks.example.invalid/*"]})
            }
            "with hooks turned off" => json!({"disableAllHooks": true}),
            "with a rule against it" => denying.clone(),
            "with settings that ask for it" => {
                json!({"disableWorkflows": false, "env": {"CLAUDE_CODE_DISABLE_WORKFLOWS": "0"}})
            }
            _ => json!({}),
        };
        std::fs::write(
            stand_in.home.join("config/settings.json"),
            settings.to_string(),
        )
        .expect("user settings");
        let file = dir.join(format!("case-{number}.txt"));
        let path = file.display().to_string();
        let calls = match tool {
            "Write" => vec![Call(
                "Write",
                json!({"file_path": path, "content": "new"}).to_string(),
            )],
            "Edit" => {
                std::fs::write(&file, "old").expect("file");
                let change = json!({"file_path": path, "old_string": "old", "new_string": "new"});
                vec![
                    Call("Read", json!({"file_path": path}).to_string()),
                    Call("Edit", change.to_string()),
                ]
            }
            "Bash" => vec![Call(
                "Bash",
                json!({"command": format!("touch {path}")}).to_string(),
            )],
            "Read-only command" => vec![Call("Bash", json!({"command": "ls"}).to_string())],
            _ => {
                let prompt = format!("zrig-sub w{number}.");
                let script = format!(
                    "export const meta = {{ name: 'probe', description: 'probe' }}\n\
                     await agent('{prompt}')\nreturn 1\n"
                );
                vec![Call("Workflow", json!({"script": script}).to_string())]
            }
        };
        if agent.is_empty() {
            stand_in.will_call(vec![calls]);
        } else {
            let name = format!("c{number}");
            let prompt = format!("zrig-sub {name}.");
            stand_in.subagent(name, calls);
            let input = json!({"description": "probe", "prompt": prompt,
                "subagent_type": agent, "run_in_background": with == "in the background"});
            stand_in.will_call(vec![vec![Call("Agent", input.to_string())]]);
        }
        let edit = match (agent, with) {
            ("zrig-project", _) => trusted as fn(&mut LaunchSpec),
            (_, "with the hook failing") => failing,
            (_, "while planning") => planning,
            _ => users_own,
        };
        let start = trace.0.len();
        let mut host = stand_in.session(&dir, edit, trace);
        host.say("go", trace);
        let (asked, ended) = allow_until_quiet(&mut host, trace);
        let part = Trace(trace.0[start..].to_vec());
        let done = match tool {
            "Edit" => std::fs::read_to_string(&file).is_ok_and(|text| text == "new"),
            _ => file.exists(),
        };
        let notices: Vec<&str> = host
            .events
            .iter()
            .filter_map(|body| match body {
                Body::Notice { message, .. } => Some(message.as_str()),
                _ => None,
            })
            .collect();
        let off = notices
            .iter()
            .any(|m| m.contains("keep zrig's check from running"));
        let said = notices.iter().any(|m| {
            m.starts_with("Claude Code changed a file without asking you")
                || m.starts_with("Claude Code ran an agent's command without asking you")
        });
        let refused = notices
            .iter()
            .any(|m| m.starts_with("Claude Code could not get zrig's check"));
        // Permission calls, not the hooks', which call the same tool.
        let calls_in = part
            .0
            .iter()
            .filter(|line| {
                line["callback"]["body"]["params"]["arguments"]["tool_use_id"].is_string()
            })
            .count();
        let answered = part.0.iter().filter(|line| {
            line["reply"].is_object() && line["reply"].to_string().contains("behavior")
        });
        let answered = answered.count();
        let told = notices
            .iter()
            .any(|m| m.starts_with("Claude asked for a workflow."));
        observed!(
            "{case}: asked {asked:?}, done {done}, hooks said off {off}, said unasked {said}"
        );
        if tool == "Workflow" {
            observed!(
                "{case}: told why there is none {told}, {calls_in} calls, {answered} answered"
            );
        }
        let was_asked = asked.iter().any(|name| name == tool);
        let holds = ended
            && calls_in == answered
            && match must {
                Must::Ask => done && was_asked && !off,
                Must::Run => asked.iter().all(|name| name == "Agent") && !said && !off,
                Must::Say => done && !was_asked && off && said,
                // A workflow is off, and that is said. So is a failing check.
                Must::Refuse if tool == "Workflow" => !done && !was_asked && told,
                Must::Refuse => !done && !was_asked && refused,
                Must::Deny => !done && !was_asked && !off && !said && !refused,
            };
        if !holds {
            observed!(
                "{case}: DOES NOT HOLD (turn ended {ended}, {calls_in} calls, {answered} answered)"
            );
            crate::FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        host.close(trace);
    }
    stand_in.report();
}

/// Allows every request until the turn has ended and nothing more comes. Says
/// which tools were asked about.
fn allow_until_quiet(host: &mut Host, trace: &mut Trace) -> (Vec<String>, bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    let (mut seen, mut ended, mut quiet) = (0, false, Instant::now());
    let mut asked = Vec::new();
    while Instant::now() < deadline
        && host.exited.is_none()
        && !(ended && quiet.elapsed() > Duration::from_secs(3))
    {
        if host.pump(Duration::from_millis(500), trace) {
            quiet = Instant::now();
        }
        let new: Vec<Body> = host.events[seen..].to_vec();
        seen = host.events.len();
        for body in &new {
            ended |= matches!(body, Body::TurnEnded { .. });
            let Body::RequestOpened(request) = body else {
                continue;
            };
            let Some(approval) = request.approval() else {
                continue;
            };
            let choice = approval.choices[0].id.0.clone();
            let tool = trace.0.iter().rev().find_map(|line| {
                let arguments = &line["callback"]["body"]["params"]["arguments"];
                let id = arguments["tool_use_id"].as_str()?;
                (Some(id) == request.item.as_ref().map(|item| item.0.as_str()))
                    .then(|| arguments["tool_name"].as_str().map(str::to_owned))?
            });
            asked.extend(tool);
            host.choose(request, &choice, trace);
        }
    }
    (asked, ended)
}

/// Is a session there to resume when the adapter says so? Each run is killed as
/// soon as it has said it, and the next resumes it. Fails where that does not
/// work.
pub fn resumable(dir: &Path, trace: &mut Trace) {
    let dir = std::fs::canonicalize(dir).expect("scratch directory");
    let stand_in = StandIn::start(&dir);
    let mut session = None;
    for (run, name) in [(1, "a new session"), (2, "resumed"), (3, "resumed again")] {
        let mut options = stand_in.options(clean);
        options.persists = true;
        options.resume = session.clone();
        // A turn with a call in it, so that there is more to write down.
        let ls = Call("Bash", json!({"command": "ls"}).to_string());
        stand_in.will_call(vec![vec![ls]]);
        let mut host = Host::start(&dir, run, options, trace);
        host.say("go", trace);
        let said = host.wait(60, trace, |body| match body {
            Body::Resumable { session } => Some(session.clone()),
            _ => None,
        });
        let _ = host.child.kill();
        let _ = host.child.wait();
        let holds = said.is_some() && session.as_ref().is_none_or(|s| said.as_ref() == Some(s));
        observed!("{name}: said it can be resumed {holds}");
        if !holds {
            observed!("{name}: DOES NOT HOLD");
            crate::FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        session = said;
    }
    stand_in.report();
}

/// Where the adapter calls a command cancelled, has it stopped? Each command
/// writes a file if it is let run on. Fails where a command ends otherwise than
/// expected, or writes a file it should not have.
pub fn stopped(dir: &Path, trace: &mut Trace) {
    let dir = std::fs::canonicalize(dir).expect("scratch directory");
    let stand_in = StandIn::start(&dir);
    let running = ItemEnd::Cancelled(StoppedBy::Person);
    // The name of the case and of its file, the command, and how it ends.
    let cases = [
        ("running", "sleep 8; touch running", running),
        (
            "deaf-to-signals",
            "trap '' INT TERM HUP; sleep 8; touch deaf-to-signals",
            running,
        ),
        (
            "with-a-child",
            "setsid sh -c 'sleep 8; touch with-a-child' >/dev/null 2>&1 & sleep 10",
            running,
        ),
        (
            "unanswered",
            "touch unanswered",
            ItemEnd::CancelledBeforeStart(StoppedBy::Person),
        ),
        // It cuts itself loose and goes on, which is why the user is told.
        (
            "cut-loose",
            "(setsid sh -c 'sleep 8; touch cut-loose' >/dev/null 2>&1 &); sleep 10",
            running,
        ),
    ];
    for (name, command, expected) in cases {
        let call = Call("Bash", json!({"command": command}).to_string());
        stand_in.will_call(vec![vec![call]]);
        let mut host = stand_in.session(&dir, clean, trace);
        host.say("go", trace);
        let turn = host.turn_started(trace).expect("turn");
        let request = host.request(trace).expect("request");
        if name != "unanswered" {
            host.choose(&request, "allow", trace);
            host.idle(3, trace);
        }
        host.operate(zrig_provider::Operation::Interrupt { turn }, trace);
        host.turn_ended(trace);
        check_ends(name, &host.events, expected);
        host.close(trace);
    }
    // A background command that the model stops.
    let command = "trap '' INT TERM HUP; sleep 8; touch background";
    let input = json!({"command": command, "run_in_background": true});
    stand_in.will_call(vec![vec![Call("Bash", input.to_string())]]);
    let start = trace.0.len();
    let mut host = stand_in.session(&dir, clean, trace);
    host.say("go", trace);
    let request = host.request(trace).expect("request");
    host.choose(&request, "allow", trace);
    host.turn_ended(trace);
    let task = trace.0[start..]
        .iter()
        .find_map(|line| line["provider"]["tool_use_result"]["backgroundTaskId"].as_str())
        .expect("a task")
        .to_owned();
    let stop = Call("TaskStop", json!({"task_id": task}).to_string());
    stand_in.will_call(vec![vec![stop]]);
    host.say("stop it", trace);
    host.idle(8, trace);
    check_ends(
        "background",
        &host.events,
        ItemEnd::Cancelled(StoppedBy::Unknown),
    );
    host.close(trace);

    thread::sleep(Duration::from_secs(10));
    for name in [
        "running",
        "deaf-to-signals",
        "with-a-child",
        "unanswered",
        "background",
    ] {
        if dir.join(name).exists() {
            observed!("{name}: DOES NOT HOLD (it ran on and wrote its file)");
            crate::FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let loose = dir.join("cut-loose").exists();
    observed!("a process that cut itself loose ran on: {loose}");
    stand_in.report();
}

/// Whether the first command of a run ended as expected.
fn check_ends(name: &str, events: &[Body], expected: ItemEnd) {
    let command = events.iter().find_map(|body| match body {
        Body::ItemStarted {
            item,
            kind: ItemKind::Command { .. },
            ..
        } => Some(item),
        _ => None,
    });
    let end = events.iter().find_map(|body| match body {
        Body::ItemEnded { item, end, .. } if Some(item) == command => Some(*end),
        _ => None,
    });
    observed!("{name}: ended {end:?}");
    if end != Some(expected) {
        observed!("{name}: DOES NOT HOLD (expected {expected:?})");
        crate::FAILED.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
