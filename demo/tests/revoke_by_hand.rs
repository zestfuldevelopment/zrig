use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

/// A person's two Enters: the phone is revoked at the first and the host stops
/// at the second. The phone's key is in a file of this user's and not on screen.
#[test]
fn rig_auth_002_the_phone_is_revoked_when_the_person_says() {
    let mut program = Command::new(env!("CARGO_BIN_EXE_zrig-demo"))
        .args(["revoke", "--json"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the program runs");
    let mut input = program.stdin.take().expect("piped");
    let mut out = BufReader::new(program.stdout.take().expect("piped"));
    let mut said = String::new();
    let mut read_to = |said: &mut String, words: &str| {
        while !said.contains(words) {
            assert!(out.read_line(said).expect("text") > 0, "{said}");
        }
    };
    read_to(&mut said, "to revoke the phone.");

    // The first line is for a program that starts the clients.
    let first = said.lines().next().expect("a line");
    let place: Value = serde_json::from_str(first).expect("JSON");
    let file = place["phone_line"]
        .as_str()
        .expect("the line's file")
        .to_owned();
    assert!(place["session_folder"].is_string());
    assert!(said.contains(&format!("ZRIG_LINE='{file}'")), "{said}");
    let line: Value =
        serde_json::from_slice(&std::fs::read(&file).expect("the line")).expect("JSON");
    let key = line["key"].as_str().expect("a key");
    assert!(line["port"].is_u64() && line["session"].is_string());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).expect("the file").permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }

    input.write_all(b"\n").expect("a line");
    read_to(&mut said, "to stop the host.");
    input.write_all(b"\n").expect("a line");
    out.read_to_string(&mut said).expect("text");
    assert!(program.wait().expect("it ends").success(), "{said}");
    assert!(said.contains("counts 1 start(s) and 0 "), "{said}");
    assert!(!said.contains(key), "the key is on screen");
    assert!(
        !std::path::Path::new(&file).exists(),
        "the key is left behind"
    );
}

/// Whoever started it may leave without revoking: nothing with a key stays.
#[test]
fn rig_auth_002_leaving_without_revoking_removes_the_key() {
    let ran = Command::new(env!("CARGO_BIN_EXE_zrig-demo"))
        .args(["revoke", "--json"])
        .stdin(Stdio::null())
        .output()
        .expect("the program runs");
    let out = String::from_utf8_lossy(&ran.stdout);
    let place: Value = serde_json::from_str(out.lines().next().expect("a line")).expect("JSON");
    let file = place["phone_line"].as_str().expect("the line's file");
    assert_eq!(ran.status.code(), Some(1), "{out}");
    assert!(!out.contains("is revoked"), "{out}");
    assert!(
        !std::path::Path::new(file).exists(),
        "the key is left behind"
    );
}
