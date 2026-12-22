//! Deterministic session logic: no I/O, clock, threads or randomness.
//!
//! - [`Session`] is the host's side. One input gives one commit and its effects.
//! - [`apply`] folds one event into the canonical [`State`](zrig_proto::State).
//! - [`controls`] says what an actor can do in a state, and why not.
//! - [`Replica`] is a client's copy of a session. It orders, deduplicates and
//!   checks what the host sends.
//!
//! PROVISIONAL until docs/design/session-protocol.md is reviewed.

mod host;
mod project;
mod replica;

pub use host::{
    Call, Effect, Input, Released, ReplayError, RequestClose, Session, Signal, Stamp, Step, digest,
};
pub use project::{apply, check_decide, check_interrupt, check_submit, controls, offered};
pub use replica::{Checkpoint, Delivery, Replica, ResyncReason, Sync};
pub use zrig_proto as proto;
