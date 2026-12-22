//! The client replica in zrig-core, under faults (RIG-EVT-002, RIG-REN-001).

use zrig_sim::replica::{self, Link};

fn holds(link: Link) {
    let mut found = std::collections::BTreeMap::new();
    for seed in 0..1_000 {
        for (rule, detail) in replica::run(seed, link) {
            found.entry(rule).or_insert((seed, detail));
        }
    }
    for (rule, (seed, detail)) in &found {
        eprintln!("{rule:?}, seed {seed}: {detail}\n");
    }
    assert!(found.is_empty(), "{link:?}: see the breaches above");
}

#[test]
fn every_rule_holds_on_an_ordered_stream() {
    holds(Link::Ordered);
}

#[test]
fn every_rule_holds_on_a_faulty_link() {
    holds(Link::Faulty);
}
