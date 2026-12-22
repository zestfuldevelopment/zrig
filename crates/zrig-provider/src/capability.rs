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

/// One provider version and host that was probed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Probed {
    pub provider_version: String,
    pub host: String,
}

/// Support for one adapter version, provider version, host and transport.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityRecord {
    pub adapter: String,
    pub adapter_version: String,
    pub transport: String,
    /// The provider version in use. Before a run, the one that was probed.
    pub provider_version: String,
    /// The operating system and CPU in use. See [`current_host`].
    pub host: String,
    /// Where the entries were observed. Compare it with the two above to tell a
    /// person why something is unknown.
    pub probed: Vec<Probed>,
    pub entries: BTreeMap<Capability, Entry>,
}

impl CapabilityRecord {
    /// Unknown when the adapter made no statement.
    pub fn support(&self, capability: Capability) -> Support {
        self.entries
            .get(&capability)
            .map_or(Support::Unknown, |entry| entry.support)
    }

    /// The entries were observed on the version and host in use.
    pub fn is_probed(&self) -> bool {
        self.probed.iter().any(|probed| {
            probed.provider_version == self.provider_version && probed.host == self.host
        })
    }

    /// For example `0.179.0 on linux-aarch64`.
    pub fn probed_on(&self) -> String {
        let each = |probed: &Probed| format!("{} on {}", probed.provider_version, probed.host);
        self.probed.iter().map(each).collect::<Vec<_>>().join(", ")
    }

    /// Every capability, for [`Body::CapabilitiesChanged`].
    ///
    /// [`Body::CapabilitiesChanged`]: crate::Body::CapabilitiesChanged
    pub fn support_by_capability(&self) -> BTreeMap<Capability, Support> {
        Capability::ALL
            .into_iter()
            .map(|capability| (capability, self.support(capability)))
            .collect()
    }

    /// Records that the provider stopped supporting something during the run.
    pub fn withdraw(&mut self, capability: Capability, note: &str) {
        if let Some(entry) = self.entries.get_mut(&capability) {
            entry.support = Support::Unsupported;
            note.clone_into(&mut entry.note);
        }
    }

    /// Capabilities the adapter has not mentioned. Should be empty.
    pub fn unstated(&self) -> Vec<Capability> {
        Capability::ALL
            .into_iter()
            .filter(|capability| !self.entries.contains_key(capability))
            .collect()
    }

    /// The record for the provider version and host in use. Evidence does not
    /// carry over, so a difference in either makes every entry unknown.
    pub fn narrowed(&self, provider_version: &str, host: &str) -> Self {
        let mut record = self.clone();
        provider_version.clone_into(&mut record.provider_version);
        host.clone_into(&mut record.host);
        if !record.is_probed() {
            for entry in record.entries.values_mut() {
                entry.support = Support::Unknown;
                entry.evidence = Evidence::None;
                entry.note = format!("not probed; tested with {}", self.probed_on());
            }
        }
        record
    }
}

/// For example `linux-aarch64`.
pub fn current_host() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}
