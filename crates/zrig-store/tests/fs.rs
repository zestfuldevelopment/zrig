//! The real file system.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use zrig_store::{Copied, Disk, FsDisk, Incarnation, Status, Store, StoreError, read};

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

/// Every file with its content and the time of its last change.
fn all_in(dir: &Path) -> BTreeMap<OsString, (Vec<u8>, SystemTime)> {
    let files = std::fs::read_dir(dir).unwrap().map(|file| {
        let file = file.unwrap();
        let changed = file.metadata().unwrap().modified().unwrap();
        let content = std::fs::read(file.path()).unwrap();
        (file.file_name(), (content, changed))
    });
    files.collect()
}

fn records(copied: &mut Copied) -> (Status, Vec<Vec<u8>>) {
    let recovery = read(copied).unwrap();
    let records = recovery.records.into_iter().map(|it| it.payload.to_vec());
    (recovery.status, records.collect())
}

/// RIG-SES-001: whoever reads a session without a host changes nothing in it.
#[test]
fn reading_changes_nothing_also_with_a_torn_end() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("session");
    assert!(Copied::of(&dir).unwrap().is_none());
    assert!(!dir.exists());

    let (mut store, _) = Store::open(FsDisk::open(&dir).unwrap(), INC).unwrap();
    store.append(&["one", "two"]).unwrap();
    drop(store);
    std::fs::write(dir.join("phone.json"), "a key").unwrap();
    let before = all_in(&dir);
    let mut copied = Copied::of(&dir).unwrap().unwrap();
    let expected = vec![b"one".to_vec(), b"two".to_vec()];
    assert_eq!(records(&mut copied), (Status::Clean, expected.clone()));
    assert_eq!(all_in(&dir), before);
    // The files of others are left out, and nothing can be written.
    let names = copied.list().unwrap();
    assert!(!names.iter().any(|it| it == "phone.json" || it == "lock"));
    let log = names.iter().find(|it| it.starts_with("log-")).unwrap();
    let writes = [
        copied.write(log, 0, b"x"),
        copied.truncate(log, 0),
        copied.sync(log),
        copied.rename(log, "other"),
        copied.remove(log),
        copied.sync_dir(),
    ];
    for written in writes {
        let refused = written.unwrap_err().kind();
        assert_eq!(refused, std::io::ErrorKind::ReadOnlyFilesystem);
    }

    // As after a power loss while a record was being written.
    let mut file = File::options().append(true).open(dir.join(log)).unwrap();
    file.write_all(b"half a record").unwrap();
    drop(file);
    let before = all_in(&dir);
    let mut copied = Copied::of(&dir).unwrap().unwrap();
    let torn = Status::Torn { bytes: 13 };
    assert_eq!(records(&mut copied), (torn, expected));
    assert_eq!(all_in(&dir), before);
}

/// RIG-SES-001.
#[test]
fn readers_share_a_session_and_give_way_to_a_host() {
    within(Duration::from_secs(20), || {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("session");
        drop(Store::open(FsDisk::open(&dir).unwrap(), INC).unwrap());

        // As if another reader were copying right now.
        let lock = File::open(dir.join("lock")).unwrap();
        lock.lock_shared().unwrap();
        assert!(Copied::of(&dir).unwrap().is_some());
        // A host waits for it.
        let done = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(lock);
        });
        let host = FsDisk::open(&dir).unwrap();
        done.join().unwrap();
        assert!(matches!(Copied::of(&dir), Err(StoreError::InUse(_))));
        drop(host);

        // Whoever has read it holds nothing any more.
        let copied = Copied::of(&dir).unwrap();
        FsDisk::open(&dir).unwrap();
        drop(copied);
    });
}

/// RIG-SES-001, RIG-PLAT-001: on Windows, a file that somebody has open can keep others from
/// renaming or deleting it.
#[test]
fn a_host_can_replace_and_delete_what_a_reader_has_open() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("session");
    let mut open = Vec::new();
    for turn in 0..4 {
        let (mut store, _) = Store::open(FsDisk::open(&dir).unwrap(), INC).unwrap();
        store.append(&["a record"]).unwrap();
        store.snapshot(b"the state").unwrap();
        store.append(&["another"]).unwrap();
        assert_eq!(store.last_index(), 2 * (turn + 1));
        drop(store);
        // As `Copied` opens them, but kept.
        for file in std::fs::read_dir(&dir).unwrap() {
            let path = file.unwrap().path();
            if !path.ends_with("lock") {
                open.push(File::open(path).unwrap());
            }
        }
    }
    let mut copied = Copied::of(&dir).unwrap().unwrap();
    assert_eq!(
        records(&mut copied),
        (Status::Clean, vec![b"another".to_vec()])
    );
    drop(open);
}

/// Another user's files are not shown as somebody's session.
#[cfg(unix)]
#[test]
fn a_directory_that_others_can_open_is_not_read() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("session");
    drop(Store::open(FsDisk::open(&dir).unwrap(), INC).unwrap());
    let open_to_all = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&dir, open_to_all).unwrap();
    let refused = || matches!(Copied::of(&dir), Err(StoreError::Insecure { .. }));
    assert!(refused());
    // That comes before anything in it is looked for.
    std::fs::remove_file(dir.join("lock")).unwrap();
    assert!(refused());
}
