use crate::{Capability, Probed, Support};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

macro_rules! id {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<&str> for $name {
            fn from(value: &str) -> Self {
                Self(value.to_owned())
            }
        }
    )*};
}

id! {
    /// The provider's own name for a session. Opaque.
    ProviderSessionId,
    /// Chosen by the host, unique within a run.
    OpId,
    TurnId,
    /// A message or tool call within a turn.
    ItemId,
    /// Built by the adapter from the run. Never the provider's own request ID,
    /// which may repeat in the next run.
    RequestId,
    ChoiceId,
}

/// One provider process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RunId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    /// Send user input. During a turn a provider may add it to that turn.
    Submit {
        text: String,
    },
    Answer {
        request: RequestId,
        answer: Answer,
    },
    /// End one request without a decision. The adapter sends whatever its
    /// provider needs to stop waiting. It sends nothing, and rejects the
    /// operation, when the request is closed, answered or already withdrawn. It
    /// is therefore safe after an interrupt.
    Withdraw {
        request: RequestId,
    },
    /// Names the turn, so a late interrupt cannot stop the next one.
    ///
    /// The host also asks for this when the record does not say whether the provider can
    /// do it. Refuse it as unsupported only if the provider is known not to. An adapter
    /// that hands it over says what came back, and not that anything has stopped.
    Interrupt {
        turn: TurnId,
    },
    /// Ask the provider to exit.
    Shutdown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// One of the choices this request offered.
    Choice(ChoiceId),
    /// Values for a question's fields, by field ID.
    Fields(BTreeMap<String, Vec<String>>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub run: RunId,
    #[serde(flatten)]
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Body {
    /// The provider takes input. The host has its own session ID and records
    /// this one for the run. `session` is absent when the provider has none.
    /// Sent at most once in a run. [`Body::LimitsChanged`] and
    /// [`Body::CapabilitiesChanged`] report later changes.
    ///
    /// `resumed` means that the provider goes on with the session that the host asked
    /// for, and that the adapter has compared the ID. People are told so.
    SessionReady {
        session: Option<ProviderSessionId>,
        resumed: bool,
        provider_version: Option<String>,
        sandbox: Sandbox,
        approver: Approver,
    },
    /// The sandbox or who decides approvals has changed since `SessionReady`.
    /// What was shown before was judged by the old state, so the adapter closes
    /// or replaces every open approval before it sends anything else. An adapter
    /// may end the run instead.
    LimitsChanged {
        sandbox: Sandbox,
        approver: Approver,
    },
    SignIn {
        state: SignIn,
    },
    /// What the provider supports has changed since `SessionReady`. Lists every
    /// capability, not only the changed ones.
    CapabilitiesChanged {
        support: BTreeMap<Capability, Support>,
    },

    /// The provider confirmed that it took the operation. For an interrupt this
    /// means the turn is ending, not that work stopped. For an answer it does not
    /// mean the operation ran.
    OpAcknowledged {
        op: OpId,
        turn: Option<TurnId>,
    },
    /// The operation was handed over and the provider will not confirm it. A
    /// closed request is not a confirmation.
    OpSent {
        op: OpId,
    },
    /// It had no effect.
    OpRejected {
        op: OpId,
        reason: Rejection,
        message: String,
    },
    /// The outcome cannot be known, because the run ended first or the provider's
    /// reply was unusable. The provider may have acted.
    OpUnresolved {
        op: OpId,
    },

    TurnStarted {
        turn: TurnId,
    },
    TurnEnded {
        turn: TurnId,
        end: TurnEnd,
    },

    ItemStarted {
        turn: TurnId,
        item: ItemId,
        kind: ItemKind,
    },
    ItemOutput {
        item: ItemId,
        text: String,
    },
    /// `text` is the provider's final text when it sent one. It replaces the
    /// text accumulated from `ItemOutput`.
    ItemEnded {
        item: ItemId,
        end: ItemEnd,
        exit_code: Option<i64>,
        text: Option<String>,
    },

    /// Sent again with the same ID when the provider changes a request that is
    /// still open. The new version has new choice and field IDs, so an answer to
    /// the old one cannot fit it.
    RequestOpened(Request),
    RequestClosed {
        request: RequestId,
        close: RequestClose,
    },

    /// What was used since the last `Usage` of this turn, so the sum over a turn
    /// is what the turn used. The adapter drops repeats and converts running totals.
    /// Absent fields were not reported. They are not zero.
    Usage {
        turn: TurnId,
        /// All input, including tokens read from or written to a cache.
        input_tokens: Option<u64>,
        /// The part of `input_tokens` read from a cache.
        cached_input_tokens: Option<u64>,
        /// All output, including reasoning.
        output_tokens: Option<u64>,
        /// The provider's own estimate of the cost, in millionths of a US dollar.
        /// Zrig never estimates one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        estimated_cost_usd_micros: Option<u64>,
        /// Something is or may be missing from this turn's numbers. A report may
        /// carry no number, only to say this, as when a turn is cut short after
        /// its numbers were given. Those stand.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        partial: bool,
    },
    /// The provider says that a limit of the account is reached. Work may
    /// still go on.
    LimitReached {
        /// In Unix seconds, if the provider gave a time that reads as such.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<u64>,
    },
    /// Provider text for a person. Never a source of controls.
    Notice {
        level: Level,
        message: String,
    },

    /// Valid input that this adapter has no meaning for.
    Unrecognized {
        label: String,
    },
    /// Input that breaks the provider's protocol.
    Malformed {
        detail: String,
    },

    /// A later run can open this session of the provider again, even if this run never
    /// gets to say how it ended. Sent as soon as there is something to continue, and
    /// again only when the ID has changed.
    ///
    /// It says that the session can be opened, not that everything is in it. After a
    /// crash the provider can lack the last command, or the whole last turn. What
    /// happened is in the log of the host.
    ///
    /// A run without this event can still leave something to continue. One that was
    /// asked to resume and dies before it is ready names no session, here or in
    /// [`Body::RunEnded`]. The host then keeps the one that it asked for.
    Resumable {
        session: ProviderSessionId,
    },

    RunEnded {
        exit: Exit,
        /// Open this to continue in a new run. Absent when the adapter knows of nothing
        /// to resume. After [`Body::Resumable`] it names no other session.
        resumable: Option<ProviderSessionId>,
    },
}

/// Carries no account identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignIn {
    SignedIn,
    SignedOut,
    NotRequired,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rejection {
    NotReady,
    /// Closed, already answered, or from another run.
    RequestNotPending,
    /// The request did not offer this answer.
    InvalidAnswer,
    TurnNotActive,
    Unsupported,
    /// The provider refused. See the message.
    Provider,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnEnd {
    Completed,
    Interrupted,
    Failed {
        message: String,
    },
    /// The run ended first.
    Lost,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    UserMessage,
    Message,
    Reasoning,
    Command {
        command: String,
        cwd: Option<String>,
    },
    FileChange {
        changes: Vec<FileChange>,
    },
    OtherTool {
        name: String,
        input: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    /// Where the file ends up, when the change also moves it.
    pub moved_to: Option<String>,
    /// The provider's word for the change, such as `add`.
    pub change: String,
    pub diff: String,
}

/// How an item ended, as far as the provider says it. An adapter never concludes it from
/// an interrupt alone: the turn is over then, and its command may still be running. For an
/// edit it may, where the capability record says that such an edit has stopped
/// ([`Limit::RefusedFileChange`](crate::Limit)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemEnd {
    Completed,
    /// It may have run, in part or in full.
    Failed,
    /// Something stopped it from outside before it was done. What it did until then stays
    /// done.
    Cancelled(StoppedBy),
    /// It never ran, for example because it was refused.
    NotRun,
    /// It never ran, because it was cancelled before it started.
    CancelledBeforeStart(StoppedBy),
    /// It has ended, and nobody knows how.
    Ended,
    /// Nobody knows whether it has ended. The run ended first, or the provider says
    /// something that leaves it open.
    Unresolved,
}

/// Who or what stopped an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoppedBy {
    /// Someone asked for it, here or elsewhere.
    Person,
    TimeLimit,
    /// The provider does not say.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: RequestId,
    pub turn: Option<TurnId>,
    pub item: Option<ItemId>,
    pub reason: Option<String>,
    pub ask: Ask,
}

impl Request {
    pub fn approval(&self) -> Option<&Approval> {
        match &self.ask {
            Ask::Approval(approval) => Some(approval),
            Ask::Question { .. } => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Answer with [`Answer::Choice`].
    Approval(Approval),
    /// The user chooses or types something, which grants the provider nothing. So
    /// it stays answerable whatever the sandbox state, and a user who does not
    /// want to answer withdraws it. If any answer could grant a permission, the
    /// adapter reports an approval instead.
    Question { fields: Vec<Field> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub subject: Subject,
    /// Whether allowing this gives the provider more access than the session's
    /// sandbox.
    pub access: Access,
    /// Everything that may be answered. When this is empty, the request cannot be
    /// answered here.
    pub choices: Vec<Choice>,
}

/// Whether something other than approvals limits what the provider's tools can
/// reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sandbox {
    /// The provider runs its tools in a sandbox, except those that it documents
    /// otherwise and those that the user's own rules, hooks or settings let out. The host
    /// gets no request for the latter, so a view never says that everything runs
    /// in the sandbox. An adapter that knows this can happen says so in a
    /// [`Body::Notice`].
    Active,
    /// The adapter has established that there is none. A missing report is
    /// `Unknown`.
    Inactive,
    Unknown,
}

/// Who decides what the provider would ask about. A view shows `Unknown` as
/// unknown, and never names the user unless this is `User`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Approver {
    /// All of it comes to the host. The provider does not ask about every action,
    /// and rules or hooks that the user configured may settle some.
    User,
    /// A mode or an agent of the provider may approve in the user's place.
    Provider,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Expands,
    /// Counts as expansion. See [`Approval::may_expand_access`].
    Unknown,
    /// It gives no more access than the sandbox leaves, and this is how the
    /// adapter knows. A missing warning sign is not enough by itself. This does
    /// not say that the operation is harmless.
    Within(Basis),
}

/// Where it names a version and host, the adapter checked it there. After a
/// provider update, access is unknown until it is checked again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// The run reported [`Sandbox::Inactive`], so there is no limit to expand. A
    /// view then says that the operation runs without a sandbox.
    NoSandbox,
    /// The provider documents a marker for requests that leave the sandbox, the
    /// adapter has probed it here, and this request has none.
    NoMarker(Probed),
    /// This tool never runs in the sandbox, so the sandbox does not limit it
    /// either way. A view shows the full path or address and says that the
    /// operation runs outside the sandbox. It never presents this as safe.
    ///
    /// Only for a tool that the adapter knows by name and that the provider
    /// documents, or a probe showed, to run outside. Not for an MCP tool or one
    /// that the adapter does not recognize, which are `Unknown`. Not for an edit
    /// to the provider's own configuration, which is `Expands`, or `Unknown` when
    /// the real path cannot be resolved.
    NeverSandboxed(Probed),
    /// The run reported [`Sandbox::Active`], and requests of exactly this kind
    /// stayed inside when they were probed.
    ProbedCase(Probed),
}

impl Approval {
    /// Unknown counts as expansion. A host refuses these by default and tells the
    /// user why.
    pub fn may_expand_access(&self) -> bool {
        !matches!(self.access, Access::Within(_))
    }

    /// The choice that refuses and changes nothing else. It keeps the turn going
    /// when the provider allows that.
    pub fn refusal(&self) -> Option<&Choice> {
        self.choices
            .iter()
            .filter(|choice| !choice.allows && choice.scope == Scope::Once)
            .min_by_key(|choice| choice.ends_turn)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subject {
    Command {
        command: String,
        cwd: Option<String>,
    },
    FileChange {
        changes: Vec<FileChange>,
    },
    OtherTool {
        name: String,
        input: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub id: String,
    pub prompt: String,
    pub options: Vec<String>,
    pub allows_other: bool,
    pub multiple: bool,
    /// Do not log or replay the answer.
    pub secret: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: ChoiceId,
    pub label: String,
    pub allows: bool,
    pub scope: Scope,
    /// Choosing this also interrupts the turn.
    pub ends_turn: bool,
}

impl Choice {
    /// Allows later operations that nobody has seen yet. A host does not offer
    /// these by default.
    pub fn widens_later_access(&self) -> bool {
        self.allows && self.scope != Scope::Once
    }
}

/// How long an answer holds, for the same operation. An adapter does not offer a
/// choice that also covers other operations, or that has no stated duration. It
/// never uses the nearest scope instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Once,
    Session,
    /// Outlives the session.
    Persistent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestClose {
    /// An answer had been sent. The provider may still have ignored it.
    AfterAnswer,
    WithoutAnswer,
    RunEnded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Info,
    Warning,
    /// The provider says it is retrying.
    Retrying,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exit {
    /// Absent when a signal ended the process or the code is not known.
    pub code: Option<i32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(id: &str, allows: bool, scope: Scope, ends_turn: bool) -> Choice {
        Choice {
            id: id.into(),
            label: id.into(),
            allows,
            scope,
            ends_turn,
        }
    }

    #[test]
    fn unknown_access_counts_as_expansion() {
        let mut request = Approval {
            subject: Subject::OtherTool {
                name: "t".into(),
                input: String::new(),
            },
            access: Access::Unknown,
            choices: vec![
                choice("always", true, Scope::Persistent, false),
                choice("stop", false, Scope::Once, true),
                choice("never", false, Scope::Persistent, false),
                choice("no", false, Scope::Once, false),
            ],
        };
        assert!(request.may_expand_access());
        request.access = Access::Expands;
        assert!(request.may_expand_access());
        request.access = Access::Within(Basis::NoSandbox);
        assert!(!request.may_expand_access());

        assert_eq!(
            request.refusal().map(|choice| choice.id.0.as_str()),
            Some("no")
        );
        let widening = request
            .choices
            .iter()
            .filter(|choice| choice.widens_later_access());
        assert_eq!(widening.count(), 1);
    }
}
