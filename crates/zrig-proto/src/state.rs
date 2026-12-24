//! Canonical state: what every client shows after applying the same events.

use crate::{
    ActorId, Answer, Approver, Ask, CommandId, CommandKind, DispatchId, EventId, ItemId, ItemKind,
    ItemOutcome, Operation, RequestId, RunEnd, RunMode, RunProvider, Sandbox, StoppedBy, Support,
    TurnId, TurnOutcome, Usage, WithdrawReason,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Lists are in the order in which their entries were committed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub actors: Vec<Actor>,
    /// The latest provider run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Run>,
    /// Where the provider last began a session of its own that knows nothing of what is
    /// above: the sequence of that `run.starting`. Missing as long as there was nothing
    /// above that it could have known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh_start: Option<u64>,
    /// Committed events before this one are missing: the sequence of the latest
    /// `history.lost`. So what is added up over the session is not whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_lost: Option<u64>,
    pub turns: Vec<Turn>,
    /// The timeline.
    pub items: Vec<Item>,
    pub requests: Vec<Request>,
    pub unsupported: Vec<Unsupported>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub id: ActorId,
    pub label: String,
    pub can: Vec<CommandKind>,
    pub revoked: bool,
    /// The event that admitted the actor, or its latest `actor.fenced`. Each of the
    /// actor's commands names it, and the host refuses a command that names another.
    pub fence: EventId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: u64,
    pub label: String,
    pub status: RunStatus,
    /// Where the provider works, for a person to read. Never used as a path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    /// Left out when it is not known. No command changes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<RunMode>,
    /// Set if the host asked the provider to go on with its own session from an earlier
    /// run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continues: Option<Continues>,
    /// It is still starting after the time that the host allows for that. Views say
    /// so. It changes nothing that anyone can do.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delayed: bool,
    /// Empty until the run is ready.
    pub capabilities: BTreeMap<String, Support>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<Sandbox>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approver: Option<Approver>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<RunProvider>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<RunEnd>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The same session of the provider, over more than one run. That does not say that it
/// knows every step: after a crash the last one can be missing there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Continues {
    /// Where this run began: the sequence of its `run.starting`.
    pub since: u64,
    /// The provider has said that it goes on with that session. Until then nobody knows
    /// whether it knows what is above.
    pub confirmed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Starting,
    Ready,
    Ended,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub id: TurnId,
    pub run: u64,
    /// Left out while the turn is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<TurnOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Every attempt to interrupt it, the latest last. They stay after the turn
    /// ends, so a turn that completed first shows both facts.
    pub interrupts: Vec<InterruptState>,
    /// The latest report. Left out as long as there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Usage>,
}

/// One attempt. It is requested while `dispatch` is pending or sent, then
/// acknowledged, refused or unresolved. None of these says that tools have
/// stopped, or that the turn will end.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterruptState {
    pub by: ActorId,
    pub command: CommandId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<Dispatch>,
    /// The turn had not ended in the time that the host allows for that. Views say so
    /// for as long as it has not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delayed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dispatch {
    pub id: DispatchId,
    pub status: DispatchStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DispatchStatus {
    /// Committed. Nothing more is known yet.
    Pending,
    /// Handed to the provider. There is no receipt, and there may never be one.
    Sent,
    /// The provider closed the request after the answer was sent. This does not
    /// show that it used the answer.
    Closed,
    /// The provider confirmed it.
    Acknowledged,
    /// The provider said no. It had no effect.
    Refused,
    /// It may or may not have reached the provider. It is never sent again.
    Unresolved,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    /// The sequence of the event that added it. Items and requests can be
    /// merged into one timeline by this number.
    pub sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    pub kind: ItemKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operation: Option<Operation>,
    /// Left out while the item is running or streaming.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<ItemOutcome>,
    /// See [`ItemEnded`](crate::ItemEnded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<StoppedBy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    /// See [`ItemAdded`](crate::ItemAdded).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<ActorId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<CommandId>,
    /// Whether a user message reached the provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<Dispatch>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: RequestId,
    pub revision: u64,
    /// The sequence of the event that opened revision 1.
    pub sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    pub ask: Ask,
    pub digest: String,
    pub status: RequestStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<WithdrawReason>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Pending,
    /// See `decision`.
    Decided,
    /// See `reason`.
    Withdrawn,
}

/// Three separate facts: this decision, whether the provider took it
/// (`dispatch`), and what then happened (the outcome of the request's item).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub answer: Answer,
    pub by: ActorId,
    pub command: CommandId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch: Option<Dispatch>,
}

/// Events of one kind that this reader could not apply. One entry covers every
/// event with the same `kind` and `skippable`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unsupported {
    pub kind: String,
    /// False means that no action is available until a snapshot replaces this
    /// state.
    pub skippable: bool,
    pub count: u64,
    /// The sequences of the first and latest such event.
    pub first: u64,
    pub last: u64,
}

/// Something the viewer can do now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    Submit,
    Interrupt { turn: TurnId },
    Decide { request: RequestId, revision: u64 },
}

/// An action that exists but that the host would turn down, and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedAction {
    #[serde(flatten)]
    pub action: Action,
    pub reason: crate::Reason,
}

/// Every action that could apply to the current state is in exactly one list:
/// submit, then interrupt for each active turn, then decide for each pending
/// request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Controls {
    pub actions: Vec<Action>,
    pub blocked: Vec<BlockedAction>,
}
