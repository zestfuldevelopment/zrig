use std::collections::BTreeMap;

use zrig_provider::Capability as C;
use zrig_provider::Evidence::{None as NoEvidence, Observed};
use zrig_provider::Stability::{Documented, Experimental, Undocumented};
use zrig_provider::Support::{Supported, Unknown, Unsupported};
use zrig_provider::{CapabilityRecord, Entry, Limit, Observation, Probed};

/// The only Codex version these entries describe.
pub const TESTED_VERSION: &str = "0.179.0";
/// Where the recordings come from.
pub const TESTED_HOST: &str = "linux-aarch64";
/// Where the sandbox tests and every scenario that needs no account passed. A real
/// model and a signed-in account were seen only on the first. So on a Mac,
/// [`Limit::Approver`] and [`C::SignInState`] rest on runs without an account, although
/// an account can have `auto_review` as its default. The adapter asks for `user` and
/// closes the session if Codex reports anything else.
pub const TESTED_HOSTS: [&str; 2] = [TESTED_HOST, "macos-aarch64"];
/// Where `tests/sandbox/reads.rs` showed that a command can read, and neither write nor use
/// the network. All are [`TESTED_HOSTS`] too.
pub const READING_HOSTS: [&str; 2] = [TESTED_HOST, "macos-aarch64"];

/// Whether, on `host`, a command that Codex runs by itself can read the command lines and
/// the variables of the person's other programs, where keys can be. It can on a Mac: the
/// sandbox of Codex lets a command ask the system about them. `tests/sandbox/reads.rs` expects what is true today.
pub fn shows_other_programs(host: &str) -> bool {
    host.starts_with("macos-")
}
/// Where only [`Limit::RefusedFileChange`] is relied on. No request can be allowed there.
const REFUSING_HOSTS: [&str; 2] = ["linux-x86_64", "windows-x86_64"];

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
    let on = |host: &str| Probed {
        provider_version: TESTED_VERSION.into(),
        host: host.into(),
    };
    let tested = TESTED_HOSTS.map(|host| {
        let mut entries = entries.clone();
        if host != TESTED_HOST {
            for entry in entries.values_mut() {
                entry.note += "; here only on macOS 26.7.3, with a stand-in for the model";
            }
            if let Some(entry) = entries.get_mut(&C::SignInState) {
                entry.note += ", and never signed in";
            }
        }
        Observation {
            on: on(host),
            entries,
            limits: [
                Limit::Sandbox,
                Limit::Approver,
                Limit::FileChange,
                Limit::RefusedFileChange,
            ]
            .into(),
        }
    });
    let refusing = REFUSING_HOSTS.map(|host| Observation {
        on: on(host),
        entries: BTreeMap::new(),
        limits: [Limit::RefusedFileChange].into(),
    });
    CapabilityRecord {
        adapter: "codex".into(),
        adapter_version: env!("CARGO_PKG_VERSION").into(),
        transport: "app-server stdio".into(),
        provider_version: TESTED_VERSION.into(),
        host: TESTED_HOST.into(),
        observed: tested.into_iter().chain(refusing).collect(),
        entries,
    }
}
