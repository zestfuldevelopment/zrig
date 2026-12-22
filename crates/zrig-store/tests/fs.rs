//! The real file system.

use std::process::{Command, Stdio};

use zrig_store::{FsDisk, Incarnation, Status, Store, StoreError};

const INC: Incarnation = Incarnation([7; 16]);

#[test]
fn records_and_snapshots_survive_reopening() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("nested/session");
    {
        let (mut store, recovery) = Store::open(FsDisk::open(&dir).unwrap(), INC).unwrap();
        assert_eq!(recovery.status, Status::Clean);
        store.append(&["one", "two"]).unwrap();
        store.snapshot(b"state at two").unwrap();
        assert_eq!(store.append(&["three"]).unwrap(), 3);
    }
    let (store, recovery) = Store::open(FsDisk::open(&dir).unwrap(), Incarnation([8; 16])).unwrap();
    assert_eq!(store.incarnation(), INC);
    assert_eq!(recovery.status, Status::Clean);
    let snapshot = recovery.snapshot.unwrap();
    assert_eq!(
        (snapshot.index, &snapshot.payload[..]),
        (2, &b"state at two"[..])
    );
    assert_eq!(recovery.records.len(), 1);
    assert_eq!(
        (recovery.records[0].index, &recovery.records[0].payload[..]),
        (3, &b"three"[..])
    );
}

/// RIG-SES-001: a session has one host.
#[test]
fn a_second_opener_is_refused_until_the_first_is_gone() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("session");
    let first = FsDisk::open(&dir).unwrap();
    assert!(matches!(FsDisk::open(&dir), Err(StoreError::InUse(_))));
    drop(first);
    FsDisk::open(&dir).unwrap();
}

/// Not a test of its own. The next test runs it in a child process.
#[test]
#[ignore = "helper process"]
fn hold_the_lock() {
    let dir = std::env::var_os("ZRIG_TEST_DIR").unwrap();
    let (mut store, _) = Store::open(FsDisk::open(dir).unwrap(), INC).unwrap();
    store.append(&["from the child"]).unwrap();
    std::fs::write(std::env::var_os("ZRIG_TEST_READY").unwrap(), "").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(60));
}

#[test]
fn a_killed_process_releases_the_session_and_keeps_its_records() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("session");
    let ready = root.path().join("ready");
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "hold_the_lock"])
        .env("ZRIG_TEST_DIR", &dir)
        .env("ZRIG_TEST_READY", &ready)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    while !ready.exists() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "the helper ended early"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(matches!(FsDisk::open(&dir), Err(StoreError::InUse(_))));
    child.kill().unwrap();
    child.wait().unwrap();
    // Windows may release the lock shortly after the process has ended.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let disk = loop {
        match FsDisk::open(&dir) {
            Ok(disk) => break disk,
            Err(StoreError::InUse(_)) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(error) => panic!("{error}"),
        }
    };
    let (_, recovery) = Store::open(disk, INC).unwrap();
    assert_eq!(recovery.records[0].payload, b"from the child");
}

/// RIG-PRIV-004.
#[cfg(unix)]
#[test]
fn only_the_owner_can_read_a_session() {
    use std::os::unix::fs::PermissionsExt;
    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("nested/session");
    let (mut store, _) = Store::open(FsDisk::open(&dir).unwrap(), INC).unwrap();
    store.append(&["private"]).unwrap();
    store.snapshot(b"private").unwrap();
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(dir.parent().unwrap()), 0o700);
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        assert_eq!(mode(&path), 0o600, "{}", path.display());
    }
    drop(store);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o750)).unwrap();
    assert!(matches!(
        FsDisk::open(&dir),
        Err(StoreError::Insecure { .. })
    ));
}

/// Reports the access list so the run shows what was granted.
/// RIG-PRIV-004.
#[cfg(windows)]
#[test]
fn only_the_owner_can_read_a_session() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("session");
    let (mut store, _) = Store::open(FsDisk::open(&dir).unwrap(), INC).unwrap();
    store.append(&["private"]).unwrap();
    for path in [dir.clone(), dir.join("mark")] {
        let output = Command::new("icacls").arg(&path).output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        println!("{text}");
        let grants = text.matches(":(").count();
        assert_eq!(
            grants,
            1,
            "expected one entry for {}: {text}",
            path.display()
        );
        assert!(text.contains("OWNER RIGHTS"), "{text}");
    }
}

/// RIG-PRIV-004. This needs a second account. `ZRIG_TEST_AS_OTHER` is the start
/// of a command that runs the rest of it as that user, such as
/// `sudo -n -u nobody`.
#[cfg(unix)]
#[test]
#[ignore = "needs a second user in ZRIG_TEST_AS_OTHER"]
fn another_user_can_neither_read_nor_change_a_session() {
    use std::os::unix::fs::PermissionsExt;
    let prefix = std::env::var("ZRIG_TEST_AS_OTHER").expect("ZRIG_TEST_AS_OTHER is not set");
    let as_other = |script: &str, path: &std::path::Path| {
        let mut words = prefix.split_whitespace();
        let output = Command::new(words.next().unwrap())
            .args(words)
            .args(["sh", "-c", script, "sh"])
            .arg(path)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        output.status.success()
    };
    // A place that the other user can reach, unlike some temporary directories.
    let root = tempfile::tempdir_in("/tmp").unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let dir = root.path().join("session");
    let (mut store, _) = Store::open(FsDisk::open(&dir).unwrap(), INC).unwrap();
    store.append(&["one", "two"]).unwrap();
    store.snapshot(b"state at two").unwrap();
    store.append(&["private"]).unwrap();
    drop(store);

    // Without these, a broken prefix would look like a refusal.
    let open = root.path().join("open");
    std::fs::write(&open, "for everyone").unwrap();
    std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o666)).unwrap();
    assert!(as_other(r#"cat "$1" && echo more >> "$1""#, &open));
    let me = std::fs::metadata(&open).unwrap();
    let theirs = root.path().join("theirs");
    std::fs::create_dir(&theirs).unwrap();
    std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(as_other(r#": > "$1""#, &theirs.join("file")));
    let other = std::fs::metadata(theirs.join("file")).unwrap();
    let uid = std::os::unix::fs::MetadataExt::uid;
    assert_ne!(uid(&me), uid(&other), "the command ran as the same user");

    let content = || {
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .map(|path| (std::fs::read(&path).unwrap(), path))
            .collect();
        files.sort();
        files
    };
    let before = content();
    assert!(before.len() >= 4, "log, snapshot, mark and lock");
    assert!(!as_other(r#"ls "$1""#, &dir), "listed the session");
    assert!(!as_other(r#": > "$1/new""#, &dir), "added a file");
    for (_, path) in &before {
        for script in [
            r#"cat "$1""#,
            r#"echo x >> "$1""#,
            r#"rm -f "$1""#,
            r#"mv "$1" "$1.gone""#,
            r#"chmod 666 "$1""#,
        ] {
            assert!(!as_other(script, path), "{script}: {}", path.display());
        }
    }
    assert!(!as_other(r#"mv "$1" "$1.gone""#, &dir), "moved the session");
    assert_eq!(content(), before);
    let (_, recovery) = Store::open(FsDisk::open(&dir).unwrap(), INC).unwrap();
    assert_eq!(recovery.records.last().unwrap().payload, b"private");
}
