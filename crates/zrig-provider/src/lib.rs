//! The interface between the session host and a coding-agent provider.
//!
//! An adapter is a state machine with no I/O, threads, async runtime or clock.
//! The host launches the process, moves bytes and owns timeouts. The adapter
//! turns bytes into typed [`Event`]s and operations into bytes. A simulator can
//! therefore drive any adapter deterministically.
//!
//! One [`Connection`] is one run, usually one provider process. Anything the
//! provider numbers itself is only meaningful inside its run. The host has its
//! own session ID and maps it to the provider's, if there is one, for each run.
//!
//! Rules every adapter follows, checked by [`Checker`]:
//!
//! - An operation ends as exactly one of [`Body::OpAcknowledged`],
//!   [`Body::OpSent`], [`Body::OpRejected`] and [`Body::OpUnresolved`]. Use
//!   `OpSent` when the provider gives no confirmation, never a guess. The last
//!   one means the run ended first or the reply was unusable. Never resend such
//!   an operation automatically.
//! - An approval shows everything the provider said the operation will do. An
//!   adapter refuses a request it cannot show in full, and one whose operation
//!   changed after it was shown is replaced or refused. What the provider leaves
//!   out, such as the working directory, is `None`. An adapter never guesses it,
//!   and a view shows it as unknown.
//! - Once the item or turn a request belongs to has ended, the adapter takes no
//!   more answers for it, even if the provider has not closed it yet.
//! - After [`Output::CloseInput`] the adapter writes nothing and starts nothing.
//! - An operation that needs an unsupported capability is rejected.
//! - [`Connection::capabilities`] is settled at [`Body::SessionReady`]. A later
//!   change is announced with [`Body::CapabilitiesChanged`].
//! - A turn, item or request that opens also closes, exactly once. When the run
//!   ends, whatever is still open closes as lost, unresolved or run-ended.
//! - Events describe this run only. History that a provider replays on resume is
//!   not emitted, because the host already has it in its own log.
//! - An adapter that can resume sends [`Body::Resumable`] as soon as there is
//!   something to continue. [`Body::RunEnded`] never comes if the host dies first.
//! - An approval that gives no more access says how the adapter knows, and the
//!   [`Basis`] fits the sandbox that was last reported. A question grants
//!   nothing, so it has no such field.
//! - When the sandbox or the [`Approver`] changes, the adapter ends the run or
//!   sends [`Body::LimitsChanged`] and at once closes or replaces every open
//!   approval.
//! - An item may outlive its turn. Interrupting a turn does not prove that its
//!   tools stopped.
//! - [`Operation::Withdraw`] ends a request without a decision. The adapter knows
//!   what its provider needs, such as a "cancelled" reply. When a provider also
//!   needs that for open requests on interrupt, the adapter sends it, and a later
//!   `Withdraw` for the same request sends nothing.
//! - A choice the interface cannot describe exactly is not offered. It is
//!   reported as [`Body::Unrecognized`].
//! - A closed request says only whether an answer had been sent. It is not
//!   evidence that the provider acted on the answer.
//! - [`Operation::Submit`] is valid as soon as the connection has started. Some
//!   providers say nothing until they get input, so a host must not wait for
//!   [`Body::SessionReady`] first, unless [`Connection::opening`] says that it is on
//!   its way. An adapter that is not ready holds the input.
//! - On [`Operation::Shutdown`] the adapter withdraws every open request before
//!   it closes the provider's input. Closing the input alone may leave a request
//!   that can still be allowed. It takes no answers after that.
//! - Input the adapter does not understand becomes [`Body::Unrecognized`] or
//!   [`Body::Malformed`]. It is never dropped silently.
//! - [`Body::RunEnded`] is the last event, except that a later operation is
//!   rejected. An interrupt may end the run.
//!
//! Sign-in is separate from the connection. The interface reports whether the
//! user is signed in, and never starts a login or carries a provider credential.

mod capability;
mod check;
mod event;
mod framing;

pub use capability::{
    Capability, CapabilityRecord, Entry, Evidence, Limit, Observation, Probed, Stability, Support,
    current_host,
};
pub use check::{Checker, Violation};
pub use event::*;
pub use framing::{Frame, LineFramer};

use std::ffi::OsString;
use std::path::PathBuf;

/// What the host asks for when it opens a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSession {
    /// The real folder, with no link in it. Whoever starts the session resolves
    /// it once and keeps it, also for a resume. An adapter never calls an edit
    /// within the limits while this path leads to any other folder than itself.
    pub cwd: PathBuf,
    /// Continue this provider session instead of starting a new one. An adapter
    /// that cannot do so closes the run. It never starts a new session instead.
    pub resume: Option<ProviderSessionId>,
    pub approvals: ApprovalPosture,
    /// The user has agreed that this directory's own hooks and settings may run.
    /// When false, an adapter whose provider would run them anyway must prevent
    /// that at launch.
    pub trusted_workspace: bool,
}

/// How much the provider should ask before acting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalPosture {
    /// Leave the user's own provider configuration in charge. That may allow
    /// everything without asking, so a host should not default to this.
    ProviderDefault,
    /// Ask before anything the provider does not consider known-safe.
    AskFirst,
    /// Ask before every edit. Commands run without asking, in a sandbox that cannot write and
    /// has no network. So the provider can read by itself, also outside the workspace. Every
    /// request for more than that is refused.
    AskToEdit,
}

/// How to start the provider process. The host performs the launch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    /// Variables to copy from the host environment. Pass only these and
    /// `set_env`.
    pub pass_env: Vec<String>,
    /// Variables to set. Put secrets such as [`Callback::token`] here, never in
    /// `args`, which other users of the machine can read.
    pub set_env: Vec<(String, String)>,
}

/// An HTTP endpoint the host serves for one run, for providers that ask
/// questions by calling back. It listens on loopback only and must refuse any
/// request without the token, because every local process can reach it.
#[derive(Clone, PartialEq, Eq)]
pub struct Callback {
    pub url: String,
    /// Expected as `Authorization: Bearer <token>`. New for each run.
    pub token: String,
}

impl std::fmt::Debug for Callback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Callback")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

/// One provider and transport.
pub trait Provider {
    /// What this adapter supports, before a process has reported its version.
    fn capabilities(&self) -> CapabilityRecord;

    /// Whether this adapter keeps what the posture promises, on this host. A host starts
    /// nothing with one that the adapter does not name here, because an adapter may treat a
    /// posture that it does not know like the user's own configuration.
    fn can_run(&self, approvals: ApprovalPosture) -> bool {
        approvals == ApprovalPosture::AskFirst
    }

    /// Whether the host must serve a [`Callback`] for each run.
    fn needs_callback(&self) -> bool {
        false
    }

    /// Starting and resuming may need different arguments, so the request is
    /// part of the launch. `callback` is present when `needs_callback` is true.
    /// `None` means there is no process to start, and the host connects the byte
    /// stream some other way.
    fn launch(&self, open: &OpenSession, callback: Option<&Callback>) -> Option<LaunchSpec>;

    /// Arguments, before all others, that make the provider give this variable to every
    /// command it runs, also if the person's settings give commands fewer. None are needed
    /// if it always does. The host finds by it what the provider has left behind. Other
    /// users of the machine can read it.
    fn hand_on(&self, _name: &str, _value: &str) -> Vec<OsString> {
        Vec::new()
    }

    /// A variable that the provider itself gives to every command of this session, whatever
    /// the settings say. The host only looks for it: another program can have the same
    /// session open, so nothing is ended for having it.
    fn sign(&self, _session: &ProviderSessionId) -> Option<(String, String)> {
        None
    }

    /// A command that reports the sign-in state, for providers whose connection
    /// does not. It must not start a login.
    fn sign_in_check(&self) -> Option<LaunchSpec> {
        None
    }

    /// Reads the result of `sign_in_check`.
    fn sign_in_state(&self, _exit: Exit, _stdout: &[u8]) -> SignIn {
        SignIn::Unknown
    }

    /// `run` must be unique for the life of the host session. Adapters build
    /// request IDs from it, so a decision for a dead run cannot match a request
    /// from a live one.
    fn connect(&self, run: RunId, open: &OpenSession) -> Box<dyn Connection>;
}

/// The protocol state of one run.
pub trait Connection {
    fn run(&self) -> RunId;

    /// The record for the provider version that answered, once known.
    fn capabilities(&self) -> &CapabilityRecord;

    /// Call once, after the process has started or the stream is connected.
    fn start(&mut self, out: &mut Vec<Output>);

    /// Whether the provider still owes an answer before the session is open. The
    /// host asks once, after [`start`](Self::start). True until
    /// [`Body::SessionReady`], and false once the adapter gives up or the run ends.
    /// Always false for a provider that says nothing before its first message, since
    /// waiting for it would never end.
    ///
    /// Until then the adapter holds messages. Anything else it hands on or rejects at
    /// once, because the host waits for news about that from the start.
    fn opening(&self) -> bool;

    /// `op` is chosen by the host and must be unique within the run.
    fn operate(&mut self, op: OpId, operation: Operation, out: &mut Vec<Output>);

    fn receive(&mut self, input: Input, out: &mut Vec<Output>);
}

/// What the host does or publishes, in order.
#[allow(
    clippy::large_enum_variant,
    reason = "outputs are few and short-lived, and a box would burden every adapter"
)]
#[derive(Clone, Debug, PartialEq)]
pub enum Output {
    /// Write these bytes to the provider's standard input or stream, and flush.
    Write(Vec<u8>),
    /// Close the provider's input. The provider should then exit.
    CloseInput,
    /// Answer the held callback request.
    CallbackReply {
        id: u64,
        reply: CallbackReply,
    },
    Event(Event),
}

/// What the host sends back for one callback request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallbackReply {
    /// Status 200 with this JSON.
    Json(Vec<u8>),
    /// Status 202 with no body. The message was taken and needs no answer.
    Accepted,
    /// Status 400 with no body. Nothing was done.
    Refused,
}

/// What reached the host from the provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Any slice of standard output or the stream. Boundaries carry no meaning.
    Stdout(Vec<u8>),
    /// The body of a request to the [`Callback`]. The host holds it open until
    /// the matching [`Output::CallbackReply`]. `id` is unique within the run.
    Callback { id: u64, body: Vec<u8> },
    /// The process has exited, or the stream has closed, and its output has been
    /// read to the end.
    Exited(Exit),
}
