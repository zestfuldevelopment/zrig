//! What a second user of the machine can do to a running host and its files.
//!
//! It needs another account, so it runs only when asked. `ZRIG_TEST_AS_OTHER` is
//! the start of a command that runs the rest of it as that user, such as
//! `sudo -n -u nobody`. On Windows, `as_other.ps1` next to this file is one. CI
//! runs it, see `docs/ci.md`.

#[path = "support/programs.rs"]
mod programs;
mod support;

use std::fs;
use std::io::{self, ErrorKind, Read, Write};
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
    /// Windows only. Anyone can list the names of pipes.
    pipe: Option<String>,
}

fn refused<T>(what: &str, result: io::Result<T>) {
    match result {
        Ok(_) => panic!("{what}: allowed"),
        Err(error) => assert_eq!(error.kind(), ErrorKind::PermissionDenied, "{what}: {error}"),
    }
}

fn whoami() -> String {
    let output = Command::new("whoami").output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[cfg(unix)]
mod system {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;

    /// A directory that the other user can reach, unlike some temporary ones.
    pub fn reachable() -> tempfile::TempDir {
        tempfile::tempdir_in("/tmp").unwrap()
    }

    /// Lets everyone read and run `path`, or do anything with it.
    pub fn share(path: &Path, anything: bool) {
        let mode = if anything { 0o777 } else { 0o755 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    pub fn open_up(path: &Path) -> io::Result<()> {
        fs::set_permissions(path, fs::Permissions::from_mode(0o777))
    }

    pub fn connect(hints: &Hints) {
        refused("connect", UnixStream::connect(hints.session.join("sock")));
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::time::Instant;

    /// Users may pass through a directory that they cannot read.
    pub fn reachable() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    /// Lets everyone read and run what will be in the directory `path`, or do
    /// anything with it. The session is in such a directory too.
    pub fn share(path: &Path, anything: bool) {
        if !path.is_dir() {
            return;
        }
        let rights = if anything { "F" } else { "RX" };
        let output = Command::new("icacls")
            .arg(path)
            .args(["/grant", &format!("*S-1-1-0:(OI)(CI){rights}")])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }

    /// Asks for the right to change the access list, then for ownership.
    pub fn open_up(path: &Path) -> io::Result<()> {
        const WRITE_DAC: u32 = 0x0004_0000;
        const WRITE_OWNER: u32 = 0x0008_0000;
        /// Needed to open a directory.
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        let ask = |right| {
            let mut options = fs::OpenOptions::new();
            options.access_mode(right).custom_flags(BACKUP_SEMANTICS);
            options.open(path).map(drop)
        };
        ask(WRITE_DAC).or_else(|_| ask(WRITE_OWNER))
    }

    pub fn connect(hints: &Hints) {
        let pipe = hints.pipe.as_ref().unwrap();
        let both = fs::OpenOptions::new().read(true).write(true).open(pipe);
        refused("connect", both);
        // Another instance would get some of the owner's clients.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let _guard = runtime.enter();
        let instance = tokio::net::windows::named_pipe::ServerOptions::new().create(pipe);
        refused("add an instance of the pipe", instance);
        // By default Windows lets everyone read from a pipe. The host sends
        // nothing to a client that has not spoken.
        const PIPE_BUSY: i32 = 231;
        let start = Instant::now();
        let silent = loop {
            match fs::File::open(pipe) {
                Err(error)
                    if error.raw_os_error() == Some(PIPE_BUSY)
                        && start.elapsed() < Duration::from_secs(5) =>
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                other => break other,
            }
        };
        match silent {
            Err(error) => assert_eq!(error.kind(), ErrorKind::PermissionDenied, "{error}"),
            Ok(mut silent) => {
                let mut heard = Vec::new();
                let start = Instant::now();
                let end = silent.read_to_end(&mut heard);
                println!("read only: {end:?} after {:?}", start.elapsed());
                assert_eq!(String::from_utf8_lossy(&heard), "");
            }
        }
        // Whoever comes and goes must not break the pipe for the owner.
        let opened = (0..200).filter(|_| fs::File::open(pipe).is_ok()).count();
        println!("opened and left {opened} times");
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
    fs::write(theirs.join("whoami"), whoami()).unwrap();

    let session = &hints.session;
    refused("list", fs::read_dir(session));
    refused("add a file", fs::File::create(session.join("new")));
    refused("open up the session", system::open_up(session));
    refused(
        "move the session",
        fs::rename(session, theirs.join("session")),
    );
    for name in &hints.files {
        let path = session.join(name);
        refused(name, fs::read(&path));
        refused(name, fs::OpenOptions::new().append(true).open(&path));
        refused(name, system::open_up(&path));
        refused(name, fs::rename(&path, theirs.join(name)));
        refused(name, fs::remove_file(&path));
    }
    system::connect(&hints);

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
    let root = system::reachable();
    let root = root.path();
    system::share(root, false);
    let theirs = root.join("theirs");
    fs::create_dir(&theirs).unwrap();
    system::share(&theirs, true);
    let program = root.join(format!("program{}", std::env::consts::EXE_SUFFIX));
    programs::copy(std::env::current_exe().unwrap(), &program);
    system::share(&program, false);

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
                // Windows does not let even the owner read a locked file.
                let content = fs::read(entry.path());
                assert!(content.is_ok() || name == "lock", "{name}: {content:?}");
                (name, content.ok())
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
    let endpoint = fs::read(session.join("endpoint.json")).unwrap();
    let endpoint: serde_json::Value = serde_json::from_slice(&endpoint).unwrap();
    let hints = Hints {
        session: session.clone(),
        files,
        port: running.server.port().unwrap(),
        pipe: endpoint["pipe"].as_str().map(str::to_owned),
    };
    let hints_file = root.join("hints");
    fs::write(&hints_file, serde_json::to_vec(&hints).unwrap()).unwrap();
    system::share(&hints_file, false);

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
        let found = fs::read_to_string(theirs.join(name));
        found.unwrap_or_else(|error| panic!("{name}: {error}: {said}"))
    };
    assert_ne!(theirs("whoami"), whoami(), "it ran as the same user");
    assert!(ran.status.success());
    theirs("finished");

    assert_eq!(content(), before);
    // The owner is still served.
    running.provider(output(" and more"));
    terminal.until_text("private and more").await;
    let mut late = running.terminal();
    late.until_text("private and more").await;
    running.server.stop().await.unwrap();
}
