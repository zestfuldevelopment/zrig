//! Drives the unmodified `claude` binary as a subprocess (RIG-PRV-001).
//!
//! This is a ZH-M0 prototype. See `docs/providers/claude-code.md` for what was
//! observed, what the vendor documents and what is unknown.

pub mod approval;
pub mod capability;
pub mod event;
pub mod framing;
pub mod http;
pub mod launch;
pub mod session;
pub mod signin;
