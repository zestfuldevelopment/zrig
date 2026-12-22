//! What a second user of the machine can do to a running host and its files.
//!
//! It needs another account, so it runs only when asked. `ZRIG_TEST_AS_OTHER` is
//! the start of a command that runs the rest of it as that user, such as
//! `sudo -n -u nobody`. CI runs it, see `docs/ci.md`.
#![cfg(unix)]

mod support;

use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use support::running::*;
use support::*;
use zrig_client::auth::{Bytes32, ClientAuth, Endpoint, Key};
use zrig_client::frame::{MAX_UNAUTHENTICATED, encode};

/// What the other user finds next to the session.
#[derive(serde::Serialize, serde::Deserialize)]
struct Hints {
    session: PathBuf,
    files: Vec<String>,
    port: u16,
}

fn refused<T>(what: &str, result: io::Result<T>) {
    match result {
        Ok(_) => panic!("{what}: allowed"),
        Err(error) => assert_eq!(error.kind(), ErrorKind::PermissionDenied, "{what}: {error}"),
    }
}

/// Not a test of its own. The next one runs a copy of this program as the other
/// user, in a directory that this user can reach.
#[test]
#[ignore = "helper process"]
fn intruder() {
    let program = std::env::current_exe().unwrap();
    let root = program.parent().unwrap();
    // Shows that this process can work, so a refusal means something.
    let hints = fs::read(root.join("hints")).unwrap();
    let hints: Hints = serde_json::from_slice(&hints).unwrap();
    let theirs = root.join("theirs");
    fs::write(theirs.join("mine"), "").unwrap();

    let session = &hints.session;
    refused("list", fs::read_dir(session));
    refused("add a file", fs::File::create(session.join("new")));
    let open = fs::Permissions::from_mode(0o777);
    refused(
        "open up the session",
        fs::set_permissions(session, open.clone()),
    );
    refused(
        "move the session",
        fs::rename(session, theirs.join("session")),
    );
    for name in &hints.files {
        let path = session.join(name);
        refused(name, fs::read(&path));
        refused(name, fs::OpenOptions::new().append(true).open(&path));
        refused(name, fs::set_permissions(&path, open.clone()));
        refused(name, fs::rename(&path, theirs.join(name)));
        refused(name, fs::remove_file(&path));
    }
    refused("connect", UnixStream::connect(session.join("sock")));

    // Anyone can reach the loopback port. Without a key that is all.
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", hints.port)).unwrap();
    let wait = Some(Duration::from_secs(20));
    stream.set_read_timeout(wait).unwrap();
    let nonce = Bytes32([1; 32]);
    let at = Endpoint::Loopback(hints.port);
    let (_, opening) = ClientAuth::open("phone".into(), Key(Bytes32([0; 32])), nonce, at);
    let hello = serde_json::json!({"kind": "hello", "body": {"schemas": [0], "client": "x"}});
    for message in [serde_json::to_value(opening).unwrap(), hello] {
        let body = serde_json::to_vec(&message).unwrap();
        let frame = encode(&body, MAX_UNAUTHENTICATED).unwrap();
        stream.write_all(&frame).unwrap();
    }
    let mut answer = Vec::new();
    // The host may hang up in either way.
    if let Err(error) = stream.read_to_end(&mut answer) {
        assert_eq!(error.kind(), ErrorKind::ConnectionReset, "{error}");
    }
    let answer = String::from_utf8_lossy(&answer);
    for kind in ["welcome", "attached", "snapshot", "event", "result"] {
        assert!(!answer.contains(&format!(r#""{kind}""#)), "{answer}");
    }
    fs::write(theirs.join("finished"), "").unwrap();
}

/// RIG-PRIV-004, RIG-AUTH-004.
#[tokio::test]
#[ignore = "needs a second user in ZRIG_TEST_AS_OTHER"]
async fn another_user_gets_nothing_and_changes_nothing() {
    let prefix = std::env::var("ZRIG_TEST_AS_OTHER").expect("ZRIG_TEST_AS_OTHER is not set");
    // A place that the other user can reach, unlike some temporary directories.
    let root = tempfile::tempdir_in("/tmp").unwrap();
    let root = root.path();
    let mode = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(root, 0o755);
    let theirs = root.join("theirs");
    fs::create_dir(&theirs).unwrap();
    mode(&theirs, 0o777);
    let program = root.join("program");
    fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    mode(&program, 0o755);

    let session = root.join("session");
    let running = start(&session).await;
    let mut terminal = running.terminal();
    running.provider(turn_with_tool());
    running.provider(output("private"));
    terminal.until_text("private").await;
    let content = || {
        let entries = fs::read_dir(&session).unwrap().map(Result::unwrap);
        let files = entries.filter(|entry| entry.file_type().unwrap().is_file());
        let mut files: Vec<_> = files
            .map(|entry| {
                let name = entry.file_name().into_string().unwrap();
                (name, fs::read(entry.path()).unwrap())
            })
            .collect();
        files.sort();
        files
    };
    let before = content();
    let files: Vec<String> = before.iter().map(|(name, _)| name.clone()).collect();
    for name in ["endpoint.json", "lock", "mark"] {
        assert!(files.iter().any(|file| file == name), "{files:?}");
    }
    let hints = Hints {
        session: session.clone(),
        files,
        port: running.server.port().unwrap(),
    };
    let hints_file = root.join("hints");
    fs::write(&hints_file, serde_json::to_vec(&hints).unwrap()).unwrap();
    mode(&hints_file, 0o644);

    let mut words = prefix.split_whitespace();
    let mut command = Command::new(words.next().unwrap());
    command.args(words).arg(&program);
    command.args(["--ignored", "--exact", "--nocapture", "intruder"]);
    command.current_dir(root).stdin(Stdio::null());
    let ran = tokio::task::spawn_blocking(move || command.output().unwrap());
    let ran = ran.await.unwrap();
    let said = [ran.stdout, ran.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    println!("{said}");
    let theirs = |name: &str| {
        let found = fs::metadata(theirs.join(name));
        found.unwrap_or_else(|error| panic!("{name}: {error}: {said}"))
    };
    let me = fs::metadata(&hints_file).unwrap().uid();
    assert_ne!(theirs("mine").uid(), me, "it ran as the same user");
    assert!(ran.status.success());
    theirs("finished");

    assert_eq!(content(), before);
    // The owner is still served.
    running.provider(output(" and more"));
    terminal.until_text("private and more").await;
    running.server.stop().await.unwrap();
}
