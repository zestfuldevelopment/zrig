//! Evidence from one provider version and host never counts for another.

use zrig_provider::*;

const LINUX: (&str, &str) = ("1.0", "linux-aarch64");
const MAC: (&str, &str) = ("1.0", "macos-aarch64");

fn entry(support: Support, note: &str) -> Entry {
    Entry {
        support,
        stability: Stability::Documented,
        evidence: Evidence::Observed,
        note: note.into(),
    }
}

/// Everything was observed on Linux, and on a Mac only two capabilities and the
/// approver.
fn record() -> CapabilityRecord {
    let on = |(version, host): (&str, &str)| Probed {
        provider_version: version.into(),
        host: host.into(),
    };
    let all = Capability::ALL.map(|capability| (capability, entry(Support::Supported, "linux")));
    let mac = [
        (Capability::Interrupt, entry(Support::Supported, "mac")),
        (Capability::Resume, entry(Support::Unsupported, "mac")),
    ];
    CapabilityRecord {
        adapter: "test".into(),
        adapter_version: "0".into(),
        transport: "test".into(),
        provider_version: LINUX.0.into(),
        host: LINUX.1.into(),
        observed: vec![
            Observation {
                on: on(LINUX),
                entries: all.clone().into(),
                limits: [Limit::Sandbox, Limit::Approver, Limit::FileChange].into(),
            },
            Observation {
                on: on(MAC),
                entries: mac.into(),
                limits: [Limit::Approver].into(),
            },
        ],
        entries: all.into(),
    }
}

#[test]
fn rig_auth_003_a_place_switches_on_only_what_was_observed_there() {
    let mac = record().narrowed(MAC.0, MAC.1);
    for (capability, entry) in &mac.entries {
        let expected = match capability {
            Capability::Interrupt => (Support::Supported, "mac"),
            Capability::Resume => (Support::Unsupported, "mac"),
            _ => (Support::Unknown, "not observed with 1.0 on macos-aarch64"),
        };
        assert_eq!((entry.support, entry.note.as_str()), expected);
        let unseen = entry.support == Support::Unknown;
        assert_eq!(unseen, entry.evidence == Evidence::None);
    }
    assert_eq!(mac.unstated(), []);
    assert!(mac.holds(Limit::Approver));
    assert!(!mac.holds(Limit::Sandbox));
    assert!(!mac.holds(Limit::FileChange));
}

#[test]
fn rig_auth_003_a_partly_observed_place_is_not_called_tested() {
    let record = record();
    let hosts: Vec<_> = record.fully_observed().map(|on| on.host.as_str()).collect();
    assert_eq!(hosts, [LINUX.1]);
    assert_eq!(record.fully_observed_on(), "1.0 on linux-aarch64");
    assert!(record.is_fully_observed());
    assert!(!record.narrowed(MAC.0, MAC.1).is_fully_observed());

    // Lacking a limit alone is enough.
    let mut record = record;
    record.observed[1].entries = record.observed[0].entries.clone();
    assert_eq!(record.fully_observed().count(), 1);
    record.observed[1].limits = record.observed[0].limits.clone();
    assert_eq!(record.fully_observed().count(), 2);
}

#[test]
fn rig_auth_003_another_version_or_host_has_no_evidence() {
    for (version, host) in [("1.1", LINUX.1), (LINUX.0, "linux-x86_64")] {
        let other = record().narrowed(version, host);
        for capability in Capability::ALL {
            assert_eq!(other.support(capability), Support::Unknown);
        }
        for limit in [Limit::Sandbox, Limit::Approver, Limit::FileChange] {
            assert!(!other.holds(limit));
        }
        // And back again nothing is lost.
        assert_eq!(other.narrowed(LINUX.0, LINUX.1), record());
    }
}

/// A host refuses what is unsupported, and asks about what is unknown.
#[test]
fn rig_auth_003_a_withdrawn_capability_stays_withdrawn() {
    const NOWHERE: (&str, &str) = ("2.0", "linux-x86_64");
    // One was observed in both places. The other one is missing on a Mac.
    for capability in [Capability::Interrupt, Capability::FileChangeApproval] {
        let stays = |record: &CapabilityRecord, label: &str| {
            let entry = &record.entries[&capability];
            let found = (entry.support, entry.note.as_str());
            assert_eq!(
                found,
                (Support::Unsupported, "gone"),
                "{capability:?} {label}"
            );
            assert_eq!(
                record.support_by_capability()[&capability],
                Support::Unsupported
            );
        };
        for first in [LINUX, MAC, NOWHERE] {
            // Before the version is known, and after.
            let mut early = record();
            early.withdraw(capability, "gone");
            let mut late = record().narrowed(first.0, first.1);
            late.withdraw(capability, "gone");
            stays(&late, first.1);
            for next in [LINUX, MAC, NOWHERE] {
                for record in [&early, &late] {
                    let once = record.narrowed(first.0, first.1);
                    stays(&once, first.1);
                    stays(&once.narrowed(next.0, next.1), next.1);
                }
            }
            // Nothing else changes.
            let other = Capability::Resume;
            let kept = &early.narrowed(first.0, first.1).entries[&other];
            assert_eq!(*kept, record().narrowed(first.0, first.1).entries[&other]);
        }
        // Also if the adapter forgot to mention it.
        let mut silent = record();
        silent.entries.remove(&capability);
        silent.withdraw(capability, "gone");
        stays(&silent, "not mentioned");
        stays(&silent.narrowed(NOWHERE.0, NOWHERE.1), "not mentioned");
    }
}
