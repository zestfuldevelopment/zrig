use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

/// A person's two Enters: the phone is revoked at the first and the host stops
/// at the second. The phone's key is in a file of this user's and not on screen.
#[test]
fn rig_auth_002_the_phone_is_revoked_when_the_person_says() {
    let mut program = Command::new(env!("CARGO_BIN_EXE_zrig-demo"))
        .arg("revoke")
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

    let file = said
        .split("ZRIG_LINE='")
        .nth(1)
        .and_then(|rest| rest.split('\'').next())
        .expect("the line's file")
        .to_owned();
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
