//! Deterministic session logic: no I/O, clock, threads or randomness.
//!
//! - [`apply`] folds one event into the canonical [`State`](zrig_proto::State).
//! - [`controls`] says what an actor can do in a state, and why not.
//! - [`Session`] is the host's side. It says what follows from a command or from what
//!   the provider reports.
//! - [`Replica`] is a client's copy of a session. It orders, deduplicates and
//!   checks what the host sends.
//!
//! docs/design/session-protocol.md is the contract behind all of it.

mod digest;
mod outbox;
mod project;
mod replica;
mod session;

pub use digest::digest;
pub use outbox::Settled;
pub use project::{
    Sum, TotalUsage, apply, check_decide, check_fence, check_interrupt, check_submit, controls,
    is_understood, offered, tools_may_run, total_usage,
};
pub use replica::{Checkpoint, Delivery, Replica, ResyncReason, Sync};
pub use session::{Asked, Call, Input, Name, Reply, Session, Signal, Start, Step, Task};
pub use zrig_proto as proto;
