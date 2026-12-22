//! Deterministic session logic: no I/O, clock, threads or randomness.
//!
//! - [`apply`] folds one event into the canonical [`State`](zrig_proto::State).
//! - [`controls`] says what an actor can do in a state, and why not.
//! - [`Replica`] is a client's copy of a session. It orders, deduplicates and
//!   checks what the host sends.
//!
//! PROVISIONAL until docs/design/session-protocol.md is reviewed. The host's
//! command state machine follows in a later change.

mod project;
mod replica;

pub use project::{apply, check_decide, check_interrupt, check_submit, controls};
pub use replica::{Checkpoint, Delivery, Replica, ResyncReason, Sync};
pub use zrig_proto as proto;
