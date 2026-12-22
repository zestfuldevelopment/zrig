//! What this adapter can do, per tested CLI version and host (RIG-PRV-001).
//!
//! `docs/providers/claude-code.md` holds the evidence. Anything not observed on
//! the running version and host is [`Support::Unknown`].

pub const TESTED_VERSION: &str = "2.1.356";
/// `(OS, architecture)` as in [`std::env::consts`].
pub const TESTED_HOST: (&str, &str) = ("linux", "aarch64");
pub const TRANSPORT: &str = "stdio stream-json with a loopback HTTP MCP server";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Supported,
    Unsupported,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// Described in the vendor's documentation and observed.
    Documented,
    /// Observed, but the vendor does not specify it.
    Undocumented,
    /// Not observed.
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capability {
    pub operation: &'static str,
    pub support: Support,
    pub basis: Basis,
}

const fn known(operation: &'static str, support: Support, basis: Basis) -> Capability {
    Capability {
        operation,
        support,
        basis,
    }
}

use Basis::{Documented, Undocumented};
use Support::{Supported, Unknown, Unsupported};

const OBSERVED: &[Capability] = &[
    known("streaming", Supported, Documented),
    known("multi_turn", Supported, Documented),
    known("sign_in_state", Supported, Documented),
    known("resume", Supported, Documented),
    known("approval", Supported, Documented),
    // The arguments the prompt tool receives are not specified.
    known("approval_request_shape", Supported, Undocumented),
    known("questions", Supported, Undocumented),
    known("interrupt_and_exit", Supported, Documented),
    known("interrupt_keeping_process", Supported, Undocumented),
    known("interrupt_acknowledgement", Supported, Undocumented),
    known("usage", Supported, Documented),
    known("file_edit_approval", Unknown, Basis::None),
    known("input_during_turn", Unknown, Basis::None),
    known("pending_approval_survives_exit", Unsupported, Undocumented),
    known("concurrent_approvals", Unknown, Basis::None),
    known("subagent_approvals", Unknown, Basis::None),
];

/// The record for a running CLI. An untested version or host keeps the list of
/// operations and reports each as unknown.
pub fn record(cli_version: &str, host: (&str, &str)) -> Vec<Capability> {
    let tested = cli_version == TESTED_VERSION && host == TESTED_HOST;
    OBSERVED
        .iter()
        .map(|c| {
            if tested {
                *c
            } else {
                known(c.operation, Unknown, Basis::None)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rig_prv_001_untested_versions_and_hosts_are_unknown() {
        for (version, host) in [
            ("2.1.357", TESTED_HOST),
            (TESTED_VERSION, ("windows", "x86_64")),
        ] {
            let record = record(version, host);
            assert_eq!(record.len(), OBSERVED.len());
            assert!(record.iter().all(|c| c.support == Unknown));
        }
        assert!(
            record(TESTED_VERSION, TESTED_HOST)
                .iter()
                .any(|c| c.support == Unsupported)
        );
    }
}
