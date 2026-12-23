//! RIG-PLAT-001: the built command over redirected streams, on each host.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Longer than a request must have been shown before an answer is taken.
const READING: Duration = Duration::from_millis(900);

fn zrig() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zrig"));
    command
        .args(["demo"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    command
}

/// Reads until a line containing `needle`, keeping everything read.
fn until(out: &mut impl BufRead, seen: &mut String, needle: &str) {
    loop {
        let mut line = String::new();
        assert!(
            out.read_line(&mut line).unwrap() > 0,
            "{needle:?} never printed:\n{seen}"
        );
        seen.push_str(&line);
        if line.contains(needle) {
            return;
        }
    }
}

#[test]
fn a_redirected_session_can_be_followed_and_answered() {
    let mut child = zrig().spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut seen = String::new();

    until(&mut out, &mut seen, "to answer: answer 1");
    std::thread::sleep(READING);
    writeln!(input, "answer 1 1").unwrap();
    until(&mut out, &mut seen, "to type: text 2");
    std::thread::sleep(READING);
    writeln!(input, "text 2 release").unwrap();
    until(&mut out, &mut seen, "end of the demo");
    drop(input);
    for line in out.lines() {
        seen.push_str(&line.unwrap());
        seen.push('\n');
    }
    assert!(child.wait().unwrap().success());

    assert!(seen.contains("answered by you:"), "{seen}");
    assert!(seen.contains("│ Approve once"), "{seen}");
    // The hostile tool output arrived as text.
    assert!(seen.contains("<U+001B>]52;c;"), "{seen}");
    assert!(
        !seen.chars().any(|c| c.is_control() && c != '\n'),
        "{seen:?}"
    );
}

#[test]
fn end_of_input_leaves_a_waiting_request_undecided() {
    let mut child = zrig().spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"y\nyes\n1\nanswer 1 1\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let seen = String::from_utf8(output.stdout).unwrap();
    assert!(!seen.contains("answered by"), "{seen}");
    assert!(seen.contains("still waiting"), "{seen}");
}

#[test]
fn a_closed_reader_is_not_an_error() {
    let mut child = zrig().spawn().unwrap();
    drop(child.stdout.take());
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
}

#[test]
fn input_written_in_advance_applies_once_there_is_a_state() {
    let mut child = zrig().spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"interrupt\n")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let seen = String::from_utf8(output.stdout).unwrap();
    assert!(seen.contains("Interrupt acknowledged"), "{seen}");
    // Starting up is not a failure to warn about.
    assert!(!seen.contains("DISCONNECTED"), "{seen}");
}

#[test]
fn attaching_where_no_host_runs_says_so() {
    let nowhere = std::env::temp_dir().join(format!("zrig-nowhere-{}", std::process::id()));
    let run = Command::new(env!("CARGO_BIN_EXE_zrig"))
        .arg("attach")
        .arg(&nowhere)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1));
    let said = String::from_utf8_lossy(&run.stderr);
    assert!(said.contains("no session host is running there"), "{said}");
    assert!(run.stdout.is_empty());
}
