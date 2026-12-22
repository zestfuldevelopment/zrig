//! What a client and the host send each other. How a frame is delimited belongs
//! to the transport.

use crate::open::open_enum;
use crate::strict::{Members, required};
use crate::{
    ActorId, Command, CommandId, Cursor, Event, EventId, IncarnationId, Outcome, SessionId, State,
    strict,
};
use serde::de::Error as _;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;

macro_rules! frames {
    ($(#[$doc:meta])* $name:ident { $($(#[$frame_doc:meta])* $variant:ident($body:ty) = $kind:literal,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        // A snapshot is the largest and the rarest. Boxing it would save nothing
        // that matters.
        #[allow(clippy::large_enum_variant)]
        pub enum $name {
            $($(#[$frame_doc])* $variant($body),)*
            /// A kind this version does not know.
            Other(String),
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let mut frame = serializer.serialize_struct(stringify!($name), 2)?;
                match self {
                    $(Self::$variant(body) => {
                        frame.serialize_field("kind", $kind)?;
                        frame.serialize_field("body", body)?;
                    })*
                    Self::Other(kind) => {
                        frame.serialize_field("kind", kind)?;
                        frame.serialize_field("body", &serde_json::Map::new())?;
                    }
                }
                frame.end()
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = strict::read(deserializer, strict::FRAME)?;
                let mut frame: Members =
                    serde_json::from_str(text.get()).map_err(D::Error::custom)?;
                let kind: String = required(&mut frame, "kind")?;
                let body: Box<RawValue> = required(&mut frame, "body")?;
                match kind.as_str() {
                    $($kind => strict::parse(&body)
                        .map(Self::$variant)
                        .map_err(|error| D::Error::custom(format_args!("{kind}: {error}"))),)*
                    _ => Ok(Self::Other(kind)),
                }
            }
        }
    };
}

frames! {
    /// The host closes the connection on a kind it does not know.
    ClientFrame {
        /// Always first.
        Hello(Hello) = "hello",
        Attach(Attach) = "attach",
        Detach(Detach) = "detach",
        Command(Command) = "command",
        Ping(Ping) = "ping",
        Pong(Ping) = "pong",
    }
}

frames! {
    /// A client ignores a kind it does not know.
    HostFrame {
        /// The answer to `hello`.
        Welcome(Welcome) = "welcome",
        /// The answer to `attach`. Events or a snapshot follow.
        Attached(Attached) = "attached",
        /// Replaces everything the client holds for the session. The host may
        /// send one at any time, for example to a client that fell behind.
        Snapshot(Snapshot) = "snapshot",
        Event(Event) = "event",
        Result(CommandResult) = "result",
        Ping(Ping) = "ping",
        Pong(Ping) = "pong",
        /// The last frame on a connection.
        Closed(Closed) = "closed",
    }
}

/// It holds no credential. The transport knows who is on the connection before
/// the first frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// Every schema version the client can read.
    pub schemas: Vec<u32>,
    /// Client name and version, for display.
    pub client: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    /// The version the host chose from the client's list.
    pub schema: u32,
    /// Who the host takes this connection to be.
    pub actor: ActorId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attach {
    pub session: SessionId,
    /// Chosen by the client and never repeated on a connection. The answer
    /// carries it, so an answer to an earlier attach cannot pass for this one.
    pub attach: u64,
    /// The last event of the last commit the client applied. Left out to start
    /// from nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Position>,
}

/// A cursor and the event found there. The event ID exposes a host whose log was
/// replaced by an older copy without a new incarnation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub cursor: Cursor,
    pub event: EventId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detach {
    pub session: SessionId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attached {
    pub session: SessionId,
    /// The number in the `attach` this answers.
    pub attach: u64,
    pub incarnation: IncarnationId,
    /// The end of the latest commit. The client is current once it gets there.
    pub head: u64,
    pub next: Next,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Next {
    /// Events follow the position in `attach`, or start at sequence 1 if it had
    /// none.
    Events,
    /// The host knows the client's position. A snapshot follows because it is
    /// too far back.
    Snapshot,
    /// The host does not have the client's position. It has just given the actor a
    /// new fence, and a snapshot follows. The client never sends its unanswered
    /// commands again and shows their outcome as unknown.
    Diverged,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub schema: u32,
    pub session: SessionId,
    /// The number in the latest `attach` that the host has answered.
    pub attach: u64,
    /// The end of a commit, at or after every sequence that the host has named to
    /// this client since `attached`.
    pub cursor: Cursor,
    /// The event at `cursor`.
    pub event: EventId,
    pub state: State,
}

/// Sent after every event up to `sequence`, so an attached client already shows
/// the state that explains the outcome.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandResult {
    pub session: SessionId,
    pub command: CommandId,
    #[serde(flatten)]
    pub outcome: Outcome,
    /// The end of the commit that recorded the outcome. Left out when the command
    /// was refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<u64>,
}

/// Either side may send `ping`, at any time after `hello`. The other answers with a
/// `pong` that has the same `n`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ping {
    pub n: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closed {
    pub reason: CloseReason,
}

open_enum! {
    CloseReason {
        /// Final. The device's access was removed. Only pairing it again helps.
        Revoked = "revoked",
        /// Final. The host does not know this device.
        Unauthorized = "unauthorized",
        /// Final until one side is upgraded.
        UnsupportedSchema = "unsupported_schema",
        /// The peer broke the protocol.
        ProtocolError = "protocol_error",
        /// The client took too long to read.
        TooSlow = "too_slow",
        HostStopping = "host_stopping",
        /// Never sent. A client uses it when the connection dropped.
        Disconnected = "disconnected",
    }
}

impl CloseReason {
    /// Whether the client stays away until a person asks it to connect again. That
    /// includes a reason it does not know, which may be about its access.
    pub fn is_final(&self) -> bool {
        match self {
            Self::ProtocolError | Self::TooSlow | Self::HostStopping | Self::Disconnected => false,
            Self::Revoked | Self::Unauthorized | Self::UnsupportedSchema | Self::Other(_) => true,
        }
    }
}
