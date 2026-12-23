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
        let out = self.zrig(&["stop"]).output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = self.zrig(&["stop"]).stdout(Stdio::null()).status();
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
        Self::of(home.zrig(&[]))
    }

    fn of(mut command: Command) -> Self {
        let mut child = command.spawn().unwrap();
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
    let ask = || home.zrig(&["phone"]).output().unwrap();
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

    let asked = home.zrig(&["phone"]).output().unwrap();
    assert!(!asked.status.success());
    assert!(asked.stdout.is_empty());
    assert!(home.stop().contains("no host is running"));
}

#[test]
fn zrig_says_that_no_ai_takes_part() {
    let home = Home::new("scripted");
    let mut child = home.zrig(&[]).stderr(Stdio::piped()).spawn().unwrap();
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
    let mut child = home.zrig(&[]).spawn().unwrap();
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

/// RIG-PLAT-001: redirected `zrig` has no window to ask the size of, so it
/// runs no `tput` to ask. In a session of its own it has no terminal at all,
/// as under a service.
#[cfg(unix)]
#[test]
fn redirected_zrig_starts_no_tput() {
    use std::os::unix::fs::PermissionsExt;
    const ALONE: &str = "POSIX::setsid() or die 'setsid'; \
        open(my $tty, '<', '/dev/tty') and die 'there is a terminal'; \
        exec @ARGV or die 'exec'";

    let home = Home::new("tput");
    let bin = home.0.join("bin");
    let ran = home.0.join("tput-ran");
    fs::create_dir_all(&bin).unwrap();
    let tput = bin.join("tput");
    let script = format!("#!/bin/sh\n: > '{}'\necho 80\n", ran.display());
    fs::write(&tput, script).unwrap();
    fs::set_permissions(&tput, fs::Permissions::from_mode(0o755)).unwrap();

    let plain = home.zrig(&[]);
    let mut alone = Command::new("perl");
    alone
        .args(["-MPOSIX", "-e", ALONE])
        .arg(plain.get_program())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (name, value) in plain.get_envs() {
        alone.env(name, value.expect("each is set"));
    }
    alone.env("PATH", format!("{}:/usr/bin:/bin", bin.display()));

    let mut run = Run::of(alone);
    run.until("you can now: say");
    run.detach();
    assert!(!ran.exists(), "tput was run");
}
