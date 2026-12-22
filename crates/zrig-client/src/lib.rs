//! Client side of the local transport, and the wire format both sides share.
//!
//! Nothing here does I/O. See `docs/design/host.md`.

pub mod auth;
pub mod frame;
