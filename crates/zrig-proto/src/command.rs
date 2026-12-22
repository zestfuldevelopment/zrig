use crate::open::open_enum;
use crate::{Answer, CommandId, IncarnationId, RequestId, SessionId, TurnId};
use serde::{Deserialize, Serialize};

/// A request to change a session.
///
/// It does not name its actor. The host takes that from the authenticated
/// connection. To retry, send the same command again with the same ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    pub schema: u32,
    pub session: SessionId,
    /// The incarnation the client was showing when the person acted. A retry
    /// keeps it. The host turns down a command from another incarnation, because
    /// the record that prevents a second dispatch may be lost.
    pub incarnation: IncarnationId,
    pub id: CommandId,
    #[serde(flatten)]
    pub body: CommandBody,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "body", rename_all = "snake_case")]
pub enum CommandBody {
    Submit(Submit),
    Decide(Decide),
    Interrupt(Interrupt),
}

impl CommandBody {
    pub fn kind(&self) -> CommandKind {
        match self {
            Self::Submit(_) => CommandKind::Submit,
            Self::Decide(_) => CommandKind::Decide,
            Self::Interrupt(_) => CommandKind::Interrupt,
        }
    }
}

/// Send a message to the provider.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Submit {
    pub text: String,
}

/// Answer one revision of a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decide {
    pub request: RequestId,
    pub revision: u64,
    /// The digest of the request as it was shown.
    pub digest: String,
    pub answer: Answer,
}

/// Naming the turn means that a late interrupt cannot stop the next one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Interrupt {
    pub turn: TurnId,
}

open_enum! {
    CommandKind {
        Submit = "submit",
        Decide = "decide",
        Interrupt = "interrupt",
    }
}

/// How the host answered a command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Outcome {
    /// Committed. Whether the provider took it is reported by later events.
    Accepted,
    /// Evaluated and turned down. Recorded, so a retry gets the same answer.
    Rejected { reason: Reason },
    /// Not evaluated and not recorded. Nothing happened.
    Refused { reason: Reason },
}

open_enum! {
    /// Why a command was turned down or an action is blocked.
    Reason {
        // Refused.
        /// The connection's actor has no access to the session, or lost it.
        NotAdmitted = "not_admitted",
        /// The actor may see the session but not do this.
        NotPermitted = "not_permitted",
        /// The command ID was already used for something else.
        IdReused = "id_reused",
        /// The command was made against another incarnation or session.
        WrongIncarnation = "wrong_incarnation",
        WrongSession = "wrong_session",
        Malformed = "malformed",
        /// The host has too much work queued.
        Overloaded = "overloaded",

        // Rejected.
        /// The log holds an event this host cannot apply.
        UnsupportedEvent = "unsupported_event",
        /// No provider run is ready.
        NotReady = "not_ready",
        /// A turn is active or an earlier message has not been taken yet.
        Busy = "busy",
        /// The provider does not support this, or has not said that it does.
        Unsupported = "unsupported",
        UnknownTurn = "unknown_turn",
        TurnEnded = "turn_ended",
        /// An interrupt of this turn is already requested or acknowledged.
        AlreadyRequested = "already_requested",
        UnknownRequest = "unknown_request",
        AlreadyDecided = "already_decided",
        Withdrawn = "withdrawn",
        StaleRevision = "stale_revision",
        /// The digest does not match the request.
        OperationChanged = "operation_changed",
        /// The request has no answer that can be given here.
        NotAnswerable = "not_answerable",
        InvalidAnswer = "invalid_answer",

        // Reported by a client about its own view.
        CatchingUp = "catching_up",
        Gap = "gap",
        Resync = "resync",
        Closed = "closed",
    }
}
