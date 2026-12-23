//! The real file system.

use std::process::{Command, Stdio};
use std::time::Duration;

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

/// Fails if `test` takes longer than this. Without it, a test that waits for ever is
/// noticed only when CI gives up.
fn within(limit: Duration, test: impl FnOnce() + Send + 'static) {
    let (tell, done) = std::sync::mpsc::channel();
    let running = std::thread::spawn(move || {
        test();
        let _ = tell.send(());
    });
    let waited = done.recv_timeout(limit);
    let too_long = waited == Err(std::sync::mpsc::RecvTimeoutError::Timeout);
    assert!(!too_long, "still running after {limit:?}");
    if let Err(panic) = running.join() {
        std::panic::resume_unwind(panic);
    }
}

/// RIG-SES-001: a session has one host.
#[test]
fn a_second_opener_is_refused_until_the_first_is_gone() {
    within(Duration::from_secs(20), || {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("session");
        let first = FsDisk::open(&dir).unwrap();
        assert!(matches!(FsDisk::open(&dir), Err(StoreError::InUse(_))));
        drop(first);
        FsDisk::open(&dir).unwrap();
    });
}

/// A host starts its provider while it holds the lock. On Unix, the new process has a
/// copy of the lock until it runs its own program, so for a moment a session that was
/// just closed still looks open.
#[test]
fn a_process_that_is_being_started_does_not_keep_the_session() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("session");
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    let mut child = Command::new(std::env::current_exe().unwrap());
                    child.arg("--list").stdout(Stdio::null());
                    child.status().unwrap();
                }
            });
        }
        let opened = (0..2_000).map(|_| FsDisk::open(&dir).map(drop));
        let opened: Result<(), _> = opened.collect();
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        opened.unwrap();
    });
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
