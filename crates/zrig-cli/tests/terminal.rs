//! RIG-PLAT-001, RIG-SES-002 and RIG-CMD-002 in a real terminal: a
//! pseudo-terminal on Linux and macOS, ConPTY on Windows. The built command
//! runs full screen against the real session host and the scripted provider.

// The pseudo-terminal that the view's own tests use.
#[path = "../../zrig-terminal/tests/common/pty.rs"]
mod pty;

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use portable_pty::CommandBuilder;
use pty::{CTRL_Q, Terminal};

/// Longer than a request must have been shown before an answer is taken.
const READING: Duration = Duration::from_millis(900);

const TAB: &str = "\t";
const ENTER: &str = "\r";
const CTRL_O: &str = "\u{f}";

/// A home of its own, whose host is stopped when the test ends.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        // Short, because the path of a Unix socket is limited.
        let base = if cfg!(unix) {
            PathBuf::from("/tmp")
        } else {
            std::env::temp_dir()
        };
        let path = base.join(format!("zp-{}-{name}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn stop(&self) {
        let _ = Command::new(env!("CARGO_BIN_EXE_zrig"))
            .args(["demo", "stop"])
            .env("XDG_STATE_HOME", &self.0)
            .env("LOCALAPPDATA", &self.0)
            .output();
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        self.stop();
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn zrig_command(home: &Home, mut command: CommandBuilder) -> CommandBuilder {
    command.env("ZRIG_TEST_PACE_MS", "1000");
    command.env("XDG_STATE_HOME", &home.0);
    command.env("LOCALAPPDATA", &home.0);
    command.cwd(&home.0);
    command
}

fn zrig(home: &Home, columns: u16, rows: u16) -> Terminal {
    let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_zrig"));
    command.arg("demo");
    Terminal::run(zrig_command(home, command), columns, rows)
}

/// Ctrl-Q, after which the screen and cursor are as they were.
fn leave(terminal: &mut Terminal) {
    leave_with(terminal, "the session goes on");
}

fn leave_with(terminal: &mut Terminal, words: &str) {
    terminal.keys(CTRL_Q);
    terminal.wait();
    terminal.until(words);
    let screen = terminal.screen.lock().unwrap();
    assert!(!screen.screen().alternate_screen());
    assert!(!screen.screen().hide_cursor());
}

/// The ID that the details view shows after the revision.
fn request_id(screen: &str) -> String {
    let after = screen.split_once("rev 1 ‹").expect("an ID is shown").1;
    after.split_once('›').expect("it is closed").0.to_string()
}

#[test]
fn a_session_is_answered_across_a_resize_and_a_reconnect() {
    let home = Home::new("resize");
    let mut first = zrig(&home, 100, 34);
    first.until("> _");
    first.press(&["run the tests", ENTER]);
    first.until("make test");
    leave(&mut first);

    let mut again = zrig(&home, 100, 34);
    again.until("== your answer to the approval ==");
    for missed in ["The tests are running.", "Half of them are done."] {
        assert_eq!(again.text().matches(missed).count(), 1, "{}", again.text());
    }
    again.press(&[CTRL_O]);
    let id = request_id(&again.until("rev 1 ‹"));

    again.press(&[TAB, "1"]);
    again.resize(60, 30);
    // The same request and the same choice, laid out again.
    assert_eq!(request_id(&again.until("> (answering")), id);
    again.resize(100, 34);
    sleep(READING);
    again.press(&[ENTER]);
    let done = again.until("That was the last step.");
    assert!(done.contains("answered by you:"), "{done}");
    leave(&mut again);
}

#[test]
fn keys_that_arrive_before_the_request_can_be_read_decide_nothing() {
    let home = Home::new("early");
    let mut terminal = zrig(&home, 100, 34);
    terminal.until("> _");
    terminal.press(&["run the tests", ENTER]);
    terminal.until("== your answer to the approval ==");
    // All at once, as soon as it is there.
    terminal.keys(&format!("{TAB}1{ENTER}"));
    let refused = terminal.until("Not sent.");
    assert!(!refused.contains("answered by"), "{refused}");
    assert!(refused.contains("waiting for an answer"), "{refused}");
    leave(&mut terminal);
}

#[test]
fn a_stopped_host_is_shown_and_found_again() {
    let home = Home::new("lost");
    let mut terminal = zrig(&home, 100, 34);
    terminal.until("> _");
    home.stop();
    terminal.until("CLOSED: the host is stopping.");
    // Another zrig starts the host again, and the first one finds it.
    let mut other = zrig(&home, 100, 34);
    other.until("> _");
    terminal.until("zrig · connected");
    leave(&mut other);
    home.stop();
    terminal.until("CLOSED");
    leave_with(&mut terminal, "the host of this session has ended");
}

/// Follows the step the view names when there is no provider, and sends again.
#[cfg(target_os = "linux")]
fn start_over(home: &Home, mut terminal: Terminal) {
    terminal.until("leave, then run `zrig demo` again.");
    leave(&mut terminal);
    let mut again = zrig(home, 100, 34);
    again.until("> _");
    again.press(&["run the tests", ENTER]);
    again.until("make test");
    leave(&mut again);
}

/// RIG-LIFE-001: the provider ends by itself before there is any turn, and the host goes
/// on without one. Starting `zrig` again is enough to get another.
#[test]
fn a_provider_that_exits_at_once_can_be_started_over() {
    let home = Home::new("exits");
    // The provider cannot open its record where a directory is, and exits.
    let record = home.0.join("zrig").join("scripted.provider.txt");
    fs::create_dir_all(&record).unwrap();
    let mut terminal = zrig(&home, 100, 34);
    terminal.until("The provider exited with code 1.");
    terminal.press(&["hello", ENTER]);
    terminal.until("Not sent");
    terminal.until("leave, then run `zrig demo` again.");
    // Whatever stopped it is put right. The first view stays, and shows the new run too.
    fs::remove_dir(&record).unwrap();
    let mut again = zrig(&home, 100, 34);
    again.until("> _");
    again.press(&["run the tests", ENTER]);
    again.until("make test");
    terminal.until("make test");
    leave(&mut again);
    leave(&mut terminal);

    // The run is live now, so one more `zrig` starts nothing.
    let mut third = zrig(&home, 100, 34);
    third.until("make test");
    leave(&mut third);
    let started = fs::read_to_string(&record).unwrap();
    let starts = started.lines().filter(|l| l.starts_with("started"));
    assert_eq!(starts.count(), 1, "{started}");
}

/// RIG-LIFE-001: the provider is killed in the middle of a turn. Only Linux says
/// which process it is without a tool that may be missing.
#[cfg(target_os = "linux")]
#[test]
fn a_provider_that_is_killed_in_a_turn_can_be_started_over() {
    let home = Home::new("killed");
    let terminal = zrig(&home, 100, 34);
    terminal.until("> _");
    terminal.press(&["run the tests", ENTER]);
    terminal.until("make test");
    // The one process that was started to write this test's record.
    let record = home.0.join("zrig").join("scripted.provider.txt");
    let its_own = |entry: fs::DirEntry| {
        let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
        let line = fs::read(entry.path().join("cmdline")).ok()?;
        let mut words = line.split(|&b| b == 0);
        words.nth(1).filter(|w| *w == b"--play-the-provider")?;
        (words.next()? == record.as_os_str().as_encoded_bytes()).then_some(pid)
    };
    let found: Vec<u32> = fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| its_own(entry.ok()?))
        .collect();
    let [pid] = found[..] else {
        panic!("one provider: {found:?}");
    };
    // The shell's own `kill`: these tests start no other program.
    let killed = Command::new("sh")
        .args(["-c", &format!("kill -KILL {pid}")])
        .status();
    assert!(killed.unwrap().success());
    let screen = terminal.until("The turn was lost");
    assert!(!screen.contains("send your message again"), "{screen}");
    start_over(&home, terminal);
}

/// Line editing and echo are on again, which the screen cannot show.
#[cfg(unix)]
#[test]
fn leaving_puts_the_line_settings_back() {
    let home = Home::new("tty");
    let mut shell = CommandBuilder::new("sh");
    // The shell stays, so that the terminal is still in use when it is read.
    let stay = "\"$0\" demo && echo left && read line";
    shell.args(["-c", stay, env!("CARGO_BIN_EXE_zrig")]);
    let mut terminal = Terminal::run(zrig_command(&home, shell), 200, 50);
    terminal.until("> _");
    assert_ne!(terminal.settings(), terminal.fresh);
    terminal.keys(CTRL_Q);
    terminal.until("left");
    assert_eq!(terminal.settings(), terminal.fresh);
    terminal.keys("\r");
    terminal.wait();
}
