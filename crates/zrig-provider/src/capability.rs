use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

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
    /// The provider took it back during this run. See [`CapabilityRecord::withdraw`].
    Withdrawn,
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

/// What an adapter relies on when it says where an operation stays, or that it did
/// nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    /// What the provider says about its sandbox is true.
    Sandbox,
    /// Who the provider says decides approvals does decide them.
    Approver,
    /// An approved edit changes only what was shown.
    FileChange,
    /// An edit that was refused has changed nothing. One that was still open when its turn
    /// was interrupted does nothing more.
    RefusedFileChange,
}

/// What was observed with one provider version on one host. It says nothing about
/// another version or host, and what is missing here was not observed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub on: Probed,
    pub entries: BTreeMap<Capability, Entry>,
    pub limits: BTreeSet<Limit>,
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
    /// What was observed in each place. Only the place in use counts.
    pub observed: Vec<Observation>,
    /// For the version and host in use.
    pub entries: BTreeMap<Capability, Entry>,
}

impl CapabilityRecord {
    /// Unknown when the adapter made no statement.
    pub fn support(&self, capability: Capability) -> Support {
        self.entries
            .get(&capability)
            .map_or(Support::Unknown, |entry| entry.support)
    }

    /// The evidence for this limit is from the version and host in use.
    pub fn holds(&self, limit: Limit) -> bool {
        self.here()
            .is_some_and(|observed| observed.limits.contains(&limit))
    }

    /// Everything that was observed anywhere was observed on the version and host
    /// in use.
    pub fn is_fully_observed(&self) -> bool {
        self.here().is_some_and(|here| self.is_full(here))
    }

    /// The places where everything was observed that was observed anywhere. A
    /// place with less is left out, so that nobody takes it for tested.
    pub fn fully_observed(&self) -> impl Iterator<Item = &Probed> {
        let full = self
            .observed
            .iter()
            .filter(|observed| self.is_full(observed));
        full.map(|observed| &observed.on)
    }

    /// For example `0.179.0 on linux-aarch64`.
    pub fn fully_observed_on(&self) -> String {
        let each = |on: &Probed| format!("{} on {}", on.provider_version, on.host);
        self.fully_observed()
            .map(each)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn here(&self) -> Option<&Observation> {
        self.observed.iter().find(|observed| {
            observed.on.provider_version == self.provider_version && observed.on.host == self.host
        })
    }

    fn is_full(&self, observed: &Observation) -> bool {
        self.observed.iter().all(|other| {
            let mut capabilities = other.entries.keys();
            capabilities.all(|capability| observed.entries.contains_key(capability))
                && other.limits.is_subset(&observed.limits)
        })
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

    /// Records that the provider stopped supporting something during the run, also if
    /// the adapter never mentioned it. No version, host or earlier observation brings
    /// it back.
    pub fn withdraw(&mut self, capability: Capability, note: &str) {
        let stated = self.entries.get(&capability);
        let entry = Entry {
            support: Support::Unsupported,
            stability: stated.map_or(Stability::Undocumented, |entry| entry.stability),
            evidence: Evidence::Withdrawn,
            note: note.into(),
        };
        self.entries.insert(capability, entry);
    }

    /// Capabilities the adapter has not mentioned. Should be empty.
    pub fn unstated(&self) -> Vec<Capability> {
        Capability::ALL
            .into_iter()
            .filter(|capability| !self.entries.contains_key(capability))
            .collect()
    }

    /// The record for the provider version and host in use. Evidence does not
    /// carry over: what was not observed right there is unknown, whatever was
    /// observed elsewhere. What was withdrawn stays so.
    pub fn narrowed(&self, provider_version: &str, host: &str) -> Self {
        let mut record = self.clone();
        provider_version.clone_into(&mut record.provider_version);
        host.clone_into(&mut record.host);
        let here = record.here().map(|here| here.entries.clone());
        let mut here = here.unwrap_or_default();
        for (capability, entry) in &mut record.entries {
            let observed = here.remove(capability);
            if entry.evidence == Evidence::Withdrawn {
                continue;
            }
            if let Some(observed) = observed {
                *entry = observed;
            } else {
                entry.support = Support::Unknown;
                entry.evidence = Evidence::None;
                entry.note = format!("not observed with {provider_version} on {host}");
            }
        }
        record.entries.extend(here);
        record
    }
}

/// For example `linux-aarch64`.
pub fn current_host() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}
