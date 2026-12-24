//! Values shared by events, commands and state.

use crate::open::open_enum;
use crate::{IncarnationId, OptionId};
use serde::{Deserialize, Serialize};

/// A position in one session's log. The first event has sequence 1. Sequence 0
/// means that nothing has been applied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub incarnation: IncarnationId,
    pub sequence: u64,
}

/// Exactly what a tool does or asks to do. All text is provider data. Show it
/// and never interpret it.
///
/// When something about an operation does not fit here, a request for it leaves
/// out `access`, so that nobody approves what they cannot see.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Operation {
    Command {
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory: Option<String>,
    },
    FileChange {
        changes: Vec<FileChange>,
    },
    Tool {
        name: String,
        input: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    /// Where the change also moves the file to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
    /// The provider's word for the change, such as `add`.
    pub change: String,
    pub diff: String,
}

/// What a request asks a person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ask {
    /// Answer with one of `options`. With no options the request can be seen but
    /// not answered here.
    Approval {
        operation: Operation,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
        /// Left out when the adapter does not know. Then nobody can allow it, and
        /// the host declines the request.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        access: Option<Access>,
        options: Vec<ApprovalOption>,
    },
    /// Answer every question. A request with a secret question can be seen but
    /// not answered here, because answers are stored in the log.
    Question { questions: Vec<Question> },
}

open_enum! {
    /// Whether allowing an operation gives the provider more access than the run
    /// leaves it. Every value but `Expands` says that it does not, and how the
    /// adapter knows. None says that the operation is harmless.
    Access {
        Expands = "expands",
        /// The run has no sandbox, so there is no limit to expand. A view says that
        /// the operation runs without one.
        NoSandbox = "no_sandbox",
        /// The provider marks what leaves the sandbox, and this has no mark.
        NoMarker = "no_marker",
        /// This tool never runs in the sandbox, so the sandbox does not limit it
        /// either way. A view says so and shows the full path or address.
        NeverSandboxed = "never_sandboxed",
        /// Operations of exactly this kind stayed in the sandbox when tested.
        ProbedCase = "probed_case",
    }
}

impl Access {
    /// Whether this gives a reason why nothing is added. A value that this version
    /// does not know gives none.
    pub fn is_within(&self) -> bool {
        match self {
            Self::NoSandbox | Self::NoMarker | Self::NeverSandboxed | Self::ProbedCase => true,
            Self::Expands | Self::Other(_) => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalOption {
    pub id: OptionId,
    pub label: String,
    pub effect: Effect,
    pub scope: Scope,
    /// Choosing this also ends the turn.
    pub ends_turn: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Allow,
    Deny,
}

/// How long an answer holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Once,
    Session,
    /// Outlives the session, for example as a saved rule.
    Persistent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// Unique within the request.
    pub id: String,
    pub prompt: String,
    pub options: Vec<String>,
    /// Text that is not one of `options` is also accepted.
    pub free_text: bool,
    pub multiple: bool,
    pub secret: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Answer {
    Option { option: OptionId },
    Answers { answers: Vec<QuestionAnswer> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionAnswer {
    pub question: String,
    pub values: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOutcome {
    Completed,
    /// The provider ended the turn early. Tools it started may still be running.
    Interrupted,
    Failed,
    /// The provider run ended first. What the turn did last is unknown.
    Lost,
}

open_enum! {
    /// How an item ended. A value that a view does not know is shown as unknown, and
    /// never as done or not run.
    ItemOutcome {
        /// It ran to its end and worked.
        Completed = "completed",
        /// It failed. It may have run, in part or in full.
        Failed = "failed",
        /// Something stopped it from outside before it was done. What it did until then
        /// stays done.
        Cancelled = "cancelled",
        /// It never ran. That does not say that a person refused it.
        NotRun = "not_run",
        /// It has ended, and nobody knows how.
        Ended = "ended",
        /// Nobody knows whether it has ended.
        Unresolved = "unresolved",
    }
}

impl ItemOutcome {
    /// Whether the item may still be running. A value that this version does not know
    /// does not rule it out.
    pub fn may_still_run(&self) -> bool {
        match self {
            Self::Unresolved | Self::Other(_) => true,
            Self::Completed | Self::Failed | Self::Cancelled | Self::NotRun | Self::Ended => false,
        }
    }
}

open_enum! {
    /// Who or what stopped an item from outside. For a value that it does not know, a
    /// view says that the cause is unknown.
    StoppedBy {
        /// Someone asked for it. This does not say who, so a view never says "you".
        Person = "person",
        TimeLimit = "time_limit",
        /// Something stopped it, and nobody knows what.
        Unknown = "unknown",
    }
}

/// What a turn has used so far, as far as the provider says so. A number that is left out
/// was not reported. That is not zero, and 0 is a measured zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// All input, with what came from a cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<u64>,
    /// The part of `input_tokens` that came from a cache.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
    /// All output, with the reasoning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    /// The provider's own estimate, in millionths of a US dollar. It is not a bill, and a
    /// view says so. Nobody but the provider estimates.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimated_cost_usd_micros: Option<u64>,
    /// Something is or may be missing from the numbers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
}

open_enum! {
    /// An unknown kind is shown as plain text.
    ItemKind {
        UserMessage = "user_message",
        AgentMessage = "agent_message",
        Reasoning = "reasoning",
        /// Has an `operation`. `text` is its output.
        Tool = "tool",
        /// Something the host or provider says about the session.
        Notice = "notice",
        /// The provider says that a limit of the account is reached. Work may still go on,
        /// and nobody says when the limit is over. `text` says the same for a view that
        /// does not know this kind.
        Limit = "limit",
    }
}

open_enum! {
    /// Whether a run supports a capability. One that it does not list is
    /// `Unknown`. One that it loses while it runs becomes `Unsupported`.
    Support {
        Supported = "supported",
        Unsupported = "unsupported",
        Unknown = "unknown",
    }
}

open_enum! {
    /// What the host told the provider about asking, when the run started. It does not say
    /// what the provider then does: the user's own rules may let something run unasked. A
    /// view shows a value that it does not know as not known, and never as one of these.
    RunMode {
        /// To ask before it changes files.
        Edits = "edits",
        /// The same, but its commands run without asking, in a sandbox that cannot write and has
        /// no network. So it reads by itself, also outside the project.
        ReadsAndEdits = "reads_and_edits",
        /// To change files and run commands in its sandbox without asking.
        Sandbox = "sandbox",
    }
}

open_enum! {
    /// Whether the provider confines what its tools can reach.
    Sandbox {
        Active = "active",
        /// Whatever is allowed runs with the user's own access.
        Inactive = "inactive",
    }
}

open_enum! {
    /// Who decides what the provider would ask about.
    Approver {
        /// The host gets every request. The provider does not ask about everything,
        /// and rules that the user configured may settle some of it.
        User = "user",
        /// A mode or an agent of the provider may approve in the user's place.
        Provider = "provider",
    }
}

/// The provider behind a run, and where its support was tested.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunProvider {
    /// Left out when the provider has not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The operating system and CPU it runs on, such as `linux-aarch64`.
    pub host: String,
    /// Evidence from one host does not count for another. When this version and
    /// host are not listed, a view says that they are untested.
    pub tested: Vec<Tested>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tested {
    pub version: String,
    pub host: String,
}

open_enum! {
    /// Why a request ended without a decision.
    WithdrawReason {
        /// An interrupt of its turn was committed first.
        Interrupted = "interrupted",
        TurnEnded = "turn_ended",
        /// The provider closed it.
        Provider = "provider",
        /// Allowing it would give the provider more access, or might.
        ExpandsAccess = "expands_access",
        /// It has no answer that can be given here.
        NotAnswerable = "not_answerable",
        RunEnded = "run_ended",
    }
}

open_enum! {
    RunEnd {
        /// The provider could not be started.
        NotStarted = "not_started",
        /// The host saw the provider exit.
        Exited = "exited",
        /// The host lost the provider, for example because the host restarted.
        /// It may still have been running.
        Lost = "lost",
    }
}
