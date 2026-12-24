use std::collections::BTreeMap;

use zrig_provider::Capability as C;
use zrig_provider::Evidence::{None as NoEvidence, Observed};
use zrig_provider::Stability::{Documented, Experimental, Undocumented};
use zrig_provider::Support::{Supported, Unknown, Unsupported};
use zrig_provider::{CapabilityRecord, Entry, Limit, Observation, Probed};

/// The only Codex version and host these entries describe.
pub const TESTED_VERSION: &str = "0.179.0";
pub const TESTED_HOST: &str = "linux-aarch64";

pub(crate) fn record() -> CapabilityRecord {
    let entries = [
        (
            C::StreamText,
            Supported,
            Documented,
            Observed,
            "item/agentMessage/delta",
        ),
        (
            C::StreamToolOutput,
            Supported,
            Documented,
            Observed,
            "item/commandExecution/outputDelta; short output may arrive only at the end",
        ),
        (
            C::Interrupt,
            Supported,
            Documented,
            Observed,
            "turn/interrupt ends the turn",
        ),
        (
            C::InterruptStopsTools,
            Unsupported,
            Undocumented,
            Observed,
            "a running command continued and finished after the turn was interrupted",
        ),
        (
            C::SignInState,
            Supported,
            Documented,
            Observed,
            "account/read",
        ),
        (
            C::CommandApproval,
            Supported,
            Documented,
            Observed,
            "whether a command leaves the sandbox is not known, so a host refuses it by default; the \
             per-request list of choices is an experimental field",
        ),
        (
            C::FileChangeApproval,
            Supported,
            Documented,
            Observed,
            "changes come from the item",
        ),
        (
            C::Question,
            Unknown,
            Experimental,
            NoEvidence,
            "item/tool/requestUserInput is in the schema, was never received, and is refused",
        ),
        (
            C::Resume,
            Supported,
            Documented,
            Observed,
            "thread/resume in a new process",
        ),
        (
            C::ResumePendingRequest,
            Unsupported,
            Undocumented,
            Observed,
            "the turn is interrupted and the request is not asked again",
        ),
        (
            C::InputDuringTurn,
            Supported,
            Undocumented,
            Observed,
            "turn/start joins the active turn; the documented call is turn/steer",
        ),
        (
            C::Usage,
            Supported,
            Documented,
            Observed,
            "thread/tokenUsage/updated",
        ),
    ];
    let entries: BTreeMap<_, _> = entries
        .into_iter()
        .map(|(capability, support, stability, evidence, note)| {
            (
                capability,
                Entry {
                    support,
                    stability,
                    evidence,
                    note: note.into(),
                },
            )
        })
        .collect();
    let observation = Observation {
        on: Probed {
            provider_version: TESTED_VERSION.into(),
            host: TESTED_HOST.into(),
        },
        entries: entries.clone(),
        limits: [
            Limit::Sandbox,
            Limit::Approver,
            Limit::FileChange,
            Limit::Leaving,
        ]
        .into(),
    };
    CapabilityRecord {
        adapter: "codex".into(),
        adapter_version: env!("CARGO_PKG_VERSION").into(),
        transport: "app-server stdio".into(),
        provider_version: TESTED_VERSION.into(),
        host: TESTED_HOST.into(),
        observed: vec![observation],
        entries,
    }
}
