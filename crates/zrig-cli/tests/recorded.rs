//! RIG-PLAT-001: a log recorded on this host, in this test, by the real session
//! host and the scripted provider in a process of its own. It has a tool call,
//! an answer given on one of two views and an interrupt. The built command
//! replays it full screen in a real terminal and over redirected streams.

// The pseudo-terminal that the view's own tests use.
#[path = "../../zrig-terminal/tests/common/pty.rs"]
mod pty;

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use portable_pty::CommandBuilder;
use pty::{CTRL_Q, Terminal};
use serde_json::{Value, json};
use zrig_core::Replica;
use zrig_core::proto::{ActorId, Attached, Event, HostFrame, Next, SessionId};

/// Longer than a request must have been shown before an answer is taken.
const READING: Duration = Duration::from_millis(900);
/// The script's pace here, which the waits below are made for.
/// An interrupt has to arrive within one of these of the tool starting.
const PACE_MS: &str = "2000";
const PATIENCE: Duration = Duration::from_secs(40);

const TAB: &str = "\t";
const ENTER: &str = "\r";

/// A home of its own, whose host is stopped when the test ends.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        // Short, because the path of a Unix socket is limited.
        let base = if cfg!(unix) {
            PathBuf::from("/tmp")
        } else {
            std::env::temp_dir()
        };
        let path = base.join(format!("zr-{}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn zrig(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zrig"));
        command
            .args(args)
            .env("ZRIG_TEST_PACE_MS", PACE_MS)
            .env("XDG_STATE_HOME", &self.0)
            .env("LOCALAPPDATA", &self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        command
    }

    fn stop(&self) {
        let out = self.zrig(&["demo", "stop"]).output().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains("stopped"));
    }

    /// Where a view writes what it holds.
    fn dumps(&self, view: &str) -> PathBuf {
        self.0.join(view)
    }

    /// The full screen, in a terminal of its own.
    fn screen(&self, view: &str) -> Terminal {
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_zrig"));
        command.arg("demo");
        command.env("ZRIG_TEST_PACE_MS", PACE_MS);
        command.env("XDG_STATE_HOME", &self.0);
        command.env("LOCALAPPDATA", &self.0);
        command.env("ZRIG_DUMP", self.dumps(view));
        Terminal::run(command, 100, 34)
    }

    /// Redirected output.
    fn redirected(&self, view: &str) -> Redirected {
        let mut command = self.zrig(&["demo"]);
        command.env("ZRIG_DUMP", self.dumps(view));
        let mut child = command.spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let taken = seen.clone();
        // It is not read to its end: on Windows the host that it started holds
        // the pipe open.
        std::thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(read @ 1..) = output.read(&mut bytes) {
                taken.lock().unwrap().extend_from_slice(&bytes[..read]);
            }
        });
        Redirected { child, input, seen }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.zrig(&["demo", "stop"]).stdout(Stdio::null()).status();
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Redirected {
    child: Child,
    input: ChildStdin,
    seen: Arc<Mutex<Vec<u8>>>,
}

impl Redirected {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned()
    }

    fn until(&self, needle: &str) {
        let until = Instant::now() + PATIENCE;
        while !self.text().contains(needle) {
            assert!(
                Instant::now() < until,
                "{needle:?} never printed:\n{}",
                self.text()
            );
            sleep(Duration::from_millis(50));
        }
    }

    fn say(&mut self, line: &str) {
        writeln!(self.input, "{line}").unwrap();
    }

    fn detach(mut self) {
        self.say("detach");
        assert!(self.child.wait().unwrap().success());
    }
}

/// What a view held after the event at `sequence`.
fn held(directory: &Path, sequence: u64) -> Option<Value> {
    let ending = format!("-{sequence}.json");
    let file = fs::read_dir(directory).ok()?.find_map(|entry| {
        let path = entry.ok()?.path();
        path.to_str()?.ends_with(&ending).then_some(path)
    })?;
    serde_json::from_slice(&fs::read(file).ok()?).ok()
}

/// The last sequence that a view has written.
fn latest(directory: &Path) -> Option<(u64, Value)> {
    let sequences = fs::read_dir(directory).ok()?.filter_map(|entry| {
        let name = entry.ok()?.file_name().into_string().ok()?;
        let name = name.strip_suffix(".json")?;
        name.rsplit_once('-')?.1.parse::<u64>().ok()
    });
    let last = sequences.max()?;
    Some((last, held(directory, last)?))
}

/// The sequence at which every view holds what `ready` asks for.
fn all_hold(directories: &[PathBuf], ready: impl Fn(&Value) -> bool) -> u64 {
    let until = Instant::now() + PATIENCE;
    loop {
        let held: Vec<Option<(u64, Value)>> = directories.iter().map(|d| latest(d)).collect();
        if let Some(Some((first, _))) = held.first()
            && held
                .iter()
                .all(|h| h.as_ref().is_some_and(|(s, v)| s == first && ready(v)))
        {
            return *first;
        }
        assert!(Instant::now() < until, "the views never agreed: {held:#?}");
        sleep(Duration::from_millis(100));
    }
}

/// The host's own state after `sequence`, from the log on its disk.
fn hosts(events: &[Event], sequence: u64, session: &str, viewer: &str) -> Value {
    let session: SessionId = session.parse().unwrap();
    let viewer: ActorId = viewer.parse().unwrap();
    let mut replica = Replica::new(session.clone());
    let attach = replica.attach();
    replica.receive(HostFrame::Attached(Attached {
        session: session.clone(),
        attach: attach.attach,
        incarnation: events[0].cursor.incarnation.clone(),
        head: sequence,
        next: Next::Events,
    }));
    for event in events.iter().filter(|e| e.cursor.sequence <= sequence) {
        replica.receive(HostFrame::Event(event.clone()));
    }
    let mut state = serde_json::to_value(replica.checkpoint(&viewer)).unwrap();
    state["session"] = session.as_str().into();
    state["viewer"] = viewer.as_str().into();
    state
}

/// What a view held after `sequence`, and what the host held then.
fn both(events: &[Event], view: &Path, sequence: u64) -> (Value, Value) {
    let Some(held) = held(view, sequence) else {
        panic!("{view:?} holds nothing at {sequence}");
    };
    let viewer = held["viewer"].as_str().unwrap();
    let session = held["session"].as_str().unwrap();
    let hosts = hosts(events, sequence, session, viewer);
    (held, hosts)
}

/// The written rule for comparing this run with the shared fixture of the same
/// script, `scripted-run.json`: each ID that a run makes up is renamed by its
/// kind and the order in which it first appears in the log. They are the
/// session, the incarnation, the events (by sequence), commands, dispatches,
/// turns, items and requests. Nothing is left out, and nothing else is changed.
fn names(events: &[Event]) -> HashMap<String, String> {
    let mut names = HashMap::new();
    let mut counts = HashMap::new();
    for event in events {
        let event = serde_json::to_value(event).unwrap();
        let mut name = |id: &Value, name: String| {
            if let Some(id) = id.as_str() {
                names.entry(id.to_string()).or_insert(name);
            }
        };
        name(&event["session"], "ses_1".into());
        name(&event["cursor"]["incarnation"], "inc_1".into());
        name(&event["id"], format!("e{}", event["cursor"]["sequence"]));
        for (member, short) in [
            ("command", "cmd"),
            ("dispatch", "dsp"),
            ("turn", "trn"),
            ("item", "itm"),
            ("request", "req"),
        ] {
            if let Some(id) = event["body"][member].as_str()
                && !names.contains_key(id)
            {
                let count = counts.entry(short).or_insert(0);
                *count += 1;
                names.insert(id.to_string(), format!("{short}_{count}"));
            }
        }
    }
    names
}

fn renamed(names: &HashMap<String, String>, value: &mut Value) {
    match value {
        Value::String(text) => {
            if let Some(name) = names.get(text) {
                text.clone_from(name);
            }
        }
        Value::Array(all) => all.iter_mut().for_each(|v| renamed(names, v)),
        Value::Object(all) => all.values_mut().for_each(|v| renamed(names, v)),
        _ => {}
    }
}

const FIXTURE: &str = "../../fixtures/protocol/v0/scripted-run.json";

const ABOUT: &str = "One run of the scripted provider as the real host records it: a message, \
a tool call, an approval, a second message and an interrupt, after which the running command \
ends by itself. IDs are renamed by kind in the order in which they first appear; times and \
command digests are made up. crates/zrig-cli/tests/recorded.rs records such a run on each \
host, renames its IDs in the same way and compares what its views hold with the expectation \
here. It writes this file again when ZRIG_UPDATE_FIXTURE is set.";

/// Writes the shared fixture from this run: its log, and what a view held at
/// the end of it, with IDs renamed by the rule and times and command digests
/// made up.
fn write_fixture(events: &[Event], upto: u64, expect: &Value) {
    let mut names = names(events);
    let events: Vec<&Event> = events
        .iter()
        .filter(|e| e.cursor.sequence <= upto)
        .collect();
    // A request's digest is a hash of what it asks, and stays.
    let commands = events.iter().filter(|e| e.kind == "command.recorded");
    let digests = commands.filter_map(|e| {
        let event = serde_json::to_value(e).unwrap();
        event["body"]["digest"].as_str().map(str::to_string)
    });
    for (n, digest) in digests.enumerate() {
        names.insert(digest, format!("hmac-sha256:{:064}", n + 1));
    }
    let lines: Vec<String> = events
        .iter()
        .map(|event| {
            let mut line = serde_json::to_string(event).unwrap().replace(
                &format!("\"at\":{}", event.at),
                &format!("\"at\":{}", 1000 * event.cursor.sequence),
            );
            for (id, name) in &names {
                line = line.replace(&format!("\"{id}\""), &format!("\"{name}\""));
            }
            format!("    {line}")
        })
        .collect();
    let ids: Vec<String> = (1..=upto).map(|n| format!("e{n}")).collect();
    let steps = [
        json!({"attach": {"session": "ses_1", "attach": 1}}),
        json!({"frame": {"kind": "attached", "body": {
            "session": "ses_1", "attach": 1, "incarnation": "inc_1", "head": upto, "next": "events"
        }}}),
        json!({"deliver": ids}),
    ];
    let steps: String = steps.iter().map(|s| format!("    {s},\n")).collect();
    let expect = serde_json::to_string_pretty(&json!({"expect": expect})).unwrap();
    let text = format!(
        "{{\n  \"name\": \"scripted-run\",\n  \"requirements\": [\"RIG-PLAT-001\"],\n  \
         \"about\": {},\n  \"events\": [\n{}\n  ],\n  \"steps\": [\n{steps}    {}\n  ]\n}}\n",
        json!(ABOUT),
        lines.join(",\n"),
        expect.replace('\n', "\n    "),
    );
    fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE), text).unwrap();
}

/// What the shared fixture of this script expects at its end.
fn expected() -> Value {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);
    let fixture: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let steps = fixture["steps"].as_array().unwrap();
    steps.last().unwrap()["expect"].clone()
}

fn same_as_the_host(events: &[Event], view: &Path, sequence: u64) {
    let (held, hosts) = both(events, view, sequence);
    assert_eq!(held, hosts, "{view:?} at {sequence}");
}

#[test]
fn rig_plat_001_a_log_recorded_here_gives_one_state_in_both_views() {
    let home = Home::new();
    let views = [
        home.dumps("redirected"),
        home.dumps("screen"),
        home.dumps("redirected-later"),
        home.dumps("screen-later"),
    ];

    // Two views on one session. One asks, the other answers.
    let mut redirected = home.redirected("redirected");
    redirected.until("you can now: say");
    let screen = home.screen("screen");
    screen.until("> _");
    redirected.say("say run the tests");
    screen.until("== your answer to the approval ==");
    redirected.until("to answer: answer 1");
    screen.resize(60, 30);
    screen.until("== your answer to the approval ==");
    screen.resize(100, 34);
    sleep(READING);
    screen.press(&[TAB, "1"]);
    sleep(READING);
    screen.press(&[ENTER]);
    screen.until("That was the last step.");
    redirected.until("That was the last step.");

    // A second message, stopped while its command runs.
    // The turn has to be over before another message is taken.
    all_hold(&views[..2], |held| {
        held["state"]["turns"][0]["outcome"] == "completed"
    });
    redirected.say("say run them again");
    screen.until("tool [running]");
    redirected.say("interrupt");
    screen.until("Interrupt acknowledged");
    redirected.until("Interrupt acknowledged");
    // An interrupt ends the turn and not the command that runs, which ends by
    // itself. That is the last thing this script does.
    let interrupted = all_hold(&views[..2], |held| {
        let items = held["state"]["items"].as_array().unwrap();
        held["state"]["turns"][1]["outcome"] == "interrupted"
            && items.iter().all(|i| i.get("outcome").is_some())
    });

    // Both lose the host and find it again, on new connections. Two more views
    // join then, and get the log from its start.
    home.stop();
    redirected.until("CLOSED: the host is stopping");
    let later = home.redirected("redirected-later");
    let later_screen = home.screen("screen-later");
    let settled = all_hold(&views, |held| {
        let run = &held["state"]["run"];
        run["id"] == 2 && run["status"] == "ready" && held["sync"]["status"] == "live"
    });
    later.until("That was the last step.");
    later_screen.until("zrig · connected");

    screen.keys(CTRL_Q);
    later_screen.keys(CTRL_Q);
    redirected.detach();
    later.detach();
    home.stop();

    let mut disk = zrig_store::FsDisk::open(home.0.join("zrig").join("scripted")).unwrap();
    let events = zrig_host::host::stored_events(&mut disk).unwrap();
    assert_eq!(events[0].cursor.sequence, 1);

    // What the script leads to is what the Swift app and the core expect of it.
    let names = names(&events);
    let held_at_the_end = |view: &Path| {
        let mut held = held(view, interrupted).unwrap();
        renamed(&names, &mut held);
        held
    };
    if std::env::var_os("ZRIG_UPDATE_FIXTURE").is_some() {
        write_fixture(&events, interrupted, &held_at_the_end(&views[0]));
    }
    let expected = expected();
    for view in &views[..2] {
        assert_eq!(
            held_at_the_end(view),
            expected,
            "{view:?} differs from fixtures/protocol/v0/scripted-run.json. If the script, or \
             what the host records for it, has changed: write the file again with \
             `ZRIG_UPDATE_FIXTURE=1 cargo test -p zrig-cli --test recorded`, and its screen with \
             `ZRIG_UPDATE_GOLDEN=1 cargo test -p zrig-terminal --test golden`"
        );
    }

    // The views that were there throughout hold what the host holds, each time.
    for view in &views[..2] {
        for sequence in [interrupted, settled] {
            same_as_the_host(&events, view, sequence);
        }
    }
    // Those that joined afterwards went through the same states. On the way
    // they were behind, and offered nothing.
    for view in &views[2..] {
        same_as_the_host(&events, view, settled);
        let (held, hosts) = both(&events, view, interrupted);
        for member in ["session", "cursor", "state"] {
            assert_eq!(held[member], hosts[member], "{view:?}: {member}");
        }
        assert_eq!(held["actions"], json!([]), "{view:?}");
    }
}
