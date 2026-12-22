//! The session protocol, version 0: events, commands, canonical state and
//! connection frames. Serde types with no I/O.
//!
//! PROVISIONAL until docs/design/session-protocol.md is reviewed.
//!
//! JSON rules that every type here follows:
//!
//! - `kind` selects a shape. An event, a command and a frame put the shape's
//!   members in `body`.
//! - A member with no value is left out. There is no `null`.
//! - An object is never written as an array of its values, and none is read that way.
//! - Arrays are always present and their order is significant.
//! - Numbers are integers from -(2^53 - 1) to 2^53 - 1. Only `exit_code` may be
//!   negative.
//! - Member names are ASCII and none is repeated within an object.
//! - Arrays and objects are at most 64 deep, counted from the frame.
//! - A reader ignores a member it does not know and keeps it when it writes the
//!   event again. A change of meaning needs a new `kind` or a new `schema`, never
//!   a new member.
//!
//! [`HostFrame`], [`ClientFrame`], [`Event`] and [`Command`] refuse text that
//! breaks one of these anywhere, unknown members included.

mod command;
mod event;
mod frame;
mod id;
mod open;
mod state;
mod strict;
mod value;

pub use command::{Command, CommandBody, CommandKind, Decide, Interrupt, Outcome, Reason, Submit};
pub use event::*;
pub use frame::*;
pub use id::*;
pub use state::*;
pub use value::*;

/// The schema version these types describe.
pub const SCHEMA: u32 = 0;

/// The largest integer that survives every JSON implementation.
pub const MAX_INTEGER: u64 = (1 << 53) - 1;

/// The most events that one commit may have. A client stops waiting for the end
/// of a longer one.
pub const MAX_COMMIT: usize = 256;
