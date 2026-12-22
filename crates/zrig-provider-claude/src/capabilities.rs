use zrig_provider::Capability as C;
use zrig_provider::Evidence::Observed;
use zrig_provider::Stability::{Documented, NotApplicable, Undocumented};
use zrig_provider::Support::{Supported, Unsupported};
use zrig_provider::{CapabilityRecord, Entry, Probed};

/// The only Claude Code version and host these entries describe.
pub const TESTED_VERSION: &str = "2.1.356";
pub const TESTED_HOST: &str = "linux-aarch64";

pub(crate) fn record(reads_settings: bool) -> CapabilityRecord {
    let command_approval = if reads_settings {
        "--permission-prompt-tool, arguments undocumented; the sandbox is read with the \
         undocumented get_settings request; commands the model runs can read the callback \
         token, so they could cancel a request but not answer one"
    } else {
        "--permission-prompt-tool, arguments undocumented; the sandbox is not read, so \
         access is unknown and hosts refuse by default; commands the model runs can read \
         the callback token, so they could cancel a request but not answer one"
    };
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
        (
            C::CommandApproval,
            Supported,
            Undocumented,
            Observed,
            command_approval,
        ),
        (
            C::FileChangeApproval,
            Supported,
            Undocumented,
            Observed,
            "arrives as a tool with its raw input, not as a diff",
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
            "the first turn of a resumed run leaves out its subagents' tokens",
        ),
    ];
    CapabilityRecord {
        adapter: "claude-code".into(),
        adapter_version: env!("CARGO_PKG_VERSION").into(),
        transport: "stdio stream-json with an MCP callback".into(),
        provider_version: TESTED_VERSION.into(),
        host: TESTED_HOST.into(),
        probed: vec![Probed {
            provider_version: TESTED_VERSION.into(),
            host: TESTED_HOST.into(),
        }],
        entries: entries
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
            .collect(),
    }
}
