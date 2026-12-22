use crate::open::open_enum;
use crate::{Answer, CommandId, IncarnationId, RequestId, SessionId, TurnId, strict};
use serde::de::Error as _;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

/// A request to change a session.
///
/// It does not name its actor. The host takes that from the authenticated
/// connection. To retry, send the same command again with the same ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub schema: u32,
    pub session: SessionId,
    /// The incarnation the client was showing when the person acted. A retry
    /// keeps it. The host turns down a command from another incarnation, because
    /// the record that prevents a second dispatch may be lost.
    pub incarnation: IncarnationId,
    pub id: CommandId,
    pub body: CommandBody,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandBody {
    Submit(Submit),
    Decide(Decide),
    Interrupt(Interrupt),
    /// A kind this version does not know. The host refuses it by its ID, so one
    /// new command does not cost a newer client its connection.
    Other(String),
}

impl CommandBody {
    pub fn kind(&self) -> CommandKind {
        match self {
            Self::Submit(_) => CommandKind::Submit,
            Self::Decide(_) => CommandKind::Decide,
            Self::Interrupt(_) => CommandKind::Interrupt,
            Self::Other(kind) => CommandKind::Other(kind.clone()),
        }
    }

    fn write<S: SerializeStruct>(&self, to: &mut S) -> Result<(), S::Error> {
        to.serialize_field("kind", &self.kind())?;
        match self {
            Self::Submit(body) => to.serialize_field("body", body),
            Self::Decide(body) => to.serialize_field("body", body),
            Self::Interrupt(body) => to.serialize_field("body", body),
            Self::Other(_) => to.serialize_field("body", &serde_json::Map::new()),
        }
    }

    fn read(kind: String, body: &RawValue) -> serde_json::Result<Self> {
        let body = body.get();
        Ok(match CommandKind::from(kind.as_str()) {
            CommandKind::Submit => Self::Submit(serde_json::from_str(body)?),
            CommandKind::Decide => Self::Decide(serde_json::from_str(body)?),
            CommandKind::Interrupt => Self::Interrupt(serde_json::from_str(body)?),
            CommandKind::Other(kind) => Self::Other(kind),
        })
    }
}

impl Serialize for CommandBody {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut body = serializer.serialize_struct("CommandBody", 2)?;
        self.write(&mut body)?;
        body.end()
    }
}

impl<'de> Deserialize<'de> for CommandBody {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Parts {
            kind: String,
            body: Box<RawValue>,
        }
        let parts = Parts::deserialize(deserializer)?;
        Self::read(parts.kind, &parts.body).map_err(D::Error::custom)
    }
}

impl Serialize for Command {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut command = serializer.serialize_struct("Command", 6)?;
        command.serialize_field("schema", &self.schema)?;
        command.serialize_field("session", &self.session)?;
        command.serialize_field("incarnation", &self.incarnation)?;
        command.serialize_field("id", &self.id)?;
        self.body.write(&mut command)?;
        command.end()
    }
}

impl<'de> Deserialize<'de> for Command {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Parts {
            schema: u32,
            session: SessionId,
            incarnation: IncarnationId,
            id: CommandId,
            kind: String,
            body: Box<RawValue>,
        }
        let text = strict::read(deserializer, strict::ENCLOSED)?;
        let parts: Parts = serde_json::from_str(text.get()).map_err(D::Error::custom)?;
        Ok(Self {
            schema: parts.schema,
            session: parts.session,
            incarnation: parts.incarnation,
            id: parts.id,
            body: CommandBody::read(parts.kind, &parts.body).map_err(D::Error::custom)?,
        })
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
        /// The host does not know this kind of command.
        UnknownCommand = "unknown_command",
        /// The host has too much work queued.
        Overloaded = "overloaded",
        /// The log holds a required event that this reader cannot apply. A host
        /// in this position does not write to the log.
        UnsupportedEvent = "unsupported_event",

        // Rejected.
        /// No provider run is ready.
        NotReady = "not_ready",
        /// A turn is active or an earlier message has not been taken yet.
        Busy = "busy",
        /// The provider does not support this. For an interrupt, also when it has
        /// not said that it does.
        Unsupported = "unsupported",
        UnknownTurn = "unknown_turn",
        TurnEnded = "turn_ended",
        /// An interrupt of the turn was committed first.
        Interrupted = "interrupted",
        /// An interrupt of this turn is already requested or acknowledged.
        AlreadyRequested = "already_requested",
        UnknownRequest = "unknown_request",
        AlreadyDecided = "already_decided",
        Withdrawn = "withdrawn",
        StaleRevision = "stale_revision",
        /// The digest does not match the request.
        OperationChanged = "operation_changed",
        /// Allowing it would give the provider more access, or might. The host
        /// declines such a request by itself.
        ExpandsAccess = "expands_access",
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
