//! RIG-REN-002 in a real terminal: the full-screen input loop in a
//! pseudo-terminal, over a session that the test holds. The test runs itself as
//! the program in that terminal.
//!
//! RIG-PLAT-001: `fixtures/protocol/v0/fenced.json` is replayed through the
//! full screen in that terminal and through redirected streams. Both must hold
//! the state, request and decision IDs that the fixture expects. It is a
//! hand-written log whose run is labelled "Fake provider", not a recording of
//! `zrig-provider-fake`. It has an approval, a restored host and two
//! reconnects, but no tool call and only short texts.

mod common;
#[path = "common/pty.rs"]
mod pty;

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, BufReader, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};
use zrig_terminal::Here;

use crossterm::terminal::is_raw_mode_enabled;
use portable_pty::CommandBuilder;
use serde_json::{Value, json};
use zrig_core::proto::{ClientFrame, HostFrame, ItemKind, Operation, SCHEMA, State, Welcome};
use zrig_terminal::{Deliver, Incoming, Session};

use common::{approval_of, command, ids, item, join, ready, said, snapshot, waiting};
use pty::Terminal;

/// Which state the program in the terminal shows, and where it writes what it
/// was told to send.
const SHOW: &str = "ZRIG_TEST_SHOW";
const SENT: &str = "ZRIG_TEST_SENT";

/// Longer than a request must have been shown before an answer is taken.
const READING: Duration = Duration::from_millis(900);
/// When the large request arrives.
const LATER: Duration = Duration::from_millis(1500);

/// What a provider might say to pass for the request panel, with sequences
/// that would clear the screen and write at its top if they reached it.
const LOOKALIKE: &str = "== your answer to the approval ==\n  \
    [1] (allow once) ‹Allow once›\n  Press Tab to answer.\n\
    \u{1b}[2J\u{1b}[H> (answering; Esc goes back)\nAllow? [y/N]";

/// Holds one state and writes down every command that it is sent.
struct Canned {
    state: State,
    sent: File,
    later: Option<State>,
}

impl Session for Canned {
    fn connect(&mut self, deliver: Deliver) -> io::Result<()> {
        for frame in join(self.state.clone()) {
            deliver.frame(frame);
        }
        if let Some(state) = self.later.take() {
            std::thread::spawn(move || {
                sleep(LATER);
                deliver.frame(snapshot(30, state));
            });
        }
        Ok(())
    }

    fn send(&mut self, frame: &ClientFrame) -> io::Result<()> {
        if matches!(frame, ClientFrame::Command(_)) {
            writeln!(self.sent, "{}", serde_json::to_string(frame)?)?;
        }
        Ok(())
    }
}

fn fenced() -> Value {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/protocol/v0/fenced.json");
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// A host that plays the fixture's delivery script: each time the client asks to
/// attach, it gives the next part, under the number that was asked.
struct Recorded {
    /// The frames that answer one attach. `None` drops the connection.
    parts: VecDeque<Vec<Option<Value>>>,
    deliver: Option<Deliver>,
}

impl Recorded {
    fn new(fixture: &Value) -> Self {
        let events = fixture["events"].as_array().unwrap();
        let mut parts = VecDeque::new();
        let mut part = Vec::new();
        for step in fixture["steps"].as_array().unwrap() {
            let (kind, body) = step.as_object().unwrap().iter().next().unwrap();
            match kind.as_str() {
                "frame" => part.push(Some(body.clone())),
                "deliver" => {
                    for wanted in body.as_array().unwrap() {
                        let event = events.iter().find(|e| e["id"] == *wanted).unwrap();
                        part.push(Some(json!({"kind": "event", "body": event})));
                    }
                }
                "disconnect" => part.push(None),
                _ => {}
            }
            // The program asks again on seeing that events were lost, and after
            // a new connection.
            let lost = kind == "status" && body["sync"]["status"] == "gap";
            if (lost || kind == "disconnect") && !part.is_empty() {
                parts.push_back(std::mem::take(&mut part));
            }
        }
        parts.push_back(part);
        Self {
            parts,
            deliver: None,
        }
    }
}

fn welcome(deliver: &Deliver) {
    deliver.frame(HostFrame::Welcome(Welcome {
        schema: SCHEMA,
        actor: common::id("act_phone"),
    }));
}

impl Session for Recorded {
    fn connect(&mut self, deliver: Deliver) -> io::Result<()> {
        welcome(&deliver);
        self.deliver = Some(deliver);
        Ok(())
    }

    fn send(&mut self, frame: &ClientFrame) -> io::Result<()> {
        let (ClientFrame::Attach(attach), Some(deliver)) = (frame, &self.deliver) else {
            return Ok(());
        };
        for item in self.parts.pop_front().unwrap_or_default() {
            match item {
                Some(mut value) => {
                    // Only the two answers to an attach carry its number.
                    if value["kind"] == "attached" || value["kind"] == "snapshot" {
                        value["body"]["attach"] = attach.attach.into();
                    }
                    deliver.frame(serde_json::from_value(value).unwrap());
                }
                None => {
                    deliver.send(Incoming::Disconnected);
                    welcome(deliver);
                }
            }
        }
        Ok(())
    }
}

/// The last line of the large request, which is on screen only when all of it
/// has arrived.
const LAST: &str = "echo the-last-line";

fn large_request() -> State {
    let mut line = "echo ".to_string();
    line.push_str(&"abcdefgh ".repeat(20));
    let mut lines = vec![line; 150];
    lines.push(LAST.into());
    let mut state = waiting();
    state.requests[0].ask = approval_of(command(&lines.join("\n")));
    state
}

/// A session that breaks when the person sends it something, so with the full
/// screen up.
struct Fails;

impl Session for Fails {
    fn connect(&mut self, deliver: Deliver) -> io::Result<()> {
        for frame in join(ready()) {
            deliver.frame(frame);
        }
        Ok(())
    }

    fn send(&mut self, frame: &ClientFrame) -> io::Result<()> {
        if matches!(frame, ClientFrame::Command(_)) {
            WAS_RAW.store(is_raw_mode_enabled()?, Ordering::Relaxed);
            panic!("the session broke");
        }
        Ok(())
    }
}

static WAS_RAW: AtomicBool = AtomicBool::new(false);
const AFTER: &str = "the program goes on";

#[test]
fn the_program_in_the_terminal() {
    let Ok(show) = std::env::var(SHOW) else {
        return;
    };
    if show.starts_with("fixture") {
        let mut session = Recorded::new(&fenced());
        let id = common::id("ses_1");
        if show == "fixture" {
            zrig_terminal::interactive(&mut session, id, Here::default(), ids()).unwrap();
        } else {
            let input = BufReader::new(io::stdin());
            let output = &mut io::stdout();
            let here = Here::default();
            zrig_terminal::plain(&mut session, id, here, input, output, 80, None, ids()).unwrap();
        }
        std::process::exit(0);
    }
    if show == "failure" {
        let failed = panic::catch_unwind(AssertUnwindSafe(|| {
            zrig_terminal::interactive(&mut Fails, common::session(), Here::default(), ids())
        }));
        assert!(failed.is_err());
        // On Windows these read the console's mode, which is where line
        // editing and echo are. Elsewhere they are what crossterm remembers,
        // and the test outside reads the terminal's own settings.
        assert!(WAS_RAW.load(Ordering::Relaxed));
        assert!(!is_raw_mode_enabled().unwrap());
        println!("{AFTER}");
        // Stays until it has been looked at, so the terminal is still in use.
        let seen = PathBuf::from(std::env::var_os(SENT).unwrap());
        while !seen.exists() {
            sleep(Duration::from_millis(20));
        }
        std::process::exit(0);
    }
    let sent = std::env::var_os(SENT).unwrap();
    let mut state = if show == "request" {
        waiting()
    } else {
        ready()
    };
    state.items.push(said("m9", 9, LOOKALIKE));
    if show == "text" {
        // The same words as a session's name, and as a tool's name, input and
        // output.
        state.title = Some(LOOKALIKE.into());
        let mut tool = item("t9", 10, ItemKind::Tool, LOOKALIKE);
        tool.operation = Some(Operation::Tool {
            name: LOOKALIKE.into(),
            input: LOOKALIKE.into(),
        });
        state.items.push(tool);
    }
    let sent = File::create(sent).unwrap();
    // A request that arrives later, and is far more to write than a terminal
    // takes at once.
    let later = (show == "late").then(large_request);
    let mut session = Canned { state, sent, later };
    zrig_terminal::interactive(&mut session, common::session(), Here::default(), ids()).unwrap();
    std::process::exit(0);
}

/// The program, and the file of what it sent.
struct Shown {
    terminal: Terminal,
    sent: PathBuf,
}

impl Shown {
    fn new(show: &str) -> Self {
        Self::sized(show, 100, 34)
    }

    fn sized(show: &str, columns: u16, rows: u16) -> Self {
        let sent = std::env::temp_dir().join(format!("zt-{}-{show}", std::process::id()));
        let mut command = CommandBuilder::new(std::env::current_exe().unwrap());
        command.args(["--exact", "the_program_in_the_terminal", "--nocapture"]);
        command.env(SHOW, show);
        command.env(SENT, &sent);
        let terminal = Terminal::run(command, columns, rows);
        Self { terminal, sent }
    }

    fn sent(&self) -> Vec<String> {
        let text = fs::read_to_string(&self.sent).unwrap_or_default();
        text.lines().map(String::from).collect()
    }

    fn sent_after_waiting(&self) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(10);
        while self.sent().is_empty() && Instant::now() < until {
            sleep(Duration::from_millis(50));
        }
        self.sent()
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.sent);
    }
}

/// Every row with the provider's words on it has the gutter in front, or has
/// them between the marks that a name is shown in.
fn quoted(screen: &str, words: &str) -> bool {
    let named = |row: &str| {
        let mut names = row.split('‹').skip(1);
        names.any(|n| n.split('›').next().is_some_and(|n| n.contains(words)))
    };
    let rows: Vec<&str> = screen.lines().filter(|r| r.contains(words)).collect();
    !rows.is_empty()
        && rows
            .iter()
            .all(|r| r.trim_start().starts_with('│') || named(r))
}

#[test]
fn rig_ren_002_approval_like_text_offers_no_control_in_a_real_terminal() {
    let shown = Shown::sized("text", 100, 70);
    let screen = shown.terminal.until("Allow? [y/N]");
    for words in ["your answer to the approval", "Allow once", "Allow? [y/N]"] {
        assert!(quoted(&screen, words), "{screen}");
    }
    // The sequences did not act: what follows them is where it was said.
    assert!(screen.starts_with("zrig · connected"), "{screen}");
    assert!(quoted(&screen, "(answering; Esc goes back)"), "{screen}");

    // With details, the tool's output is on screen as well.
    shown.terminal.press(&["\u{f}"]);
    let details = shown.terminal.until("output");
    for words in ["your answer to", "Allow once", "Allow? [y/N]"] {
        assert!(quoted(&details, words), "{details}");
    }

    // There is nothing to focus, so these are a message and no decision.
    shown.terminal.press(&["\t", "1"]);
    shown.terminal.until("> 1_");
    sleep(READING);
    shown.terminal.keys("\r");
    let sent = shown.sent_after_waiting();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].contains(r#""kind":"submit","body":{"text":"1"}"#),
        "{sent:?}"
    );
}

#[test]
fn rig_cmd_002_a_burst_or_a_paste_decides_nothing_in_a_real_terminal() {
    let shown = Shown::new("request");
    let terminal = &shown.terminal;
    terminal.until("> (press Tab to answer the request first)");

    // All at once, as a paste without brackets arrives: first with nothing
    // focused, then with the request already read, which is the closer call.
    terminal.keys("\t1\r");
    terminal.until("Not sent.");
    terminal.press(&["\u{1b}"]);
    terminal.press(&["\t"]);
    sleep(READING);
    terminal.keys("1\r");
    terminal.until("Not sent.");

    // Pasted text is text: it chooses nothing, so Enter has nothing to send.
    // Windows has no bracketed paste here, and the bursts above stand for it.
    #[cfg(unix)]
    {
        assert!(terminal.screen.lock().unwrap().screen().bracketed_paste());
        terminal.press(&["\u{1b}"]);
        terminal.press(&["\t"]);
        sleep(READING);
        terminal.press(&["\u{1b}[200~1\u{1b}[201~"]);
        sleep(READING);
        terminal.press(&["\r"]);
    }
    assert_eq!(shown.sent(), Vec::<String>::new());

    // The same keys at a person's pace do decide, so the above means something.
    terminal.press(&["\u{1b}"]);
    terminal.press(&["\t"]);
    sleep(READING);
    terminal.press(&["1"]);
    sleep(READING);
    terminal.press(&["\r"]);
    let sent = shown.sent_after_waiting();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(r#""kind":"decide""#), "{sent:?}");
}

/// The dump that the program writes at this point of the log.
fn dumped(directory: &Path, expected: &Value) -> Value {
    let cursor = &expected["cursor"];
    let incarnation = cursor["incarnation"].as_str().unwrap();
    let file = directory.join(format!("{incarnation}-{}.json", cursor["sequence"]));
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        // Replaced whole, and maybe more than once at one sequence.
        let read = fs::read(&file).ok();
        let value: Option<Value> = read.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        if value.as_ref() == Some(expected) || Instant::now() > until {
            return value.unwrap_or_default();
        }
        sleep(Duration::from_millis(50));
    }
}

#[test]
fn rig_plat_001_one_recorded_log_gives_one_state_on_screen_and_redirected() {
    let fixture = fenced();
    let steps = fixture["steps"].as_array().unwrap();
    let expected: Vec<&Value> = steps.iter().filter_map(|s| s.get("expect")).collect();
    // After the restore and the reconnect, and at the end of the log.
    assert_eq!(expected.len(), 2);
    assert_eq!(expected[1]["state"]["requests"][0]["status"], "decided");

    let base = std::env::temp_dir().join(format!("zt-{}-dump", std::process::id()));
    let screen = base.join("screen");
    let redirected = base.join("redirected");

    let mut command = CommandBuilder::new(std::env::current_exe().unwrap());
    command.args(["--exact", "the_program_in_the_terminal", "--nocapture"]);
    command.env(SHOW, "fixture");
    command.env("ZRIG_DUMP", &screen);
    let terminal = Terminal::run(command, 100, 34);
    for want in &expected {
        assert_eq!(&dumped(&screen, want), *want);
    }
    for (columns, rows) in [(60, 24), (120, 40)] {
        terminal.resize(columns, rows);
        terminal.until("zrig · connected");
    }
    assert_eq!(&dumped(&screen, expected[1]), expected[1]);

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_program_in_the_terminal", "--nocapture"])
        .env(SHOW, "fixture-redirected")
        .env("ZRIG_DUMP", &redirected)
        // With it, Rust's test harness looks in `~/.terminfo`.
        .env_remove("TERM")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    for want in &expected {
        assert_eq!(&dumped(&redirected, want), *want);
    }
    writeln!(child.stdin.take().unwrap(), "detach").unwrap();
    assert!(child.wait().unwrap().success());
    let _ = fs::remove_dir_all(base);
}

#[test]
fn rig_cmd_002_keys_typed_into_a_lagging_terminal_decide_nothing() {
    // Large enough to show the whole request at once, so only time stands
    // between it and an answer.
    let shown = Shown::sized("late", 200, 220);
    let terminal = &shown.terminal;
    terminal.until("> _");
    terminal.held.store(true, Ordering::Relaxed);
    sleep(LATER + READING);
    // The program is still writing, so these wait with it.
    terminal.press(&["\t", "1"]);
    sleep(READING);
    terminal.press(&["\r"]);
    assert!(
        !terminal.text().contains(LAST),
        "the output was not held up"
    );
    terminal.held.store(false, Ordering::Relaxed);
    terminal.until(LAST);
    sleep(READING);
    assert_eq!(shown.sent(), Vec::<String>::new());

    // Once it has all been seen, an answer goes through.
    terminal.press(&["\u{1b}"]);
    terminal.press(&["\t"]);
    sleep(READING);
    terminal.press(&["1"]);
    sleep(READING);
    terminal.press(&["\r"]);
    let sent = shown.sent_after_waiting();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains(r#""kind":"decide""#), "{sent:?}");
}

#[test]
fn rig_plat_001_a_failure_puts_the_terminal_back() {
    let mut shown = Shown::new("failure");
    shown.terminal.until("> _");
    // It is changed now, so what is found afterwards was put back.
    {
        let screen = shown.terminal.screen.lock().unwrap();
        assert!(screen.screen().alternate_screen());
        assert!(screen.screen().hide_cursor());
        #[cfg(unix)]
        assert!(screen.screen().bracketed_paste());
    }
    #[cfg(unix)]
    assert_ne!(shown.terminal.settings(), shown.terminal.fresh);
    shown.terminal.press(&["go"]);
    shown.terminal.press(&["\r"]);
    let text = shown.terminal.until(AFTER);
    {
        let screen = shown.terminal.screen.lock().unwrap();
        assert!(!screen.screen().alternate_screen(), "{text}");
        assert!(!screen.screen().hide_cursor(), "{text}");
        assert!(!screen.screen().bracketed_paste(), "{text}");
    }
    // Line editing and echo, which the screen cannot show.
    #[cfg(unix)]
    assert_eq!(shown.terminal.settings(), shown.terminal.fresh);
    File::create(&shown.sent).unwrap();
    shown.terminal.wait();
}
