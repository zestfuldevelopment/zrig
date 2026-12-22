//! What the renderer draws, and the commands it sends.
//!
//! PROVISIONAL. These types stand in for the canonical projection and typed
//! commands of `zrig-core` and `zrig-proto` (ZRIG-12) and are to be replaced by
//! them. They carry what the terminal needs and derive nothing from events.

use crate::text::Untrusted;

/// An identifier assigned by the host. Compared as is, shown only quoted.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Default)]
pub struct Id(Untrusted);

impl Id {
    pub fn new(id: impl Into<String>) -> Self {
        Self(Untrusted::new(id))
    }

    /// The value to send back to the host. Not for display.
    pub fn as_wire(&self) -> &str {
        self.0.raw()
    }

    pub(crate) fn shown(&self) -> String {
        self.0.inline()
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct View {
    pub session: Id,
    pub cursor: u64,
    pub link: Link,
    pub sync: Sync,
    pub turn: Turn,
    pub interrupt: Interrupt,
    pub items: Vec<Item>,
    pub requests: Vec<Request>,
    /// Operations whose dispatch outcome the host does not know.
    pub unresolved: Vec<Untrusted>,
    pub can_submit: Availability,
    pub can_interrupt: Availability,
}

impl View {
    pub fn new(session: impl Into<String>) -> Self {
        Self {
            session: Id::new(session),
            cursor: 0,
            link: Link::Connected,
            sync: Sync::Current,
            turn: Turn::Idle,
            interrupt: Interrupt::None,
            items: Vec::new(),
            requests: Vec::new(),
            unresolved: Vec::new(),
            can_submit: Availability::Available,
            can_interrupt: Availability::Available,
        }
    }

    pub fn request(&self, id: &Id) -> Option<&Request> {
        self.requests.iter().find(|r| &r.id == id)
    }

    pub fn pending(&self) -> impl Iterator<Item = &Request> {
        self.requests
            .iter()
            .filter(|r| matches!(r.state, RequestState::Pending { .. }))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Link {
    Connected,
    Disconnected,
    Revoked,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sync {
    Current,
    /// Events are missing; the state shown stops before the gap.
    Gap,
    /// The host has newer state that has not arrived.
    Stale,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Turn {
    Idle,
    Running,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interrupt {
    None,
    Requested,
    Acknowledged,
    Unresolved,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Availability {
    Available,
    NotNow,
    Unsupported,
    /// An event this build cannot read may have changed what is allowed.
    UnknownEvent,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Item {
    pub id: Id,
    pub body: Body,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Body {
    Message {
        author: Author,
        text: Untrusted,
        complete: bool,
    },
    Tool {
        name: Untrusted,
        input: Untrusted,
        output: Untrusted,
        status: ToolStatus,
    },
    /// A diff or file reference. Contents are not fetched here.
    Artifact { label: Untrusted },
    /// Where a request was raised. The request itself is in [`View::requests`].
    Request(Id),
    Unsupported {
        kind: Untrusted,
        disables_controls: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Author {
    User,
    Assistant,
    System,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToolStatus {
    Running,
    Succeeded,
    Failed,
    Unresolved,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Request {
    pub id: Id,
    pub revision: u64,
    pub kind: RequestKind,
    pub prompt: Untrusted,
    /// The exact operation to be approved.
    pub operation: Option<Untrusted>,
    /// How far an approval reaches.
    pub scope: Option<Untrusted>,
    pub options: Vec<Choice>,
    pub free_text: bool,
    pub state: RequestState,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RequestKind {
    Approval,
    Question,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Choice {
    pub id: Id,
    pub label: Untrusted,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RequestState {
    Pending {
        answerable: Availability,
    },
    Decided {
        answer: Untrusted,
        actor: Untrusted,
        receipt: Receipt,
    },
    Withdrawn {
        reason: Untrusted,
    },
    Superseded,
}

/// Whether the provider has the committed decision.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Receipt {
    Waiting,
    Received,
    Unresolved,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Command {
    Submit {
        text: String,
    },
    Decide {
        request: Id,
        revision: u64,
        option: Id,
    },
    AnswerText {
        request: Id,
        revision: u64,
        text: String,
    },
    Interrupt,
}

impl Command {
    pub fn request(&self) -> Option<&Id> {
        match self {
            Command::Decide { request, .. } | Command::AnswerText { request, .. } => Some(request),
            _ => None,
        }
    }
}

/// A command with the ID that makes retrying it safe.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Envelope {
    pub command_id: String,
    pub command: Command,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct CommandResult {
    pub command_id: String,
    pub outcome: Outcome,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    Accepted,
    Rejected(Rejection),
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Rejection {
    AlreadyResolved,
    StaleRevision,
    Revoked,
    Unsupported,
    Other(Untrusted),
}
