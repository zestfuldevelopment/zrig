//! Counts breaches of each replica rule over a range of seeds, and what occurred.
use std::collections::BTreeMap;
use zrig_sim::replica::{self, Counts, Link};

fn main() {
    let args: Vec<u64> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let (from, to) = (
        args.first().copied().unwrap_or(0),
        args.get(1).copied().unwrap_or(2000),
    );
    for link in [Link::Ordered, Link::Faulty] {
        println!("== {link:?}");
        let mut found: BTreeMap<_, (u64, u64, String)> = BTreeMap::new();
        let mut counts = Counts::new();
        for seed in from..to {
            let (breaches, seen) = replica::run(seed, link);
            for (what, count) in seen {
                *counts.entry(what).or_default() += count;
            }
            for (rule, detail) in breaches {
                // Group by what happened, without IDs and numbers.
                let line = detail.lines().next().unwrap_or_default();
                let kind: String = line.chars().filter(|c| !c.is_ascii_digit()).collect();
                found.entry((rule, kind)).or_insert((0, seed, detail)).0 += 1;
            }
        }
        for ((rule, kind), (n, seed, detail)) in found {
            println!("{n:5} {rule:?} (seed {seed}): {kind}");
            if std::env::var_os("TRAIL").is_some() {
                println!("{detail}");
            }
        }
        for (what, count) in counts {
            println!("{count:8} {what}");
        }
    }
}
