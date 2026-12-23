//! RIG-PLAT-001, RIG-SES-002 and RIG-CMD-002 in a real terminal: a
//! pseudo-terminal on Linux and macOS, ConPTY on Windows. The built command
//! runs full screen against the real session host and the scripted provider.

use std::fs;
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

/// Longer than a request must have been shown before an answer is taken.
const READING: Duration = Duration::from_millis(900);
/// The scripted turn takes several seconds, and a shared runner adds to that.
const PATIENCE: Duration = Duration::from_secs(40);

const TAB: &str = "\t";
const ENTER: &str = "\r";
const CTRL_O: &str = "\u{f}";
const CTRL_Q: &str = "\u{11}";

/// What a view says when `zrig stop` ends its host. Windows has no signal for
/// a host to end cleanly on, so there the connection is just lost.
const STOPPED: &str = if cfg!(windows) {
    "DISCONNECTED"
} else {
    "CLOSED: the host is stopping."
};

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
            .arg("stop")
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

fn cells(count: u16) -> NonZeroU16 {
    NonZeroU16::new(count).expect("a terminal has rows and columns")
}

/// A terminal with one program in it, and what its screen shows.
struct Terminal {
    master: Box<dyn MasterPty + Send>,
    keys: Arc<Mutex<Box<dyn Write + Send>>>,
    screen: Arc<Mutex<vt100::Parser>>,
    child: Box<dyn Child + Send + Sync>,
}

impl Terminal {
    fn run(home: &Home, mut command: CommandBuilder, columns: u16, rows: u16) -> Self {
        let size = PtySize {
            rows,
            cols: columns,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pty = native_pty_system().openpty(size).unwrap();
        command.env("XDG_STATE_HOME", &home.0);
        command.env("LOCALAPPDATA", &home.0);
        command.env("TERM", "xterm-256color");
        command.cwd(&home.0);
        let child = pty.slave.spawn_command(command).unwrap();
        drop(pty.slave);
        let keys = Arc::new(Mutex::new(pty.master.take_writer().unwrap()));
        let screen = Arc::new(Mutex::new(vt100::Parser::new(
            cells(rows),
            cells(columns),
            0,
        )));
        let mut output = pty.master.try_clone_reader().unwrap();
        let (seen, answer) = (screen.clone(), keys.clone());
        std::thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(read @ 1..) = output.read(&mut bytes) {
                // ConPTY asks where the cursor is, and waits for the answer.
                if bytes[..read].windows(4).any(|w| w == b"\x1b[6n") {
                    let _ = answer.lock().unwrap().write_all(b"\x1b[1;1R");
                }
                seen.lock().unwrap().process(&bytes[..read]);
            }
        });
        Self {
            master: pty.master,
            keys,
            screen,
            child,
        }
    }

    fn zrig(home: &Home, columns: u16, rows: u16) -> Self {
        let command = CommandBuilder::new(env!("CARGO_BIN_EXE_zrig"));
        Self::run(home, command, columns, rows)
    }

    fn text(&self) -> String {
        self.screen.lock().unwrap().screen().contents()
    }

    fn until(&self, needle: &str) -> String {
        let until = Instant::now() + PATIENCE;
        loop {
            let text = self.text();
            if text.contains(needle) {
                return text;
            }
            assert!(Instant::now() < until, "{needle:?} never shown:\n{text}");
            sleep(Duration::from_millis(50));
        }
    }

    fn keys(&self, keys: &str) {
        let mut to = self.keys.lock().unwrap();
        to.write_all(keys.as_bytes()).unwrap();
        to.flush().unwrap();
    }

    /// One key at a time, each given time to be seen on screen.
    fn press(&self, keys: &[&str]) {
        for key in keys {
            self.keys(key);
            sleep(Duration::from_millis(300));
        }
    }

    fn resize(&self, columns: u16, rows: u16) {
        self.screen
            .lock()
            .unwrap()
            .screen_mut()
            .set_size(cells(rows), cells(columns));
        self.master
            .resize(PtySize {
                rows,
                cols: columns,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
    }

    fn wait(&mut self) {
        let until = Instant::now() + PATIENCE;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "{status:?}:\n{}", self.text());
                return;
            }
            assert!(Instant::now() < until, "did not end:\n{}", self.text());
            sleep(Duration::from_millis(50));
        }
    }

    /// Ctrl-Q, after which the screen and cursor are as they were.
    fn leave(&mut self) {
        self.keys(CTRL_Q);
        self.wait();
        self.until("the session goes on");
        let screen = self.screen.lock().unwrap();
        assert!(!screen.screen().alternate_screen());
        assert!(!screen.screen().hide_cursor());
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// The ID that the details view shows after the revision.
fn request_id(screen: &str) -> String {
    let after = screen.split_once("rev 1 ‹").expect("an ID is shown").1;
    after.split_once('›').expect("it is closed").0.to_string()
}

#[test]
fn a_session_is_answered_across_a_resize_and_a_reconnect() {
    let home = Home::new("resize");
    let mut first = Terminal::zrig(&home, 100, 34);
    first.until("> _");
    first.press(&["run the tests", ENTER]);
    first.until("make test");
    first.leave();

    let mut again = Terminal::zrig(&home, 100, 34);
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
    again.leave();
}

#[test]
fn keys_that_arrive_before_the_request_can_be_read_decide_nothing() {
    let home = Home::new("early");
    let mut terminal = Terminal::zrig(&home, 100, 34);
    terminal.until("> _");
    terminal.press(&["run the tests", ENTER]);
    terminal.until("== your answer to the approval ==");
    // All at once, as soon as it is there.
    terminal.keys(&format!("{TAB}1{ENTER}"));
    let refused = terminal.until("Not sent.");
    assert!(!refused.contains("answered by"), "{refused}");
    assert!(refused.contains("waiting for an answer"), "{refused}");
    terminal.leave();
}

#[test]
fn a_stopped_host_is_shown_and_found_again() {
    let home = Home::new("lost");
    let mut terminal = Terminal::zrig(&home, 100, 34);
    terminal.until("> _");
    home.stop();
    terminal.until(STOPPED);
    // Another zrig starts the host again, and the first one finds it.
    let mut other = Terminal::zrig(&home, 100, 34);
    other.until("> _");
    terminal.until("zrig · connected");
    other.leave();
    home.stop();
    terminal.until(STOPPED);
    terminal.leave();
}

/// Line editing and echo are on again, which the screen cannot show.
#[cfg(unix)]
#[test]
fn leaving_puts_the_line_settings_back() {
    let home = Home::new("tty");
    let mut shell = CommandBuilder::new("sh");
    shell.args(["-c", "\"$0\" && stty -a", env!("CARGO_BIN_EXE_zrig")]);
    let mut terminal = Terminal::run(&home, shell, 200, 50);
    terminal.until("> _");
    terminal.keys(CTRL_Q);
    terminal.wait();
    let settings = terminal.until("icanon");
    let off: Vec<&str> = settings
        .split_whitespace()
        .filter(|word| ["-icanon", "-echo", "-isig", "-opost"].contains(word))
        .collect();
    assert!(off.is_empty(), "{off:?}:\n{settings}");
}
