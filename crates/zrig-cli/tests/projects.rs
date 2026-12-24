//! RIG-SES-003, RIG-AUTH-003, RIG-CFG-002: the commands for the sessions of folders. No
//! real provider takes part. The one that is named is this test program, which does not
//! know the arguments and ends at once. That is enough for a host and its views.

#[path = "../../zrig-terminal/tests/common/pty.rs"]
mod pty;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
        let path = base.join(format!("zh-{}-{name}", std::process::id()));
        fs::create_dir(&path).expect("every test has a name of its own");
        fs::create_dir(path.join("empty")).unwrap();
        Self(path)
    }

    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.0.join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn variables(&self) -> [(&'static str, PathBuf); 5] {
        [
            ("HOME", self.0.clone()),
            ("USERPROFILE", self.0.clone()),
            ("XDG_STATE_HOME", self.0.join("s")),
            ("LOCALAPPDATA", self.0.join("s")),
            // No provider is installed here.
            ("PATH", self.0.join("empty")),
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
        let [out, err] = ["out", "err"].map(|name| self.0.join(name));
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
        let mut command = CommandBuilder::new(env!("CARGO_BIN_EXE_zrig"));
        command.args(arguments);
        command.cwd(folder);
        for (name, value) in self.variables() {
            command.env(name, value);
        }
        Terminal::run(command, 200, 34)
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
    assert!(again.err.contains("\"approve edits\""), "{}", again.err);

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
    let line = |state: &str, name: &str| format!("{state}  codex     ~{sep}{name}{sep}app");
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
    let place = format!("the folder is ~{sep}app, and the mode is \"approve edits\"");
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

    // Whoever comes back has read it.
    let mut terminal = home.terminal(&folder, &[]);
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();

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

/// RIG-AUTH-003: a pipe confirms nothing. Neither does a person who can't see the question.
#[test]
fn without_a_terminal_a_provider_starts_only_with_yes() {
    let home = Home::new("script");
    let folder = home.folder("app");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    for more in [&[][..], &["--plain"]] {
        let said = home.run(&folder, &[&arguments, more].concat());
        said.refused(&["the mode is \"approve edits\"", "--yes replaces"]);
    }
    assert!(home.kept().is_empty());
    let said = home.run(&folder, &[&["--yes"], &arguments[..]].concat());
    assert!(said.good, "{}", said.err);
    assert!(
        said.err.contains("the mode is \"approve edits\""),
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
    use std::thread::sleep;
    use std::time::{Duration, Instant};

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
    let words = if here == "linux-aarch64" {
        "You approve each edit that Codex asks for, if zrig has checked your version".to_owned()
    } else {
        format!(
            "zrig refuses each edit that Codex asks for, because its approvals have not been checked on {here}"
        )
    };
    assert!(said.err.contains(&words), "{}", said.err);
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
        list[0].starts_with("unclear") && list[0].ends_with("a"),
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
        .refused(&["The program is", "pressed Enter"]);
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
    assert!(home.list()[0].ends_with("renamed"), "{:?}", home.list());
}

/// RIG-SES-002: a session whose host has ended does not go on.
#[test]
fn leaving_a_view_says_whether_the_session_goes_on() {
    let home = Home::new("left");
    let folder = home.folder("app");
    home.start(&folder, &[]);
    let mut terminal = home.terminal(&folder, &[]);
    terminal.until("The provider exited");
    home.zrig(&folder, &["stop"]).says("stopped");
    terminal.keys(CTRL_Q);
    let shown = terminal.until("the host of this session has ended");
    assert!(!shown.contains("the session goes on"), "{shown}");
    terminal.wait();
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
    for arguments in [&[][..], &["--provider", "codex", "--program", &program()]] {
        home.zrig(&folder, arguments).refused(&["format 2"]);
    }
    let shown = home.list();
    assert_eq!(shown.len(), 1);
    assert!(shown[0].starts_with("unreadable"), "{shown:?}");
    assert!(shown[0].contains(file.to_str().unwrap()), "{shown:?}");

    // A person can say that another folder has nothing to do with it.
    let other = home.folder("other");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    home.zrig(&other, &arguments)
        .refused(&["session.json", "at a terminal"]);
    assert_eq!(home.kept().len(), 1);
    let mut terminal = home.terminal(&other, &arguments);
    terminal.until("Type yes to do so");
    terminal.keys("yes\r");
    terminal.until("Press Enter to go on");
    terminal.keys("\r");
    terminal.until("The provider exited");
    terminal.keys(CTRL_Q);
    terminal.until("the session goes on");
    terminal.wait();
    assert_eq!(home.kept().len(), 2);
    // Once, and only for that folder.
    assert!(home.zrig(&other, &[]).good);
    home.zrig(&home.folder("third"), &arguments)
        .refused(&["at a terminal"]);
    assert_eq!(home.kept().len(), 2);
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);
    // So that it can be stopped at the end.
    fs::write(&file, content).unwrap();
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

/// RIG-LIFE-001: the view of a folder's session names that folder's commands, and
/// they start it over. Who started an attached host is not known, so none is named.
#[test]
fn rig_life_001_the_view_of_a_folder_names_its_commands() {
    const STEP: &str = "run `zrig stop`, then `zrig`.";
    let home = Home::new("over");
    let folder = home.folder("app");
    // The named program ends at once, so there is no provider.
    home.start(&folder, &[]);
    let leave = |mut terminal: Terminal| {
        terminal.keys(CTRL_Q);
        terminal.wait();
        terminal.until("zrig: the session goes on.");
    };
    let view = home.terminal(&folder, &[]);
    view.until(STEP);
    let session = home.kept().remove(0);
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

    home.zrig(&folder, &["stop"]).says("stopped");
    let again = home.terminal(&folder, &["--yes"]);
    again.until(STEP);
    leave(again);
}
