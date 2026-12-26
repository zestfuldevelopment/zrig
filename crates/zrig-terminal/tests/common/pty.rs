//! A program in a real pseudo-terminal (ConPTY on Windows), with its screen
//! read by a terminal emulator. Shared with the tests of `zrig-cli`.

// Each test program uses its own part of this.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

/// The scripted turn takes several seconds, and a shared runner adds to that.
const PATIENCE: Duration = Duration::from_secs(40);
pub const CTRL_Q: &str = "\u{11}";

fn cells(count: u16) -> NonZeroU16 {
    NonZeroU16::new(count).expect("a terminal has rows and columns")
}

/// A terminal with one program in it, and what its screen shows.
pub struct Terminal {
    master: Box<dyn MasterPty + Send>,
    keys: Arc<Mutex<Box<dyn Write + Send>>>,
    pub screen: Arc<Mutex<vt100::Parser>>,
    child: Box<dyn Child + Send + Sync>,
    /// While true, no more output is taken, as by a terminal that lags.
    pub held: Arc<AtomicBool>,
    /// [`Self::settings`] before any program was in the terminal.
    #[cfg(unix)]
    pub fresh: String,
}

/// The terminal's own settings: line editing, echo and the rest, which the
/// screen cannot show. They are read from outside, so no program is needed.
#[cfg(unix)]
fn settings(master: &(dyn MasterPty + Send)) -> String {
    let it = master.get_termios().expect("a terminal has settings");
    format!(
        "{:?} {:?} {:?} {:?}",
        it.input_flags, it.output_flags, it.control_flags, it.local_flags
    )
}

impl Terminal {
    pub fn run(command: CommandBuilder, columns: u16, rows: u16) -> Self {
        let size = PtySize {
            rows,
            cols: columns,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pty = native_pty_system().openpty(size).unwrap();
        let mut command = command;
        command.env("TERM", "xterm-256color");
        // Nothing here is to touch the person's home folder. With `TERM` set,
        // Rust's test harness looks for the terminal's description in
        // `~/.terminfo` unless this names a place. And a program is started in
        // the home folder unless it is given a directory.
        command.env(
            "TERMINFO_DIRS",
            "/etc/terminfo:/lib/terminfo:/usr/share/terminfo",
        );
        if command.get_cwd().is_none() {
            command.cwd(env!("CARGO_TARGET_TMPDIR"));
        }
        #[cfg(unix)]
        let fresh = settings(&*pty.master);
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
        let held = Arc::new(AtomicBool::new(false));
        let hold = held.clone();
        std::thread::spawn(move || {
            let mut bytes = [0; 4096];
            while let Ok(read @ 1..) = output.read(&mut bytes) {
                // ConPTY asks where the cursor is, and waits for the answer.
                if bytes[..read].windows(4).any(|w| w == b"\x1b[6n") {
                    let _ = answer.lock().unwrap().write_all(b"\x1b[1;1R");
                }
                seen.lock().unwrap().process(&bytes[..read]);
                while hold.load(Ordering::Relaxed) {
                    sleep(Duration::from_millis(10));
                }
            }
        });
        Self {
            master: pty.master,
            keys,
            screen,
            child,
            held,
            #[cfg(unix)]
            fresh,
        }
    }

    #[cfg(unix)]
    pub fn settings(&self) -> String {
        settings(&*self.master)
    }

    pub fn text(&self) -> String {
        self.screen.lock().unwrap().screen().contents()
    }

    pub fn until(&self, needle: &str) -> String {
        let until = Instant::now() + PATIENCE;
        loop {
            // `zrig` breaks a long sentence between words and sets the rest in by six
            // spaces. Read it as the one sentence that it is.
            let text = self.text().replace("\n      ", " ");
            if text.contains(needle) {
                return text;
            }
            assert!(Instant::now() < until, "{needle:?} never shown:\n{text}");
            sleep(Duration::from_millis(50));
        }
    }

    pub fn keys(&self, keys: &str) {
        let mut to = self.keys.lock().unwrap();
        to.write_all(keys.as_bytes()).unwrap();
        to.flush().unwrap();
    }

    /// One key at a time, each given time to be seen on screen.
    pub fn press(&self, keys: &[&str]) {
        for key in keys {
            self.keys(key);
            sleep(Duration::from_millis(300));
        }
    }

    pub fn resize(&self, columns: u16, rows: u16) {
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

    pub fn wait(&mut self) {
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
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}
