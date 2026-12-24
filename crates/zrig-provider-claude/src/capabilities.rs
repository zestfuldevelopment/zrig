use std::collections::BTreeMap;

use zrig_provider::Capability as C;
use zrig_provider::Evidence::Observed;
use zrig_provider::Stability::{Documented, NotApplicable, Undocumented};
use zrig_provider::Support::{Supported, Unknown, Unsupported};
use zrig_provider::{CapabilityRecord, Entry, Limit, Observation, Probed};

/// The only Claude Code version and host these entries describe.
pub const TESTED_VERSION: &str = "2.1.356";
pub const TESTED_HOST: &str = "linux-aarch64";

pub(crate) fn record() -> CapabilityRecord {
    let entries = [
        (
            C::StreamText,
            Supported,
            Documented,
            Observed,
            "partial message events",
        ),
        (
            C::StreamToolOutput,
            Unsupported,
            NotApplicable,
            Observed,
            "a tool result arrives once, when the tool ends",
        ),
        (
            C::Interrupt,
            Supported,
            Undocumented,
            Observed,
            "a control message; the documented SIGINT ends the process and is not used",
        ),
        (
            C::InterruptStopsTools,
            Supported,
            Undocumented,
            Observed,
            "a foreground command did not finish, though its result says it was rejected",
        ),
        (
            C::SignInState,
            Supported,
            Documented,
            Observed,
            "the exit code of claude auth status",
        ),
        // Not marked as working until the access judgement has been reviewed.
        (
            C::CommandApproval,
            Unknown,
            Undocumented,
            Observed,
            "--permission-prompt-tool, arguments undocumented; no document says that the \
             sandbox flag is the only way a request leaves the sandbox, so no command is \
             reported as staying within and the host declines each one asked about; only calls that reach zrig are the user's to decide, as \
             the user's allow rules, their hooks and read-only commands run unasked, and an allow rule \
             for a command can let it leave the sandbox unasked; a command outside the sandbox \
             could take the place of zrig's program on the side channel and answer, until zrig \
             has ended the run",
        ),
        (
            C::FileChangeApproval,
            Unknown,
            Undocumented,
            Observed,
            "arrives as a tool with its raw input, not as a diff; awaits the same review",
        ),
        (
            C::Question,
            Supported,
            Undocumented,
            Observed,
            "AskUserQuestion, answered through the input the permission tool returns",
        ),
        (C::Resume, Supported, Documented, Observed, "--resume"),
        (
            C::ResumePendingRequest,
            Unsupported,
            Undocumented,
            Observed,
            "the request is not asked again",
        ),
        (
            C::InputDuringTurn,
            Supported,
            Undocumented,
            Observed,
            "input joins the running turn at the next tool result",
        ),
        (
            C::Usage,
            Supported,
            Documented,
            Observed,
            "marked partial where something may be missing, as on the first turn of a resumed run, \
             which leaves out its subagents' tokens",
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
        limits: [Limit::FileChange].into(),
    };
    CapabilityRecord {
        adapter: "claude-code".into(),
        adapter_version: env!("CARGO_PKG_VERSION").into(),
        transport: "stdio stream-json and an MCP server on a side channel".into(),
        provider_version: TESTED_VERSION.into(),
        host: TESTED_HOST.into(),
        observed: vec![observation],
        entries,
    }
}
