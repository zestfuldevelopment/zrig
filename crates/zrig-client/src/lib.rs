//! Client side of the local transport, and the wire format both sides share.
//!
//! Only [`connect`] does I/O. See `docs/design/host.md`.

pub mod auth;
pub mod connect;
pub mod frame;
