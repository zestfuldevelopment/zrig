//! RIG-PLAT-001 and RIG-SES-002: the built command over redirected streams, on
//! each host, with the real session host and the scripted provider.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

/// Longer than a request must have been shown before an answer is taken.
const READING: Duration = Duration::from_millis(900);
/// The script's pace here, which the waits below are made for.
const PACE_MS: &str = "1000";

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
        let path = base.join(format!("zt-{}-{name}", std::process::id()));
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

    /// What the provider counted.
    fn provider(&self) -> String {
        fs::read_to_string(self.0.join("zrig/scripted.provider.txt")).unwrap()
    }

    fn stop(&self) -> String {
        let out = self.zrig(&["demo", "stop"]).output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.zrig(&["demo", "stop"]).stdout(Stdio::null()).status();
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// One run of `zrig`. It is not read to its end: on Windows the host that it
/// started holds the pipe open.
struct Run {
    child: Child,
    input: ChildStdin,
    out: BufReader<ChildStdout>,
    seen: String,
}

impl Run {
    fn start(home: &Home) -> Self {
        let mut child = home.zrig(&["demo"]).spawn().unwrap();
        let input = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            input,
            out,
            seen: String::new(),
        }
    }

    /// Reads until a line containing `needle`, keeping everything read.
    fn until(&mut self, needle: &str) {
        loop {
            let mut line = String::new();
            assert!(
                self.out.read_line(&mut line).unwrap() > 0,
                "{needle:?} never printed:\n{}",
                self.seen
            );
            self.seen.push_str(&line);
            if line.contains(needle) {
                return;
            }
        }
    }

    fn say(&mut self, line: &str) {
        writeln!(self.input, "{line}").unwrap();
    }

    fn detach(mut self) -> String {
        self.say("detach");
        assert!(self.child.wait().unwrap().success());
        self.seen
    }
}

#[test]
fn a_session_is_left_during_a_tool_call_and_continued() {
    let home = Home::new("continued");
    let mut first = Run::start(&home);
    first.until("you can now: say");
    first.say("say run the tests");
    first.until("make test");
    first.detach();
    // Long enough for the turn to go on to its request with nobody attached.
    std::thread::sleep(Duration::from_secs(9));

    let mut again = Run::start(&home);
    again.until("to answer: answer 1");
    for missed in ["The tests are running.", "Half of them are done."] {
        assert_eq!(again.seen.matches(missed).count(), 1, "{}", again.seen);
    }
    std::thread::sleep(READING);
    again.say("answer 1 1");
    again.until("That was the last step.");
    let seen = again.detach();
    assert!(seen.contains("answered by you:"), "{seen}");
    assert!(
        !seen.chars().any(|c| c.is_control() && c != '\n'),
        "{seen:?}"
    );
    // One provider, one message, one answer.
    let counted = home.provider();
    assert_eq!(counted.matches("started").count(), 1, "{counted}");
    assert_eq!(counted.matches("received").count(), 2, "{counted}");
}

/// RIG-SES-003, RIG-REN-001: a new host starts a new provider, which has never heard of
/// what is on the screen.
#[test]
fn rig_ses_003_after_a_stop_the_view_says_where_the_provider_began_again() {
    let home = Home::new("again");
    let mut first = Run::start(&home);
    first.until("you can now: say");
    first.say("say run the tests");
    first.until("make test");
    let seen = first.detach();
    assert!(!seen.contains("started again"), "{seen}");
    home.stop();

    let mut again = Run::start(&home);
    again.until("you can now: say");
    let seen = again.detach();
    let words = seen.split_whitespace().collect::<Vec<_>>().join(" ");
    for said in [
        "was started again here. It doesn't know anything above this line.",
        "doesn't remember this conversation, so say again what you need.",
    ] {
        assert_eq!(words.matches(said).count(), 1, "{seen}");
    }
}

/// Interrupts a plain view, after its host has been stopped if `stopped`, and returns
/// once it has said this.
#[cfg(unix)]
fn interrupt(home: &Home, stopped: bool, says: &str) {
    let mut command = home.zrig(&["demo"]);
    let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("you can now: say") {
        line.clear();
        assert!(out.read_line(&mut line).unwrap() > 0, "it ended");
    }
    if stopped {
        home.stop();
    }
    // The shell's own `kill`: these tests start no other program.
    let sent = Command::new("sh")
        .args(["-c", &format!("kill -INT {}", child.id())])
        .status();
    assert!(sent.unwrap().success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    // Read by lines, because the host holds the pipe of a test's `zrig` open.
    let mut said = BufReader::new(child.stderr.take().unwrap());
    let mut words = String::new();
    while !words.contains(says) {
        assert!(said.read_line(&mut words).unwrap() > 0, "{words}");
    }
}

/// RIG-CMD-003: plain mode takes `Ctrl-C` as any program does, and says that
/// this ends the view and not the session.
#[cfg(unix)]
#[test]
fn an_interrupt_leaves_plain_mode_and_says_that_the_session_goes_on() {
    let home = Home::new("signal");
    interrupt(&home, false, "the session goes on");
    let mut again = Run::start(&home);
    again.until("you can now: say");
    again.detach();
}

/// RIG-SES-002: not when its host has ended meanwhile.
#[cfg(unix)]
#[test]
fn an_interrupt_after_a_stop_says_that_the_host_has_ended() {
    let home = Home::new("ended");
    interrupt(&home, true, "the host of this session has ended");
}

#[test]
fn input_written_in_advance_leaves_a_request_undecided() {
    let home = Home::new("undecided");
    let mut run = Run::start(&home);
    run.until("you can now: say");
    // The answers are already in the pipe when the request is printed.
    run.say("say run the tests\ny\nyes\n1\nanswer 1 1");
    run.until("to answer: answer 1");
    let seen = run.detach();
    assert!(!seen.contains("answered by"), "{seen}");
}

#[test]
fn stop_ends_the_host_and_keeps_the_session() {
    let home = Home::new("stopped");
    assert!(home.stop().contains("no host is running"));
    let mut run = Run::start(&home);
    run.until("you can now: say");
    run.say("say run the tests");
    run.until("make test");
    run.detach();
    assert!(home.stop().contains("stopped"));
    assert!(home.stop().contains("no host is running"));

    let mut again = Run::start(&home);
    again.until("run the tests");
    again.detach();
}

#[test]
fn a_phone_is_told_how_to_reach_the_running_host() {
    let home = Home::new("phone");
    let ask = || home.zrig(&["demo", "phone"]).output().unwrap();
    assert!(!ask().status.success());

    let mut run = Run::start(&home);
    run.until("you can now: say");
    let answer = ask();
    assert!(answer.status.success());
    let file = PathBuf::from(String::from_utf8(answer.stdout).unwrap().trim());
    let told = fs::read_to_string(&file).unwrap();
    for field in ["\"port\"", "\"device_id\"", "\"key\"", "\"session\""] {
        assert!(told.contains(field), "no {field}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    // Windows has no modes: the access list must name the owner and no other.
    #[cfg(windows)]
    {
        let listed = Command::new("icacls").arg(&file).output().unwrap();
        let text = String::from_utf8_lossy(&listed.stdout);
        // Past the harness's capture, so that the job's log shows the list.
        let shown = text.replace(&*file.to_string_lossy(), "phone.json");
        writeln!(std::io::stderr(), "icacls: {}", shown.trim()).unwrap();
        assert_eq!(text.matches(":(").count(), 1, "{text}");
        assert!(text.contains("OWNER RIGHTS"), "{text}");
    }
    run.detach();
    home.stop();
    assert!(!file.exists());
    assert!(!ask().status.success());
}

#[test]
fn what_a_killed_host_left_is_not_taken_for_a_running_one() {
    let home = Home::new("killed");
    let mut run = Run::start(&home);
    run.until("you can now: say");
    let directory = home.0.join("zrig/scripted");
    let left: Vec<_> = ["endpoint.json", "phone.json"]
        .into_iter()
        .map(|name| directory.join(name))
        .map(|path| (fs::read(&path).unwrap(), path))
        .collect();
    run.detach();
    home.stop();
    for (bytes, path) in left {
        fs::write(path, bytes).unwrap();
    }

    let asked = home.zrig(&["demo", "phone"]).output().unwrap();
    assert!(!asked.status.success());
    assert!(asked.stdout.is_empty());
    assert!(home.stop().contains("no host is running"));
}

#[test]
fn zrig_says_that_no_ai_takes_part() {
    let home = Home::new("scripted");
    let mut child = home.zrig(&["demo"]).stderr(Stdio::piped()).spawn().unwrap();
    // One line only: on Windows the host may hold this pipe open too. The
    // reader is kept, because `zrig` writes here once more as it leaves.
    let mut said = BufReader::new(child.stderr.take().unwrap());
    let mut first = String::new();
    said.read_line(&mut first).unwrap();
    assert!(first.contains("scripted. No AI takes part"), "{first}");
    writeln!(child.stdin.take().unwrap(), "detach").unwrap();
    assert!(child.wait().unwrap().success());
}

#[test]
fn a_closed_reader_is_not_an_error() {
    let home = Home::new("closed");
    let mut child = home.zrig(&["demo"]).spawn().unwrap();
    drop(child.stdout.take());
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
}

#[test]
fn attaching_where_no_host_runs_says_so() {
    let home = Home::new("nowhere");
    let run = home
        .zrig(&["attach"])
        .arg(home.0.join("nothing"))
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1));
    let said = String::from_utf8_lossy(&run.stderr);
    assert!(said.contains("no session host is running there"), "{said}");
    assert!(run.stdout.is_empty());
}
