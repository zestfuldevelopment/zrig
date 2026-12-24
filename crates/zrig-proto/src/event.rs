use crate::strict::{Members, optional, required};
use crate::{
    ActorId, Answer, Approver, Ask, CommandId, CommandKind, Cursor, DispatchId, DispatchStatus,
    EventId, ItemId, ItemKind, ItemOutcome, Operation, Outcome, RequestId, RunEnd, RunMode,
    RunProvider, SCHEMA, Sandbox, SessionId, StoppedBy, Support, TurnId, TurnOutcome, Usage,
    WithdrawReason, strict,
};
use serde::de::Error as _;
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

/// One committed fact about a session.
///
/// The body is kept as the bytes that were read, and unknown envelope members
/// are kept too. An event of any kind can therefore be written again unchanged.
/// Use [`Event::decode`] for the typed body.
#[derive(Clone, Debug)]
pub struct Event {
    pub schema: u32,
    pub session: SessionId,
    pub cursor: Cursor,
    pub id: EventId,
    /// Host clock, in milliseconds since the Unix epoch. For display only. It
    /// never decides order.
    pub at: u64,
    pub kind: String,
    /// Whether a reader that does not support this kind may go on offering
    /// actions. When it is left out, it is false.
    pub skippable: bool,
    /// Whether this is the last event of its commit. A client shows nothing of a
    /// commit before it has this event. When it is left out, it is false.
    pub ends_commit: bool,
    body: Box<RawValue>,
    unknown: Members,
    unknown_in_cursor: Members,
}

/// A valid envelope around a body that this version cannot use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undecodable {
    Schema(u32),
    Kind,
    Body(String),
}

impl Event {
    /// `ends_commit` says whether this is the last event of its commit. Without one
    /// that is, a client waits and shows nothing of the commit.
    pub fn new(
        session: SessionId,
        cursor: Cursor,
        id: EventId,
        at: u64,
        body: &EventBody,
        ends_commit: bool,
    ) -> Self {
        let raw = body.to_raw();
        debug_assert!(
            strict::check(&raw, strict::ENCLOSED - 1).is_ok(),
            "no reader takes this event: {body:?}"
        );
        Self {
            schema: SCHEMA,
            session,
            cursor,
            id,
            at,
            kind: body.kind().to_owned(),
            skippable: body.skippable(),
            ends_commit,
            body: raw,
            unknown: Members::new(),
            unknown_in_cursor: Members::new(),
        }
    }

    /// The body exactly as it was read.
    pub fn raw_body(&self) -> &str {
        self.body.get()
    }

    pub fn decode(&self) -> Result<EventBody, Undecodable> {
        if self.schema != SCHEMA {
            return Err(Undecodable::Schema(self.schema));
        }
        match EventBody::from_raw(&self.kind, &self.body) {
            None => Err(Undecodable::Kind),
            Some(Err(error)) => Err(Undecodable::Body(error.to_string())),
            Some(Ok(body)) => Ok(body),
        }
    }
}

/// Compares decoded values. Whitespace, member order and escapes do not matter.
impl PartialEq for Event {
    fn eq(&self, other: &Self) -> bool {
        self.schema == other.schema
            && self.session == other.session
            && self.cursor == other.cursor
            && self.id == other.id
            && self.at == other.at
            && self.kind == other.kind
            && self.skippable == other.skippable
            && self.ends_commit == other.ends_commit
            && same_value(&self.body, &other.body)
            && same_members(&self.unknown, &other.unknown)
            && same_members(&self.unknown_in_cursor, &other.unknown_in_cursor)
    }
}

fn same_members(a: &Members, b: &Members) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.0 == b.0 && same_value(a.1, b.1))
}

fn same_value(a: &RawValue, b: &RawValue) -> bool {
    let value = |raw: &RawValue| serde_json::from_str::<serde_json::Value>(raw.get());
    a.get() == b.get() || matches!((value(a), value(b)), (Ok(a), Ok(b)) if a == b)
}

impl Eq for Event {}

impl Serialize for Event {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct FullCursor<'a> {
            #[serde(flatten)]
            known: &'a Cursor,
            #[serde(flatten)]
            unknown: &'a Members,
        }

        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("schema", &self.schema)?;
        map.serialize_entry("session", &self.session)?;
        if self.unknown_in_cursor.is_empty() {
            map.serialize_entry("cursor", &self.cursor)?;
        } else {
            let (known, unknown) = (&self.cursor, &self.unknown_in_cursor);
            map.serialize_entry("cursor", &FullCursor { known, unknown })?;
        }
        map.serialize_entry("id", &self.id)?;
        map.serialize_entry("at", &self.at)?;
        map.serialize_entry("kind", &self.kind)?;
        map.serialize_entry("skippable", &self.skippable)?;
        map.serialize_entry("ends_commit", &self.ends_commit)?;
        map.serialize_entry("body", &self.body)?;
        for (name, value) in &self.unknown {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for Event {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = strict::read(deserializer, strict::ENCLOSED)?;
        let mut members: Members = serde_json::from_str(text.get()).map_err(D::Error::custom)?;
        let mut cursor: Members = required(&mut members, "cursor")?;
        Ok(Self {
            schema: required(&mut members, "schema")?,
            session: required(&mut members, "session")?,
            cursor: Cursor {
                incarnation: required(&mut cursor, "incarnation")?,
                sequence: required(&mut cursor, "sequence")?,
            },
            id: required(&mut members, "id")?,
            at: required(&mut members, "at")?,
            kind: required(&mut members, "kind")?,
            skippable: optional(&mut members, "skippable")?.unwrap_or(false),
            ends_commit: optional(&mut members, "ends_commit")?.unwrap_or(false),
            body: members
                .remove("body")
                .ok_or_else(|| D::Error::missing_field("body"))?,
            unknown: members,
            unknown_in_cursor: cursor,
        })
    }
}

macro_rules! event_bodies {
    ($($(#[$doc:meta])* $variant:ident = $kind:literal, skippable: $skippable:literal;)*) => {
        /// The typed body of every event this version writes.
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum EventBody {
            $($(#[$doc])* $variant($variant),)*
        }

        impl EventBody {
            /// Every kind this version writes, with its `skippable` value.
            pub const KINDS: &'static [(&'static str, bool)] = &[$(($kind, $skippable)),*];

            pub fn kind(&self) -> &'static str {
                match self { $(Self::$variant(_) => $kind,)* }
            }

            pub fn skippable(&self) -> bool {
                match self { $(Self::$variant(_) => $skippable,)* }
            }

            fn to_raw(&self) -> Box<RawValue> {
                match self { $(Self::$variant(body) => serde_json::value::to_raw_value(body),)* }
                    .expect("bodies have string keys and no failing serializers")
            }

            fn from_raw(kind: &str, raw: &RawValue) -> Option<serde_json::Result<Self>> {
                match kind {
                    $($kind => Some(strict::parse(raw).map(Self::$variant)),)*
                    _ => None,
                }
            }
        }

        $(impl From<$variant> for EventBody {
            fn from(body: $variant) -> Self { Self::$variant(body) }
        })*
    };
}

// An event is skippable only when it cannot change which actions are available.
event_bodies! {
    SessionCreated = "session.created", skippable: false;
    SessionRestarted = "session.restarted", skippable: true;
    HistoryLost = "history.lost", skippable: false;
    ActorAdmitted = "actor.admitted", skippable: false;
    ActorRevoked = "actor.revoked", skippable: false;
    ActorFenced = "actor.fenced", skippable: false;
    RunStarting = "run.starting", skippable: false;
    RunDelayed = "run.delayed", skippable: true;
    RunReady = "run.ready", skippable: false;
    RunEnded = "run.ended", skippable: false;
    TurnStarted = "turn.started", skippable: false;
    TurnEnded = "turn.ended", skippable: false;
    UsageReported = "usage.reported", skippable: true;
    ItemAdded = "item.added", skippable: true;
    ItemDelta = "item.delta", skippable: true;
    ItemEnded = "item.ended", skippable: true;
    RequestOpened = "request.opened", skippable: false;
    RequestDecided = "request.decided", skippable: false;
    RequestWithdrawn = "request.withdrawn", skippable: false;
    InterruptRequested = "interrupt.requested", skippable: false;
    InterruptDelayed = "interrupt.delayed", skippable: false;
    DispatchIntended = "dispatch.intended", skippable: false;
    DispatchUpdated = "dispatch.updated", skippable: false;
    CommandRecorded = "command.recorded", skippable: false;
}

/// The first event of every log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCreated {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// The host opened this log again after stopping. If a provider run was live,
/// `run.ended` follows in the same commit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRestarted {}

/// Committed events after the previous one were lost. This is the first event of
/// a new incarnation. No actor is admitted until the host admits it again,
/// because a revocation may be among the lost events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryLost {}

/// The actor may now see the session and submit the commands in `can`. For an
/// actor that is already admitted this replaces `label` and `can`, and its commands
/// stay valid.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorAdmitted {
    pub actor: ActorId,
    pub label: String,
    pub can: Vec<CommandKind>,
}

/// Final. A device that is paired again gets a new actor ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorRevoked {
    pub actor: ActorId,
}

/// A client of this actor named an event that the log does not have, so events
/// were lost. The record that stops a second dispatch may be one of them. From
/// here on the host refuses every command that the actor made before this, and
/// this event's ID is the actor's new [`fence`](crate::Actor::fence).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActorFenced {
    pub actor: ActorId,
}

/// The host is about to start a provider run. Runs count up from 1 and a number
/// is never reused.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunStarting {
    pub run: u64,
    /// The provider's name for a person to read.
    pub label: String,
    /// Where the provider works, for a person to read. Nobody may use it as a path: it
    /// can be shortened, and the reader may be on another computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    /// Chosen at the host's computer, and no command changes it. Left out when it is not
    /// known. A view then says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<RunMode>,
    /// The host asks the provider to go on with its own session from an earlier run.
    /// Left out, the provider starts a new one and knows nothing of what is above.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continues: bool,
}

/// The provider has not finished starting in the time that the host allows for it. It
/// may still do so. Written only while the run is starting, and at most once in a run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunDelayed {
    pub run: u64,
}

/// The run accepts input. Sent again when any of this changes. Each one replaces
/// all that an earlier one said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunReady {
    pub run: u64,
    pub capabilities: BTreeMap<String, Support>,
    /// Left out when it is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<Sandbox>,
    /// Left out when it is not known. A view then says so and never names the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approver: Option<Approver>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<RunProvider>,
    /// The provider has confirmed that it goes on with the session that the host asked
    /// for. Only for a run that began with `continues`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continues: bool,
}

/// Also closes what the run left open, without further events. Pending requests
/// are withdrawn as `run_ended`, active turns end as `lost` and open items as
/// `unresolved`. A dispatch becomes `unresolved` when it is `pending`, or when it is
/// `sent` and its turn had not ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEnded {
    pub run: u64,
    pub reason: RunEnd,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnStarted {
    pub turn: TurnId,
    pub run: u64,
}

/// Also withdraws the pending requests of the turn as `turn_ended`. It does not
/// end the turn's items. A tool may still be running.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnEnded {
    pub turn: TurnId,
    pub outcome: TurnOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The turn's total so far, and not what came on top. So the last report counts, and the
/// same one again changes nothing. It may come after the end of the turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageReported {
    pub turn: TurnId,
    pub usage: Usage,
}

/// A new entry at the end of the timeline. Its turn may already have ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemAdded {
    pub item: ItemId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    pub kind: ItemKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<Operation>,
    /// Set when the item is already complete. No `item.ended` follows, so this is only for
    /// an item with nothing more to say about its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<ItemOutcome>,
    /// With `Limit`, when the provider lifts it, in seconds since the Unix epoch. For
    /// display only. Left out when the provider has not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
    /// The actor and command behind a user message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<ActorId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CommandId>,
}

/// Text to append. Where one delta ends and the next starts means nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemDelta {
    pub item: ItemId,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemEnded {
    pub item: ItemId,
    pub outcome: ItemOutcome,
    /// With `Cancelled`, who or what stopped it. Left out, that is unknown. With
    /// `NotRun` it was cancelled before it started. With another outcome it says nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<StoppedBy>,
    /// When present, replaces all text received so far.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
}

/// Opens a request at revision 1, or replaces a pending request with its next
/// revision. An answer to an earlier revision can no longer commit. It belongs to
/// the run that is live, and without a turn it stays pending until that run ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestOpened {
    pub request: RequestId,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    pub ask: Ask,
    /// Identifies exactly what is asked, the options included. A decision
    /// repeats it.
    pub digest: String,
}

/// The one decision for this request. It does not say that the provider has
/// received it, or that the operation ran.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestDecided {
    pub request: RequestId,
    pub revision: u64,
    pub answer: Answer,
    pub by: ActorId,
    pub command: CommandId,
}

/// The request ended without a decision. When its turn or run has closed it
/// already, this changes nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestWithdrawn {
    pub request: RequestId,
    pub revision: u64,
    pub reason: WithdrawReason,
}

/// Also withdraws the pending requests of the turn as `interrupted`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterruptRequested {
    pub turn: TurnId,
    pub by: ActorId,
    pub command: CommandId,
}

/// The turn has not ended in the time that the host allows for that after an interrupt,
/// whatever the provider has answered. It still may. Another attempt is possible now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterruptDelayed {
    pub turn: TurnId,
    /// The one of the attempt.
    pub dispatch: DispatchId,
}

/// What a dispatch acts on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// A user message to submit.
    Item(ItemId),
    /// A decision to deliver.
    Request(RequestId),
    /// A turn to interrupt. The command or the dispatch tells which attempt.
    Turn(TurnId),
}

/// The host will hand this to the provider once the event is durable. The effect
/// of a command is handed over once at most.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchIntended {
    pub dispatch: DispatchId,
    pub command: CommandId,
    pub run: u64,
    pub target: Target,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchUpdated {
    pub dispatch: DispatchId,
    pub target: Target,
    pub status: DispatchStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The turn an acknowledged message started or joined.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
}

/// The receipt for a command the host evaluated. A retry gets the same outcome.
///
/// What an accepted command said is only in the event that it caused, earlier in
/// the same commit. What a rejected one said is nowhere.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRecorded {
    pub actor: ActorId,
    pub command: CommandId,
    /// Tells a retry from another command with the same ID. Only the host can
    /// compute it, because a plain hash of a short text could be guessed.
    pub digest: String,
    /// Accepted or rejected. A refused command is not recorded.
    pub outcome: Outcome,
}
