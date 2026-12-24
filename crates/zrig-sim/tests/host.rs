//! The real host and store under crashes and disk faults, first with stand-in
//! session logic (RIG-SES-001, RIG-EVT-001, RIG-EVT-002, RIG-EVT-004, RIG-EVT-005,
//! RIG-EVT-006),
//! which is evidence about storage and delivery only. Then with the real one
//! (RIG-CMD-001, RIG-CMD-002, RIG-CMD-004, RIG-CMD-005, RIG-CMD-006, RIG-AUTH-003).

use zrig_sim::host::{self, Breaches, Counts, Plant, Rule};

const SEEDS: u64 = 240;
/// These take longer.
const REAL_SEEDS: u64 = 150;
const THREADS: u64 = 4;

const FAULTS: [&str; 31] = [
    "client broke the protocol",
    "client named a position inside a commit",
    "client named an unknown position",
    "client told: accepted",
    "client told: rejected",
    "client told: unknown, and it was accepted",
    "client told: unknown, and it was not accepted",
    "client up to date while another is past its limit",
    "command for another session",
    "command with an old fence",
    "commit failed",
    "commit too long for clients",
    "device from before a loss connected",
    "directory sync failed",
    "killed at a disk call",
    "killed between calls",
    "killed in a write",
    "new incarnation after damage",
    "older batch damaged and mark gone",
    "older copy put back",
    "only a version byte damaged",
    "open failed",
    "power loss",
    "refused to open after damage",
    "snapshot for a client past its limit",
    "snapshot sent",
    "stored data damaged",
    "sync failed",
    "too many fences",
    "unknown device connected",
    "write failed",
];

/// What must occur with the real session logic.
const SITUATIONS: [&str; 59] = [
    "answer left out, because the request changed",
    "client told: accepted",
    "client told: refused",
    "client told: rejected",
    "client told: unknown, and it was accepted",
    "client told: unknown, and it was not accepted",
    "client up to date while another is past its limit",
    "command with an old fence",
    "decision accepted",
    "dispatch left in doubt",
    "interrupt accepted",
    "interrupt accepted while the turn goes on",
    "interrupt accepted, though unchecked",
    "interrupt refused before its time was over",
    "item cancelled",
    "item cancelled before it started",
    "item cancelled by a person",
    "item cancelled by a time limit",
    "item cancelled by something unknown",
    "item completed",
    "item ended somehow",
    "item failed",
    "item not run",
    "item still open at the end of its run",
    "item unresolved",
    "message accepted",
    "older copy put back",
    "provider reached a limit",
    "provider waits on after it refused an answer",
    "rejected: already decided",
    "rejected: already requested",
    "rejected: busy",
    "rejected: expands access",
    "rejected: invalid answer",
    "rejected: not ready",
    "rejected: operation changed",
    "rejected: stale revision",
    "rejected: turn ended",
    "rejected: unsupported",
    "rejected: withdrawn",
    "request changed while it was open",
    "request closed after its answer",
    "request ended with its turn or run",
    "request refused by the host with a denial",
    "request repeated while an answer was on its way",
    "request with a repeated option withdrawn",
    "request with two grants of one ID withdrawn",
    "request withdrawn after its answer was refused",
    "run goes on with its session",
    "run started anew below a conversation",
    "run started anew below nothing but a limit",
    "run started anew below nothing but a notice",
    "snapshot for a client past its limit",
    "sum of what the turns used is not whole",
    "sum of what the turns used is whole",
    "turn goes on after a confirmed interrupt",
    "turn goes on after an interrupt",
    "unanswered command survived a crash",
    "usage reported after the end of its turn",
];

#[test]
fn storage_and_delivery_hold_and_every_fault_occurs() {
    hold(SEEDS, |seed| host::run(seed, Plant::None), &FAULTS);
}

#[test]
fn the_real_session_logic_follows_the_contract() {
    hold(REAL_SEEDS, host::run_real, &SITUATIONS);
}

/// No seed breaks a rule, and together they reach all of `wanted`.
fn hold(seeds: u64, run: fn(u64) -> (Breaches, Counts), wanted: &[&str]) {
    let part = |thread| {
        let mut counts = Counts::new();
        for seed in (thread..seeds).step_by(THREADS as usize) {
            let (breaches, seen) = run(seed);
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
    let missing = wanted.iter();
    let missing = missing.filter(|what| !all.iter().any(|c| c.contains_key(**what)));
    assert_eq!(missing.collect::<Vec<_>>(), Vec::<&&str>::new());
}

#[test]
fn a_disk_that_lies_about_syncing_is_noticed() {
    for plant in [Plant::SyncLies, Plant::DirSyncLies] {
        // The store often notices a lost sync itself and does not open. This
        // needs a seed in which it opens with less than was committed.
        let caught = (0..40).any(|seed| {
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
