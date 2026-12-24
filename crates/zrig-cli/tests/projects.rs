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
        fs::create_dir_all(path.join("empty")).unwrap();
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

    fn zrig(&self, folder: &Path, arguments: &[&str]) -> Said {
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
        for session in self.kept() {
            let about = fs::read(session.join("session.json")).unwrap_or_default();
            let Ok(about) = serde_json::from_slice::<serde_json::Value>(&about) else {
                continue;
            };
            if let Some(folder) = about["folder"].as_str() {
                self.zrig(&self.0, &["stop", folder]);
            }
        }
        let _ = fs::remove_dir_all(&self.0);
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

    // It says which folder it is for, so nobody is asked elsewhere.
    home.start(&home.folder("asked"), &[]);
    assert_eq!(home.kept().len(), 2);

    // Another one does not. A person can say that a folder has nothing to do with it.
    fs::write(&file, "").unwrap();
    let other = home.folder("other");
    let program = program();
    let arguments = ["--provider", "codex", "--program", &program];
    home.zrig(&other, &arguments)
        .refused(&["session.json", "at a terminal"]);
    assert_eq!(home.kept().len(), 2);
    let mut terminal = home.terminal(&other, &arguments);
    terminal.until("Type yes to do so");
    terminal.keys("yes\r");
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
    let arguments = ["new", "--provider", "codex", "--program", &program];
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
    assert!(made.err.contains("this is session 2 of ~"), "{}", made.err);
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

    // Nor does a host start for the older one, whoever asks.
    home.zrig(&folder, &["stop"]).says("stopped");
    home.zrig(&folder, &["--serve", old.to_str().unwrap()])
        .refused(&["a newer session"]);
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
        &["new", "--provider", "codex", "--program", &program],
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
        let back = || run(&["--plain"]);
        let new = || run(&["new", "--provider", "codex", "--program", &program]);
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
