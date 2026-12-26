//! RIG-SES-003, RIG-AUTH-003, RIG-CFG-002: the commands for the sessions of folders. No
//! real provider takes part. The one that is named is this test program, which does not
//! know the arguments and ends at once. That is enough for a host and its views.

#[path = "../../zrig-host/tests/support/programs.rs"]
mod programs;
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

    fn variables(&self) -> [(&'static str, PathBuf); 10] {
        let path = ["empty", "empty2"].map(|name| self.0.join(name));
        // A test can make this one, and then the files of zrig are outside of the home.
        let me = Some(self.0.join("me")).filter(|me| me.exists());
        let me = me.unwrap_or_else(|| self.0.clone());
        [
            ("HOME", me.clone()),
            ("USERPROFILE", me.clone()),
            // zrig looks for a person's keys there too. Never in a real one.
            ("XDG_CONFIG_HOME", me.join(".config")),
            ("GH_CONFIG_DIR", me.join(".config/gh")),
            ("CODEX_HOME", me.join(".codex")),
            ("CLAUDE_CONFIG_DIR", me.join(".claude")),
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
        self.run_until(&[], folder, arguments, |_| true)
    }

    /// With these variables too. A view stays until it says how the run has ended.
    fn with(&self, more: &[(&str, &Path)], folder: &Path, arguments: &[&str]) -> Said {
        let views = arguments.contains(&"--plain");
        let ends = ["Nothing was started", "The provider exited"];
        self.run_until(more, folder, arguments, |said| {
            !views || ends.iter().any(|words| said.contains(words))
        })
    }

    fn run_until(
        &self,
        more: &[(&str, &Path)],
        folder: &Path,
        arguments: &[&str],
        is_enough: impl Fn(&str) -> bool,
    ) -> Said {
        // Files, because on Windows a host holds the pipes of the command that started it.
        // Of its own, because two commands may run at the same time.
        static RUNS: AtomicUsize = AtomicUsize::new(0);
        let run = RUNS.fetch_add(1, Ordering::Relaxed);
        let [out, err] = ["out", "err"].map(|name| self.0.join(format!("{name}{run}")));
        let mut child = Command::new(env!("CARGO_BIN_EXE_zrig"))
            .args(arguments)
            .current_dir(folder)
            .envs(self.variables())
            .envs(more.iter().copied())
            .stdin(Stdio::piped())
            .stdout(fs::File::create(&out).unwrap())
            .stderr(fs::File::create(&err).unwrap())
            .spawn()
            .unwrap();
        until("it has said enough", || {
            let has_ended = child.try_wait().unwrap().is_some();
            has_ended || is_enough(&fs::read_to_string(&out).unwrap())
        });
        // A view leaves then. Other commands do not read it.
        let _ = child.stdin.take().unwrap().write_all(b"detach\n");
        let good = child.wait().unwrap().success();
        let [out, err] = [out, err].map(|path| fs::read_to_string(path).unwrap());
        Said { good, out, err }
    }

    /// In the mode in which the provider reads by itself, where that can be had, unless
    /// `more` names one. A script has to name it.
    fn start(&self, folder: &Path, more: &[&str]) -> Said {
        let program = program();
        let mode = ["--mode", "reads_and_edits"];
        let is_named = more.contains(&"--mode") || !reads_here();
        let mode = if is_named { &[][..] } else { &mode };
        let all = [&["--provider", "codex", "--program", &program], mode, more].concat();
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

    /// What the only session says that its provider may do.
    fn mode(&self) -> String {
        let about = fs::read(self.kept()[0].join("session.json")).unwrap();
        let about: serde_json::Value = serde_json::from_slice(&about).unwrap();
        about["mode"].as_str().unwrap().to_owned()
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
    assert!(again.err.contains("  Commands: "), "{}", again.err);

    // Another one only while nothing runs.
    let other = home.0.join("another");
    programs::copy(program(), &other);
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
    let place = format!("zrig: start Codex in ~{sep}app?");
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

/// RIG-REN-001: what is to be read before a start, or on leaving, is not cut inside a word.
#[test]
fn rig_ren_001_what_is_said_around_a_view_breaks_between_words() {
    let home = Home::new("wrap");
    let folder = home.folder("app");
    let program = program();
    let arguments = [
        "--provider",
        "codex",
        "--mode",
        "edits",
        "--program",
        &program,
    ];
    // In a pipe each is one line, for whatever reads it.
    let piped = home.run(&folder, &arguments);
    let mut lines = piped.err.lines();
    let line = lines.find(|line| line.starts_with("  Commands:")).unwrap();
    let words: Vec<&str> = line.split_whitespace().collect();
    assert!(words.len() > 20, "{line}");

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

/// RIG-AUTH-003: whoever comes back to a provider that runs has read it.
#[cfg(unix)]
#[test]
fn nobody_is_asked_again_while_the_provider_runs() {
    let home = Home::new("runs");
    let folder = home.folder("app");
    let program = home.0.join("stays");
    // It says nothing, and ends with its input.
    programs::script(
        &program,
        "#!/bin/sh\nwhile read -r line; do :; done\n",
        0o700,
    );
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

/// RIG-AUTH-003: a pipe confirms nothing. Neither does a person who can't see the question.
#[test]
fn without_a_terminal_a_provider_starts_only_with_yes() {
    let home = Home::new("script");
    let folder = home.folder("app");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    for more in [&[][..], &["--plain"]] {
        let said = home.run(&folder, &[&arguments, more].concat());
        said.refused(&["zrig: start Codex in ~", "  Commands: ", "--yes replaces"]);
    }
    assert!(home.kept().is_empty());
    let said = home.run(&folder, &[&["--yes"], &arguments[..]].concat());
    assert!(said.good, "{}", said.err);
    assert!(said.err.contains("  Commands: "), "{}", said.err);
    // Whoever only comes back is not asked.
    assert!(home.run(&folder, &[]).good);
    home.zrig(&folder, &["stop"]).says("stopped");
    home.run(&folder, &[]).refused(&["--yes replaces"]);

    // The other questions need a person all the same.
    let me = home.folder("me");
    home.run(&me, &[&["--yes"], &arguments[..]].concat())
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

/// A folder in the home folder, as `zrig` names it.
fn in_home(name: &str) -> String {
    format!("~{}{name}", std::path::MAIN_SEPARATOR)
}

/// What `zrig` says of a host that may belong to the folder `app`.
fn could_be_app() -> String {
    format!("It could be {}", in_home("app"))
}

/// Whether the mode in which Codex reads by itself can be had here. The tests of the adapter
/// say where that is true.
fn reads_here() -> bool {
    use zrig_provider::Provider;
    zrig_provider_codex::Codex::default().can_run(zrig_provider::ApprovalPosture::AskToEdit)
}

/// Whether a command then sees what other programs were started with too, as on a Mac.
fn shows_other_programs() -> bool {
    zrig_provider_codex::shows_other_programs(&zrig_provider::current_host())
}

/// Whether a new session with Codex gets that mode without anybody naming it.
fn reads_by_default() -> bool {
    reads_here() && !shows_other_programs()
}

/// The rows that zrig says before a start in that mode.
fn reads() -> Vec<&'static str> {
    let mut rows = READS.to_vec();
    if shows_other_programs() {
        rows.splice(
            2..2,
            [
                "  A command can read other programs' command lines and variables, where keys",
                "  can be. That goes to OpenAI too.",
            ],
        );
    }
    rows
}

const READS: [&str; 6] = [
    "  Reading: unasked, also outside the project. Pictures and .env files too.",
    "  All goes to OpenAI. Kept out: zrig's own files, common places for keys.",
    "  MCP servers: off, on in edits.",
    "  Edits: Codex asks you before each. If it isn't 0.179.0, the session ends.",
    "  Commands: no writing, no network. Project's AGENTS.md: only if Codex opens it.",
    "  Your own Codex rules and hooks can let edits and commands through unasked.",
];

/// The rows of the older mode.
fn asks_first() -> String {
    let here = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let edits = if ["linux-aarch64", "macos-aarch64"].contains(&here.as_str()) {
        "Codex asks you before each. zrig refuses them if it isn't 0.179.0.".to_owned()
    } else {
        format!("zrig refuses them all. They haven't been checked on {here}.")
    };
    [
        &*format!("  Edits: {edits}"),
        "  Commands: zrig refuses them, so Codex can't read text files or the project's \
         AGENTS.md: put what it needs into your message.",
        "  Pictures: opened unasked, also outside the project. They go to OpenAI.",
        "  Codex's web search, apps, plugins and image generation are off.",
        "  MCP servers you've set up in Codex can run without asking.",
        READS[5],
    ]
    .join("\n")
}

/// RIG-AUTH-003: zrig promises nothing that was not checked on this system.
#[test]
fn the_words_before_the_start_are_true_on_this_computer() {
    let home = Home::new("words");
    let program = program();
    let start = ["--provider", "codex", "--program", &program];
    let mut terminal = home.terminal(&home.folder("app"), &start);
    terminal.until("Press Enter to go on");
    terminal.keys("\r");
    let shown = terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    let mode = if reads_by_default() {
        "reads_and_edits"
    } else {
        "edits"
    };
    assert_eq!(home.mode(), mode, "{shown}");
}

const NOT_BY_YES: &str = "--yes alone doesn't let Codex read by itself";

/// RIG-AUTH-003: nobody reads what a script prints, so it has to name the mode in which the
/// provider reads by itself.
#[test]
fn yes_alone_does_not_let_a_provider_read_by_itself() {
    let home = Home::new("alone");
    let program = program();
    let start = ["--provider", "codex", "--program", &program];
    let said = home.zrig(&home.folder("app"), &start);
    assert!(said.good, "{}", said.err);
    assert!(said.err.contains(&asks_first()), "{}", said.err);
    assert_eq!(
        said.err.contains(NOT_BY_YES),
        reads_by_default(),
        "{}",
        said.err
    );
    assert_eq!(home.mode(), "edits");

    let home = Home::new("named");
    let folder = home.folder("app");
    let said = home.start(&folder, &["--mode", "edits"]);
    assert!(!said.err.contains(NOT_BY_YES), "{}", said.err);
    assert_eq!(home.mode(), "edits");
    if !reads_here() {
        return;
    }
    let home = Home::new("both");
    let folder = home.folder("app");
    let said = home.start(&folder, &["--mode", "reads_and_edits"]);
    assert!(said.err.contains(&reads().join("\n")), "{}", said.err);
    assert!(!said.err.contains(NOT_BY_YES), "{}", said.err);
    assert_eq!(home.mode(), "reads_and_edits");
    // It is said only where a session is made.
    let said = home.zrig(&folder, &[]);
    assert!(said.good && !said.err.contains(NOT_BY_YES), "{}", said.err);
    assert_eq!(home.mode(), "reads_and_edits");
}

/// RIG-AUTH-003, RIG-REN-001: more than this nobody reads before every start.
#[test]
fn what_is_read_before_a_start_is_a_few_rows_and_a_question() {
    if !reads_here() {
        return;
    }
    let home = Home::new("short");
    let folder = home.folder("app");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    let named = ["--mode", "reads_and_edits"];
    let terminal = home.terminal_of(80, &folder, &[&arguments[..], &named].concat());
    let shown = terminal.until("Press Enter to go on");
    let rows: Vec<&str> = shown.lines().map(str::trim_end).collect();
    assert!(rows[0].starts_with("zrig: start Codex in ~"), "{shown}");
    let end = 1 + reads().len();
    assert_eq!(rows[1..end], reads(), "{shown}");
    assert!(rows[end].starts_with("  Program:"), "{shown}");
    terminal.keys("\u{3}");
}

const OTHER_WAY: &str = "Go on in the new way?";

/// A session that was made before Codex could read by itself, and its folder. Its host has
/// stopped.
fn an_older_session(name: &str) -> (Home, PathBuf) {
    let home = Home::new(name);
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let file = home.kept()[0].join("session.json");
    let content = fs::read_to_string(&file).unwrap();
    let older = content.replace("\"reads_and_edits\"", "\"edits\"");
    fs::write(&file, older).unwrap();
    (home, folder)
}

/// RIG-AUTH-003: where a command would see more of other programs, nobody is asked to
/// change over. Whoever names the mode still gets the question.
#[test]
fn an_older_session_is_asked_nothing_where_commands_see_more() {
    if !reads_here() || !shows_other_programs() {
        return;
    }
    let (home, folder) = an_older_session("unasked");
    let terminal = home.terminal(&folder, &[]);
    let shown = terminal.until("Press Enter to go on");
    assert!(!shown.contains(OTHER_WAY), "{shown}");
    terminal.keys("\u{3}");
    drop(terminal);
    let terminal = home.terminal(&folder, &["--mode", "reads_and_edits"]);
    let shown = terminal.until(OTHER_WAY);
    assert!(shown.contains("command lines and variables"), "{shown}");
    terminal.keys("\u{3}");
}

/// RIG-AUTH-003: what a session may do changes only after a yes, and only when it starts.
#[test]
fn an_older_session_reads_by_itself_only_after_a_yes() {
    if !reads_by_default() {
        return;
    }
    let (home, folder) = an_older_session("reads");
    let file = home.kept()[0].join("session.json");
    let before = fs::read(&file).unwrap();
    let all = || home.kept()[0].read_dir().unwrap().count();
    let files = all();

    // A yes alone isn't enough: whoever leaves then has started nothing.
    for leaves in ["no\r", "\u{3}"] {
        let terminal = home.terminal(&folder, &[]);
        let shown = terminal.until(OTHER_WAY);
        for words in [
            "Codex reads without asking, also outside the project",
            "What it reads goes to OpenAI",
            "Your MCP servers are off then",
            "asks you before each edit",
        ] {
            assert!(shown.contains(words), "{shown}");
        }
        assert!(!shown.contains("zrig: start Codex"), "{shown}");
        terminal.keys("yes\r");
        let shown = terminal.until("Press Enter to go on");
        assert!(shown.contains(READS[0]), "{shown}");
        terminal.keys(leaves);
        if leaves == "no\r" {
            terminal.until("nothing was started or changed");
        }
        assert_eq!((fs::read(&file).unwrap(), all()), (before.clone(), files));
    }
    // Neither is leaving at the question itself.
    let terminal = home.terminal(&folder, &[]);
    terminal.until(OTHER_WAY);
    terminal.keys("\u{3}");
    drop(terminal);
    assert_eq!((fs::read(&file).unwrap(), all()), (before, files));

    let mut terminal = home.terminal(&folder, &[]);
    terminal.until(OTHER_WAY);
    terminal.keys("yes\r");
    terminal.until("Press Enter to go on");
    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    assert_eq!(home.mode(), "reads_and_edits");
    // Nobody is asked again.
    home.zrig(&folder, &["stop"]).says("stopped");
    let shown = home.terminal(&folder, &[]).until("Press Enter to go on");
    assert!(!shown.contains(OTHER_WAY), "{shown}");
}

/// RIG-AUTH-003: any word but yes leaves the session as it is, and zrig asks this once.
#[test]
fn an_older_session_goes_on_as_it_was_after_a_no() {
    if !reads_by_default() {
        return;
    }
    let (home, folder) = an_older_session("keeps");
    let file = home.kept()[0].join("session.json");
    let before = fs::read(&file).unwrap();
    // Until a start follows, nobody has decided anything.
    for (leaves, asked) in [("no\r", true), ("\r", true), ("\r", false)] {
        let mut terminal = home.terminal(&folder, &[]);
        if asked {
            terminal.until(OTHER_WAY);
            terminal.keys("y\r");
        }
        let shown = terminal.until("Press Enter to go on");
        assert_eq!(shown.contains(OTHER_WAY), asked, "{shown}");
        assert!(
            shown.contains("zrig refuses them, so Codex can't read text files"),
            "{shown}"
        );
        terminal.keys(leaves);
        if leaves == "\r" {
            terminal.until("The provider exited");
            terminal.keys(CTRL_Q);
            terminal.until("the session goes on");
            terminal.wait();
            home.zrig(&folder, &["stop"]).says("stopped");
        } else {
            terminal.until("nothing was started or changed");
        }
        assert_eq!(fs::read(&file).unwrap(), before);
    }
}

/// RIG-AUTH-003: `--yes` is for the start. It answers nothing about the mode, and neither
/// does a pipe. A host that goes on keeps the mode that it was started with.
#[test]
fn only_a_person_changes_the_mode_of_an_older_session() {
    if !reads_here() {
        return;
    }
    let (home, folder) = an_older_session("script");
    let file = home.kept()[0].join("session.json");
    let before = fs::read(&file).unwrap();
    home.run(&folder, &[]).refused(&["--yes replaces"]);
    let said = home.run(&folder, &["--yes"]);
    assert!(said.good, "{}", said.err);
    assert!(said.err.contains(&asks_first()), "{}", said.err);
    assert!(!said.err.contains(OTHER_WAY), "{}", said.err);
    // Its provider has ended, and another start in this host is no other mode.
    let session = home.kept().remove(0);
    home.until_ended(&session, 2);
    let terminal = home.terminal(&folder, &[]);
    let shown = terminal.until("Press Enter to go on");
    assert!(!shown.contains(OTHER_WAY), "{shown}");
    assert!(!shown.contains("  Reading: "), "{shown}");
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");
    home.zrig(&folder, &["stop"]).says("stopped");
    // Also at a terminal.
    let terminal = home.terminal(&folder, &["--yes"]);
    let shown = terminal.until("The provider exited");
    assert!(!shown.contains(OTHER_WAY), "{shown}");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    home.zrig(&folder, &["stop"]).says("stopped");
    assert_eq!(fs::read(&file).unwrap(), before);
    // None of this was an answer.
    if reads_by_default() {
        home.terminal(&folder, &[]).until(OTHER_WAY);
    }
}

/// RIG-AUTH-003, RIG-SES-003: two windows, and one changes the mode while the other waits.
/// What the other one has agreed to is not what would start then.
#[test]
fn a_yes_to_the_old_mode_does_not_start_the_new_one() {
    if !reads_by_default() {
        return;
    }
    for (first, second) in [("yes\r", "no\r"), ("no\r", "yes\r")] {
        let (home, folder) = an_older_session(&format!("two-{}", first.len()));
        let answered = |answer: &str| {
            let terminal = home.terminal(&folder, &[]);
            terminal.until(OTHER_WAY);
            terminal.keys(answer);
            terminal.until("Press Enter to go on");
            terminal
        };
        let (one, two) = (answered(first), answered(second));
        two.keys("\r");
        two.until("The provider exited");
        two.keys(CTRL_Q);
        two.until("the session goes on");
        let mode = home.mode();
        assert_eq!(mode == "reads_and_edits", second == "yes\r");
        one.keys("\r");
        if first == "yes\r" {
            // Its host runs in the old mode.
            one.until("End it first");
        } else {
            one.until("has changed since somebody was asked");
        }
        assert_eq!(home.mode(), mode);
        assert_eq!(home.runs(&home.kept()[0], "run.starting"), 2);
    }
}

/// RIG-AUTH-003, RIG-CFG-002: the way back needs no question, because the provider only asks
/// more then. If zrig has not checked a new version of the provider, there has to be one.
#[test]
fn a_session_can_go_back_to_the_older_mode() {
    if !reads_here() {
        return;
    }
    let home = Home::new("back");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    let back = ["--mode", "edits"];
    // Its host keeps the mode that it was started with.
    home.zrig(&folder, &back).refused(&["End it first"]);
    assert_eq!(home.mode(), "reads_and_edits");
    home.zrig(&folder, &["stop"]).says("stopped");
    let said = home.zrig(&folder, &back);
    assert!(
        said.good && said.err.contains(&asks_first()),
        "{}",
        said.err
    );
    assert_eq!(home.mode(), "edits");
    home.zrig(&folder, &["stop"]).says("stopped");
    // They have decided, so nobody asks them.
    let terminal = home.terminal(&folder, &[]);
    let shown = terminal.until("Press Enter to go on");
    assert!(!shown.contains(OTHER_WAY), "{shown}");
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");

    // Forward again only with a yes to exactly that, whatever else is named.
    let forward = ["--yes", "--mode", "reads_and_edits"];
    home.run(&folder, &forward)
        .refused(&["only somebody at a terminal"]);
    assert_eq!(home.mode(), "edits");
    let terminal = home.terminal(&folder, &forward);
    let shown = terminal.until(OTHER_WAY);
    assert!(shown.contains("What it reads goes to OpenAI"), "{shown}");
    assert_eq!(home.mode(), "edits");
    terminal.keys("yes\r");
    terminal.until("The provider exited");
    assert_eq!(home.mode(), "reads_and_edits");
}

/// RIG-AUTH-003: a session that `zrig new` makes has its own mode, and the rows before the
/// start are about that one. The older session keeps the one that it had.
#[test]
fn another_session_in_a_folder_has_a_mode_of_its_own() {
    let home = Home::new("newmode");
    let folder = home.folder("app");
    let program = program();
    home.start(&folder, &["--mode", "edits"]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let first = home.kept().remove(0);
    let before = fs::read(first.join("session.json")).unwrap();
    let mode_of = |session: &Path| {
        let about = fs::read(session.join("session.json")).unwrap();
        let about: serde_json::Value = serde_json::from_slice(&about).unwrap();
        about["mode"].as_str().unwrap().to_owned()
    };
    let new = ["new", "--provider", "codex", "--program", &program, "--yes"];
    home.run(&folder, &[&new[..], &["--mode", "sandbox"]].concat())
        .refused(&["no mode \"sandbox\""]);
    let mut known = vec![first.clone()];
    let mut cases = vec![
        // In a script nobody reads what `zrig` says first.
        (&[][..], "edits", asks_first(), reads_by_default()),
        (&["--mode", "edits"], "edits", asks_first(), false),
    ];
    if reads_here() {
        let named = "reads_and_edits";
        cases.push((
            &["--mode", "reads_and_edits"],
            named,
            reads().join("\n"),
            false,
        ));
    }
    for (named, mode, rows, how) in cases {
        let said = home.run(&folder, &[&new[..], named].concat());
        assert!(said.good && said.err.contains(&rows), "{}", said.err);
        assert_eq!(said.err.contains(NOT_BY_YES), how, "{}", said.err);
        let mut all = home.kept();
        all.retain(|it| !known.contains(it));
        assert_eq!(mode_of(&all[0]), mode);
        known.append(&mut all);
        home.zrig(&folder, &["stop"]).says("stopped");
    }
    assert_eq!(fs::read(first.join("session.json")).unwrap(), before);
}

/// RIG-AUTH-003, RIG-CFG-002: a mode is named because of what it allows, so another one
/// never takes its place.
#[test]
fn a_named_mode_is_that_one_or_nothing_starts() {
    let home = Home::new("mode");
    let folder = home.folder("app");
    for unknown in ["sandbox", "Edits", ""] {
        let program = program();
        let start = ["--provider", "codex", "--program", &program];
        let said = home.zrig(&folder, &[&start[..], &["--mode", unknown]].concat());
        said.refused(&[
            &format!("no mode \"{unknown}\""),
            "There is: reads_and_edits, edits",
        ]);
    }
    if !reads_here() {
        let program = program();
        let start = ["--provider", "codex", "--program", &program];
        home.zrig(
            &folder,
            &[&start[..], &["--mode", "reads_and_edits"]].concat(),
        )
        .refused(&["not been checked on this system"]);
    }
    assert!(home.kept().is_empty());
    home.start(&folder, &["--mode", "edits"]);
    assert_eq!(home.mode(), "edits");
    // Neither while its host runs nor after that.
    for _ in 0..2 {
        home.zrig(&folder, &["--mode", "sandbox"])
            .refused(&["no mode \"sandbox\""]);
        home.zrig(&folder, &["stop"]);
    }
    assert_eq!(home.runs(&home.kept()[0], "run.starting"), 1);
}

/// RIG-AUTH-003: a provider that reads by itself is kept out of the places for keys. So it
/// can't work in one of them, and zrig says that before anything starts.
#[test]
fn nobody_reads_by_itself_in_a_place_for_keys() {
    if !reads_here() {
        return;
    }
    let home = Home::new("keys");
    let me = home.folder("me");
    let folder = me.join(".ssh").join("app");
    fs::create_dir_all(&folder).unwrap();
    let program = program();
    let start = ["--provider", "codex", "--program", &program];
    home.zrig(
        &folder,
        &[&start[..], &["--mode", "reads_and_edits"]].concat(),
    )
    .refused(&["one of the places for keys", "`--mode edits` can be used"]);
    assert!(home.kept().is_empty());
    let said = home.zrig(&folder, &start);
    assert!(
        said.good && said.err.contains(&asks_first()),
        "{}",
        said.err
    );
    assert_eq!(home.mode(), "edits");
    home.zrig(&folder, &["stop"]).says("stopped");
    // Nobody is asked about a mode that can't be had here.
    let terminal = home.terminal(&folder, &[]);
    let shown = terminal.until("Press Enter to go on");
    assert!(!shown.contains(OTHER_WAY), "{shown}");
    terminal.keys("no\r");
    terminal.until("nothing was started or changed");
}

/// RIG-AUTH-003: a host can start the provider again days later. The places for keys are
/// those that there are by then.
#[cfg(unix)]
#[test]
fn each_run_is_kept_out_of_the_places_for_keys_that_there_are() {
    if !reads_here() {
        return;
    }
    let home = Home::new("places");
    let (me, folder) = (home.folder("me"), home.folder("app"));
    let program = home.0.join("says");
    programs::script(&program, "#!/bin/sh\necho \"$@\" > \"$0.said\"\n", 0o700);
    let closed = || {
        let said = fs::read_to_string(home.0.join("says.said")).unwrap();
        [".ssh", ".aws"].map(|name| {
            let place = me.join(name).to_str().unwrap().to_owned();
            said.contains(&format!("{place}\"=\"deny\""))
        })
    };
    fs::create_dir(me.join(".ssh")).unwrap();
    let program = program.to_str().unwrap();
    let start = ["--provider", "codex", "--program", program];
    let start = [&start[..], &["--mode", "reads_and_edits"]].concat();
    assert!(home.zrig(&folder, &start).good);
    let session = home.kept().remove(0);
    home.until_ended(&session, 1);
    assert_eq!(closed(), [true, false]);
    let host = || {
        let said = fs::read(session.with_added_extension("host")).unwrap();
        let said: serde_json::Value = serde_json::from_slice(&said).unwrap();
        said["id"].as_str().unwrap().to_owned()
    };
    let first = host();

    fs::remove_dir(me.join(".ssh")).unwrap();
    fs::create_dir(me.join(".aws")).unwrap();
    assert!(home.zrig(&folder, &[]).good);
    home.until_ended(&session, 2);
    assert_eq!(host(), first);
    assert_eq!(closed(), [false, true]);
}

/// RIG-CFG-002, RIG-AUTH-003: this is what an older zrig meets in a session of this one. It
/// must not start the provider in some other mode.
#[test]
fn a_mode_that_zrig_does_not_know_is_refused_and_left_alone() {
    let (home, folder) = an_older_session("unknown");
    let file = home.kept()[0].join("session.json");
    let content = fs::read_to_string(&file).unwrap();
    let without = content.replace("\"mode\":\"edits\",", "");
    let unknown = content.replace("\"mode\":\"edits\"", "\"mode\":\"newer\"");
    for (changed, why) in [(unknown, "newer"), (without, "mode")] {
        assert_ne!(changed, content);
        fs::write(&file, &changed).unwrap();
        home.zrig(&folder, &[]).refused(&["cannot use it", why]);
        assert!(home.list()[0].starts_with("unreadable"));
        assert_eq!(fs::read_to_string(&file).unwrap(), changed);
    }
    fs::write(&file, content).unwrap();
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
    let first = home.kept()[0].clone();
    let said = first.with_added_extension("host");
    home.start(&home.folder("b"), &[]);
    // Its host writes this file once more when its provider has ended, over what the test
    // has damaged.
    home.until_ended(&first, 1);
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
    in_the_place_of_a_host_of(&home.kept()[0], ready, stop)
}

fn in_the_place_of_a_host_of(directory: &Path, ready: bool, stop: bool) -> fs::File {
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
            until_it_has_surely_looked();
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
        let ends = [
            "The provider exited",
            "has changed since somebody was asked",
        ];
        // One reading of both for everything: a window that redraws can lack a line for a
        // moment.
        let mut said = [String::new(), String::new()];
        until("both have an answer", || {
            said = [windows[0].text(), windows[1].text()];
            said.iter()
                .all(|text| ends.iter().any(|words| text.contains(words)))
        });
        for words in ends {
            let count = said.iter().filter(|text| text.contains(words)).count();
            assert_eq!(count, 1, "{words}: {said:?}");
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
        // For a moment the first one can have been in the way. It has started nothing. If its
        // host was there right after the takeover, the second one is asked once more.
        let mut asked_again = false;
        until("the second one has an answer", || {
            let said = second.text();
            if !asked_again && said.contains("has ended in the meantime") {
                asked_again = true;
                second.keys("\r");
            }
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
        let before = having_said(home, "still waiting for the host to end");
        let opens = scope.spawn(move || home.zrig(folder, &another));
        until("it waits for the end", || {
            having_said(home, "still waiting for the host to end") > before
        });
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

/// For a `zrig` that waits for a starting host, which shows nowhere. Under a tracer, as in a
/// build whose programs are recorded, its way there takes many times as long.
fn until_it_has_surely_looked() {
    let status = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mut tracer = status
        .lines()
        .filter_map(|it| it.strip_prefix("TracerPid:"));
    let is_traced = tracer.any(|it| it.trim() != "0");
    std::thread::sleep(std::time::Duration::from_millis(if is_traced {
        5000
    } else {
        500
    }));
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
    // With `--yes`, which is how these commands run, that is the first thing it says.
    having_said(home, "zrig: the folder is ")
}

/// How many of the commands that have run here have said this.
fn having_said(home: &Home, words: &str) -> usize {
    let files = fs::read_dir(&home.0).unwrap().map(|it| it.unwrap().path());
    let said = files.filter_map(|file| fs::read_to_string(file).ok());
    said.filter(|it| it.contains(words)).count()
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

const STOPPED: &str = "zrig wasn't running this session when this was read";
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
        terminal.until("A new start doesn't know this conversation.");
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
    // No turn ran here, so there is nothing to show before the next start.
    let here = "Here, `zrig` starts it again.";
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

/// RIG-SES-001: whoever stops a host is told that the session is shown, only where there is
/// something to show.
#[test]
fn after_a_stop_only_a_session_with_something_in_it_is_said_to_be_shown() {
    let shows = "Here, `zrig` shows it, and can start it again.";
    let home = Home::new("shows");
    let folder = home.folder("app");
    let session = home.with_a_conversation(&folder, false);
    let started = home.runs(&session, "run.starting");
    assert!(home.zrig(&folder, &[]).good);
    assert_eq!(home.runs(&session, "run.starting"), started + 1);
    let said = home.zrig(&folder, &["stop"]);
    assert!(said.good && said.err.contains(shows), "{}", said.err);
    // And it does.
    home.run(&folder, &[]).says(STOPPED);
}

/// RIG-SES-003: also if it is made at once, and has the old one's time.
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

/// A folder whose first session has ended and whose second one runs, and their files.
fn two_sessions(home: &Home, folder: &Path) -> [PathBuf; 2] {
    home.start(folder, &[]);
    let first = home.kept()[0].clone();
    home.zrig(folder, &["stop"]).says("stopped");
    let said = home.zrig(folder, &another(&program()));
    assert!(said.good, "{}", said.err);
    let second = home.kept().into_iter().find(|it| *it != first).unwrap();
    [first, second].map(|session| session.join("session.json"))
}

fn another(program: &str) -> [&str; 6] {
    ["new", "--provider", "codex", "--program", program, "--yes"]
}

/// RIG-SES-001, RIG-CFG-002: whichever session of the folder can't be read, a person can end
/// the host that runs there. The file is named and stays as it is.
#[test]
fn a_host_can_be_stopped_although_a_session_cannot_be_read() {
    let home = Home::new("deaf");
    let folder = home.folder("app");
    let files = two_sessions(&home, &folder);
    for file in &files {
        let content = fs::read_to_string(file).unwrap();
        let newer = content.replace("\"format\":1", "\"format\":2");
        assert_ne!(newer, content);
        fs::write(file, &newer).unwrap();
        // It is still not known which one is current, so nothing starts.
        home.zrig(&folder, &[]).refused(&["format 2"]);
        home.zrig(&folder, &another(&program()))
            .refused(&["format 2"]);
        let said = home.zrig(&folder, &["stop"]);
        assert!(said.good && said.out.contains("stopped"), "{}", said.err);
        assert!(said.err.contains(file.to_str().unwrap()), "{}", said.err);
        assert_eq!(fs::read_to_string(file).unwrap(), newer);
        fs::write(file, content).unwrap();
        assert!(home.list().iter().all(|it| it.starts_with("stopped")));
        assert!(home.zrig(&folder, &["--program", &program()]).good);
    }
    home.zrig(&folder, &["stop"]).says("stopped");
}

/// RIG-SES-003: nor does that end the host of a folder that another one has replaced.
#[cfg(unix)]
#[test]
fn an_unreadable_session_of_a_replaced_folder_is_stopped_only_with_yes() {
    let home = Home::new("deaf2");
    let (folder, renamed) = (home.folder("app"), home.0.join("renamed"));
    home.start(&folder, &[]);
    let file = home.kept()[0].join("session.json");
    let content = fs::read_to_string(&file).unwrap();
    fs::rename(&folder, &renamed).unwrap();
    let folder = home.folder("app");
    fs::write(&file, content.replace("\"format\":1", "\"format\":2")).unwrap();
    let runs = || background_runs(&home, &file, &content);
    home.zrig(&folder, &["stop"]).refused(&["zrig stop --yes"]);
    assert!(runs());
    // Its own folder is still the same one, under another name.
    home.zrig(&renamed, &["stop"]).says("stopped");
    assert!(!runs());
    fs::write(&file, content).unwrap();
}

/// What `zrig list` says about the session once its file can be read.
#[cfg(unix)]
fn background_runs(home: &Home, file: &Path, readable: &str) -> bool {
    let was = fs::read(file).unwrap();
    fs::write(file, readable).unwrap();
    let list = home.list();
    fs::write(file, was).unwrap();
    list[0].starts_with("running")
}

/// RIG-SES-001, RIG-CFG-002: a file that doesn't even name its folder could be that of the
/// current session. So zrig names it before it goes on with an older one, and asks before
/// it makes another one.
#[test]
fn an_older_session_does_not_silently_become_the_current_one() {
    let home = Home::new("older");
    let folder = home.folder("app");
    let program = program();
    let [_, file] = two_sessions(&home, &folder);
    let content = fs::read_to_string(&file).unwrap();
    let named = file.to_str().unwrap();
    fs::write(&file, "").unwrap();

    // Its host still runs: a second provider must not start next to it.
    home.zrig(&folder, &[])
        .refused(&[named, &could_be_app(), "zrig stop \""]);
    let terminal = home.terminal(&folder, &["--yes"]);
    let shown = terminal.until("zrig stop");
    assert!(!shown.contains("Type yes"), "{shown}");
    // In a script a stop can't end it, and says so.
    let said = home.zrig(&folder, &["stop"]);
    assert!(
        said.out.contains("no other host is running"),
        "{}",
        said.out
    );
    assert!(said.err.contains(named), "{}", said.err);
    let terminal = home.terminal(&folder, &["stop"]);
    terminal.until("Type yes to do so");
    terminal.keys("yes\r");
    terminal.until("zrig: stopped");

    // Nobody can make a third one by accident.
    home.zrig(&folder, &another(&program))
        .refused(&[named, "at a terminal"]);
    assert_eq!(home.kept().len(), 2);
    let said = home.zrig(&folder, &[]);
    assert!(said.good && said.err.contains(named), "{}", said.err);
    assert_eq!(fs::read_to_string(&file).unwrap(), "");
    home.zrig(&folder, &["stop"]).says("stopped");
    fs::write(&file, content).unwrap();
}

/// RIG-SES-001, RIG-SES-003: a file that can be read again makes its session the current one
/// again. The host of the older one, which was started meanwhile, must not stay unseen.
#[test]
fn a_repaired_file_leads_to_no_second_host() {
    let home = Home::new("repair");
    let folder = home.folder("app");
    let [_, file] = two_sessions(&home, &folder);
    home.zrig(&folder, &["stop"]).says("stopped");
    let content = fs::read_to_string(&file).unwrap();
    fs::write(&file, "").unwrap();
    assert!(home.zrig(&folder, &["--program", &program()]).good);
    fs::write(&file, content).unwrap();

    let running = || {
        home.list()
            .iter()
            .filter(|it| it.starts_with("running"))
            .count()
    };
    let program = program();
    for arguments in [&[][..], &another(&program)] {
        home.zrig(&folder, arguments).refused(&[
            "still runs for this folder",
            "session 1",
            "`zrig stop`",
        ]);
        assert_eq!(running(), 1);
    }
    home.zrig(&folder, &["stop"]).says("stopped");
    assert_eq!(running(), 0);
    let said = home.zrig(&folder, &["--program", &program]);
    assert!(said.good, "{}", said.err);
    assert_eq!(running(), 1);
}

/// RIG-SES-001: whichever one comes first, a stop that fails for one session still reaches
/// the host of the other, and it is not said that all went well.
#[test]
fn a_stop_that_fails_for_one_session_still_reaches_the_other() {
    let home = Home::new("halfway");
    let folder = home.folder("app");
    let files = two_sessions(&home, &folder);
    let [first, second] = files.clone().map(|file| {
        let session = file.parent().unwrap().to_owned();
        (session.with_added_extension("host"), file)
    });
    let stop_without = |host: &Path, other: &str| {
        let kept = host.with_added_extension("kept");
        fs::rename(host, &kept).unwrap();
        // Nothing can be said there.
        fs::create_dir(host).unwrap();
        let said = home.zrig(&folder, &["stop"]);
        assert!(!said.good && !said.out.contains("stopped"), "{}", said.out);
        let list = home.list();
        let its = list.iter().find(|it| it.contains(other)).unwrap();
        assert!(its.starts_with("stopped"), "{list:?}");
        fs::remove_dir(host).unwrap();
        fs::rename(kept, host).unwrap();
    };
    stop_without(&first.0, "session 2");

    // Now the older one runs.
    let content = fs::read_to_string(&second.1).unwrap();
    fs::write(&second.1, "").unwrap();
    assert!(home.zrig(&folder, &["--program", &program()]).good);
    fs::write(&second.1, content).unwrap();
    stop_without(&second.0, "session 1");
}

/// RIG-SES-003: the same if the older session was for another folder with this name.
#[cfg(unix)]
#[test]
fn a_replaced_folder_leads_to_no_second_host() {
    let home = Home::new("repair2");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    let old = home.kept()[0].clone();
    home.zrig(&folder, &["stop"]).says("stopped");
    fs::rename(&folder, home.0.join("before")).unwrap();
    let folder = home.folder("app");
    let program = program();
    let terminal = home.terminal(&folder, &another(&program));
    terminal.until("Type yes to do so");
    terminal.keys("yes\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    let new = home.kept().into_iter().find(|it| *it != old).unwrap();
    let file = new.join("session.json");
    let content = fs::read_to_string(&file).unwrap();
    fs::write(&file, "").unwrap();
    let named = file.to_str().unwrap();
    home.zrig(&folder, &[])
        .refused(&[named, "can't tell which folder", "zrig stop \""]);
    let terminal = home.terminal(&folder, &["--yes"]);
    let shown = terminal.until("zrig stop");
    assert!(!shown.contains("Type yes"), "{shown}");
    fs::write(&file, content).unwrap();
    home.zrig(&folder, &["stop"]).says("stopped");
}

/// RIG-SES-003: a folder that was renamed while its host runs is still the same one.
#[cfg(unix)]
#[test]
fn a_folder_renamed_while_its_host_runs_gets_no_second_one() {
    let home = Home::new("renamed");
    let (folder, renamed) = (home.folder("app"), home.0.join("renamed"));
    home.start(&folder, &[]);
    fs::rename(&folder, &renamed).unwrap();
    let program = program();
    let start = ["--provider", "codex", "--program", &program];
    home.zrig(&renamed, &start)
        .refused(&["still runs for this folder", "`zrig stop`"]);
    assert_eq!(home.kept().len(), 1);
    home.zrig(&renamed, &["stop"]).says("stopped");
    assert!(home.zrig(&renamed, &start).good);
}

/// RIG-SES-003, RIG-CFG-002: and so it is if the session can't be read any more, as long as
/// its file says which folder it was for, with its host and without.
#[cfg(unix)]
#[test]
fn a_renamed_folder_whose_session_cannot_be_read_gets_no_second_one() {
    let home = Home::new("renamed2");
    let (folder, renamed) = (home.folder("app"), home.0.join("renamed"));
    home.start(&folder, &[]);
    let file = home.kept()[0].join("session.json");
    let content = fs::read_to_string(&file).unwrap();
    fs::write(&file, content.replace("\"format\":1", "\"format\":2")).unwrap();
    fs::rename(&folder, &renamed).unwrap();
    let program = program();
    let start = ["--provider", "codex", "--program", &program];
    for runs in [true, false] {
        let said = if runs {
            &[
                "format 2",
                "a host still runs for this folder",
                "`zrig stop`",
            ][..]
        } else {
            &["format 2"]
        };
        home.zrig(&renamed, &[]).refused(said);
        home.zrig(&renamed, &start).refused(said);
        home.zrig(&renamed, &another(&program)).refused(said);
        assert_eq!(home.kept().len(), 1);
        if runs {
            home.zrig(&renamed, &["stop"]).says("stopped");
        }
    }
    fs::write(&file, content).unwrap();
}

/// RIG-SES-001, RIG-SES-003: an earlier zrig could give each name of a folder a session of
/// its own. A host of the other one is not missed because its file can't be read.
#[cfg(unix)]
#[test]
fn a_host_under_the_folders_old_name_is_found_although_its_file_cannot_be_read() {
    let home = Home::new("oldname");
    let folder = home.folder("app");
    let [first, second] = two_sessions(&home, &folder);
    home.zrig(&folder, &["stop"]).says("stopped");
    let newer = fs::read_to_string(&second).unwrap();
    fs::write(&second, "").unwrap();
    assert!(home.zrig(&folder, &["--program", &program()]).good);
    fs::write(&second, newer).unwrap();
    let content = fs::read_to_string(&first).unwrap();
    let elsewhere = content
        .replace("\"format\":1", "\"format\":2")
        .replace("/app\"", "/before\"");
    fs::write(&first, elsewhere).unwrap();

    home.zrig(&folder, &[]).refused(&[
        "a host still runs for this folder",
        "can't be read",
        "`zrig stop`",
    ]);
    home.zrig(&folder, &["stop"]).says("stopped");
    assert!(home.zrig(&folder, &["--program", &program()]).good);
    home.zrig(&folder, &["stop"]).says("stopped");
    fs::write(&first, content).unwrap();
}

/// RIG-SES-001: a file that names no folder can have a host in any one. No way in starts a
/// second provider next to it, and no yes counts.
#[test]
fn no_way_in_starts_a_provider_next_to_a_host_that_may_be_of_the_folder() {
    let home = Home::new("unsaid");
    let folder = home.folder("app");
    let program = program();
    let start = ["--provider", "codex", "--program", &program];
    let away = home.folder("away");
    home.start(&away, &[]);
    home.zrig(&away, &["stop"]).says("stopped");
    let moved = home.0.join("moved");
    fs::rename(&away, &moved).unwrap();
    let before = home.kept()[0].clone();
    let [_, file] = {
        home.start(&folder, &[]);
        let first = home.kept().into_iter().find(|it| *it != before).unwrap();
        home.zrig(&folder, &["stop"]).says("stopped");
        let said = home.zrig(&folder, &another(&program));
        assert!(said.good, "{}", said.err);
        let second = home
            .kept()
            .into_iter()
            .find(|it| *it != first && *it != before);
        [first, second.unwrap()].map(|session| session.join("session.json"))
    };
    let busy = home.folder("busy");
    home.start(&busy, &[]);
    let content = fs::read_to_string(&file).unwrap();
    fs::write(&file, "").unwrap();
    let named = file.to_str().unwrap();
    let other = home.folder("other");

    let ways: [(&Path, Vec<&str>); 5] = [
        (&folder, vec![]),
        (&folder, another(&program).to_vec()),
        (&folder, start.to_vec()),
        (&other, start.to_vec()),
        (&moved, vec!["move", away.to_str().unwrap()]),
    ];
    let only_this = format!("zrig stop \"{}\"", file.parent().unwrap().display());
    for (folder, arguments) in &ways {
        home.zrig(folder, arguments)
            .refused(&[named, "can't tell which folder", &only_this]);
        if arguments.first() != Some(&"move") {
            let arguments = [&["--yes"], &arguments[..]].concat();
            let arguments = match arguments.as_slice() {
                [_, "new", rest @ ..] => [&["new"], rest].concat(),
                _ => arguments,
            };
            let terminal = home.terminal(folder, &arguments);
            let shown = terminal.until("zrig stop");
            assert!(!shown.contains("Type yes"), "{shown}");
        }
    }
    assert_eq!(home.kept().len(), 4);

    // The command ends that host from any folder, and not the one of that folder.
    let kept = file.parent().unwrap().to_str().unwrap().to_owned();
    home.zrig(&busy, &["stop", &kept])
        .refused(&["nobody can tell for which folder", "at a terminal"]);
    let terminal = home.terminal(&busy, &["stop", &kept]);
    let shown = terminal.until("Type yes to do so");
    assert!(
        shown.contains("nobody can tell for which folder"),
        "{shown}"
    );
    terminal.keys("yes\r");
    terminal.until("zrig: stopped");
    let running: Vec<_> = home.list();
    let running: Vec<_> = running
        .iter()
        .filter(|it| it.starts_with("running"))
        .collect();
    assert!(
        running.len() == 1 && running[0].contains(&in_home("busy")),
        "{running:?}"
    );
    home.zrig(&busy, &["stop", &kept])
        .says("no host is running");
    home.zrig(&busy, &["stop"]).says("stopped");
    // Without a host it is a question again.
    home.zrig(&folder, &another(&program))
        .refused(&[named, "another folder", "at a terminal"]);
    fs::write(&file, content).unwrap();
}

/// RIG-SES-001, RIG-SES-003: with --yes and nobody at a terminal, an ended provider gets no
/// new start either while another session of the folder has a host.
#[test]
fn with_yes_an_ended_run_gets_no_new_start_next_to_an_older_host() {
    let home = Home::new("older4");
    let folder = home.folder("app");
    let [first, second] =
        two_sessions(&home, &folder).map(|file| file.parent().unwrap().to_owned());
    home.until_ended(&second, 1);
    let host = in_the_place_of_a_host_of(&first, true, false);
    home.run(&folder, &["--yes", "--plain"])
        .refused(&["still runs for this folder", "session 1"]);
    assert_eq!(home.runs(&second, "run.starting"), 1);
    drop(host);
    home.zrig(&folder, &["stop"]).says("stopped");
}

/// RIG-SES-001: only a stop after the answer counts, also if a host runs by then.
#[test]
fn a_stop_before_the_answer_does_not_end_a_window_that_joins() {
    let home = Home::new("joins4");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let terminal = home.terminal(&folder, &[]);
    terminal.until("Press Enter to go on");
    // Others start a host, stop it and start another one.
    assert!(home.zrig(&folder, &[]).good);
    home.zrig(&folder, &["stop"]).says("stopped");
    assert!(home.zrig(&folder, &[]).good);
    terminal.keys("\r");
    terminal.until("The provider exited");
    let shown = terminal.text();
    assert!(!shown.contains("asked to stop"), "{shown}");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    home.zrig(&folder, &["stop"]).says("stopped");
}

/// RIG-SES-001: nor after a host that ends only while zrig waits for it.
#[test]
fn a_host_that_has_ended_meanwhile_gets_no_successor_next_to_such_a_host() {
    let home = Home::new("after4");
    let (folder, other) = (home.folder("app"), home.folder("other"));
    home.start(&folder, &[]);
    let first = home.kept()[0].clone();
    home.zrig(&folder, &["stop"]).says("stopped");
    home.start(&other, &[]);
    let second = home.kept().into_iter().find(|it| *it != first).unwrap();
    let file = second.join("session.json");
    let content = fs::read_to_string(&file).unwrap();
    fs::write(&file, "").unwrap();

    let host = in_the_place_of_a_host_of(&first, false, false);
    std::thread::scope(|scope| {
        let opens = scope.spawn(|| home.zrig(&folder, &[]));
        until_it_has_surely_looked();
        assert!(!opens.is_finished());
        drop(host);
        let words = ["has ended in the meantime", &could_be_app()];
        opens.join().unwrap().refused(&words);
    });
    assert_eq!(home.runs(&first, "run.starting"), 1);
    fs::write(&file, content).unwrap();
    home.zrig(&other, &["stop"]).says("stopped");
}

/// RIG-SES-001, RIG-CFG-002: a file that names its folder blocks only that one, also if a
/// newer zrig has written it.
#[test]
fn a_session_that_names_its_folder_blocks_no_other_folder() {
    let home = Home::new("named4");
    let (folder, other) = (home.folder("app"), home.folder("other"));
    home.start(&folder, &[]);
    let file = home.kept()[0].join("session.json");
    let content = fs::read_to_string(&file).unwrap();
    let mut newer: serde_json::Value = serde_json::from_str(&content).unwrap();
    newer["format"] = 2.into();
    newer["mode"] = "of_a_newer_zrig".into();
    newer["identity"] = "of a newer zrig".into();
    newer["more"] = true.into();
    fs::write(&file, newer.to_string()).unwrap();

    home.start(&other, &[]);
    home.zrig(&folder, &[])
        .refused(&["a host still runs for this folder", "format 2"]);
    home.zrig(&other, &["stop"]).says("stopped");
    home.zrig(&folder, &["stop"]).says("stopped");
    fs::write(&file, content).unwrap();
}

/// RIG-SES-001: nor does a provider that has ended get a new start next to such a host.
#[test]
fn an_ended_run_gets_no_new_start_next_to_a_host_that_may_be_of_the_folder() {
    let home = Home::new("ended4");
    let (folder, other) = (home.folder("app"), home.folder("other"));
    home.start(&folder, &[]);
    let first = home.kept()[0].clone();
    home.until_ended(&first, 1);
    home.start(&other, &[]);
    let second = home.kept().into_iter().find(|it| *it != first).unwrap();
    let file = second.join("session.json");
    let content = fs::read_to_string(&file).unwrap();
    fs::write(&file, "").unwrap();

    // With --yes, nobody needs to be at a terminal.
    home.run(&folder, &["--yes", "--plain"])
        .refused(&[&could_be_app(), "zrig stop \""]);
    let terminal = home.terminal(&folder, &[]);
    let shown = terminal.until("zrig stop");
    assert!(shown.contains(&could_be_app()), "{shown}");
    assert!(!shown.contains("Press Enter"), "{shown}");
    assert_eq!(home.runs(&first, "run.starting"), 1);
    fs::write(&file, content).unwrap();
    home.zrig(&folder, &["stop"]).says("stopped");
    home.zrig(&other, &["stop"]).says("stopped");
}

/// RIG-SES-003: nor does the older session come back if the folder was renamed, a link led to
/// it from its old name, and somebody started over there. A move takes both along.
#[cfg(unix)]
#[test]
fn an_older_session_does_not_come_back_under_the_folders_old_name() {
    let home = Home::new("linked");
    let (folder, moved) = (home.folder("app"), home.0.join("moved"));
    let program = program();
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    fs::rename(&folder, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &folder).unwrap();
    let said = home.zrig(&moved, &another(&program));
    assert!(said.good, "{}", said.err);
    home.zrig(&moved, &["stop"]).says("stopped");
    fs::remove_file(&folder).unwrap();
    fs::rename(&moved, &folder).unwrap();

    // As after a rename: nothing opens before a move.
    home.zrig(&folder, &[]).refused(&["zrig move", "~/moved"]);
    home.zrig(&folder, &["move", moved.to_str().unwrap()])
        .says("goes on in ~/app");
    let list = home.list();
    assert_eq!(list.len(), 2, "{list:?}");
    assert!(list.iter().all(|it| it.contains("~/app")), "{list:?}");
    assert!(list[0].contains("an older one"), "{list:?}");
    assert!(list[1].contains("session 2") && !list[1].contains("an older one"));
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
    let me = home.folder("me");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    home.zrig(&me, &arguments)
        .refused(&["not a single project", "at a terminal"]);
    for answer in ["y\r", "\r"] {
        let terminal = home.terminal(&me, &arguments);
        terminal.until("Type yes to do so");
        terminal.keys(answer);
        terminal.until("nothing was started or changed");
    }
    assert_eq!(home.kept(), [""; 0].map(PathBuf::from));

    let mut terminal = home.terminal(&me, &arguments);
    terminal.until("Type yes to do so");
    terminal.keys("yes\r");
    terminal.until("Press Enter to go on");
    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    // It is not asked again.
    assert!(home.zrig(&me, &[]).good);
    assert_eq!(home.kept().len(), 1);
}

/// RIG-AUTH-003: a command could pass for the person in all of these, so nobody is asked.
#[test]
fn no_session_is_made_where_zrig_keeps_its_files() {
    let home = Home::new("own");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    let nothing = |folder: &Path| {
        home.zrig(folder, &arguments)
            .refused(&["zrig keeps its own files in", "pass for you"]);
    };
    // Also before the first session.
    nothing(&home.0);
    assert_eq!(home.kept(), [""; 0].map(PathBuf::from));
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let session = &home.kept()[0];
    for around in [&home.0, session.parent().unwrap(), session] {
        nothing(around);
    }
    fs::rename(&folder, home.0.join("before")).unwrap();
    home.zrig(&home.0, &["move", folder.to_str().unwrap()])
        .refused(&["zrig keeps its own files in"]);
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
    // A short link to it does not help, because clients use the real path.
    let link = short.join("link");
    std::os::unix::fs::symlink(&home.0, &link).unwrap();
    for state in [home.0.clone(), link] {
        home.0 = state;
        home.zrig(&folder, &["--provider", "codex", "--program", &program])
            .refused(&["too long", "XDG_STATE_HOME"]);
        assert_eq!(home.kept(), [""; 0].map(PathBuf::from));
    }
    drop(home);
    let _ = fs::remove_dir_all(short);
}

/// RIG-SES-003: an earlier zrig could have a session there, because it used the path with its
/// links. Moving the folder is enough to go on.
#[cfg(unix)]
#[test]
fn a_session_with_a_long_path_behind_a_link_says_how_it_goes_on() {
    let mut home = Home::new("behind");
    let folder = home.folder("app");
    let short = home.0.clone();
    home.0 = short.join("a");
    fs::create_dir_all(home.0.join("empty")).unwrap();
    home.start(&folder, &[]);
    let session = home.kept().remove(0);
    home.until_ended(&session, 1);
    home.zrig(&folder, &["stop"]).says("stopped");

    let long = short.join("x".repeat(100));
    fs::rename(&home.0, &long).unwrap();
    std::os::unix::fs::symlink(&long, &home.0).unwrap();
    home.zrig(&folder, &[]).refused(&[
        "too long for a host",
        "move the folder `zrig`",
        "XDG_STATE_HOME",
    ]);
    assert_eq!(home.runs(&session, "run.starting"), 1);

    fs::remove_file(&home.0).unwrap();
    fs::rename(&long, &home.0).unwrap();
    home.start(&folder, &[]);
    home.until_ended(&session, 2);
    home.zrig(&folder, &["stop"]).says("stopped");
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
    view.until("A new start doesn't know this conversation.");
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
    programs::copy(std::env::current_exe().unwrap(), &first);
    let started = home.zrig(&folder, &["--provider", "codex"]);
    assert!(started.good, "{}", started.err);
    let session = home.kept().remove(0);
    home.until_ended(&session, 1);
    fs::rename(first, second).unwrap();
    assert!(home.zrig(&folder, &[]).good);
    home.until_ended(&session, 2);
    // RIG-LIFE-001, RIG-AUTH-003: on macOS the host can't see all that a provider starts,
    // so there it never says that nothing is left.
    const LEFT: &str = "Something that it had started may still be running.";
    const NEXT: &str = "A new start doesn't know this conversation.";
    let host = session.with_added_extension("host");
    let known = fs::read_to_string(&host).unwrap();
    let left = known.replace("\"left\":false", "\"left\":true");
    // From a host that doesn't look, as an earlier zrig didn't.
    let unknown = known.replace("\"left\":false,", "");
    assert!(left != known && unknown != known, "{known}");
    let mac = cfg!(target_os = "macos");
    for (over, may) in [(known, mac), (left, true), (unknown, true)] {
        fs::write(&host, over).unwrap();
        let terminal = home.terminal(&folder, &[]);
        let ended = "Codex exited with code 101. The host goes on without it.";
        terminal.until(ended);
        assert_eq!(terminal.until(NEXT).contains(LEFT), may);
    }
}

/// RIG-LIFE-001, RIG-AUTH-003: the new session would never say what may still be running of
/// the old one, so `zrig new` says it before it asks.
#[test]
fn zrig_new_says_what_may_still_be_running_of_the_old_session() {
    const WORDS: &str = "Something that the provider has started may still be running.";
    let home = Home::new("rest");
    let folder = home.folder("app");
    let program = program();
    let new = ["new", "--provider", "codex", "--program", &program, "--yes"];
    // What the last host of the session has said of its run.
    let says = |session: &Path, words: serde_json::Value| {
        let file = session.with_added_extension("host");
        let mut host: serde_json::Value =
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert!(host["over"].is_object(), "{host}");
        host["over"]["left_words"] = words;
        fs::write(file, host.to_string()).unwrap();
    };
    home.start(&folder, &[]);
    let first = home.kept().remove(0);
    home.until_ended(&first, 1);
    home.zrig(&folder, &["stop"]).says("stopped");
    says(&first, WORDS.into());
    let said = home.zrig(&folder, &new);
    let of_first = format!("in session 1: {WORDS}");
    assert!(said.good && said.err.contains(&of_first), "{}", said.err);

    // Also where the host could not say it, the note beside the session does.
    let second = home.kept().into_iter().find(|it| *it != first).unwrap();
    home.until_ended(&second, 1);
    home.zrig(&folder, &["stop"]).says("stopped");
    says(&second, serde_json::Value::Null);
    fs::write(second.with_added_extension("unconfirmed"), "").unwrap();
    let said = home.zrig(&folder, &new);
    let of_second = "something that session 2 had started may still be running.";
    assert!(said.good && said.err.contains(of_second), "{}", said.err);
}

/// RIG-LIFE-001, RIG-AUTH-003: a session that is only shown gets no start, which would say
/// it. So it is said with the session.
#[test]
fn a_session_that_is_only_shown_says_what_may_still_be_running() {
    const EARLIER: &str = "Something that an earlier run had started may still be running.";
    let home = Home::new("shown");
    let folder = home.folder("app");
    let session = home.with_a_conversation(&folder, false);
    // As if nobody had seen the end of an earlier run.
    let note = session.with_added_extension("unconfirmed");
    fs::write(&note, "").unwrap();
    let said = home.run(&folder, &[]);
    said.says(STOPPED);
    assert!(said.err.contains(EARLIER), "{}", said.err);
    fs::remove_file(note).unwrap();
    let said = home.run(&folder, &[]);
    said.says(STOPPED);
    assert!(!said.err.contains(EARLIER), "{}", said.err);
}

/// RIG-LIFE-001, RIG-AUTH-003: however a host ends, the next `zrig` says so if nobody has
/// seen that nothing is left of its provider.
#[cfg(unix)]
#[test]
fn what_nobody_has_seen_to_end_is_said_before_the_next_start() {
    const EARLIER: &str = "Something that an earlier run had started may still be running.";
    let home = Home::new("note");
    let folder = home.folder("app");
    // A run that goes on until its input closes. One that has ended by itself would have
    // been seen to leave nothing.
    let program = home.0.join("provider");
    programs::script(&program, "#!/bin/sh\nexec /bin/cat >/dev/null\n", 0o755);
    let program = program.to_str().unwrap();
    let first = home.zrig(&folder, &["--provider", "codex", "--program", program]);
    assert!(first.good && !first.err.contains(EARLIER), "{}", first.err);
    home.zrig(&folder, &["stop"]).says("stopped");
    let said = home.zrig(&folder, &[]);
    assert!(said.good, "{}", said.err);
    // On macOS, nobody can tell.
    let mac = cfg!(target_os = "macos");
    assert_eq!(said.err.contains(EARLIER), mac, "{}", said.err);
    // As if somebody had ended every zrig at once.
    let place = home.0.to_str().unwrap();
    // The host is held first, or it would start a new guard, which would end the run.
    use rustix::process::Signal;
    for (word, signal) in [
        ("--serve", Signal::STOP),
        ("--guard", Signal::KILL),
        ("--serve", Signal::KILL),
    ] {
        for process in processes(&[word, place]) {
            let _ = rustix::process::kill_process(process, signal);
        }
    }
    let until = Instant::now() + Duration::from_secs(20);
    while !processes(&["--serve", place]).is_empty() {
        assert!(Instant::now() < until, "the host has not ended");
        sleep(Duration::from_millis(20));
    }
    let said = home.zrig(&folder, &[]);
    assert!(said.err.contains(EARLIER), "{}", said.err);
    // A later run that ends cleanly can't tell about that one.
    home.zrig(&folder, &["stop"]).says("stopped");
    let said = home.zrig(&folder, &[]);
    assert!(said.err.contains(EARLIER), "{}", said.err);
}

/// RIG-AUTH-003: the yes is for the program that was there when somebody was asked.
#[test]
fn a_program_that_is_updated_after_the_question_is_not_started() {
    let home = Home::new("updated");
    let folder = home.folder("app");
    let program = home.0.join(if cfg!(windows) { "p.exe" } else { "p" });
    let update = || {
        let new = home.0.join("new");
        programs::copy(std::env::current_exe().unwrap(), &new);
        // As a real update does. A copy keeps the old time on Windows, and a file that gets
        // a name which was just in use even gets the time at which the old one was made.
        // Only Windows needs the file open for writing to set it.
        let mut options = fs::File::options();
        let file = options.read(true).write(cfg!(windows)).open(&new).unwrap();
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
        terminal.until(WHY);
        let session = home.kept().remove(0);
        home.until_ended(&session, run);
        leave(terminal);
        // Whoever is asked now agrees to the new one.
        let terminal = ask(&[]);
        terminal.until("Codex could not be started.");
        terminal.until("The session's last note on it: ");
        terminal.until(WHY);
        terminal.keys("\r");
        home.until_ended(&session, run + 1);
        terminal.until("The provider exited with code 101");
        leave(terminal);
    }
}

/// Another file with the same program, as an update brings one.
fn another_zrig(home: &Home) -> PathBuf {
    let another = home
        .0
        .join(if cfg!(windows) { "zrig2.exe" } else { "zrig2" });
    let new = home.0.join("zrig2.new");
    programs::copy(env!("CARGO_BIN_EXE_zrig"), &new);
    fs::rename(new, &another).unwrap();
    another
}

/// RIG-AUTH-003: a host from before an update starts the provider by its own rules, and
/// nobody is asked to agree to others.
#[test]
fn a_host_of_another_zrig_is_not_asked_for_a_run() {
    let home = Home::new("another");
    let folder = home.folder("app");
    let (another, program) = (another_zrig(&home), program());
    let by_another = |arguments: &[&str]| {
        let mut child = Command::new(&another)
            .args(arguments)
            .current_dir(&folder)
            .envs(home.variables())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(b"detach\n");
        assert!(child.wait().unwrap().success());
    };
    by_another(&["--provider", "codex", "--program", &program, "--yes"]);
    let session = home.kept().remove(0);
    home.until_ended(&session, 1);

    const WORDS: &str = "is from another version of zrig";
    // Every computer's rules have this, in each mode.
    const RULES: &str = READS[5];
    let shown = home.run(&folder, &[]);
    assert!(shown.good && shown.err.contains(WORDS), "{}", shown.err);
    assert!(!shown.err.contains(RULES), "{}", shown.err);
    home.zrig(&folder, &[])
        .refused(&["nothing was started", WORDS, "`zrig stop`, then `zrig`"]);
    #[cfg(unix)]
    {
        let mut terminal = home.terminal(&folder, &[]);
        terminal.until("The provider exited");
        terminal.keys(CTRL_Q);
        terminal.until("the session goes on");
        terminal.wait();
        assert!(!terminal.text().contains("Press Enter"));
    }
    assert_eq!(home.runs(&session, "run.starting"), 1);
    // Its own zrig knows the rules.
    by_another(&["--yes"]);
    home.until_ended(&session, 2);

    home.zrig(&folder, &["stop"]).says("stopped");
    let started = home.zrig(&folder, &[]);
    assert!(started.good, "{}", started.err);
    assert!(started.err.contains(RULES) && !started.err.contains(WORDS));
    home.until_ended(&session, 3);
}

/// RIG-AUTH-003: that host ends while `zrig` waits for it. This zrig starts the next one, so
/// a person reads its rules before the question, and a script gets them too.
#[test]
fn after_a_host_of_another_zrig_the_rules_are_said() {
    let home = Home::new("after");
    let folder = home.folder("app");
    home.start(&folder, &["--mode", "edits"]);
    let session = home.kept().remove(0);
    home.until_ended(&session, 1);
    home.zrig(&folder, &["stop"]).says("stopped");
    const ENDED: &str = "has ended in the meantime";
    let has_rules = |said: &str| {
        let (before, after) = said.split_once(ENDED).unwrap();
        assert!(before.contains("is from another version of zrig"), "{said}");
        assert!(!before.contains(READS[5]), "{said}");
        for row in asks_first().lines() {
            assert!(after.contains(row), "{said}");
        }
        assert!(after.contains("  Program: "), "{said}");
    };

    let host = in_the_place_of_a_host(&home, false, false);
    let mut terminal = home.terminal(&folder, &[]);
    terminal.until("is from another version of zrig");
    drop(host);
    let asked = terminal.until("Press Enter to go on");
    has_rules(&asked);
    assert!(asked.contains("start Codex in"), "{asked}");
    assert_eq!(home.runs(&session, "run.starting"), 1);
    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    home.zrig(&folder, &["stop"]).says("stopped");

    let host = in_the_place_of_a_host(&home, false, false);
    std::thread::scope(|scope| {
        // Not at its first words: the host has to be there still when it looks for one.
        let has_looked = || having_said(&home, "is from another version of zrig");
        let before = has_looked();
        let opens = scope.spawn(|| home.zrig(&folder, &[]));
        until("it has looked", || has_looked() > before);
        // It says that before it asks the host for anything, which shows nowhere.
        a_moment();
        drop(host);
        let said = opens.join().unwrap();
        assert!(said.good, "{}", said.err);
        has_rules(&said.err);
    });
}

/// RIG-AUTH-003: an update while somebody reads the rules.
#[cfg(unix)]
#[test]
fn a_zrig_that_is_replaced_after_the_question_starts_nothing() {
    let home = Home::new("replaced");
    let folder = home.folder("app");
    let program = program();
    let mut command = CommandBuilder::new(another_zrig(&home));
    command.args(["--provider", "codex", "--program", &program]);
    command.cwd(&folder);
    for (name, value) in home.variables() {
        command.env(name, value);
    }
    let terminal = Terminal::run(command, 200, 34);
    terminal.until("Press Enter to go on");
    another_zrig(&home);
    terminal.keys("\r");
    terminal.until("zrig itself has been replaced");
    assert!(!home.list()[0].starts_with("running"));
}

/// RIG-AUTH-003: if the project holds the files of zrig, a command of the provider could pass
/// for the person. So no provider starts there, also for a session that is there already.
#[test]
fn no_provider_starts_in_a_project_that_holds_the_files_of_zrig() {
    let home = Home::new("in");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let state = folder.join("s");
    fs::rename(home.0.join("s"), &state).unwrap();
    let zrig = |folder: &Path, arguments: &[&str]| {
        let state = [("XDG_STATE_HOME", &*state), ("LOCALAPPDATA", &*state)];
        home.with(&state, folder, arguments)
    };
    // It can be read. Nothing starts, so nobody is asked, and nobody needs --yes.
    for more in [&["--plain"][..], &["--plain"], &["--yes", "--plain"]] {
        let said = zrig(&folder, more);
        said.says("Nothing was started: zrig keeps files of its own");
        for words in ["zrig keeps its own files in", "can still be read"] {
            assert!(said.err.contains(words), "{}", said.err);
        }
        assert!(!said.err.contains("  Commands: "), "{}", said.err);
        assert!(!said.out.contains("start over"), "{}", said.out);
        said.says("you can now: nothing");
    }
    // Here `zrig` only shows it, so starting it again is not promised.
    let said = zrig(&folder, &["stop"]);
    said.says("stopped");
    let shows = "this session has stopped. Here, `zrig` shows it.";
    assert!(said.err.contains(shows), "{}", said.err);
    // No start comes here, so what one would say is said all the same (RIG-LIFE-001).
    let session = fs::read_dir(state.join("zrig").join("sessions")).unwrap();
    let mut session = session.map(|it| it.unwrap().path());
    let session = session.find(|it| it.is_dir()).unwrap();
    let note = session.with_added_extension("unconfirmed");
    // Of an earlier run than the last, so that the host that shows the session leaves it.
    fs::write(&note, "earlier\n").unwrap();
    let said = zrig(&folder, &["--plain"]);
    let earlier = "Something that an earlier run had started may still be running.";
    assert!(said.err.contains(earlier), "{}", said.err);
    fs::remove_file(note).unwrap();
    zrig(&folder, &["stop"]).says("stopped");
    // Another one can't be made beside it.
    let program = program();
    zrig(
        &folder,
        &["new", "--yes", "--provider", "codex", "--program", &program],
    )
    .refused(&["zrig keeps its own files in", "pass for you"]);
    // And it can leave, although the folder is still there.
    let out = home.folder("out");
    let old = folder.to_str().unwrap();
    zrig(&out, &["move", old]).says("the session goes on in");
    let said = zrig(&out, &["--yes", "--plain"]);
    said.says("The provider exited");
    assert!(said.err.contains("  Commands: "), "{}", said.err);
    zrig(&out, &["stop"]).says("stopped");
    zrig(
        &folder,
        &["--yes", "--provider", "codex", "--program", &program],
    )
    .refused(&["zrig keeps its own files in"]);
}

/// RIG-AUTH-003: the folder in which a client shows that it can write.
#[cfg(target_os = "linux")]
#[test]
fn clients_show_themselves_in_the_runtime_folder_if_it_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new("rt");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    home.zrig(&folder, &["stop"]).says("stopped");
    let session = &home.kept()[0];
    let private = |folder: &Path, mode| {
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    };
    // The home is in `/tmp`, where a sandbox lets commands write.
    let project = PathBuf::from(format!("/dev/shm/zh-{}", std::process::id()));
    let runtime = project.join("run");
    fs::create_dir_all(&runtime).unwrap();
    let temporary = home.folder("run");
    private(&temporary, 0o700);
    for (runtime, mode, is_used) in [
        (&runtime, 0o700, true),
        (&runtime, 0o770, false),
        (&temporary, 0o700, false),
    ] {
        private(runtime, mode);
        let with = [("XDG_RUNTIME_DIR", &**runtime)];
        let said = home.with(&with, &folder, &["--yes", "--plain"]);
        assert!(said.good, "{}", said.err);
        let json = fs::read_to_string(session.join("endpoint.json")).unwrap();
        let json: serde_json::Value = serde_json::from_str(&json).unwrap();
        let around = Path::new(json["shown"].as_str().unwrap()).parent().unwrap();
        let expected = if is_used { runtime } else { session };
        assert_eq!(around, expected.canonicalize().unwrap());
        home.with(&with, &folder, &["stop"]).says("stopped");
        assert_eq!(fs::read_dir(runtime).unwrap().count(), 0);
    }
    // Everything else of zrig is outside of this project.
    private(&runtime, 0o700);
    let with = [("XDG_RUNTIME_DIR", &*runtime)];
    let program = program();
    let start = [
        "--yes",
        "--provider",
        "codex",
        "--program",
        &program,
        "--plain",
    ];
    home.with(&with, &project, &start)
        .says("Nothing was started: zrig keeps files of its own");
    home.with(&with, &project, &["stop"]).says("stopped");
    fs::remove_dir_all(&project).unwrap();
}

/// Every process: its ID, its parent's, and its command, if asked for with its variables
/// behind it. Linux is asked directly, so that no `ps` has to be installed there.
#[cfg(target_os = "linux")]
fn listed(with_variables: bool) -> Vec<(i32, i32, String)> {
    let all = fs::read_dir("/proc").unwrap().flatten();
    let all = all.filter_map(|entry| {
        let id = entry.file_name().to_str()?.parse().ok()?;
        // What has gone in the meantime, or is somebody else's, reads as empty.
        let read = |name: &str| {
            let all = fs::read(entry.path().join(name)).unwrap_or_default();
            String::from_utf8_lossy(&all).replace('\0', " ")
        };
        // The name can have spaces and brackets. The state and the parent follow it.
        let stat = read("stat");
        let parent = stat.rsplit_once(')')?.1.split_ascii_whitespace().nth(1)?;
        let mut command = read("cmdline");
        if with_variables {
            command += &read("environ");
        }
        Some((id, parent.parse().ok()?, command))
    });
    all.collect()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn listed(with_variables: bool) -> Vec<(i32, i32, String)> {
    let how = if with_variables { "-AEww" } else { "-axww" };
    let listed = Command::new("ps")
        .args([how, "-o", "pid=,ppid=,command="])
        .output();
    let listed = String::from_utf8_lossy(&listed.unwrap().stdout).into_owned();
    let lines = listed.lines().filter_map(|line| {
        let mut words = line.split_ascii_whitespace();
        let id = words.next()?.parse().ok()?;
        let parent = words.next()?.parse().ok()?;
        Some((id, parent, words.collect::<Vec<_>>().join(" ")))
    });
    lines.collect()
}

/// The processes whose command has all of these words.
#[cfg(unix)]
fn processes(words: &[&str]) -> Vec<rustix::process::Pid> {
    let all = listed(false).into_iter();
    let all = all.filter(|(_, _, command)| words.iter().all(|word| command.contains(word)));
    all.map(|(id, _, _)| rustix::process::Pid::from_raw(id).unwrap())
        .collect()
}

/// RIG-LIFE-001, RIG-AUTH-003: a command in a group of its own, which nothing tells that the
/// provider has gone, ends with its host: if that is killed, if its guard was killed before,
/// and after `zrig stop`.
#[cfg(unix)]
#[test]
fn what_a_provider_has_started_ends_with_the_host() {
    use rustix::process::{Signal, kill_process};
    for how in [
        "killed",
        "guard killed first",
        "stopped",
        "ended by another",
    ] {
        let home = Home::new(&format!("end{}", how.len()));
        let folder = home.folder("app");
        let beats = home.0.join("beats");
        let program = home.0.join("provider");
        // `set -m` gives what runs in the background a group of its own. The second one has
        // no sign of its run any more.
        let script = format!(
            "#!/bin/sh\nset -m\nbeat=\"while :; do echo beat >> '{0}'; /bin/sleep 0.05; done\"\n\
             /bin/sh -c \"$beat\" </dev/null >/dev/null 2>&1 &\n\
             /usr/bin/env -u ZRIG_RUN /bin/sh -c \"$beat\" </dev/null >/dev/null 2>&1 &\n\
             exec /bin/cat >/dev/null\n",
            beats.display()
        );
        programs::script(&program, &script, 0o755);
        let count = || fs::read(&beats).map_or(0, |all| all.len());
        let within = |what: &str, is_so: &dyn Fn() -> bool| {
            let until = Instant::now() + Duration::from_secs(10);
            while !is_so() {
                assert!(Instant::now() < until, "{how}: {what}");
                sleep(Duration::from_millis(20));
            }
        };

        let program = program.to_str().unwrap();
        // As if a provider of another host had started all of this.
        let outer = format!("outer-{}", std::process::id());
        let arguments = ["--yes", "--provider", "codex", "--program", program];
        let said = home.with(&[("ZRIG_RUN", Path::new(&outer))], &folder, &arguments);
        assert!(said.good, "{}", said.err);
        within("the command has started", &|| count() > 0);
        let place = home.0.to_str().unwrap();
        let hosts = processes(&["--serve", place]);
        let &[host] = &hosts[..] else {
            panic!("{hosts:?}");
        };
        let of_host = || {
            let parent_of_it = host.as_raw_nonzero().get();
            let guard = listed(false).into_iter().find(|(_, parent, command)| {
                let mut words = command.split_ascii_whitespace();
                *parent == parent_of_it && words.any(|word| word == "--guard")
            });
            guard.and_then(|(id, _, _)| rustix::process::Pid::from_raw(id))
        };
        let mut guard = of_host().expect("a guard stands beside the host");
        within("the guard is in a session of its own", &|| {
            rustix::process::getsid(Some(guard)) == Ok(guard)
        });
        match how {
            "killed" => kill_process(host, Signal::KILL).unwrap(),
            "ended by another" => {
                let outer = format!("ZRIG_RUN={outer}");
                let mut ended = 0;
                for (id, _, command) in listed(true) {
                    if command.split_ascii_whitespace().any(|word| word == outer) {
                        let id = rustix::process::Pid::from_raw(id).unwrap();
                        let _ = kill_process(id, Signal::KILL);
                        ended += 1;
                    }
                }
                assert_eq!(ended, 1, "only the host has that name");
            }
            "stopped" => home.zrig(&folder, &["stop"]).says("stopped"),
            _ => {
                kill_process(guard, Signal::KILL).unwrap();
                within("another guard stands", &|| {
                    of_host().is_some_and(|now| now != guard)
                });
                guard = of_host().unwrap();
                kill_process(host, Signal::KILL).unwrap();
            }
        }
        within("the command has ended", &|| {
            let before = count();
            sleep(Duration::from_millis(400));
            count() == before
        });
        within("the guard has ended", &|| {
            !processes(&["--guard"]).contains(&guard)
        });
    }
}
