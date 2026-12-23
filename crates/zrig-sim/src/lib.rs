//! Deterministic fault injection for a zrig session.
//!
//! One seed decides everything: scheduling, IDs, provider behaviour, what the
//! clients do and which faults occur. See `docs/design/fault-model.md`.

pub mod check;
pub mod dir;
pub mod disk;
pub mod fact;
pub mod host;
pub mod ports;
pub mod replica;
pub mod rng;
pub mod session;
pub mod standin;
pub mod sweep;
pub mod world;
