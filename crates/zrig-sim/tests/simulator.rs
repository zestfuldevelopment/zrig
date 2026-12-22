//! Checks on the simulator itself, then the fixed seed set.

use std::collections::BTreeSet;
use std::process::Command;

use zrig_sim::check::Invariant;
use zrig_sim::standin::Plant;
use zrig_sim::sweep::{self, BUGS, Bug, FIXED_SEEDS};

#[test]
fn a_seed_always_gives_the_same_log() {
    for seed in 0..40 {
        let (a, b) = (sweep::run(seed, None, true), sweep::run(seed, None, true));
        assert!(!a.log.is_empty());
        assert_eq!(a.log, b.log, "seed {seed}");
    }
}

#[test]
fn different_seeds_give_different_logs() {
    let digests: BTreeSet<u64> = (0..200)
        .map(|s| sweep::run(s, None, false).digest)
        .collect();
    assert_eq!(digests.len(), 200);
}

/// The same on every platform. Update these when the simulator changes on
/// purpose, and say so in the change description.
#[test]
fn digests_match_the_pinned_ones() {
    let digests = [0, 1, 2, 3].map(|s| format!("{:016x}", sweep::run(s, None, false).digest));
    assert_eq!(digests, PINNED);
}

const PINNED: [&str; 4] = [
    "2290229c0f59e17c",
    "7d6169710e718bf2",
    "06c40cdb7703c4c9",
    "03c0ea818b52f638",
];

#[test]
fn a_source_the_seed_does_not_control_is_noticed() {
    let bug = Some(Bug::Host(Plant::Unseeded));
    assert_ne!(
        sweep::run(1, bug, false).digest,
        sweep::run(1, bug, false).digest
    );
}

/// RIG-EVT-002/004, RIG-CMD-001/002/004/005/006, and revocation from
/// RIG-AUTH-002, against the stand-in host. Every situation that the matrix
/// names must come up.
#[test]
fn fixed_seeds_hold_every_invariant_and_hit_every_fault() {
    let report = sweep::sweep(FIXED_SEEDS, None, 5);
    for f in &report.failures {
        eprintln!("seed {}: {:?}\n  {}", f.seed, f.violation, f.reproduce());
    }
    assert!(report.failures.is_empty(), "see the seeds above");
    assert_eq!(report.never_hit(), []);
    assert_eq!(report.never_came_up(), []);
}

/// Enough for the rarest plant to be caught several times over.
const PLANT_SEEDS: u64 = 240;

/// An invariant that nothing can break proves nothing.
#[test]
fn every_planted_bug_is_caught_by_its_invariant() {
    let mut missed = Vec::new();
    for (bug, expected) in BUGS {
        let report = sweep::sweep(0..PLANT_SEEDS, Some(*bug), usize::MAX);
        let hits = report.failures.iter();
        let hits = hits.filter(|f| f.violation.invariant == *expected).count();
        println!(
            "{:24} {expected:?}: {hits} of {PLANT_SEEDS} seeds",
            bug.name()
        );
        if hits == 0 {
            missed.push(bug.name());
        }
    }
    assert!(missed.is_empty(), "not caught: {missed:?}");
}

/// A log must have each fact exactly once and with the right fields, whatever
/// kind it is. This also covers kinds and fields that are added later.
#[test]
fn a_fact_of_any_kind_lost_repeated_or_altered_is_caught() {
    let missed: Vec<_> = Bug::mangles()
        .filter(|bug| {
            let report = sweep::sweep(0..PLANT_SEEDS, Some(*bug), 1);
            if let Some(f) = report.failures.first() {
                println!(
                    "{:30} {:?} in seed {}",
                    bug.name(),
                    f.violation.invariant,
                    f.seed
                );
            }
            report.failures.is_empty()
        })
        .map(Bug::name)
        .collect();
    assert!(missed.is_empty(), "not caught: {missed:?}");
}

#[test]
fn every_plant_is_listed() {
    let listed = |p: &Plant| BUGS.iter().any(|(b, _)| *b == Bug::Host(*p));
    let unlisted: Vec<_> = Plant::ALL.iter().filter(|p| !listed(p)).collect();
    assert_eq!(unlisted, [&Plant::Unseeded], "it has its own test");
}

#[test]
fn every_invariant_has_a_planted_bug() {
    let tested = |i: &Invariant| BUGS.iter().any(|(_, expected)| expected == i);
    let untested: Vec<_> = Invariant::ALL.iter().filter(|i| !tested(i)).collect();
    assert!(untested.is_empty(), "{untested:?}");
}

/// A host that did nothing would break no safety rule, so check that the
/// healthy runs contain real work.
#[test]
fn healthy_runs_exercise_every_kind_of_event() {
    let log: String = (0..200).map(|s| sweep::run(s, None, true).log).collect();
    for kind in [
        "RunStarted",
        "TurnStarted",
        "Text",
        "ToolStarted",
        "ToolFinished",
        "Malformed",
        "Opened",
        "Decided",
        "Withdrawn",
        "InterruptRequested",
        "InterruptAcked",
        "TurnEnded",
        "RunExited",
        "Delivered",
        "Unresolved",
        "Revoked",
        "Said",
        "secret: Some",
        "Restarted",
        "Accepted",
        "Busy",
        "Stale",
        "NoTurn",
        "Forbidden",
        "Conflict",
    ] {
        assert!(log.contains(kind), "no {kind} in 200 seeds");
    }
}

#[test]
fn a_failure_prints_a_command_that_reproduces_it() {
    let bug = Some(Bug::Host(Plant::DecideTwice));
    let failure = sweep::sweep(0..240, bug, 1).failures.remove(0);
    let line = failure.reproduce();
    assert_eq!(line.lines().count(), 1);
    let args = line.split_once(" -- ").expect("arguments").1;
    let run = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zrig-sim"));
        command.args(args.split(' ')).output().expect("runs")
    };
    let (first, second) = (run(), run());
    assert_eq!(first.status.code(), Some(1));
    assert_eq!(first.stdout, second.stdout);
    let text = String::from_utf8(first.stdout).expect("text");
    assert!(text.contains(&failure.violation.detail), "{text}");
}
