//! Crashes and corruption at every point, checked against a list of what was
//! acknowledged. Supports RIG-SES-002, RIG-CMD-001 and RIG-EVT-001: nothing
//! acknowledged is lost silently and no index is reused with other content.

mod common;

use common::{MemDisk, Rng};
use zrig_store::{Disk, Incarnation, Recovery, Status, Store, StoreError};

fn inc(n: u8) -> Incarnation {
    Incarnation([n; 16])
}

/// A snapshot in these tests is the list of all records it covers, so any
/// recovery can be expanded to the full history.
fn encode(records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for record in records {
        out.push(u8::try_from(record.len()).unwrap());
        out.extend_from_slice(record);
    }
    out
}

fn expand(recovery: &Recovery) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    if let Some(snapshot) = &recovery.snapshot {
        let mut rest = &snapshot.payload[..];
        while let Some((&len, tail)) = rest.split_first() {
            all.push(tail[..len as usize].to_vec());
            rest = &tail[len as usize..];
        }
        assert_eq!(all.len() as u64, snapshot.index);
    }
    for record in &recovery.records {
        all.push(record.payload.clone());
        assert_eq!(all.len() as u64, record.index);
    }
    all
}

#[derive(Default)]
struct Model {
    attempted: Vec<Vec<u8>>,
    acked: usize,
}

/// Appends batches of one to three records with a snapshot after every fourth
/// batch, until done or the disk fails.
fn workload(disk: MemDisk, model: &mut Model, batches: usize) -> Result<(), StoreError> {
    let (mut store, recovery) = Store::open(disk, inc(1))?;
    assert_eq!(recovery.status, Status::Clean);
    for batch in 0..batches {
        let records: Vec<Vec<u8>> = (0..=batch % 3)
            .map(|n| format!("batch {batch} record {n}").into_bytes())
            .collect();
        model.attempted.extend(records.iter().cloned());
        store.append(&records)?;
        model.acked = model.attempted.len();
        if batch % 4 == 3 {
            store.snapshot(&encode(&model.attempted))?;
        }
    }
    Ok(())
}

/// What must hold after any crash, however it happened.
fn check_after_crash(disk: &MemDisk, model: &Model, context: &str) -> Vec<Vec<u8>> {
    let (store, recovery) =
        Store::open(disk.clone(), inc(2)).unwrap_or_else(|error| panic!("{context}: {error}"));
    let found = expand(&recovery);
    assert!(
        found.len() >= model.acked,
        "{context}: an acknowledged record is gone"
    );
    assert_eq!(
        found,
        model.attempted[..found.len()],
        "{context}: content differs"
    );
    assert!(
        !matches!(recovery.status, Status::Lost { .. }),
        "{context}: {:?}",
        recovery.status
    );
    if model.acked > 0 {
        assert_eq!(
            store.incarnation(),
            inc(1),
            "{context}: incarnation changed"
        );
    }
    found
}

/// RIG-EVT-004.
#[test]
fn every_crash_point_keeps_acknowledged_records() {
    const BATCHES: usize = 14;
    let whole = MemDisk::default();
    workload(whole.clone(), &mut Model::default(), BATCHES).unwrap();
    let ops = whole.ops();
    let mut cases = 0;
    for op in 0..ops {
        for partial in [0, 100, 255] {
            let disk = MemDisk::default();
            disk.crash_at(op, partial);
            let mut model = Model::default();
            workload(disk.clone(), &mut model, BATCHES).unwrap_err();

            let killed = disk.after_kill();
            let found = check_after_crash(&killed, &model, &format!("kill at {op}/{partial}"));
            // Recovery made what it returned durable, so power loss right after
            // a restart takes nothing back.
            for seed in 0..4 {
                let again = killed.after_power_loss(&mut Rng(seed));
                let refound =
                    check_after_crash(&again, &model, &format!("kill, power loss at {op}"));
                assert!(
                    refound.len() >= found.len(),
                    "published records vanished at {op}"
                );
            }
            for seed in 0..24 {
                let mut rng = Rng(seed << 32 | op as u64);
                let lost = disk.after_power_loss(&mut rng);
                check_after_crash(
                    &lost,
                    &model,
                    &format!("power loss at {op}/{partial} seed {seed}"),
                );
                cases += 1;
            }
        }
    }
    println!("{ops} operations, {cases} power-loss cases");
}

/// After a failed sync the records can still be read back, and a second sync
/// can succeed without writing them. Recovery must not trust either.
/// RIG-EVT-004.
#[test]
fn records_from_a_failed_sync_are_written_again_before_use() {
    const BATCHES: usize = 14;
    let whole = MemDisk::default();
    workload(whole.clone(), &mut Model::default(), BATCHES).unwrap();
    let names = whole.op_names();
    let mut readable = 0;
    for op in (0..names.len()).filter(|&op| names[op].starts_with("sync")) {
        let disk = MemDisk::default();
        disk.lose_sync_at(op);
        let mut model = Model::default();
        workload(disk.clone(), &mut model, BATCHES).unwrap_err();
        let context = format!("lost {} at {op}", names[op]);
        let restarted = disk.after_kill();
        let found = check_after_crash(&restarted, &model, &context);
        readable += usize::from(found.len() > model.acked);
        for seed in 0..16 {
            let later = restarted.after_power_loss(&mut Rng(seed));
            let refound = check_after_crash(&later, &model, &context);
            assert!(
                refound.len() >= found.len(),
                "{context}: published records vanished"
            );
        }
        // The restarted process carries on, then the power fails.
        let (mut store, _) = Store::open(restarted.clone(), inc(2)).unwrap();
        store.append(&["after the restart"]).unwrap();
        for seed in 0..16 {
            let later = restarted.after_power_loss(&mut Rng(seed));
            let (_, recovery) = Store::open(later, inc(3)).unwrap();
            let all = expand(&recovery);
            assert_eq!(all[..found.len()], found[..], "{context}");
            assert_eq!(all[found.len()..], [b"after the restart"], "{context}");
        }
    }
    assert!(readable > 0, "no case read back an unsynced record");
}

/// RIG-EVT-004.
#[test]
fn a_crash_during_recovery_is_recoverable() {
    const BATCHES: usize = 9;
    let whole = MemDisk::default();
    workload(whole.clone(), &mut Model::default(), BATCHES).unwrap();
    for op in 0..whole.ops() {
        let disk = MemDisk::default();
        disk.crash_at(op, 200);
        let mut model = Model::default();
        workload(disk.clone(), &mut model, BATCHES).unwrap_err();
        for seed in 0..4 {
            let mut rng = Rng(seed << 32 | op as u64);
            let damaged = disk.after_power_loss(&mut rng);
            let probe = damaged.fork();
            let before = probe.ops();
            Store::open(probe.clone(), inc(2)).unwrap();
            for second in before..probe.ops() {
                let again = damaged.fork();
                again.crash_at(second, 100);
                Store::open(again.clone(), inc(3)).unwrap_err();
                let context = format!("crash at {op}, then in recovery at {second}, seed {seed}");
                check_after_crash(&again.after_kill(), &model, &context);
                check_after_crash(&again.after_power_loss(&mut rng), &model, &context);
            }
        }
    }
}

/// Checks one act of corruption on an intact store. Returns whether it cost data.
fn check_after_corruption(disk: &MemDisk, model: &Model, context: &str) -> bool {
    match Store::open(disk.clone(), inc(2)) {
        Err(StoreError::Unrecoverable(_) | StoreError::UnsupportedVersion { .. }) => true,
        Err(error) => panic!("{context}: {error}"),
        Ok((store, recovery)) => {
            let found = expand(&recovery);
            assert_eq!(
                found,
                model.attempted[..found.len()],
                "{context}: wrong content"
            );
            if found.len() == model.acked {
                return false;
            }
            let first_lost = found.len() as u64 + 1;
            assert_eq!(
                recovery.status,
                Status::Lost { first_lost },
                "{context}: silent loss"
            );
            assert_eq!(store.incarnation(), inc(2), "{context}: incarnation kept");
            if !context.ends_with("deleted") {
                assert!(
                    !recovery.set_aside.is_empty(),
                    "{context}: the damaged file was not kept"
                );
            }
            true
        }
    }
}

/// RIG-EVT-005.
#[test]
fn every_corrupted_byte_is_repaired_or_reported() {
    let disk = MemDisk::default();
    let mut model = Model::default();
    workload(disk.clone(), &mut model, 10).unwrap();
    let (mut repaired, mut reported) = (0, 0);
    for (name, len) in disk.files() {
        for at in 0..len {
            let bad = disk.fork();
            bad.corrupt(&name, |content| content[at] ^= 0x40);
            let cost = check_after_corruption(&bad, &model, &format!("{name} byte {at}"));
            if cost {
                reported += 1
            } else {
                repaired += 1
            }
            let cut = disk.fork();
            cut.corrupt(&name, |content| content.truncate(at));
            check_after_corruption(&cut, &model, &format!("{name} cut to {at}"));
        }
        let gone = disk.fork();
        gone.delete(&name);
        check_after_corruption(&gone, &model, &format!("{name} deleted"));
    }
    println!("{repaired} flips cost nothing, {reported} were reported");
    assert!(repaired > 0 && reported > 0);
}

/// The second record of a torn batch can be intact. It must not reappear after
/// a new record that happens to end where it begins.
#[test]
fn a_dropped_record_does_not_come_back() {
    let disk = MemDisk::default();
    let (mut store, _) = Store::open(disk.clone(), inc(1)).unwrap();
    store.append(&["kept"]).unwrap();
    disk.crash_at(disk.ops() + 1, 0);
    store.append(&["old one", "old two"]).unwrap_err();
    let disk = disk.after_kill();
    let log = "log-00000000000000000001";
    disk.corrupt(log, |content| {
        let at = content
            .windows(7)
            .position(|window| window == b"old one")
            .unwrap();
        content[at] ^= 1;
    });
    let (mut store, recovery) = Store::open(disk.clone(), inc(2)).unwrap();
    assert!(matches!(recovery.status, Status::Torn { .. }));
    store.append(&["new one"]).unwrap();
    let (store, recovery) = Store::open(disk, inc(2)).unwrap();
    assert_eq!(expand(&recovery), [&b"kept"[..], b"new one"]);
    assert_eq!(
        (recovery.status, store.incarnation()),
        (Status::Clean, inc(1))
    );
}

#[test]
fn an_unreadable_newest_snapshot_costs_nothing() {
    let disk = MemDisk::default();
    let mut model = Model::default();
    workload(disk.clone(), &mut model, 14).unwrap();
    let snapshots: Vec<_> = disk
        .files()
        .into_iter()
        .filter(|(name, _)| name.starts_with("snap-"))
        .collect();
    assert_eq!(
        snapshots.len(),
        2,
        "older snapshots are deleted, one is kept as a fallback"
    );
    let (newest, len) = &snapshots[1];
    for at in (0..*len).filter(|&at| at != 7) {
        let bad = disk.fork();
        bad.corrupt(newest, |content| content[at] ^= 1);
        let (store, recovery) = Store::open(bad, inc(2)).unwrap();
        assert_eq!(recovery.status, Status::Clean, "byte {at}");
        assert_eq!(expand(&recovery), model.attempted, "byte {at}");
        assert_eq!(recovery.set_aside.len(), 1);
        assert_eq!(store.incarnation(), inc(1));
    }
}

/// While recovery replaces files, the proof of the loss must survive a crash.
/// RIG-EVT-005.
#[test]
fn a_crash_while_recording_a_loss_does_not_hide_it() {
    let disk = MemDisk::default();
    workload(disk.clone(), &mut Model::default(), 5).unwrap();
    disk.corrupt("snap-00000000000000000007", |content| content[60] ^= 1);
    disk.corrupt("log-00000000000000000001", |content| {
        *content.last_mut().unwrap() ^= 1
    });
    // Only the later segment now proves that record 7 was synced.
    disk.delete("mark");
    let probe = disk.fork();
    let before = probe.ops();
    let (_, recovery) = Store::open(probe.clone(), inc(2)).unwrap();
    assert_eq!(recovery.status, Status::Lost { first_lost: 7 });
    for op in before..probe.ops() {
        let crashed = disk.fork();
        crashed.crash_at(op, 100);
        Store::open(crashed.clone(), inc(2)).unwrap_err();
        for seed in 0..16 {
            let (_, recovery) =
                Store::open(crashed.after_power_loss(&mut Rng(seed)), inc(3)).unwrap();
            assert_eq!(
                recovery.status,
                Status::Lost { first_lost: 7 },
                "crash at {op}"
            );
        }
    }
}

/// The mark can be lost with the power. Damage before the last batch must still
/// be recognized, because a later batch proves the damaged one was synced.
/// RIG-EVT-005.
#[test]
fn damage_before_the_last_batch_is_reported_without_the_mark() {
    let disk = MemDisk::default();
    let (mut store, _) = Store::open(disk.clone(), inc(1)).unwrap();
    let mut ends = Vec::new();
    for n in 0..5 {
        store.append(&[format!("record {n}")]).unwrap();
        ends.push(
            disk.files()
                .iter()
                .find(|(name, _)| name.starts_with("log-"))
                .unwrap()
                .1,
        );
    }
    let log = "log-00000000000000000001";
    disk.delete("mark");
    for at in 44..ends[4] {
        let bad = disk.fork();
        bad.corrupt(log, |content| content[at] ^= 1);
        match Store::open(bad, inc(2)) {
            // Nothing at all is left, which must not look like a new session.
            Err(StoreError::Unrecoverable(_)) if at < ends[0] => {}
            Ok((_, recovery)) if at >= ends[0] => {
                assert!(matches!(recovery.status, Status::Lost { .. }), "byte {at}");
            }
            other => panic!("byte {at}: {other:?}"),
        }
    }
    // The documented hole: no mark, and a log that ends exactly after a batch.
    let bad = disk.fork();
    bad.corrupt(log, |content| content.truncate(ends[3]));
    let (_, recovery) = Store::open(bad, inc(2)).unwrap();
    assert_eq!(recovery.status, Status::Clean);
}

/// An older mark says too little. A later batch or segment still proves that the
/// damaged one was synced.
/// RIG-EVT-005.
#[test]
fn an_older_mark_does_not_hide_a_loss() {
    let disk = MemDisk::default();
    let (mut store, _) = Store::open(disk.clone(), inc(1)).unwrap();
    store.append(&["one"]).unwrap();
    store.snapshot(b"one").unwrap();
    let mark = disk.content("mark");
    store.append(&["two"]).unwrap();
    store.append(&["three"]).unwrap();
    let second = "log-00000000000000000002";
    let (_, len) = disk
        .files()
        .into_iter()
        .find(|(name, _)| name == second)
        .unwrap();
    store.append(&["four"]).unwrap();
    let restore = |disk: &MemDisk| disk.corrupt("mark", |content| content.clone_from(&mark));

    let batch = disk.fork();
    restore(&batch);
    batch.corrupt(second, |content| content[len - 1] ^= 1);
    let (_, recovery) = Store::open(batch, inc(2)).unwrap();
    assert_eq!(recovery.status, Status::Lost { first_lost: 3 });

    // Now the damage is at the end of a segment that has a successor.
    store.snapshot(b"four").unwrap();
    store.append(&["five"]).unwrap();
    restore(&disk);
    disk.delete("snap-00000000000000000004");
    disk.corrupt(second, |content| {
        content.pop();
    });
    let (_, recovery) = Store::open(disk, inc(2)).unwrap();
    assert_eq!(recovery.status, Status::Lost { first_lost: 4 });
}

/// RIG-EVT-005.
#[test]
fn a_loss_is_reported_until_the_caller_appends() {
    let disk = MemDisk::default();
    let mut model = Model::default();
    workload(disk.clone(), &mut model, 3).unwrap();
    // Opening syncs the mark. Without it this would be the documented hole.
    Store::open(disk.clone(), inc(2)).unwrap();
    disk.corrupt("log-00000000000000000001", |content| {
        let len = content.len();
        content.truncate(len - 1);
    });
    // Crash at every point of the recovery that installs the new incarnation.
    let probe = disk.fork();
    let before = probe.ops();
    Store::open(probe.clone(), inc(2)).unwrap();
    for op in before..probe.ops() {
        let crashed = disk.fork();
        crashed.crash_at(op, 0);
        Store::open(crashed.clone(), inc(2)).unwrap_err();
        for next in [
            crashed.after_kill(),
            crashed.after_power_loss(&mut Rng(op as u64)),
        ] {
            let (store, recovery) = Store::open(next, inc(3)).unwrap();
            assert_eq!(
                recovery.status,
                Status::Lost { first_lost: 6 },
                "crash at {op}"
            );
            assert_ne!(store.incarnation(), inc(1));
        }
    }

    let (store, _) = Store::open(disk.clone(), inc(2)).unwrap();
    drop(store);
    let (mut store, recovery) = Store::open(disk.clone(), inc(3)).unwrap();
    assert_eq!(recovery.status, Status::Lost { first_lost: 6 });
    assert_eq!(store.incarnation(), inc(2));
    store.append(&["fence"]).unwrap();
    let (store, recovery) = Store::open(disk, inc(3)).unwrap();
    assert_eq!(recovery.status, Status::Clean);
    assert_eq!(store.incarnation(), inc(2));
    assert_eq!(expand(&recovery).last().unwrap(), b"fence");
}

/// Positions in the new history must not look like positions in the old one.
/// RIG-EVT-005.
#[test]
fn a_loss_needs_an_incarnation_that_was_not_used() {
    let disk = MemDisk::default();
    workload(disk.clone(), &mut Model::default(), 3).unwrap();
    Store::open(disk.clone(), inc(2)).unwrap();
    disk.corrupt("log-00000000000000000001", |content| {
        content.pop();
    });
    let before = disk.files();
    let used = Store::open(disk.clone(), inc(1));
    assert!(matches!(used, Err(StoreError::Unrecoverable(_))));
    assert_eq!(disk.files(), before);
    let (store, _) = Store::open(disk, inc(2)).unwrap();
    assert_eq!(store.incarnation(), inc(2));
}

#[test]
fn opening_removes_unfinished_writes_and_nothing_of_others() {
    let mut disk = MemDisk::default();
    workload(disk.clone(), &mut Model::default(), 3).unwrap();
    let before = disk.files();
    disk.write("snap-00000000000000000009.tmp", 0, b"half")
        .unwrap();
    disk.write("endpoint.json", 0, b"{}").unwrap();
    Store::open(disk.clone(), inc(2)).unwrap();
    assert_eq!(disk.content("endpoint.json"), b"{}");
    disk.delete("endpoint.json");
    let names = |files: Vec<(String, usize)>| -> Vec<String> {
        files.into_iter().map(|(name, _)| name).collect()
    };
    assert_eq!(names(disk.files()), names(before));
}

#[test]
fn reading_changes_nothing_and_matches_recovery() {
    let disk = MemDisk::default();
    let mut model = Model::default();
    disk.crash_at(60, 200);
    workload(disk.clone(), &mut model, 14).unwrap_err();
    let mut disk = disk.after_kill();
    let before = disk.op_names().len();
    let seen = zrig_store::read(&mut disk).unwrap();
    assert!(
        disk.op_names()[before..]
            .iter()
            .all(|op| ["list", "read"].contains(op))
    );
    let (_, recovery) = Store::open(disk, inc(2)).unwrap();
    assert_eq!(
        (seen.status, expand(&seen)),
        (recovery.status, expand(&recovery))
    );
}

/// A failed sync ends the store, and is not retried.
/// RIG-EVT-004.
#[test]
fn any_storage_error_poisons_the_store() {
    let disk = MemDisk::default();
    let (mut store, _) = Store::open(disk.clone(), inc(1)).unwrap();
    store.append(&["one"]).unwrap();
    let before = disk.ops();
    disk.crash_at(before + 1, 0);
    assert!(matches!(
        store.append(&["two"]),
        Err(StoreError::Io { op: "sync", .. })
    ));
    assert_eq!(disk.op_names()[before..], ["write", "sync"]);
    assert_eq!(store.last_index(), 1);
    // Even if the storage would work again.
    disk.crash_at(usize::MAX, 0);
    assert!(matches!(
        store.append(&["three"]),
        Err(StoreError::Poisoned)
    ));
    assert!(matches!(store.snapshot(b""), Err(StoreError::Poisoned)));
    assert_eq!(disk.ops(), before + 2);
}

type Change = dyn Fn(&mut Vec<u8>);

fn contents(disk: &MemDisk) -> Vec<(String, Vec<u8>)> {
    let names = disk.files().into_iter().map(|(name, _)| name);
    names
        .map(|name| (name.clone(), disk.content(&name)))
        .collect()
}

/// A power cut may keep any part of what was not synced. Whatever it keeps, damage
/// to a batch that was acknowledged is never taken for a torn write.
/// Found in review. RIG-EVT-005.
#[test]
fn damage_to_the_last_batch_is_a_loss_even_after_a_power_cut() {
    for seed in 0..200 {
        let disk = MemDisk::default();
        let (mut store, _) = Store::open(disk.clone(), inc(1)).unwrap();
        for batch in 1..=2 + seed % 4 {
            store.append(&[format!("batch {batch}")]).unwrap();
        }
        let last = store.last_index();
        drop(store);
        let disk = disk.after_power_loss(&mut Rng(seed));
        let intact = Store::open(disk.fork(), inc(2)).unwrap().1;
        assert_eq!(intact.status, Status::Clean, "seed {seed}");
        disk.corrupt("log-00000000000000000001", |content| {
            content.pop();
        });
        // The mark itself may be gone as well.
        let unmarked = disk.fork();
        unmarked.delete("mark");
        for damaged in [disk, unmarked] {
            let (_, recovery) = Store::open(damaged, inc(2)).unwrap();
            let lost = Status::Lost { first_lost: last };
            assert_eq!(recovery.status, lost, "seed {seed}");
        }
    }
}

/// A snapshot stands in for the segment that says a loss is not recorded yet.
/// Found in review. RIG-EVT-005.
#[test]
fn a_snapshot_cannot_hide_a_loss_that_is_not_recorded_yet() {
    let disk = MemDisk::default();
    let (mut store, _) = Store::open(disk.clone(), inc(1)).unwrap();
    store.append(&["one"]).unwrap();
    store.append(&["two"]).unwrap();
    drop(store);
    disk.corrupt("log-00000000000000000001", |content| {
        content.pop();
    });
    let lost = Status::Lost { first_lost: 2 };
    let (mut store, recovery) = Store::open(disk.clone(), inc(2)).unwrap();
    assert_eq!(recovery.status, lost);
    let before = contents(&disk);
    let early = store.snapshot(b"one");
    assert!(matches!(early, Err(StoreError::LossPending)));
    assert_eq!(contents(&disk), before);
    let again = Store::open(disk.after_kill(), inc(3)).unwrap().1;
    assert_eq!(again.status, lost);

    // The same when there is a snapshot at this position already.
    let twice = MemDisk::default();
    let (mut other, _) = Store::open(twice.clone(), inc(1)).unwrap();
    other.append(&["one"]).unwrap();
    other.snapshot(b"one").unwrap();
    other.append(&["two"]).unwrap();
    twice.corrupt("log-00000000000000000002", |content| {
        content.pop();
    });
    let (mut other, recovery) = Store::open(twice, inc(2)).unwrap();
    assert_eq!(recovery.status, lost);
    let early = other.snapshot(b"one");
    assert!(matches!(early, Err(StoreError::LossPending)));

    // The store is still usable, and a snapshot is fine after the fence.
    store.append(&["fence"]).unwrap();
    let begin = disk.ops();
    let probe = disk.fork();
    store.snapshot(b"one, fence").unwrap();
    let end = disk.ops();
    drop(store);
    let (_, recovery) = Store::open(disk, inc(3)).unwrap();
    assert_eq!(recovery.status, Status::Clean);
    assert_eq!(recovery.snapshot.unwrap().payload, b"one, fence");
    // No crash on the way brings the loss back, or loses the fence.
    for op in 0..end - begin {
        let crashed = probe.fork();
        let (mut store, _) = Store::open(crashed.clone(), inc(3)).unwrap();
        crashed.crash_at(crashed.ops() + op, 0);
        store.snapshot(b"one, fence").unwrap_err();
        for next in [
            crashed.after_kill(),
            crashed.after_power_loss(&mut Rng(op as u64)),
        ] {
            let (store, recovery) = Store::open(next, inc(4)).unwrap();
            assert_eq!(recovery.status, Status::Clean, "crash at {op}");
            assert_eq!(store.incarnation(), inc(2), "crash at {op}");
            assert_eq!(store.last_index(), 2, "crash at {op}");
        }
    }
}

#[test]
fn a_newer_format_is_refused_and_left_alone() {
    let disk = MemDisk::default();
    workload(disk.clone(), &mut Model::default(), 5).unwrap();
    // Files that recovery reads. The first segment is covered by a snapshot.
    for name in [
        "snap-00000000000000000007",
        "log-00000000000000000008",
        "mark",
    ] {
        // One as a newer build would write it, and one with another layout.
        let resealed = |content: &mut Vec<u8>| {
            content[7] = 9;
            let covered = if name.starts_with("snap") {
                content.len()
            } else {
                44
            };
            let mut sum = crc32fast::Hasher::new();
            sum.update(&content[..40]);
            sum.update(&content[44..covered]);
            content[40..44].copy_from_slice(&sum.finalize().to_le_bytes());
        };
        // For the mark this changes one slot. The other one stays valid.
        let relaid = |content: &mut Vec<u8>| {
            content[7] = 9;
            content.insert(8, 0);
        };
        let changes: &[&Change] = match name {
            // It is overwritten in place, so another layout looks like a torn
            // write. A format that changes it has to change the others too.
            "mark" => &[&resealed],
            _ => &[&resealed, &relaid],
        };
        for change in changes {
            let newer = disk.fork();
            newer.corrupt(name, change);
            let files = contents(&newer);
            assert!(matches!(
                zrig_store::read(&mut newer.clone()),
                Err(StoreError::UnsupportedVersion { version: 9, .. })
            ));
            let error = Store::open(newer.clone(), inc(2)).unwrap_err();
            assert!(
                matches!(error, StoreError::UnsupportedVersion { version: 9, .. }),
                "{name}: {error}"
            );
            assert_eq!(contents(&newer), files);
        }
    }
}

/// Found by the simulator: this used to ask for a newer build.
#[test]
fn a_damaged_version_byte_costs_nothing() {
    let disk = MemDisk::default();
    let mut model = Model::default();
    workload(disk.clone(), &mut model, 5).unwrap();
    for (name, _) in disk.files() {
        if name == "lock" {
            continue;
        }
        for version in [0, 2, 237, 255] {
            let bad = disk.fork();
            bad.corrupt(&name, |content| content[7] = version);
            let context = format!("{name} with version {version}");
            assert!(!check_after_corruption(&bad, &model, &context), "{context}");
        }
    }
}
