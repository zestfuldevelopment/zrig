use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    StreamText,
    StreamToolOutput,
    Interrupt,
    /// An interrupt also stops commands that are already running.
    InterruptStopsTools,
    SignInState,
    CommandApproval,
    FileChangeApproval,
    /// The provider blocks on a typed question.
    Question,
    Resume,
    /// A request pending at exit is asked again after resume.
    ResumePendingRequest,
    InputDuringTurn,
    Usage,
}

impl Capability {
    pub const ALL: [Self; 12] = [
        Self::StreamText,
        Self::StreamToolOutput,
        Self::Interrupt,
        Self::InterruptStopsTools,
        Self::SignInState,
        Self::CommandApproval,
        Self::FileChangeApproval,
        Self::Question,
        Self::Resume,
        Self::ResumePendingRequest,
        Self::InputDuringTurn,
        Self::Usage,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    Supported,
    Unsupported,
    Unknown,
}

/// What the vendor says about the interface used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stability {
    /// Documented with no experimental label.
    Documented,
    Experimental,
    Undocumented,
    NotApplicable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    /// Seen in a probe of the tested version.
    Observed,
    /// Stated by the vendor and not probed.
    VendorDocs,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub support: Support,
    pub stability: Stability,
    pub evidence: Evidence,
    pub note: String,
}

/// Support for one adapter version, provider version and transport.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityRecord {
    pub adapter: String,
    pub adapter_version: String,
    pub transport: String,
    /// The provider version the entries describe.
    pub provider_version: String,
    pub entries: BTreeMap<Capability, Entry>,
}

impl CapabilityRecord {
    /// Unknown when the adapter made no statement.
    pub fn support(&self, capability: Capability) -> Support {
        self.entries
            .get(&capability)
            .map_or(Support::Unknown, |entry| entry.support)
    }

    /// Capabilities the adapter has not mentioned. Should be empty.
    pub fn unstated(&self) -> Vec<Capability> {
        Capability::ALL
            .into_iter()
            .filter(|capability| !self.entries.contains_key(capability))
            .collect()
    }

    /// The record for another provider version. Evidence does not carry over, so
    /// everything becomes unknown.
    pub fn for_provider_version(&self, version: &str) -> Self {
        let mut record = self.clone();
        if version != self.provider_version {
            for entry in record.entries.values_mut() {
                entry.support = Support::Unknown;
                entry.evidence = Evidence::None;
                entry.note = format!("not probed; tested with {}", self.provider_version);
            }
            version.clone_into(&mut record.provider_version);
        }
        record
    }
}
