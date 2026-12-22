//! Counts breaches of each replica rule over a range of seeds.
use std::collections::BTreeMap;
use zrig_sim::replica::{self, Link};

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
        for seed in from..to {
            for (rule, detail) in replica::run(seed, link) {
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
    }
}
