//! RIG-SES-003, RIG-AUTH-003, RIG-CFG-002: the commands for the sessions of folders. No
//! real provider takes part. The one that is named is this test program, which does not
//! know the arguments and ends at once. That is enough for a host and its views.

#[path = "../../zrig-terminal/tests/common/pty.rs"]
mod pty;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use portable_pty::CommandBuilder;
use pty::{CTRL_Q, Terminal};

/// A home folder of its own, whose hosts are stopped when the test ends.
struct Home(PathBuf);

struct Said {
    good: bool,
    out: String,
    err: String,
}

impl Said {
    /// It was refused, with all of these words and without any output.
    fn refused(&self, words: &[&str]) {
        assert!(!self.good, "{}", self.out);
        assert_eq!(self.out, "");
        for word in words {
            assert!(self.err.contains(word), "no {word:?} in: {}", self.err);
        }
    }

    fn says(&self, words: &str) {
        assert!(self.good, "{}", self.err);
        assert!(self.out.contains(words), "no {words:?} in: {}", self.out);
    }
}

fn program() -> String {
    let program = std::env::current_exe().unwrap();
    program.to_str().unwrap().to_owned()
}

/// Like `until`, for a sentence that can be broken between two rows.
fn until_words(terminal: &Terminal, words: &str) {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let shown = terminal.text();
        let shown: Vec<&str> = shown.split_whitespace().collect();
        let shown = shown.join(" ");
        if shown.contains(words) {
            return;
        }
        assert!(Instant::now() < until, "{words:?} never shown:\n{shown}");
        sleep(Duration::from_millis(50));
    }
}

impl Home {
    fn new(name: &str) -> Self {
        // Short, because the path of a Unix socket is limited.
        let base = if cfg!(unix) {
            PathBuf::from("/tmp")
        } else {
            std::env::temp_dir()
        };
        // Two tests can choose the same name, and may run at the same time.
        static HOMES: AtomicUsize = AtomicUsize::new(0);
        let home = HOMES.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!("zh-{}-{home}{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        fs::create_dir(path.join("empty")).unwrap();
        Self(path)
    }

    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.0.join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn variables(&self) -> [(&'static str, PathBuf); 6] {
        let path = ["empty", "empty2"].map(|name| self.0.join(name));
        [
            ("HOME", self.0.clone()),
            ("USERPROFILE", self.0.clone()),
            ("XDG_STATE_HOME", self.0.join("s")),
            ("LOCALAPPDATA", self.0.join("s")),
            ("ZRIG_TEST_PACE_MS", "10".into()),
            // No provider is installed here.
            ("PATH", std::env::join_paths(path).unwrap().into()),
        ]
    }

    /// In a script. There is no terminal to press Enter in.
    fn zrig(&self, folder: &Path, arguments: &[&str]) -> Said {
        match arguments {
            [first, ..] if !first.starts_with("--") => self.run(folder, arguments),
            _ => self.run(folder, &[&["--yes"], arguments].concat()),
        }
    }

    fn run(&self, folder: &Path, arguments: &[&str]) -> Said {
        // Files, because on Windows a host holds the pipes of the command that started it.
        // Of its own, because two commands may run at the same time.
        static RUNS: AtomicUsize = AtomicUsize::new(0);
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        let [out, err] = ["out", "err"].map(|name| self.0.join(format!("{name}{run}")));
        let mut child = Command::new(env!("CARGO_BIN_EXE_zrig"))
            .args(arguments)
            .current_dir(folder)
            .envs(self.variables())
            .stdin(Stdio::piped())
            .stdout(fs::File::create(&out).unwrap())
            .stderr(fs::File::create(&err).unwrap())
            .spawn()
            .unwrap();
        // A view leaves then. Other commands do not read it.
        let _ = child.stdin.take().unwrap().write_all(b"detach\n");
        let good = child.wait().unwrap().success();
        let [out, err] = [out, err].map(|path| fs::read_to_string(path).unwrap());
        Said { good, out, err }
    }

    fn start(&self, folder: &Path, more: &[&str]) -> Said {
        let program = program();
        let all = [&["--provider", "codex", "--program", &program], more].concat();
        let said = self.zrig(folder, &all);
        assert!(said.good, "{}", said.err);
        said
    }

    fn terminal(&self, folder: &Path, arguments: &[&str]) -> Terminal {
        self.terminal_of(200, folder, arguments)
    }

    fn terminal_of(&self, columns: u16, folder: &Path, arguments: &[&str]) -> Terminal {
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_zrig"));
        command.args(arguments);
        command.cwd(folder);
        for (name, value) in self.variables() {
            command.env(name, value);
        }
        Terminal::run(command, columns, 34)
    }

    /// Where the sessions are kept.
    fn kept(&self) -> Vec<PathBuf> {
        // One name at a time, so that it is written as zrig writes it.
        let folder = self.0.join("s").join("zrig").join("sessions");
        let all = fs::read_dir(folder);
        let all = all.into_iter().flatten().map(|entry| entry.unwrap().path());
        let mut all: Vec<PathBuf> = all.filter(|it| it.is_dir()).collect();
        all.sort();
        all
    }

    /// How often the session's log has this event of a run.
    fn runs(&self, session: &Path, event: &str) -> usize {
        let files = fs::read_dir(session).unwrap();
        let files = files.map(|file| file.unwrap().path());
        let logs = files.filter(|file| {
            let name = file.file_name().unwrap().to_string_lossy();
            name.starts_with("log-")
        });
        let logs = logs.map(|log| fs::read(log).unwrap());
        let logs = logs.map(|log| String::from_utf8_lossy(&log).matches(event).count());
        logs.sum()
    }

    /// Until this many runs have ended, and the host has said so to whoever asks.
    fn until_ended(&self, session: &Path, runs: usize) {
        let until = Instant::now() + Duration::from_secs(20);
        let said = format!("\"run\":{runs},\"how\"");
        let host = session.with_added_extension("host");
        while self.runs(session, "run.ended") < runs
            || !fs::read_to_string(&host).is_ok_and(|host| host.contains(&said))
        {
            assert!(Instant::now() < until, "run {runs} has not ended");
            sleep(Duration::from_millis(20));
        }
    }

    /// The lines of `zrig list`, in the order of the folders.
    fn list(&self) -> Vec<String> {
        let said = self.zrig(&self.0, &["list"]);
        assert!(said.good, "{}", said.err);
        said.out.lines().map(str::to_owned).collect()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // A renamed folder is found only from inside.
        for folder in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            if folder.path().is_dir() {
                self.zrig(&folder.path(), &["stop"]);
            }
        }
        for session in self.kept() {
            let about = fs::read(session.join("session.json")).unwrap_or_default();
            let Ok(about) = serde_json::from_slice::<serde_json::Value>(&about) else {
                continue;
            };
            if let Some(folder) = about["folder"].as_str() {
                self.zrig(&self.0, &["stop", folder]);
            }
        }
        // Before its files go: without them nobody could end it any more.
        let left = self.zrig(&self.0, &["list"]);
        let left = left.out.contains("running") || left.out.contains("unclear");
        let _ = fs::remove_dir_all(&self.0);
        if left && !std::thread::panicking() {
            panic!("a host of {} is left", self.0.display());
        }
    }
}

#[test]
fn without_a_session_nothing_is_started_and_both_ways_are_named() {
    let home = Home::new("none");
    let folder = home.folder("app");
    let words = ["~", "zrig --provider codex", "zrig demo"];
    home.zrig(&folder, &[]).refused(&words);
    home.zrig(&folder, &["--provider", "other"])
        .refused(&["no provider \"other\"", "codex"]);
    home.zrig(&folder, &["stop"]).refused(&["no session"]);
    home.zrig(&folder, &["phone"]).refused(&["no session"]);
    home.zrig(&folder, &["list"]).says("there are no sessions");
    assert_eq!(home.kept(), [""; 0].map(PathBuf::from));
}

/// ZRIG-56.
#[test]
fn rig_auth_003_a_missing_program_is_named_before_anything_is_made() {
    let home = Home::new("program");
    let folder = home.folder("app");
    let start = |program: &str| home.zrig(&folder, &["--provider", "codex", "--program", program]);
    home.zrig(&folder, &["--provider", "codex"])
        .refused(&["codex was not found", "--program <path>"]);
    fs::write(folder.join("codex"), "").unwrap();
    for wrong in ["codex", "./codex", ""] {
        start(wrong).refused(&["--program needs the whole path"]);
    }
    let gone = folder.join("gone");
    start(gone.to_str().unwrap()).refused(&["--program needs the whole path", "gone"]);
    start(folder.to_str().unwrap()).refused(&["--program needs the whole path"]);
    #[cfg(unix)]
    start(folder.join("codex").to_str().unwrap()).refused(&["not a program that you can start"]);
    assert_eq!(home.kept(), [""; 0].map(PathBuf::from));

    // The session keeps it.
    home.start(&folder, &[]);
    let about = || fs::read_to_string(home.kept()[0].join("session.json")).unwrap();
    let named = serde_json::to_string(&program()).unwrap();
    assert!(about().contains(&named), "{}", about());
    home.zrig(&folder, &["stop"]).says("stopped");
    let again = home.zrig(&folder, &[]);
    assert!(again.good);
    assert!(
        again.err.contains("Commands: zrig refuses them"),
        "{}",
        again.err
    );

    // Another one only while nothing runs.
    let other = home.0.join("another");
    fs::copy(program(), &other).unwrap();
    let other = other.to_str().unwrap();
    home.zrig(&folder, &["--program", other])
        .refused(&["zrig stop"]);
    assert!(about().contains(&named));
    home.zrig(&folder, &["stop"]).says("stopped");
    assert!(home.zrig(&folder, &["--program", other]).good);
    assert!(!about().contains(&named));

    // The session can still be read without it, and zrig says what is missing.
    home.zrig(&folder, &["stop"]).says("stopped");
    fs::remove_file(other).unwrap();
    let said = home.zrig(&folder, &[]);
    assert!(said.good, "{}", said.err);
    assert!(said.err.contains("another\" is not there"), "{}", said.err);
    assert!(said.err.contains("--program <path>"), "{}", said.err);
}

#[test]
fn rig_ses_003_every_folder_has_its_own_session_and_returns_to_it() {
    let home = Home::new("two");
    let folders = ["one/app", "two/app"].map(|name| home.folder(name));
    for folder in &folders {
        home.start(folder, &[]);
    }
    let kept = home.kept();
    assert_eq!(kept.len(), 2);
    let sep = std::path::MAIN_SEPARATOR;
    let line = |state: &str, name: &str| {
        format!("{state}  codex     ~{sep}{name}{sep}app   (session 1, just now)")
    };
    assert_eq!(
        home.list(),
        [line("running", "one"), line("running", "two")]
    );

    home.zrig(&folders[0], &["stop"]).says("stopped");
    assert_eq!(
        home.list(),
        [line("stopped", "one"), line("running", "two")]
    );
    let other = folders[1].to_str().unwrap();
    home.zrig(&folders[0], &["stop", other]).says("stopped");
    home.zrig(&folders[0], &["stop", other])
        .says("no host is running");
    assert_eq!(
        home.list(),
        [line("stopped", "one"), line("stopped", "two")]
    );

    for again in [&[][..], &["--provider", "codex"]] {
        assert!(home.zrig(&folders[0], again).good);
    }
    assert_eq!(home.kept(), kept);
    let inside = home.folder("one/app/src");
    home.zrig(&inside, &[])
        .refused(&["no session", "There is a session in ~"]);
    assert_eq!(home.kept(), kept);
}

#[test]
fn a_phone_is_let_in_only_when_somebody_asks_for_it() {
    let home = Home::new("phone");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    let file = home.kept()[0].join("phone.json");
    let port = || {
        let endpoint = fs::read(home.kept()[0].join("endpoint.json")).unwrap();
        let endpoint: serde_json::Value = serde_json::from_slice(&endpoint).unwrap();
        endpoint["loopback"].as_u64().or(endpoint["port"].as_u64())
    };
    assert!(!file.exists());
    assert_eq!(port(), None);
    home.zrig(&folder, &["phone"]).refused(&["zrig --phone"]);
    home.zrig(&folder, &["--phone"])
        .refused(&["zrig stop", "zrig --phone"]);
    home.zrig(&folder, &["stop"]).says("stopped");
    home.zrig(&folder, &["phone"])
        .refused(&["no host is running"]);
    assert!(home.zrig(&folder, &["--phone"]).good);
    home.zrig(&folder, &["phone"]).says(file.to_str().unwrap());
    // It is not kept for the next time.
    home.zrig(&folder, &["stop"]).says("stopped");
    assert!(home.zrig(&folder, &[]).good);
    assert!(!file.exists());
}

/// RIG-SES-003: every run names its folder, so that views can tell two sessions apart.
#[test]
fn rig_ses_003_every_run_names_its_folder_as_the_list_does() {
    let home = Home::new("log");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let renamed = home.0.join("größer app");
    fs::rename(&folder, &renamed).unwrap();
    home.zrig(&renamed, &["move", "../app"]).says("goes on in");
    assert!(home.zrig(&renamed, &[]).good);
    home.zrig(&renamed, &["stop"]).says("stopped");

    let mut log = String::new();
    for file in fs::read_dir(&home.kept()[0]).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if name.starts_with("log-") || name.starts_with("snapshot-") {
            log += &String::from_utf8_lossy(&fs::read(&path).unwrap());
        }
    }
    let slash = if cfg!(windows) { "\\\\" } else { "/" };
    for name in ["app", "größer app"] {
        let said = format!("\"directory\":\"~{slash}{name}\"");
        assert!(log.contains(&said), "{said}: {log}");
    }
}

#[test]
fn rig_ses_003_a_renamed_folder_goes_on_with_its_session() {
    let home = Home::new("move");
    let (old, new) = (home.folder("old"), home.0.join("new"));
    home.start(&old, &[]);
    let kept = home.kept();
    home.zrig(&home.folder("else"), &["move", old.to_str().unwrap()])
        .refused(&["still there"]);
    home.zrig(&old, &["stop"]).says("stopped");
    fs::rename(&old, &new).unwrap();
    assert!(home.list()[0].contains("the folder is gone"));
    home.zrig(&new, &[])
        .refused(&["no session", "zrig move <old folder>", "old"]);
    // Also by a path that starts here.
    home.zrig(&new, &["move", "../old"]).says("goes on in");
    assert!(home.zrig(&new, &[]).good);
    assert_eq!(home.kept(), kept);

    home.zrig(&new, &["stop"]).says("stopped");
    let taken = home.folder("taken");
    home.start(&taken, &[]);
    fs::rename(&new, &old).unwrap();
    home.zrig(&taken, &["move", new.to_str().unwrap()])
        .refused(&["a session of its own"]);
}

/// RIG-AUTH-003: what the provider may do is there to be read before the view covers it,
/// and before anything of the provider runs.
#[test]
fn the_folder_and_the_mode_are_read_before_the_provider_starts() {
    let home = Home::new("read");
    let folder = home.folder("app");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    let sep = std::path::MAIN_SEPARATOR;
    let place = format!("start Codex in ~{sep}app?");
    let runs = || home.list()[0].starts_with("running");

    let mut terminal = home.terminal(&folder, &arguments);
    let shown = terminal.until("Press Enter to go on");
    assert!(shown.contains(&place), "{shown}");
    assert!(!runs());
    terminal.keys("\r");
    terminal.until("The provider exited");
    assert!(runs());
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();

    // The provider has ended, so coming back is another start.
    let terminal = home.terminal(&folder, &[]);
    let shown = terminal.until("Press Enter to go on");
    assert!(shown.contains("Codex exited with"), "{shown}");
    assert!(shown.contains(&place), "{shown}");
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");
    assert!(runs());

    // The next start says it again, also in plain mode. Any word but yes is a no.
    home.zrig(&folder, &["stop"]).says("stopped");
    for (arguments, answer) in [(&[][..], "no\r"), (&["--plain"], "q\r"), (&[], "\u{3}")] {
        let terminal = home.terminal(&folder, arguments);
        terminal.until("Press Enter to go on");
        terminal.keys(answer);
        if answer != "\u{3}" {
            terminal.until("nothing was started or changed");
        }
        assert!(!runs());
    }
    let terminal = home.terminal(&folder, &["--plain"]);
    terminal.until("Press Enter to go on");
    terminal.keys("yes\r");
    terminal.until("The provider exited");
    assert!(runs());
}

/// RIG-AUTH-003: whoever comes back to a provider that runs has read it.
#[cfg(unix)]
#[test]
fn nobody_is_asked_again_while_the_provider_runs() {
    let home = Home::new("runs");
    let folder = home.folder("app");
    let program = home.0.join("stays");
    // It says nothing, and ends with its input.
    fs::write(&program, "#!/bin/sh\nwhile read -r line; do :; done\n").unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o700);
    fs::set_permissions(&program, mode).unwrap();
    let arguments = [
        "--provider",
        "codex",
        "--program",
        program.to_str().unwrap(),
    ];
    let leave = |mut terminal: Terminal| {
        terminal.keys(CTRL_Q);
        terminal.wait();
        terminal.until("the session goes on");
    };
    let terminal = home.terminal(&folder, &arguments);
    terminal.until("Press Enter to go on");
    terminal.keys("\r");
    terminal.until("The provider is starting.");
    leave(terminal);
    let terminal = home.terminal(&folder, &[]);
    terminal.until("The provider is starting.");
    leave(terminal);
    assert_eq!(home.runs(&home.kept()[0], "run.starting"), 1);
}

/// RIG-REN-001: what is to be read before a start, or on leaving, is not cut inside a word.
#[test]
fn rig_ren_001_what_is_said_around_a_view_breaks_between_words() {
    let home = Home::new("wrap");
    let folder = home.folder("app");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    // In a pipe each is one line, for whatever reads it.
    let piped = home.run(&folder, &arguments);
    let line = piped.err.lines().find(|it| it.contains("Commands: "));
    let words: Vec<&str> = line.unwrap().split_whitespace().collect();
    assert!(words.len() > 15, "{words:?}");

    let mut terminal = home.terminal_of(50, &folder, &arguments);
    let shown = terminal.until("Ctrl-C to leave");
    let shown: Vec<&str> = shown.split_whitespace().collect();
    let found = shown.windows(words.len()).any(|at| at == words);
    assert!(found, "{words:?}\n{shown:?}");

    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    let left = terminal.until("host.");
    terminal.wait();
    let left: Vec<&str> = left.split_whitespace().collect();
    let words =
        "zrig: the session goes on. Here, `zrig` returns to it and `zrig stop` ends its host.";
    let words: Vec<&str> = words.split_whitespace().collect();
    assert!(left.windows(words.len()).any(|at| at == words), "{left:?}");
}

/// RIG-AUTH-003: a pipe confirms nothing. Neither does a person who can't see the question.
#[test]
fn without_a_terminal_a_provider_starts_only_with_yes() {
    let home = Home::new("script");
    let folder = home.folder("app");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    for more in [&[][..], &["--plain"]] {
        let said = home.run(&folder, &[&arguments, more].concat());
        said.refused(&["Commands: zrig refuses them", "--yes replaces"]);
    }
    assert!(home.kept().is_empty());
    let said = home.run(&folder, &[&["--yes"], &arguments[..]].concat());
    assert!(said.good, "{}", said.err);
    assert!(
        said.err.contains("Commands: zrig refuses them"),
        "{}",
        said.err
    );
    // Whoever only comes back is not asked.
    assert!(home.run(&folder, &[]).good);
    home.zrig(&folder, &["stop"]).says("stopped");
    home.run(&folder, &[]).refused(&["--yes replaces"]);

    // The other questions need a person all the same.
    home.run(&home.0, &[&["--yes"], &arguments[..]].concat())
        .refused(&["not a single project", "at a terminal"]);
}

#[cfg(unix)]
#[test]
fn a_question_that_nobody_can_see_is_not_asked() {
    let home = Home::new("unseen");
    let folder = home.folder("app");
    let hidden = home.0.join("hidden");
    let mut command = CommandBuilder::new("/bin/sh");
    command.args([
        "-c",
        "exec \"$0\" \"$@\" 2> \"$HIDDEN\"",
        env!("CARGO_BIN_EXE_zrig"),
    ]);
    command.args(["--provider", "codex", "--program", &program()]);
    command.cwd(&folder);
    for (name, value) in home.variables() {
        command.env(name, value);
    }
    command.env("HIDDEN", &hidden);
    let terminal = Terminal::run(command, 200, 34);
    let until = Instant::now() + Duration::from_secs(20);
    let said = || fs::read_to_string(&hidden).unwrap_or_default();
    while !said().contains("--yes replaces") {
        assert!(Instant::now() < until, "{} / {}", said(), terminal.text());
        sleep(Duration::from_millis(20));
    }
    assert!(home.kept().is_empty());
}

/// Nothing is written before the answer.
#[test]
fn a_no_changes_nothing() {
    let home = Home::new("no");
    let folder = home.folder("app");
    let program = program();
    let refuse = |arguments: &[&str]| {
        let terminal = home.terminal(&folder, arguments);
        terminal.until("Press Enter to go on");
        terminal.keys("no\r");
        terminal.until("nothing was started or changed");
    };
    refuse(&["--provider", "codex", "--program", &program]);
    assert!(home.kept().is_empty());

    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let file = home.kept()[0].join("session.json");
    let before = fs::read(&file).unwrap();
    refuse(&["--program", env!("CARGO_BIN_EXE_zrig")]);
    assert_eq!(fs::read(&file).unwrap(), before);
}

/// RIG-AUTH-003: zrig promises no edits where it refuses them all.
#[test]
fn the_words_before_the_start_are_true_on_this_computer() {
    let home = Home::new("words");
    let said = home.start(&home.folder("app"), &[]);
    let here = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let edits = if ["linux-aarch64", "macos-aarch64"].contains(&here.as_str()) {
        "Codex asks you before each. zrig refuses them if it isn't 0.179.0.".to_owned()
    } else {
        format!("zrig refuses them all. They haven't been checked on {here}.")
    };
    let rows = [
        &*format!("  Edits: {edits}"),
        "  Commands: zrig refuses them, so Codex can't read your files. It doesn't get the \
         project's AGENTS.md either: put what it needs into your message.",
        "  Your own Codex rules and hooks can let edits and commands through unasked.",
    ];
    assert!(said.err.contains(&rows.join("\n")), "{}", said.err);
}

/// RIG-AUTH-003, RIG-CFG-002: a mode is named because of what it allows, so another one
/// never takes its place.
#[test]
fn a_mode_that_there_is_not_starts_nothing() {
    let home = Home::new("mode");
    let folder = home.folder("app");
    let program = program();
    let start = ["--provider", "codex", "--program", &program, "--yes"];
    for unknown in ["sandbox", "Edits", ""] {
        let said = home.run(&folder, &[&start[..], &["--mode", unknown]].concat());
        said.refused(&[&format!("no mode \"{unknown}\""), "There is: edits"]);
    }
    assert!(home.kept().is_empty());
    let said = home.run(&folder, &[&start[..], &["--mode", "edits"]].concat());
    assert!(said.good, "{}", said.err);
    let session = home.kept().remove(0);
    home.until_ended(&session, 1);

    // Neither while its host runs nor after that.
    for _ in 0..2 {
        let said = home.run(&folder, &["--yes", "--mode", "sandbox"]);
        said.refused(&["no mode \"sandbox\""]);
        home.run(&folder, &["stop"]);
    }
    let said = home.run(
        &folder,
        &[&["new"], &start[..], &["--mode", "sandbox"]].concat(),
    );
    said.refused(&["no mode \"sandbox\""]);
    assert_eq!(home.kept(), std::slice::from_ref(&session));
    assert_eq!(home.runs(&session, "run.starting"), 1);
}

/// RIG-AUTH-003, RIG-REN-001: more than this nobody reads before every start.
#[test]
fn what_is_read_before_a_start_has_five_rows() {
    let home = Home::new("short");
    let folder = home.folder("app");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    let terminal = home.terminal_of(80, &folder, &arguments);
    let shown = terminal.until("Press Enter to go on");
    let rows: Vec<&str> = shown.lines().map(str::trim_end).collect();
    let after = rows.iter().position(|row| row.starts_with("  Program:"));
    assert!(rows[0].starts_with("zrig: start Codex in ~"), "{shown}");
    assert_eq!(after, Some(5), "{shown}");
    terminal.keys("\u{3}");
}

/// Two windows wait for Enter. What the second one asked for is not lost in silence when
/// the first one's host does without it.
#[test]
fn a_window_that_waited_is_told_what_the_running_host_lacks() {
    let home = Home::new("waits");
    let folder = home.folder("app");
    let program = program();
    let another = env!("CARGO_BIN_EXE_zrig");
    let new = ["--provider", "codex", "--program"];
    // First nobody has a session yet, and then there is one.
    for provider in [&new[..], &["--program"]] {
        let of = |program| [provider, &[program]].concat();
        let first = home.terminal(&folder, &of(&program));
        let phone = home.terminal(&folder, &[&["--phone"], &of(&program)[..]].concat());
        let other = home.terminal(&folder, &of(another));
        for window in [&first, &phone, &other] {
            window.until("Press Enter to go on");
        }
        first.keys("\r");
        first.until("The provider exited");
        phone.keys("\r");
        phone.until("no phone may connect to it");
        other.keys("\r");
        other.until("End it first");
        first.keys(CTRL_Q);
        first.until("the session goes on");
        assert_eq!(home.kept().len(), 1);
        home.zrig(&folder, &["stop"]).says("stopped");
    }
}

/// RIG-SES-003: a folder that has the path of another one never reaches its session, and
/// the other one still does.
#[cfg(unix)]
#[test]
fn a_replaced_folder_reaches_the_session_only_after_a_yes() {
    let home = Home::new("other");
    let (folder, renamed) = (home.folder("app"), home.0.join("renamed"));
    home.start(&folder, &["--phone"]);
    let replace = || {
        fs::rename(&folder, &renamed).unwrap();
        home.folder("app");
    };
    replace();
    let file = home.kept()[0].join("session.json");
    let before = fs::read(&file).unwrap();
    for command in ["phone", "stop"] {
        let words = ["app is not the folder that this session was for"];
        home.zrig(&folder, &[command]).refused(&words);
        home.zrig(&home.0, &[command, "app"]).refused(&words);
    }
    let list = home.list();
    assert!(list[0].starts_with("running"), "{list:?}");
    assert!(
        list[0].contains("another folder has this name now"),
        "{list:?}"
    );

    // The folder itself has another name now.
    home.zrig(&renamed, &["phone"]).says("phone.json");
    home.zrig(&renamed, &["move", "../app"])
        .refused(&["Use `zrig stop` first"]);
    home.zrig(&renamed, &[])
        .refused(&["no session", "zrig move", "app"]);
    home.zrig(&renamed, &["stop"]).says("stopped");
    assert_eq!(fs::read(&file).unwrap(), before);
    home.zrig(&renamed, &["move", "../app"]).says("goes on in");
    home.zrig(&folder, &["stop"]).refused(&["no session"]);

    // The old host cannot be stopped from here in any other way.
    fs::rename(&folder, home.0.join("spare")).unwrap();
    fs::rename(&renamed, &folder).unwrap();
    home.zrig(&folder, &["move", "../renamed"])
        .says("goes on in");
    home.start(&folder, &[]);
    replace();
    let mut terminal = home.terminal(&folder, &[]);
    terminal.until("is ended then. Type yes to do so");
    assert!(home.list()[0].starts_with("running"));
    terminal.keys("yes\r");
    terminal.until("Press Enter to go on");
    assert!(home.list()[0].contains("another folder has this name now"));
    terminal.keys("\r");
    terminal.until("The provider exited");
    let list = home.list();
    assert!(
        list[0].starts_with("running") && !list[0].contains("another"),
        "{list:?}"
    );
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    assert_eq!(home.kept().len(), 1);
}

/// RIG-SES-003: what a host says can be damaged. The others are still listed.
#[test]
fn a_host_that_nobody_can_tell_about_hides_no_other() {
    let home = Home::new("unclear");
    home.start(&home.folder("a"), &[]);
    let said = home.kept()[0].with_added_extension("host");
    home.start(&home.folder("b"), &[]);
    let before = fs::read(&said).unwrap();
    fs::write(&said, "{").unwrap();
    let list = home.zrig(&home.0, &["list"]);
    // First, so that the host can be stopped again whatever comes out.
    fs::write(&said, before).unwrap();
    assert!(list.good, "{}", list.err);
    let list: Vec<&str> = list.out.lines().collect();
    assert!(
        list[0].starts_with("unclear") && list[0].contains("a   (session 1"),
        "{list:?}"
    );
    assert!(list[1].starts_with("running"), "{list:?}");
    assert!(list[2].starts_with("unclear"), "{list:?}");
    assert!(home.list().iter().all(|it| it.starts_with("running")));
}

/// In the place of a host: it holds the directory and says this about itself.
fn in_the_place_of_a_host(home: &Home, ready: bool, stop: bool) -> fs::File {
    let directory = &home.kept()[0];
    let alive = directory.with_added_extension("alive");
    let alive = fs::File::options().write(true).open(alive).unwrap();
    // Not `try_lock`: a program that another test starts has a copy for a moment.
    alive.lock().unwrap();
    let said = serde_json::json!({ "id": "test", "ready": ready, "phone": false, "stop": stop });
    fs::write(directory.with_added_extension("host"), said.to_string()).unwrap();
    alive
}

/// RIG-AUTH-003: the question is left out only while a host runs that somebody has agreed
/// to, and that goes on.
#[test]
fn no_provider_starts_without_a_yes_because_a_host_was_just_there() {
    let home = Home::new("just");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");

    // It is asked to stop and has not ended yet.
    let host = in_the_place_of_a_host(&home, true, true);
    home.run(&folder, &[]).refused(&["pressed Enter"]);
    // Nor does it matter any more what that one lacks.
    home.run(&folder, &["--phone"])
        .refused(&["a phone on this computer can connect", "pressed Enter"]);
    home.run(&folder, &["--program", env!("CARGO_BIN_EXE_zrig")])
        .refused(&["  Program: ", "pressed Enter"]);
    drop(host);

    // It is still starting when `zrig` sees it, and then ends. No phone may connect to it,
    // so with `--phone` more would start than anybody has agreed to.
    for arguments in [&[][..], &["--phone"]] {
        let host = in_the_place_of_a_host(&home, false, false);
        std::thread::scope(|scope| {
            let opens = scope.spawn(|| home.run(&folder, arguments));
            std::thread::sleep(std::time::Duration::from_millis(500));
            assert!(!opens.is_finished());
            drop(host);
            let words = ["has ended in the meantime", "pressed Enter"];
            opens.join().unwrap().refused(&words);
        });
    }
    assert!(home.list()[0].starts_with("stopped"));
}

/// The same at a terminal, where somebody can say yes.
#[cfg(unix)]
#[test]
fn a_host_that_has_just_ended_is_started_again_after_a_yes() {
    let home = Home::new("again-yes");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    for (ready, stop, arguments) in [
        (true, true, &[][..]),
        (false, false, &[]),
        (false, false, &["--phone"]),
    ] {
        let host = in_the_place_of_a_host(&home, ready, stop);
        let terminal = home.terminal(&folder, arguments);
        if !arguments.is_empty() {
            terminal.until("a phone on this computer can connect");
        }
        if stop {
            terminal.until("Press Enter to go on");
            terminal.keys("\r");
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(host);
        } else {
            std::thread::sleep(std::time::Duration::from_millis(500));
            drop(host);
            terminal.until("Press Enter to go on");
            terminal.keys("\r");
        }
        terminal.until("The provider exited");
        terminal.keys(CTRL_Q);
        terminal.until("the session goes on");
        let phone = home.zrig(&folder, &["phone"]);
        assert_eq!(phone.good, !arguments.is_empty(), "{}", phone.err);
        home.zrig(&folder, &["stop"]).says("stopped");
    }
}

/// RIG-SES-003, RIG-AUTH-003: a yes is for the session as it was when somebody was asked.
#[cfg(unix)]
#[test]
fn a_yes_does_not_count_for_a_session_that_has_changed_since() {
    let home = Home::new("since");
    let (folder, third) = (home.folder("app"), home.folder("third"));
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let state = |words: &str| assert!(home.list()[0].starts_with(words), "{:?}", home.list());

    // It is moved away while the question waits.
    let waits = home.terminal(&folder, &[]);
    waits.until("Press Enter to go on");
    fs::rename(&folder, home.0.join("before")).unwrap();
    home.zrig(&third, &["move", "../app"]).says("goes on in");
    waits.keys("\r");
    waits.until("has changed since somebody was asked");
    state("stopped");

    // The same, and it also runs there already.
    let waits = home.terminal(&third, &[]);
    waits.until("Press Enter to go on");
    fs::rename(&third, home.0.join("away")).unwrap();
    let fourth = home.folder("fourth");
    home.zrig(&fourth, &["move", "../third"]).says("goes on in");
    home.start(&fourth, &[]);
    waits.keys("\r");
    waits.until("has changed since somebody was asked");
    state("running");
    home.zrig(&fourth, &["stop"]).says("stopped");

    // Two windows ask in the place of the folder, and the slower one ends no host.
    fs::rename(&fourth, home.0.join("spare")).unwrap();
    let fourth = home.folder("fourth");
    let (first, second) = (home.terminal(&fourth, &[]), home.terminal(&fourth, &[]));
    for window in [&first, &second] {
        window.until("Type yes to do so");
        window.keys("yes\r");
        window.until("Press Enter to go on");
    }
    first.keys("\r");
    first.until("The provider exited");
    second.keys("\r");
    second.until("has changed since somebody was asked");
    state("running");
}

/// RIG-SES-003: a running host is joined only for what this window has shown.
#[cfg(unix)]
#[test]
fn nobody_joins_the_host_of_another_folder_or_program() {
    let home = Home::new("joins");
    let folder = home.folder("app");
    let (program, another) = (program(), env!("CARGO_BIN_EXE_zrig"));

    // Another folder gets the path while the first question waits, and its host runs.
    let waits = home.terminal(&folder, &["--provider", "codex", "--program", &program]);
    waits.until("Press Enter to go on");
    fs::rename(&folder, home.0.join("before")).unwrap();
    let folder = home.folder("app");
    home.start(&folder, &[]);
    waits.keys("\r");
    waits.until("has changed since somebody was asked");
    assert_eq!(home.kept().len(), 1);
    home.zrig(&folder, &["stop"]).says("stopped");

    // The host that ran is gone, and another window starts one with another program while
    // the second question waits.
    let host = in_the_place_of_a_host(&home, false, false);
    let waits = home.terminal(&folder, &["--program", &program]);
    std::thread::sleep(std::time::Duration::from_millis(500));
    drop(host);
    waits.until("has ended in the meantime");
    waits.until("Press Enter to go on");
    let other = home.zrig(&folder, &["--program", another]);
    assert!(other.good, "{}", other.err);
    waits.keys("\r");
    waits.until("has changed since somebody was asked");
    assert!(home.list()[0].starts_with("running"));
    home.zrig(&folder, &["stop"]).says("stopped");
}

/// RIG-SES-003: a window that asks for more than the host has is told to end it only if it
/// is the host of this folder.
#[cfg(unix)]
#[test]
fn nobody_is_sent_to_end_the_host_of_another_folder() {
    let home = Home::new("ends");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let more = [&["--phone"][..], &["--program", env!("CARGO_BIN_EXE_zrig")]];
    let waits = more.map(|more| home.terminal(&folder, more));
    for window in &waits {
        window.until("Press Enter to go on");
    }
    fs::rename(&folder, home.0.join("before")).unwrap();
    let third = home.folder("third");
    home.zrig(&third, &["move", "../app"]).says("goes on in");
    home.start(&third, &[]);
    for window in &waits {
        window.keys("\r");
        let said = window.until("has changed since somebody was asked");
        assert!(!said.contains("zrig stop"), "{said}");
    }
    assert!(home.list()[0].starts_with("running"));
}

/// The host of `home`, once somebody has asked it to end.
#[cfg(unix)]
fn until_asked(home: &Home) {
    until("the host is asked", || {
        let host = home.kept()[0].with_added_extension("host");
        fs::read_to_string(host).is_ok_and(|host| host.contains("\"stop\":true"))
    });
}

/// RIG-SES-003: two windows take the session of a replaced folder while its host still
/// runs. One of them gets it and starts, and the other one says why it does not.
#[cfg(unix)]
#[test]
fn one_of_two_windows_that_take_a_session_starts() {
    // Whether the second yes comes only once the host has been asked to end.
    for later in [true, false] {
        let home = Home::new("take");
        let folder = home.folder("app");
        home.start(&folder, &[]);
        home.zrig(&folder, &["stop"]).says("stopped");
        let host = in_the_place_of_a_host(&home, true, false);
        fs::rename(&folder, home.0.join("before")).unwrap();
        let folder = home.folder("app");
        let windows = [home.terminal(&folder, &[]), home.terminal(&folder, &[])];
        for window in &windows {
            window.until("Type yes to do so");
            window.keys("yes\r");
            window.until("Press Enter to go on");
        }
        windows[0].keys("\r");
        if later {
            until_asked(&home);
        }
        windows[1].keys("\r");
        until_asked(&home);
        a_moment();
        drop(host);
        let has = |window: &Terminal, words: &str| window.text().contains(words);
        let ends = [
            "The provider exited",
            "has changed since somebody was asked",
        ];
        until("both have an answer", || {
            let done = |window| ends.iter().any(|words| has(window, words));
            windows.iter().all(done)
        });
        for words in ends {
            let count = windows.iter().filter(|window| has(window, words)).count();
            let [first, second] = &windows;
            assert_eq!(count, 1, "{words}: {} {}", first.text(), second.text());
        }
        assert!(home.list()[0].starts_with("running"));
        assert_eq!(stops(&home), 0);
    }
}

/// RIG-SES-003, RIG-AUTH-003: a yes for the old folder starts nothing if another window
/// takes the session over while that start waits.
#[cfg(unix)]
#[test]
fn a_start_that_waits_ends_when_another_window_takes_the_session() {
    let (home, folder) = with_a_session("w", Then::Start);
    let (home, folder) = (&home, &folder);
    let host = in_the_place_of_a_host(home, false, false);
    std::thread::scope(|scope| {
        let before = named(home);
        let first = scope.spawn(|| home.zrig(folder, &[]));
        until("the first one waits", || named(home) > before);
        fs::rename(folder, home.0.join("before")).unwrap();
        let second = home.terminal(&home.folder("app"), &[]);
        second.until("Type yes to do so");
        second.keys("yes\r");
        second.until("Press Enter to go on");
        second.keys("\r");
        until_asked(home);
        a_moment();
        assert!(!first.is_finished());
        drop(host);
        let first = first.join().unwrap();
        first.refused(&["has changed since somebody was asked", "Try again"]);
        // For a moment the first one can have been in the way. It has started nothing.
        until("the second one has an answer", || {
            let said = second.text();
            said.contains("The provider exited") || said.contains("has just been started")
        });
        assert_eq!(stops(home), 0);
    });
}

/// RIG-SES-003: another program waits for the end of the old one, like any other start.
#[test]
fn another_program_can_be_named_while_the_host_is_stopping() {
    let home = Home::new("names");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let host = in_the_place_of_a_host(&home, true, true);
    std::thread::scope(|scope| {
        let another = ["--program", env!("CARGO_BIN_EXE_zrig")];
        let (home, folder) = (&home, &folder);
        let opens = scope.spawn(move || home.zrig(folder, &another));
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!opens.is_finished());
        drop(host);
        let said = opens.join().unwrap();
        assert!(said.good, "{}", said.err);
        assert!(said.err.contains("the session goes on"), "{}", said.err);
        home.zrig(folder, &["stop"]).says("stopped");
    });
}

/// RIG-SES-003: Enter is said after the stop, so it counts. A stop when nothing runs says so.
#[test]
fn a_stop_while_the_question_is_open_does_not_undo_the_answer() {
    let home = Home::new("answers");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let terminal = home.terminal(&folder, &[]);
    terminal.until("Press Enter to go on");
    home.zrig(&folder, &["stop"]).says("no host");
    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    home.zrig(&folder, &["stop"]).says("stopped");
}

/// What another window does while the first one waits for something. The four tests below
/// run through all pairs of a wait and one of these.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    Start,
    WithPhone,
    OtherProgram,
    Stop,
    Phone,
    Move,
}

impl Then {
    fn all() -> impl Iterator<Item = Self> {
        use Then::*;
        let all = [Start, WithPhone, OtherProgram, Stop, Phone, Move];
        // Windows renames no folder that a program is in.
        all.into_iter().filter(|then| cfg!(unix) || *then != Move)
    }

    fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::Start => &[],
            Self::WithPhone => &["--phone"],
            Self::OtherProgram => &["--program", env!("CARGO_BIN_EXE_zrig")],
            Self::Stop => &["stop"],
            Self::Phone => &["phone"],
            Self::Move => &["move", "../app"],
        }
    }

    /// With `--yes` where that counts. A folder that moves gets its new name first.
    fn run(self, home: &Home, folder: &Path) -> Said {
        if self != Self::Move {
            return home.zrig(folder, self.arguments());
        }
        let moved = home.0.join("moved");
        fs::rename(folder, &moved).unwrap();
        home.zrig(&moved, self.arguments())
    }
}

/// A folder `app` whose session has had a host.
fn with_a_session(name: &str, then: Then) -> (Home, PathBuf) {
    let home = Home::new(&format!("{name}-{}", then as usize));
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    (home, folder)
}

fn a_moment() {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

fn until(what: &str, mut is_so: impl FnMut() -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !is_so() {
        assert!(std::time::Instant::now() < until, "never: {what}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// In how many commands `zrig` has named the folder. After that it knows of every stop
/// that was there before.
fn named(home: &Home) -> usize {
    let files = fs::read_dir(&home.0).unwrap().map(|it| it.unwrap().path());
    let said = files.filter_map(|file| fs::read_to_string(file).ok());
    said.filter(|it| it.contains("  Commands: ")).count()
}

/// How often somebody has said stop to the only session.
fn stops(home: &Home) -> u64 {
    let host = home.kept()[0].with_added_extension("host");
    // It can be missing for a moment while it is replaced.
    let host = fs::read(host).unwrap_or_default();
    let host: serde_json::Value = serde_json::from_slice(&host).unwrap_or_default();
    host["stops"].as_u64().unwrap_or(0)
}

/// It has come to a host and left it running.
fn was_there(said: &Said, then: Then) {
    assert!(said.good, "{then:?}: {}", said.err);
    assert!(said.err.contains("the session goes on"), "{}", said.err);
}

/// RIG-SES-003, RIG-AUTH-003: first the question, then all others, then Enter.
#[test]
fn pairs_with_an_open_question() {
    for then in Then::all() {
        let (home, folder) = with_a_session("q", then);
        let first = home.terminal(&folder, &[]);
        first.until("Press Enter to go on");
        let second = then.run(&home, &folder);
        first.keys("\r");
        match then {
            Then::Start | Then::WithPhone => was_there(&second, then),
            Then::OtherProgram => {
                was_there(&second, then);
                first.until("has changed since somebody was asked");
                assert!(home.list()[0].starts_with("running"));
                continue;
            }
            Then::Stop => second.says("no host is running"),
            Then::Phone => second.refused(&["no host is running"]),
            Then::Move => {
                second.says("goes on in");
                first.until("has changed since somebody was asked");
                assert!(home.list()[0].starts_with("stopped"));
                continue;
            }
        }
        // It joins the host that runs, or starts one, because Enter came last.
        first.until("The provider exited");
        first.keys(CTRL_Q);
        first.until("the session goes on");
        assert!(home.list()[0].starts_with("running"));
        assert_eq!(
            home.zrig(&folder, &["phone"]).good,
            then == Then::WithPhone,
            "{then:?}"
        );
    }
}

/// RIG-LIFE-001, RIG-AUTH-003: the same while the host goes on without its provider, so the
/// question is about another run in it.
#[test]
fn pairs_with_an_open_question_about_another_run() {
    for then in Then::all() {
        let (home, folder) = with_a_session("a", then);
        home.start(&folder, &[]);
        let session = home.kept().remove(0);
        home.until_ended(&session, 2);
        let first = home.terminal(&folder, &[]);
        first.until("Codex exited with code 101. The host goes on without it.");
        first.until("Press Enter to go on");
        let second = then.run(&home, &folder);
        match then {
            Then::Start => {
                was_there(&second, then);
                home.until_ended(&session, 3);
            }
            Then::WithPhone => second.refused(&["no phone may connect"]),
            Then::OtherProgram => second.refused(&["End it first"]),
            Then::Stop => second.says("stopped"),
            Then::Phone => second.refused(&["zrig --phone"]),
            Then::Move => {
                second.refused(&["still works with the old path"]);
                // Another one has the path now.
                home.folder("app");
            }
        }
        first.keys("\r");
        if then == Then::Move {
            first.until("has changed since somebody was asked");
        } else {
            // One yes is one start. Here somebody else's was faster, or none was.
            home.until_ended(&session, 3);
            first.until("The provider exited");
            first.keys(CTRL_Q);
            first.until("the session goes on");
        }
        a_moment();
        let runs = if then == Then::Move { 2 } else { 3 };
        assert_eq!(home.runs(&session, "run.starting"), runs, "{then:?}");
        assert!(home.list()[0].starts_with("running"), "{then:?}");
    }
}

/// RIG-AUTH-003: the folder can be replaced after `zrig` has looked, so the host looks too.
#[cfg(unix)]
#[test]
fn a_host_starts_another_run_only_in_the_folder_that_it_was_started_for() {
    let home = Home::new("looks");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    let session = home.kept().remove(0);
    home.until_ended(&session, 1);
    // As `zrig` asks for it. The host writes nothing while nobody asks.
    let ask = || {
        let file = session.with_added_extension("host");
        let said = || serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        let mut host: serde_json::Value = said();
        let program = zrig_host::program::Exactly::of(Some(Path::new(&program())));
        host["again"] = serde_json::json!({"run": 1, "program": program});
        let new = home.0.join("asks");
        fs::write(&new, host.to_string()).unwrap();
        fs::rename(new, &file).unwrap();
        until("the host has seen it", || said()["again"].is_null());
    };
    let before = home.0.join("before");
    fs::rename(&folder, &before).unwrap();
    home.folder("app");
    ask();
    a_moment();
    assert_eq!(home.runs(&session, "run.starting"), 1);
    fs::remove_dir(&folder).unwrap();
    fs::rename(&before, &folder).unwrap();
    ask();
    home.until_ended(&session, 2);
}

/// The same while a start waits for a host that somebody else has started, which then
/// ends without having been ready.
#[test]
fn pairs_with_a_start_that_waits() {
    for then in Then::all() {
        let (home, folder) = with_a_session("s", then);
        let (home, folder) = (&home, &folder);
        let host = in_the_place_of_a_host(home, false, false);
        std::thread::scope(|scope| {
            let before = named(home);
            let first = scope.spawn(|| home.zrig(folder, &[]));
            until("the first one waits", || named(home) > before);
            let second = scope.spawn(move || then.run(home, folder));
            if then == Then::Stop {
                // It does not wait for the end of a host that is asked to stop.
                until("the start ends", || first.is_finished());
            } else if !matches!(then, Then::Start | Then::WithPhone) {
                until("the second one ends", || second.is_finished());
            }
            a_moment();
            assert_eq!(first.is_finished(), then == Then::Stop, "{then:?}");
            let waits = matches!(then, Then::Start | Then::WithPhone | Then::Stop);
            assert_eq!(second.is_finished(), !waits, "{then:?}");
            drop(host);
            let (first, second) = (first.join().unwrap(), second.join().unwrap());
            match then {
                Then::Start => was_there(&second, then),
                // The first one may have been faster, and its host allows no phone.
                Then::WithPhone if second.good => was_there(&second, then),
                Then::WithPhone => second.refused(&["no phone can connect"]),
                Then::OtherProgram => second.refused(&["End it first"]),
                Then::Stop => {
                    second.says("stopped");
                    first.refused(&["asked to stop"]);
                    assert!(home.list()[0].starts_with("stopped"));
                    return;
                }
                Then::Phone => second.refused(&["still starting"]),
                Then::Move => {
                    second.refused(&["still works with the old path"]);
                    // The folder that it was for has another name now.
                    first.refused(&["has changed since somebody was asked"]);
                    return;
                }
            }
            was_there(&first, then);
            assert!(home.list()[0].starts_with("running"));
        });
    }
}

/// The same while a stop waits for the end of the host.
#[test]
fn pairs_with_a_stop_that_waits() {
    for then in Then::all() {
        let (home, folder) = with_a_session("e", then);
        let (home, folder) = (&home, &folder);
        let host = in_the_place_of_a_host(home, true, false);
        std::thread::scope(|scope| {
            let first = scope.spawn(|| home.zrig(folder, &["stop"]));
            until("the first one has said stop", || stops(home) == 1);
            let second = scope.spawn(move || then.run(home, folder));
            let waits = !matches!(then, Then::Phone | Then::Move);
            if then == Then::Stop {
                until("the second one has said stop", || stops(home) == 2);
            } else if !waits {
                until("the second one ends", || second.is_finished());
            }
            a_moment();
            assert!(!first.is_finished(), "{then:?}");
            assert_eq!(second.is_finished(), !waits, "{then:?}");
            drop(host);
            first.join().unwrap().says("stopped");
            let second = second.join().unwrap();
            let runs = match then {
                // They came after the stop, so it does not mean them.
                Then::Start | Then::WithPhone | Then::OtherProgram => {
                    was_there(&second, then);
                    true
                }
                Then::Stop => {
                    second.says("stopped");
                    false
                }
                Then::Phone => {
                    second.refused(&["just stopping"]);
                    false
                }
                Then::Move => {
                    second.refused(&["still works with the old path"]);
                    false
                }
            };
            assert_eq!(home.list()[0].starts_with("running"), runs, "{then:?}");
        });
    }
}

/// The same while `zrig move` asks, because another folder has the old name now.
#[cfg(unix)]
#[test]
fn pairs_with_the_question_of_a_move() {
    for then in Then::all() {
        let (home, folder) = with_a_session("m", then);
        fs::rename(&folder, home.0.join("before")).unwrap();
        let (folder, third) = (home.folder("app"), home.folder("third"));
        let first = home.terminal(&third, &["move", "../app"]);
        first.until("Type yes to do so");
        let ends_with = match then {
            // Another folder than the session's own, so it asks for a yes too.
            Then::Start | Then::WithPhone | Then::OtherProgram => {
                let second = home.terminal(&folder, then.arguments());
                second.until("Type yes to do so");
                second.keys("yes\r");
                second.until("Press Enter to go on");
                second.keys("\r");
                second.until("The provider exited");
                "has changed since somebody was asked"
            }
            Then::Stop => {
                home.zrig(&folder, &["stop", "--yes"])
                    .says("no host is running");
                "goes on in"
            }
            Then::Phone => {
                home.zrig(&folder, &["phone"]).refused(&[]);
                "goes on in"
            }
            Then::Move => {
                let fourth = home.folder("fourth");
                let second = home.terminal(&fourth, &["move", "../app"]);
                second.until("Type yes to do so");
                second.keys("yes\r");
                second.until("goes on in");
                "has changed since somebody was asked"
            }
        };
        first.keys("yes\r");
        first.until(ends_with);
    }
}

/// RIG-SES-003: nobody waits without a word for a host that cannot open the session.
#[test]
fn a_session_that_another_program_has_open_is_named_at_once() {
    let home = Home::new("open");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let store = fs::File::options()
        .write(true)
        .open(home.kept()[0].join("lock"))
        .unwrap();
    store.lock().unwrap();
    home.zrig(&folder, &[])
        .refused(&["did not start", "another program has this session open"]);
    assert!(home.list()[0].starts_with("stopped"));
    drop(store);
    home.start(&folder, &[]);
}

/// RIG-SES-003: whatever is at the path of a folder that is gone, its host can be ended,
/// also without a terminal.
#[cfg(unix)]
#[test]
fn the_host_of_a_folder_that_is_gone_can_be_ended() {
    let home = Home::new("gone");
    let other = home.folder("other");
    let nothing = |_: &Path| {};
    let file = |at: &Path| fs::write(at, "a file").unwrap();
    let folder = |at: &Path| fs::create_dir(at).unwrap();
    let link = |at: &Path| std::os::unix::fs::symlink(&other, at).unwrap();
    type Put<'a> = &'a dyn Fn(&Path);
    let cases: [(&str, Put<'_>, bool); 4] = [
        ("nothing", &nothing, false),
        ("file", &file, false),
        ("folder", &folder, true),
        ("link", &link, true),
    ];
    for (name, put, is_another) in cases {
        let at = home.folder(name);
        home.start(&at, &[]);
        // It is kept, so that its number is not used again.
        fs::rename(&at, home.0.join(format!("{name}-before"))).unwrap();
        put(&at);
        let is_running = || home.list().iter().any(|it| it.starts_with("running"));
        assert!(is_running(), "{name}");
        if is_another {
            let way_out = format!("`zrig stop --yes \"{name}\"`");
            home.zrig(&home.0, &["stop", name])
                .refused(&["is not the folder", &way_out]);
            assert!(is_running(), "{name}");
            home.zrig(&home.0, &["stop", "--yes", name]).says("stopped");
        } else {
            home.zrig(&home.0, &["stop", name]).says("stopped");
        }
        assert!(!is_running(), "{name}");
    }
    // Ending a host moves no session.
    let list = home.list();
    let of = |words: &str| list.iter().filter(|it| it.contains(words)).count();
    assert_eq!(
        (of("the folder is gone"), of("another folder")),
        (2, 2),
        "{list:?}"
    );
}

/// RIG-SES-003: nobody ends the wrong one of two hosts.
#[cfg(unix)]
#[test]
fn a_path_that_stands_for_two_sessions_ends_neither() {
    let home = Home::new("both");
    let (one, two) = (home.folder("one"), home.folder("two"));
    home.start(&one, &[]);
    home.start(&two, &[]);
    let running = || {
        let list = home.list();
        list.iter().filter(|it| it.starts_with("running")).count()
    };
    let refuses = |path: &str| {
        for words in [
            &["stop", path][..],
            &["stop", "--yes", path],
            &["phone", path],
        ] {
            home.zrig(&home.0, words)
                .refused(&["stands for two sessions", "one", "two"]);
        }
        assert_eq!(running(), 2);
    };
    // A link in the place of the one leads to the other.
    let before = home.0.join("before");
    fs::rename(&one, &before).unwrap();
    std::os::unix::fs::symlink(&two, &one).unwrap();
    refuses("one");
    // In that other folder itself, only its own session is meant.
    home.zrig(&two, &["phone"])
        .refused(&["no phone may connect"]);
    fs::remove_file(&one).unwrap();

    // The one's own folder is at the path of the other.
    fs::rename(&two, home.0.join("spare")).unwrap();
    fs::rename(&before, &two).unwrap();
    refuses("two");
    // The way out that the message names.
    fs::rename(&two, &before).unwrap();
    home.zrig(&home.0, &["stop", "two"]).says("stopped");
    assert_eq!(running(), 1);
    home.zrig(&home.0, &["stop", "before"]).says("stopped");
    assert_eq!(running(), 0);
}

/// RIG-SES-003: `zrig move` is no way around the question.
#[cfg(unix)]
#[test]
fn a_replaced_folder_takes_the_session_with_move_only_after_a_yes() {
    let home = Home::new("take");
    let (folder, renamed) = (home.folder("app"), home.0.join("renamed"));
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    fs::rename(&folder, &renamed).unwrap();
    let (folder, third) = (home.folder("app"), home.folder("third"));
    let file = home.kept()[0].join("session.json");
    let before = fs::read(&file).unwrap();
    for (here, old) in [(&folder, "."), (&folder, "../app"), (&third, "../app")] {
        home.zrig(here, &["move", old])
            .refused(&["is not the folder", "at a terminal"]);
    }
    let terminal = home.terminal(&folder, &["move", "."]);
    terminal.until("Type yes to do so");
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");
    assert_eq!(fs::read(&file).unwrap(), before);

    // The session's own folder needs none, by whichever name.
    home.zrig(&renamed, &["move", "."]).says("goes on in");
    fs::rename(&renamed, home.0.join("spare")).unwrap();
    let renamed = home.folder("renamed");
    let terminal = home.terminal(&renamed, &["move", "."]);
    terminal.until("Type yes to do so");
    terminal.keys("yes\r");
    terminal.until("goes on in");
    let list = home.list();
    assert!(list[0].contains("renamed   (session 1"), "{list:?}");
}

impl Home {
    /// Every file of the sessions, with its content.
    fn all(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut folders = vec![self.0.join("s").join("zrig").join("sessions")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let content = fs::read(&path).unwrap();
                    files.insert(path, content);
                }
            }
        }
        files
    }

    /// A stopped session in which somebody has asked for something, and nobody has answered
    /// the request that came of it. The conversation is that of the demo.
    ///
    /// If its host was `killed`, the log is as it was in that moment. One that stops notes
    /// that the run has ended.
    fn with_a_conversation(&self, folder: &Path, killed: bool) -> PathBuf {
        self.start(folder, &[]);
        self.zrig(folder, &["stop"]).says("stopped");
        let session = self.kept().pop().unwrap();
        let stored = |folder: &Path| {
            let files = fs::read_dir(folder).unwrap();
            let files = files.map(|file| file.unwrap().path());
            files.filter(|file| {
                let name = file.file_name().unwrap().to_string_lossy().into_owned();
                name == "mark" || name.starts_with("log-") || name.starts_with("snap-")
            })
        };
        let demo = self.0.join("s").join("zrig").join("scripted");
        let copy = || {
            stored(&session).for_each(|file| fs::remove_file(file).unwrap());
            for file in stored(&demo) {
                fs::copy(&file, session.join(file.file_name().unwrap())).unwrap();
            }
        };
        let mut terminal = self.terminal(folder, &["demo"]);
        terminal.until("> _");
        terminal.keys("run the tests\r");
        terminal.until("== your answer to the approval ==");
        if killed {
            copy();
        }
        terminal.keys(CTRL_Q);
        terminal.wait();
        self.zrig(folder, &["demo", "stop"]).says("stopped");
        if !killed {
            copy();
        }
        session
    }
}

const STOPPED: &str = "zrig isn't running this session any more";
const NO_ANSWER: &str = "This request got no answer before the session stopped.";

/// RIG-SES-001, RIG-LIFE-001: a stopped session is read without its provider, and without
/// a question. It stays as it is, byte for byte.
#[test]
fn a_stopped_session_is_read_and_nothing_starts() {
    for killed in [false, true] {
        let home = Home::new("read");
        let folder = home.folder("app");
        let session = home.with_a_conversation(&folder, killed);
        let before = home.all();
        let started = home.runs(&session, "run.starting");

        // Without a terminal.
        let said = home.run(&folder, &[]);
        said.says(STOPPED);
        for words in [
            "run the tests",
            "make test",
            NO_ANSWER,
            "This turn was lost",
        ] {
            assert!(said.out.contains(words), "no {words:?} in: {}", said.out);
        }
        assert!(said.err.contains("nothing was started"), "{}", said.err);
        assert_eq!(home.all(), before);

        // Two at once.
        let mut windows = [(); 2].map(|()| home.terminal(&folder, &[]));
        for terminal in &windows {
            terminal.until(STOPPED);
            let shown = terminal.until("Enter start again");
            assert!(shown.contains(NO_ANSWER), "{shown}");
            assert!(!shown.contains("your answer"), "{shown}");
        }
        for terminal in &mut windows {
            // Neither answers the request.
            terminal.keys("\t1");
            terminal.keys(CTRL_Q);
            terminal.until("nothing was started. Here, `zrig` shows this session again.");
            terminal.wait();
        }
        assert_eq!(home.all(), before);
        assert_eq!(home.runs(&session, "run.starting"), started);
    }
}

/// RIG-AUTH-003: the Enter that leaves the view is no yes, also if it is pressed twice.
#[test]
fn a_stopped_session_starts_only_after_the_question() {
    let home = Home::new("enter");
    let folder = home.folder("app");
    let session = home.with_a_conversation(&folder, false);
    let before = home.all();
    let started = home.runs(&session, "run.starting");
    let ask = || {
        let terminal = home.terminal(&folder, &[]);
        terminal.until("Enter start again");
        terminal.keys("\r\r");
        sleep(Duration::from_millis(100));
        terminal.keys("\r");
        until_words(&terminal, "A new start doesn't know this conversation.");
        terminal.until("Press Enter to start Codex again, or Ctrl-C to leave:");
        assert_eq!(home.all(), before);
        terminal
    };
    let terminal = ask();
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");
    assert_eq!(home.all(), before);
    // While nobody has seen the question yet, this leaves too.
    let terminal = home.terminal(&folder, &[]);
    terminal.until("Enter start again");
    terminal.keys("\r");
    terminal.until("A new start");
    terminal.keys("\u{3}");
    terminal.until("nothing was started or changed");
    assert_eq!(home.all(), before);

    let terminal = ask();
    terminal.keys("\r");
    terminal.until("The provider exited");
    assert_eq!(home.runs(&session, "run.starting"), started + 1);
}

/// In plain mode the question follows below, because what was read stays on the screen.
#[test]
fn plain_mode_prints_a_stopped_session_and_then_asks() {
    let home = Home::new("plain");
    let folder = home.folder("app");
    home.with_a_conversation(&folder, false);
    let before = home.all();
    let terminal = home.terminal(&folder, &["--plain"]);
    terminal.until("Press Enter to start Codex again");
    let shown = terminal.text();
    assert!(shown.contains(NO_ANSWER), "{shown}");
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");
    assert_eq!(home.all(), before);
}

/// RIG-AUTH-003: whoever names one of these asks for a start. Without a terminal that is
/// refused, and it doesn't succeed by only showing the session.
#[test]
fn what_is_named_for_a_start_is_not_passed_over() {
    let home = Home::new("named");
    let folder = home.folder("app");
    home.with_a_conversation(&folder, false);
    let before = home.all();
    assert!(home.run(&folder, &[]).good);
    let program = program();
    for named in [
        &["--mode", "edits"][..],
        &["--phone"],
        &["--provider", "codex"],
        &["--program", &program],
    ] {
        home.run(&folder, named).refused(&["--yes replaces"]);
    }
    assert_eq!(home.all(), before);
}

/// RIG-SES-003: whoever has started the host meanwhile, there is only one.
#[test]
fn whoever_reads_joins_a_host_that_somebody_has_started() {
    let home = Home::new("meanwhile");
    let folder = home.folder("app");
    let session = home.with_a_conversation(&folder, true);
    let reader = home.terminal(&folder, &[]);
    reader.until("Enter start again");
    assert!(home.zrig(&folder, &[]).good);
    let started = home.runs(&session, "run.starting");
    // It shows what was there, and is in nobody's way.
    assert!(reader.text().contains(STOPPED));
    home.until_ended(&session, started);
    reader.keys("\r");
    reader.until("The host goes on without it.");
    assert_eq!(home.runs(&session, "run.starting"), started);
}

/// RIG-EVT-005: what is left of a damaged session is not shown as if it were all.
#[test]
fn a_damaged_session_is_not_shown_as_a_whole_one() {
    let home = Home::new("damaged");
    let folder = home.folder("app");
    let session = home.with_a_conversation(&folder, false);
    let log = session.join("log-00000000000000000001");
    let mut content = fs::read(&log).unwrap();
    let middle = content.len() / 2;
    content[middle] ^= 1;
    fs::write(&log, content).unwrap();
    let before = home.all();
    let words = "this session can't be shown as it was stored: what was stored from record";
    home.run(&folder, &[]).refused(&[words, "--yes"]);
    let terminal = home.terminal(&folder, &[]);
    terminal.until(words);
    terminal.until("Press Enter to go on");
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");
    assert_eq!(home.all(), before);
}

/// RIG-SES-002: a session whose host has ended does not go on.
#[test]
fn leaving_a_view_says_whether_the_session_goes_on() {
    let home = Home::new("left");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    let mut terminal = home.terminal(&folder, &["--yes"]);
    terminal.until("The provider exited");
    // Whoever only names the folder is somewhere else.
    let here = "Here, `zrig` shows it, and can start it again.";
    let said = home.zrig(&home.0, &["stop", "app"]);
    assert!(said.good && !said.err.contains(here), "{}", said.err);
    terminal.keys(CTRL_Q);
    let shown = terminal.until("this session has stopped");
    assert!(!shown.contains("the session goes on"), "{shown}");
    terminal.wait();
    home.start(&folder, &[]);
    let said = home.zrig(&folder, &["stop"]);
    assert!(said.good && said.err.contains(here), "{}", said.err);
    let said = home.zrig(&folder, &["stop"]);
    assert!(said.good && !said.err.contains(here), "{}", said.err);
}

/// Windows gives a folder that is made at once under the old name its old time of creation.
#[cfg(unix)]
#[test]
fn rig_ses_003_another_folder_under_the_old_name_needs_a_yes() {
    let home = Home::new("again");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let file = home.kept()[0].join("session.json");
    let about = || fs::read_to_string(&file).unwrap();
    // It is kept, so that its number is not used again.
    fs::rename(&folder, home.0.join("before")).unwrap();
    let (before, folder) = (about(), home.folder("app"));
    home.zrig(&folder, &[])
        .refused(&["is not the folder", "at a terminal"]);
    let terminal = home.terminal(&folder, &[]);
    terminal.until("Type yes to do so");
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");
    // Nor when the session has another provider than the one that is asked for.
    let other = before.replace("\"codex\"", "\"other\"");
    assert_ne!(other, before);
    fs::write(&file, &other).unwrap();
    home.zrig(&folder, &["--provider", "codex"])
        .refused(&["a session with other"]);
    assert_eq!(about(), other);
    fs::write(&file, &before).unwrap();

    let mut terminal = home.terminal(&folder, &[]);
    terminal.until("Type yes to do so");
    terminal.keys("yes\r");
    terminal.until("Press Enter to go on");
    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    assert_ne!(about(), before);
    assert!(home.zrig(&folder, &[]).good);
    assert_eq!(home.kept().len(), 1);
}

#[test]
fn rig_cfg_002_a_session_of_another_version_is_refused_and_left_alone() {
    let home = Home::new("version");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let file = home.kept()[0].join("session.json");
    let content = fs::read_to_string(&file).unwrap();
    let newer = content.replace("\"format\":1", "\"format\":2");
    assert_ne!(newer, content);
    fs::write(&file, &newer).unwrap();
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    let new = ["new", "--provider", "codex", "--program", &program, "--yes"];
    for arguments in [&[][..], &arguments, &new, &["stop"]] {
        home.zrig(&folder, arguments).refused(&["format 2"]);
    }
    let shown = home.list();
    assert_eq!(shown.len(), 1);
    assert!(shown[0].starts_with("unreadable"), "{shown:?}");
    assert!(shown[0].contains(file.to_str().unwrap()), "{shown:?}");

    // It says which folder it is for, so nobody is asked elsewhere.
    home.start(&home.folder("asked"), &[]);
    assert_eq!(home.kept().len(), 2);

    // Another one does not. A person can say that a folder has nothing to do with it.
    fs::write(&file, "").unwrap();
    let other = home.folder("other");
    home.zrig(&other, &arguments)
        .refused(&["session.json", "at a terminal"]);
    assert_eq!(home.kept().len(), 2);
    let mut terminal = home.terminal(&other, &arguments);
    terminal.until("Type yes to do so");
    terminal.keys("yes\r");
    terminal.until("Press Enter to go on");
    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    assert_eq!(home.kept().len(), 3);
    // Once, and only for that folder.
    assert!(home.zrig(&other, &[]).good);
    home.zrig(&home.folder("third"), &arguments)
        .refused(&["at a terminal"]);
    assert_eq!(home.kept().len(), 3);
    assert_eq!(fs::read_to_string(&file).unwrap(), "");
    // So that it can be stopped at the end.
    fs::write(&file, content).unwrap();
}

/// Everything in a directory, by name.
fn content(directory: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut all: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| (path.clone(), fs::read(path).unwrap()))
        .collect();
    all.sort();
    all
}

/// RIG-SES-001.
#[test]
fn starting_over_leaves_the_older_session_as_it_is() {
    let home = Home::new("new");
    let folder = home.folder("app");
    let program = program();
    let arguments = ["new", "--provider", "codex", "--program", &program, "--yes"];
    home.start(&folder, &["--phone"]);
    let old = home.kept()[0].clone();
    let phone = |session: &Path| {
        let file = fs::read(session.join("phone.json")).unwrap();
        serde_json::from_slice::<serde_json::Value>(&file).unwrap()
    };
    let paired = phone(&old);

    home.zrig(&folder, &["new"])
        .refused(&["with which provider", "zrig new --provider codex"]);
    home.zrig(&folder, &["new", "--provider", "other"])
        .refused(&["no provider \"other\""]);
    home.zrig(&folder, &["new", "--provider", "codex"])
        .refused(&["zrig stop"]);
    home.zrig(&folder, &arguments).refused(&["zrig stop"]);
    assert_eq!(home.kept(), std::slice::from_ref(&old));
    home.zrig(&folder, &["stop"]).says("stopped");
    home.zrig(&folder, &["new", "--provider", "codex"])
        .refused(&["codex was not found"]);
    assert_eq!(home.kept(), std::slice::from_ref(&old));

    let before = content(&old);
    let made = home.zrig(&folder, &arguments);
    assert!(made.good, "{}", made.err);
    assert!(made.err.contains("will be session 2 of ~"), "{}", made.err);
    // The phone was set up for the older one.
    let words = "set up for session 1 cannot enter the new one";
    assert!(made.err.contains(words), "{}", made.err);
    assert!(!made.err.contains("no answer"), "{}", made.err);
    let kept = home.kept();
    let new = kept.iter().find(|it| **it != old).unwrap();
    let states = || {
        let all = home.list();
        let all = all.iter().map(|line| {
            let older = line.contains("an older one");
            (line.split(' ').next().unwrap().to_owned(), older)
        });
        all.collect::<Vec<_>>()
    };
    let state = |word: &str, older| (word.to_owned(), older);
    assert_eq!(states(), [state("stopped", true), state("running", false)]);

    // From now on every command means the new one.
    home.zrig(&folder, &["stop"]).says("stopped");
    assert_eq!(states(), [state("stopped", true), state("stopped", false)]);
    assert!(home.zrig(&folder, &["--phone"]).good);
    assert_eq!(states(), [state("stopped", true), state("running", false)]);
    // What the phone knows does not fit it.
    let now = phone(new);
    assert_ne!(now["key"], paired["key"]);
    assert_ne!(now["session"], paired["session"]);

    home.zrig(&folder, &["stop"]).says("stopped");
    assert_eq!(states(), [state("stopped", true), state("stopped", false)]);
    assert_eq!(content(&old), before);
    assert_eq!(home.kept(), kept);
}

/// RIG-SES-001.
#[test]
fn a_damaged_session_does_not_keep_anybody_from_starting_over() {
    let home = Home::new("damaged");
    let folder = home.folder("app");
    let program = program();
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let old = home.kept()[0].clone();
    let logs = content(&old).into_iter().filter(|(path, _)| {
        let name = path.file_name().unwrap().to_str().unwrap();
        name.starts_with("log-")
    });
    let mut damaged = 0;
    for (path, mut bytes) in logs {
        // Behind the header, so that whole records come after it.
        if bytes.len() > 200 {
            bytes[100] ^= 1;
            fs::write(path, bytes).unwrap();
            damaged += 1;
        }
    }
    assert!(damaged > 0);
    let before = content(&old);
    let made = home.zrig(
        &folder,
        &["new", "--provider", "codex", "--program", &program, "--yes"],
    );
    assert!(made.good, "{}", made.err);
    assert!(made.err.contains("it is not known"), "{}", made.err);
    assert_eq!(content(&old), before);
    assert_eq!(home.kept().len(), 2);
}

/// RIG-SES-001: two providers never work in one folder, whoever is faster.
#[test]
fn starting_over_and_returning_at_once_leave_one_host() {
    let home = Home::new("race");
    let folder = home.folder("app");
    let program = program();
    home.start(&folder, &[]);
    let (mut newer, mut refused) = (0, 0);
    for round in 0..12_u64 {
        home.zrig(&folder, &["stop"]).says("stopped");
        let run = |arguments: &[&str]| {
            let mut child = Command::new(env!("CARGO_BIN_EXE_zrig"))
                .args(arguments)
                .current_dir(&folder)
                .envs(home.variables())
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            // A view goes on when its input ends, so it is told to leave.
            let _ = child.stdin.take().unwrap().write_all(b"detach\n");
            child
        };
        let back = || run(&["--yes", "--plain"]);
        let new = || run(&["new", "--provider", "codex", "--program", &program, "--yes"]);
        // Each is first in half of the rounds, by more and more.
        let pause = || std::thread::sleep(std::time::Duration::from_millis(round / 2 * 4));
        let (mut back, mut made) = if round % 2 == 0 {
            let back = back();
            pause();
            (back, new())
        } else {
            let made = new();
            pause();
            (back(), made)
        };
        let made = made.wait().unwrap();
        let _ = back.wait().unwrap();
        let list = home.list();
        let runs: Vec<_> = list.iter().filter(|it| it.starts_with("running")).collect();
        assert!(runs.len() <= 1, "round {round}: {list:?}");
        assert!(
            runs.iter().all(|it| !it.contains("an older one")),
            "round {round}: {list:?}"
        );
        if made.success() {
            newer += 1;
        } else {
            refused += 1;
        }
        assert_eq!(list.len(), 1 + newer, "round {round}: {list:?}");
        assert!(home.zrig(&folder, &[]).good);
    }
    println!("started over {newer} times, refused {refused} times");
}

/// RIG-SES-001, RIG-AUTH-003: nothing is made before somebody has agreed, and a stop from
/// another window in between counts.
#[cfg(unix)]
#[test]
fn starting_over_waits_for_a_yes() {
    let (home, folder) = with_a_session("over", Then::Start);
    let old = home.kept();
    let before = content(&old[0]);
    let program = program();
    let arguments = ["new", "--provider", "codex", "--program", &program];
    home.zrig(&folder, &arguments).refused(&["pressed Enter"]);
    let terminal = home.terminal(&folder, &arguments);
    terminal.until("Press Enter to go on");
    assert!(terminal.text().contains("will be session 2"));
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");
    assert_eq!(
        (home.kept(), content(&old[0])),
        (old.clone(), before.clone())
    );

    // Another window goes on with the older one in the meantime.
    let terminal = home.terminal(&folder, &arguments);
    terminal.until("Press Enter to go on");
    home.start(&folder, &[]);
    terminal.keys("\r");
    terminal.until("End it first");
    assert_eq!(home.kept(), old);
    home.zrig(&folder, &["stop"]).says("stopped");

    let mut terminal = home.terminal(&folder, &arguments);
    terminal.until("Press Enter to go on");
    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    assert_eq!(home.kept().len(), 2);
}

/// RIG-SES-001: the folder that the older session was for may still exist elsewhere.
#[cfg(unix)]
#[test]
fn starting_over_in_the_place_of_another_folder_needs_a_yes() {
    let home = Home::new("place");
    let folder = home.folder("app");
    let program = program();
    let arguments = ["new", "--provider", "codex", "--program", &program, "--yes"];
    home.start(&folder, &[]);
    fs::rename(&folder, home.0.join("before")).unwrap();
    let folder = home.folder("app");
    home.zrig(&folder, &arguments)
        .refused(&["old folder", "`zrig stop --yes`"]);
    home.zrig(&folder, &["stop", "--yes"]).says("stopped");
    home.zrig(&folder, &arguments).refused(&["at a terminal"]);
    assert_eq!(home.kept().len(), 1);
    let mut terminal = home.terminal(&folder, &arguments);
    terminal.until("Type yes to do so");
    assert!(
        terminal
            .text()
            .contains("not the folder that this session was for")
    );
    terminal.keys("yes\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    let list = home.list();
    assert!(list[0].contains("session 1") && list[0].contains("another folder has this name"));
    assert!(
        list[1].starts_with("running") && list[1].contains("session 2"),
        "{list:?}"
    );
}

/// The home folder is not a project. Only a person can decide that it is.
#[test]
fn a_folder_that_is_too_wide_needs_a_yes() {
    let home = Home::new("wide");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    home.zrig(&home.0, &arguments)
        .refused(&["not a single project", "at a terminal"]);
    for answer in ["y\r", "\r"] {
        let terminal = home.terminal(&home.0, &arguments);
        terminal.until("Type yes to do so");
        terminal.keys(answer);
        terminal.until("nothing was started or changed");
    }
    assert_eq!(home.kept(), [""; 0].map(PathBuf::from));

    let mut terminal = home.terminal(&home.0, &arguments);
    terminal.until("Type yes to do so");
    terminal.keys("yes\r");
    terminal.until("Press Enter to go on");
    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    // It is not asked again.
    assert!(home.zrig(&home.0, &[]).good);
    assert_eq!(home.kept().len(), 1);
}

/// The path of a socket is limited.
#[cfg(unix)]
#[test]
fn a_state_folder_with_a_long_path_is_refused_with_a_way_out() {
    let mut home = Home::new("long");
    let folder = home.folder("app");
    let short = home.0.clone();
    home.0 = short.join("x".repeat(100));
    fs::create_dir_all(home.0.join("empty")).unwrap();
    let program = program();
    home.zrig(&folder, &["--provider", "codex", "--program", &program])
        .refused(&["too long", "XDG_STATE_HOME"]);
    assert_eq!(home.kept(), [""; 0].map(PathBuf::from));
    drop(home);
    let _ = fs::remove_dir_all(short);
}

/// RIG-LIFE-001, RIG-AUTH-003: the view of a folder's session names that folder's command,
/// and it starts the provider over in the same host, after a yes. Who started an attached
/// host is not known, so no command is named there.
#[test]
fn rig_life_001_the_view_of_a_folder_names_its_commands() {
    const STEP: &str = "leave, then run `zrig` again.";
    let home = Home::new("over");
    let folder = home.folder("app");
    // The named program ends at once, so there is no provider.
    home.start(&folder, &["--phone"]);
    let session = home.kept().remove(0);
    home.until_ended(&session, 1);
    let leave = |mut terminal: Terminal| {
        terminal.keys(CTRL_Q);
        terminal.wait();
        terminal.until("zrig: the session goes on.");
    };
    let view = home.terminal(&folder, &[]);
    view.until("Codex exited with code 101.");
    until_words(&view, "A new start doesn't know this conversation.");
    // The host lets it in, also if nobody names it now.
    view.until("With --phone, a phone on this computer can");
    view.until("Press Enter to go on");
    assert_eq!(home.runs(&session, "run.starting"), 1, "nobody agreed yet");
    view.keys("\r");
    home.until_ended(&session, 2);
    view.until(STEP);

    let attached = home.terminal(&folder, &["attach", session.to_str().unwrap()]);
    attached.until("The provider ");
    // The rest of the screen is painted with it.
    let screen = attached.until("> (the provider is not ready)");
    assert!(!screen.contains("start over"), "{screen}");
    // Leaving an attached view says nothing.
    let mut attached = attached;
    attached.keys(CTRL_Q);
    attached.wait();
    leave(view);
    // Without a terminal nobody can agree, and the session is only shown.
    let shown = home.run(&folder, &[]);
    assert!(shown.good && shown.out.contains("exited with code 101"));
    assert_eq!(home.runs(&session, "run.starting"), 2);

    // A script can agree. What it shows then is the new run, however far that is.
    let agreed = home.zrig(&folder, &[]);
    assert!(agreed.good, "{}", agreed.err);
    home.until_ended(&session, 3);
}

/// RIG-AUTH-003, RIG-LIFE-001: somebody has installed the provider in another way since its
/// last run. The yes is for the one that would start now, and counts at once.
#[test]
fn a_yes_counts_after_the_program_has_moved() {
    let home = Home::new("moved");
    let folder = home.folder("app");
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    let [first, second] = ["empty", "empty2"].map(|path| home.folder(path).join(name));
    fs::copy(std::env::current_exe().unwrap(), &first).unwrap();
    let started = home.zrig(&folder, &["--provider", "codex"]);
    assert!(started.good, "{}", started.err);
    let session = home.kept().remove(0);
    home.until_ended(&session, 1);
    fs::rename(first, second).unwrap();
    assert!(home.zrig(&folder, &[]).good);
    home.until_ended(&session, 2);
    let terminal = home.terminal(&folder, &[]);
    terminal.until("Codex exited with code 101. The host goes on without it.");
    terminal.until("may still be running");
}

/// RIG-AUTH-003: the yes is for the program that was there when somebody was asked.
#[test]
fn a_program_that_is_updated_after_the_question_is_not_started() {
    let home = Home::new("updated");
    let folder = home.folder("app");
    let program = home.0.join(if cfg!(windows) { "p.exe" } else { "p" });
    let update = || {
        let new = home.0.join("new");
        fs::copy(std::env::current_exe().unwrap(), &new).unwrap();
        // As a real update does. A copy keeps the old time on Windows, and a file that gets
        // a name which was just in use even gets the time at which the old one was made.
        let file = fs::File::options().write(true).open(&new).unwrap();
        file.set_modified(std::time::SystemTime::now()).unwrap();
        drop(file);
        // Windows does not write over a program that runs, but it lets it be moved away.
        let _ = fs::rename(&program, home.0.join("old"));
        fs::rename(new, &program).unwrap();
    };
    update();
    let named = program.to_str().unwrap();
    let first = ["--provider", "codex", "--program", named];
    let ask = |arguments: &[&str]| {
        let terminal = home.terminal(&folder, arguments);
        terminal.until("Press Enter to go on");
        terminal
    };
    let leave = |mut terminal: Terminal| {
        terminal.keys(CTRL_Q);
        terminal.wait();
    };
    const WHY: &str = "is not the program that was there when somebody agreed";

    // For a host that is still to be started, and for one that goes on.
    for (run, arguments) in [(1, &first[..]), (3, &[])] {
        let terminal = ask(arguments);
        update();
        terminal.keys("\r");
        until_words(&terminal, WHY);
        let session = home.kept().remove(0);
        home.until_ended(&session, run);
        leave(terminal);
        // Whoever is asked now agrees to the new one.
        let terminal = ask(&[]);
        terminal.until("Codex could not be started.");
        terminal.until("The session's last note on it:");
        until_words(&terminal, WHY);
        terminal.keys("\r");
        home.until_ended(&session, run + 1);
        terminal.until("The provider exited with code 101");
        leave(terminal);
    }
}
