//! The interface between the session host and a coding-agent provider.
//!
//! An adapter is a state machine with no I/O, threads, async runtime or clock.
//! The host launches the process, moves bytes and owns timeouts. The adapter
//! turns bytes into typed [`Event`]s and operations into bytes. A simulator can
//! therefore drive any adapter deterministically.
//!
//! One [`Connection`] is one provider process, called a run. Anything the
//! provider numbers itself is only meaningful inside its run.
//!
//! Rules every adapter follows, checked by [`Checker`]:
//!
//! - An operation gets at most one of [`Body::OpAcknowledged`],
//!   [`Body::OpRejected`] and [`Body::OpUnresolved`]. The last one is emitted
//!   when the run ends before the provider replied. Never resend such an
//!   operation automatically.
//! - A turn, item or request that opens also closes, exactly once. When the run
//!   ends, whatever is still open closes as lost, unresolved or run-ended.
//! - An item may outlive its turn. Interrupting a turn does not prove that its
//!   tools stopped.
//! - A closed request says only whether an answer had been sent. It is not
//!   evidence that the provider acted on the answer.
//! - Input the adapter does not understand becomes [`Body::Unrecognized`] or
//!   [`Body::Malformed`]. It is never dropped silently.
//! - [`Body::RunEnded`] is the last event.

mod capability;
mod check;
mod event;
mod framing;

pub use capability::{Capability, CapabilityRecord, Entry, Evidence, Stability, Support};
pub use check::{Checker, Violation};
pub use event::*;
pub use framing::{Frame, LineFramer};

use std::ffi::OsString;
use std::path::PathBuf;

/// What the host asks for when it opens a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSession {
    pub cwd: PathBuf,
    /// Continue this provider session instead of starting a new one.
    pub resume: Option<ProviderSessionId>,
    pub approvals: ApprovalPosture,
}

/// How much the provider should ask before acting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalPosture {
    /// Leave the user's own provider configuration in charge.
    ProviderDefault,
    /// Ask before anything the provider does not consider known-safe.
    AskFirst,
}

/// How to start the provider process. The host performs the launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    /// Variables to copy from the host environment. Pass nothing else.
    pub pass_env: Vec<String>,
}

/// One provider and transport.
pub trait Provider {
    /// What this adapter supports, before a process has reported its version.
    fn capabilities(&self) -> CapabilityRecord;

    /// Starting and resuming may need different arguments, so the request is
    /// part of the launch.
    fn launch(&self, open: &OpenSession) -> LaunchSpec;

    /// `run` must be unique for the life of the host session. Adapters build
    /// request IDs from it, so a decision for a dead run cannot match a request
    /// from a live one.
    fn connect(&self, run: RunId, open: &OpenSession) -> Box<dyn Connection>;
}

/// The protocol state of one provider process.
pub trait Connection {
    fn run(&self) -> RunId;

    /// The record for the provider version that answered, once known.
    fn capabilities(&self) -> &CapabilityRecord;

    /// Call once, after the process has started.
    fn start(&mut self, out: &mut Vec<Output>);

    /// `op` is chosen by the host and must be unique within the run.
    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>);

    fn receive(&mut self, input: Input, out: &mut Vec<Output>);
}

/// What the host does or publishes, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    /// Write these bytes to the provider's standard input and flush.
    Write(Vec<u8>),
    /// Close the provider's standard input. The provider should then exit.
    CloseInput,
    Event(Event),
}

/// What reached the host from the provider process.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Any slice of standard output. Boundaries carry no meaning.
    Stdout(Vec<u8>),
    /// The process has exited and its output has been read to the end.
    Exited(Exit),
}
