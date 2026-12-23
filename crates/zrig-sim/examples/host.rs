//! Counts breaches of each host rule, and the faults, over a range of seeds.
use std::collections::BTreeMap;
use zrig_sim::host::{self, Counts, Plant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |n: usize, or| args.get(n).and_then(|a| a.parse().ok()).unwrap_or(or);
    let plant = match args.get(2).map(String::as_str) {
        Some("sync") => Plant::SyncLies,
        Some("dir") => Plant::DirSyncLies,
        _ => Plant::None,
    };
    let mut found: BTreeMap<_, (u64, u64, String)> = BTreeMap::new();
    let mut all = Counts::new();
    for seed in number(0, 0)..number(1, 1000) {
        let (breaches, counts) = if args.get(2).is_some_and(|a| a == "real") {
            host::run_real(seed)
        } else {
            host::run(seed, plant)
        };
        for (what, count) in counts {
            *all.entry(what).or_default() += count;
        }
        for (rule, detail) in breaches {
            found.entry(rule).or_insert((0, seed, detail)).0 += 1;
        }
    }
    for (rule, (count, seed, detail)) in &found {
        println!("{rule:?}: {count} seeds, first {seed}: {detail}\n");
    }
    println!("{} rules broken\n{all:#?}", found.len());
}
