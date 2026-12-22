//! What the fake process and its adapter write to each other, one JSON object
//! per line. The process numbers everything from 0 in each run.

use serde::{Deserialize, Serialize};
use zrig_provider::{Approver, Capability, Sandbox};

/// What a request is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum About {
    Command,
    /// Moves a file. The command is its path.
    File,
    /// Has a text answer and runs nothing.
    Question,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub(crate) enum ToProcess {
    Submit {
        id: String,
        text: String,
    },
    Answer {
        id: String,
        request: u64,
        version: u32,
        allow: bool,
    },
    Cancel {
        request: u64,
    },
    Interrupt {
        id: String,
        turn: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub(crate) enum FromProcess {
    Ready {
        session: Option<String>,
        resumed: bool,
        sandbox: Sandbox,
        approver: Approver,
    },
    /// Without `ok` it is unusable: something came of the message, but not what.
    Took {
        id: String,
        ok: Option<bool>,
    },
    Turn {
        turn: u64,
    },
    Ended {
        turn: u64,
        interrupted: bool,
    },
    /// A message, complete.
    Text {
        turn: u64,
        item: u64,
        text: String,
    },
    Tool {
        turn: u64,
        item: u64,
        about: About,
        command: String,
    },
    Done {
        item: u64,
        declined: bool,
    },
    /// The operation of an open item is now another one.
    Altered {
        item: u64,
        command: String,
    },
    /// A higher version replaces an open request.
    Ask {
        turn: u64,
        item: Option<u64>,
        request: u64,
        version: u32,
        about: About,
        command: String,
        expands: Option<bool>,
    },
    Closed {
        request: u64,
    },
    /// A running total for the turn.
    Used {
        turn: u64,
        tokens: u64,
    },
    Lost {
        capability: Capability,
    },
    /// The settings have changed to these.
    Settings {
        sandbox: Sandbox,
        approver: Approver,
    },
}
