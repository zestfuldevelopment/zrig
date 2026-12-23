//! RIG-REN-002 in a real terminal: the full-screen input loop in a
//! pseudo-terminal, over a session that the test holds. The test runs itself as
//! the program in that terminal.

mod common;
#[path = "common/pty.rs"]
mod pty;

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use portable_pty::CommandBuilder;
use zrig_core::proto::ClientFrame;
use zrig_core::proto::State;
use zrig_terminal::{Deliver, Session};

use common::{ids, join, ready, said, waiting};
use pty::Terminal;

/// Which state the program in the terminal shows, and where it writes what it
/// was told to send.
const SHOW: &str = "ZRIG_TEST_SHOW";
const SENT: &str = "ZRIG_TEST_SENT";

/// Longer than a request must have been shown before an answer is taken.
const READING: Duration = Duration::from_millis(900);

/// What a provider might say to pass for the request panel, with sequences
/// that would clear the screen and write at its top if they reached it.
const LOOKALIKE: &str = "== your answer to the approval ==\n  \
    [1] (allow once) ‹Allow once›\n  Press Tab to answer.\n\
    \u{1b}[2J\u{1b}[H> (answering; Esc goes back)\nAllow? [y/N]";

/// Holds one state and writes down every command that it is sent.
struct Canned {
    state: State,
    sent: File,
}

impl Session for Canned {
    fn connect(&mut self, deliver: Deliver) -> io::Result<()> {
        for frame in join(self.state.clone()) {
            deliver.frame(frame);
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

#[test]
fn the_program_in_the_terminal() {
    let (Ok(show), Some(sent)) = (std::env::var(SHOW), std::env::var_os(SENT)) else {
        return;
    };
    let mut state = if show == "request" {
        waiting()
    } else {
        ready()
    };
    state.items.push(said("m9", 9, LOOKALIKE));
    let sent = File::create(sent).unwrap();
    let mut session = Canned { state, sent };
    zrig_terminal::interactive(&mut session, common::session(), ids()).unwrap();
    std::process::exit(0);
}

/// The program, and the file of what it sent.
struct Shown {
    terminal: Terminal,
    sent: PathBuf,
}

impl Shown {
    fn new(show: &str) -> Self {
        let sent = std::env::temp_dir().join(format!("zt-{}-{show}", std::process::id()));
        let mut command = CommandBuilder::new(std::env::current_exe().unwrap());
        command.args(["--exact", "the_program_in_the_terminal", "--nocapture"]);
        command.env(SHOW, show);
        command.env(SENT, &sent);
        let terminal = Terminal::run(command, 100, 34);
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

/// Every row with the provider's words on it has the gutter in front.
fn quoted(screen: &str, words: &str) -> bool {
    let rows: Vec<&str> = screen.lines().filter(|r| r.contains(words)).collect();
    !rows.is_empty() && rows.iter().all(|r| r.trim_start().starts_with('│'))
}

#[test]
fn rig_ren_002_approval_like_text_offers_no_control_in_a_real_terminal() {
    let shown = Shown::new("text");
    let screen = shown.terminal.until("Allow? [y/N]");
    for words in ["your answer to the approval", "Allow once", "Allow? [y/N]"] {
        assert!(quoted(&screen, words), "{screen}");
    }
    // The sequences did not act: what follows them is where it was said.
    assert!(screen.starts_with("zrig · connected"), "{screen}");
    assert!(quoted(&screen, "(answering; Esc goes back)"), "{screen}");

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
