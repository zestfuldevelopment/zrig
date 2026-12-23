use std::process::{Command, Stdio};

/// The program as it is run: the real host, session logic and bridge, the
/// scripted provider in a process of its own, and two clients.
#[test]
fn rig_ses_001_rig_ses_002_the_first_demonstration_is_met() {
    let ran = Command::new(env!("CARGO_BIN_EXE_zrig-demo"))
        .args(["first", "--json"])
        .stdin(Stdio::null())
        .output()
        .expect("the program runs");
    let out = String::from_utf8_lossy(&ran.stdout);
    let err = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(0), "{out}\n{err}");
    assert_eq!(out.lines().count(), 3, "{out}");
    assert!(
        out.lines().all(|line| line.contains(r#""result":"met""#)),
        "{out}"
    );
}
