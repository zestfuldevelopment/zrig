//! The real host and store under crashes and disk faults, with stand-in session
//! logic (RIG-SES-001, RIG-EVT-001, RIG-EVT-002). Evidence about storage and
//! delivery only.

use zrig_sim::host::{self, Counts, Plant, Rule};

const SEEDS: u64 = 240;
const THREADS: u64 = 4;

const FAULTS: [&str; 19] = [
    "client broke the protocol",
    "client named an unknown position",
    "commit failed",
    "device from before a loss connected",
    "directory sync failed",
    "killed at a disk call",
    "killed between calls",
    "killed in a write",
    "new incarnation after damage",
    "older batch damaged and mark gone",
    "only a version byte damaged",
    "open failed",
    "power loss",
    "refused to open after damage",
    "snapshot sent",
    "stored data damaged",
    "sync failed",
    "unknown device connected",
    "write failed",
];

#[test]
fn storage_and_delivery_hold_and_every_fault_occurs() {
    let part = |thread| {
        let mut counts = Counts::new();
        for seed in (thread..SEEDS).step_by(THREADS as usize) {
            let (mut breaches, seen) = host::run(seed, Plant::None);
            // About zrig-core. See tests/replica.rs.
            breaches.remove(&Rule::Converges);
            assert!(breaches.is_empty(), "seed {seed}: {breaches:#?}");
            for (what, count) in seen {
                *counts.entry(what).or_default() += count;
            }
        }
        counts
    };
    let all: Vec<Counts> = std::thread::scope(|scope| {
        let parts: Vec<_> = (0..THREADS).map(|t| scope.spawn(move || part(t))).collect();
        let joined = parts.into_iter().map(|p| p.join());
        joined.map(|p| p.expect("see the seed above")).collect()
    });
    for fault in FAULTS {
        assert!(all.iter().any(|c| c.contains_key(fault)), "no {fault}");
    }
}

#[test]
fn a_disk_that_lies_about_syncing_is_noticed() {
    for plant in [Plant::SyncLies, Plant::DirSyncLies] {
        let caught = (0..20).any(|seed| {
            let (breaches, _) = host::run(seed, plant);
            breaches.contains_key(&Rule::KeepsHistory)
        });
        assert!(caught, "{plant:?}");
    }
}

#[test]
fn a_seed_always_does_the_same() {
    // A lying disk makes the breach text, with its trail, part of the comparison.
    for seed in 0..10 {
        assert_eq!(
            host::run(seed, Plant::SyncLies),
            host::run(seed, Plant::SyncLies)
        );
    }
}
