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
    /// Names the turn, so a late interrupt cannot stop the next one.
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
    SessionReady {
        session: ProviderSessionId,
        resumed: bool,
        provider_version: Option<String>,
    },
    SignIn {
        state: SignIn,
    },

    /// The provider replied to the operation, or showed that it took effect when
    /// its protocol has no reply. For an interrupt this means the turn is ending,
    /// not that work stopped. Answers are never
    /// acknowledged this way. Their only signal is `RequestClosed`.
    OpAcknowledged {
        op: OpId,
        turn: Option<TurnId>,
    },
    OpRejected {
        op: OpId,
        reason: Rejection,
        message: String,
    },
    /// The run ended before the provider replied. It may have acted.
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

    RequestOpened(Request),
    RequestClosed {
        request: RequestId,
        close: RequestClose,
    },

    /// Absent fields were not reported. They are not zero.
    Usage {
        turn: TurnId,
        input_tokens: Option<u64>,
        cached_input_tokens: Option<u64>,
        output_tokens: Option<u64>,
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

    RunEnded {
        exit: Exit,
        /// Open this to continue in a new run. Absent when there is nothing to
        /// resume.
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
    /// The provider's word for the change, such as `add`.
    pub change: String,
    pub diff: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemEnd {
    Completed,
    Failed,
    /// Refused before it ran.
    Declined,
    /// The run ended first. Side effects are unknown.
    Unresolved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: RequestId,
    pub turn: Option<TurnId>,
    pub item: Option<ItemId>,
    pub subject: Subject,
    pub reason: Option<String>,
    /// Whether allowing this gives the provider more access than the session's
    /// sandbox. `None` means unknown. An adapter says `Some(false)` only for a
    /// case it knows stays inside, never because a warning sign is missing. See
    /// [`Request::may_expand_access`].
    pub expands_access: Option<bool>,
    /// Everything that may be answered with [`Answer::Choice`]. When this is
    /// empty and there are no fields, the request cannot be answered here.
    pub choices: Vec<Choice>,
}

impl Request {
    /// Unknown counts as expansion. A host refuses these by default and tells the
    /// user why.
    pub fn may_expand_access(&self) -> bool {
        self.expands_access != Some(false)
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
    Question {
        fields: Vec<Field>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Once,
    Session,
    /// Outlives the session, for example a saved rule. Also used when the
    /// provider remembers the answer and does not say for how long.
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
        let mut request = Request {
            id: "r".into(),
            turn: None,
            item: None,
            subject: Subject::OtherTool {
                name: "t".into(),
                input: String::new(),
            },
            reason: None,
            expands_access: None,
            choices: vec![
                choice("always", true, Scope::Persistent, false),
                choice("stop", false, Scope::Once, true),
                choice("never", false, Scope::Persistent, false),
                choice("no", false, Scope::Once, false),
            ],
        };
        assert!(request.may_expand_access());
        request.expands_access = Some(true);
        assert!(request.may_expand_access());
        request.expands_access = Some(false);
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
