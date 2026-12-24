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
//! - After [`Output::CloseInput`] the adapter writes nothing to the provider's input
//!   and starts nothing. On a side channel it may still answer, and allows nothing.
//! - The side channel is lost once [`Input::SideClosed`] has come, or once the
//!   adapter has sent [`Output::CloseSide`]. From then on the adapter writes
//!   nothing there, reads nothing from it and takes no more answers that would go
//!   there, and it closes every open request that could only be answered there.
//!   Unless the input is already closed, it also withdraws the capabilities that
//!   needed the channel and says so, and if the provider cannot safely run without
//!   it, asks for [`Output::Kill`]. After [`Output::CloseInput`] the provider is on
//!   its way out and its program goes first: the host's limit for the exit bounds
//!   what else could take that program's place.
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
use std::time::Duration;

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
}

/// How to start the provider process. The host performs the launch.
#[derive(Clone, PartialEq, Eq)]
pub struct LaunchSpec {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    /// Variables to copy from the host environment. Pass only these and
    /// `set_env`.
    pub pass_env: Vec<String>,
    /// Variables to set. Put secrets such as those of [`SideChannel::set_env`]
    /// here, never in `args`, which other users of the machine can read.
    pub set_env: Vec<(String, String)>,
}

/// Shows the names of `set_env` and no value.
impl std::fmt::Debug for LaunchSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchSpec")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("cwd", &self.cwd)
            .field("pass_env", &self.pass_env)
            .field("set_env", &names(&self.set_env))
            .finish()
    }
}

fn names(variables: &[(String, String)]) -> Vec<&str> {
    variables.iter().map(|(name, _)| name.as_str()).collect()
}

/// A second pair of byte streams for one run, for a provider that asks over one.
/// The provider starts this program, which connects it to the host. The host
/// decides what the program is, carries the bytes both ways as
/// [`Input::Side`] and [`Output::WriteSide`], and lets nobody else connect.
///
/// The provider speaks JSON-RPC 2.0 on it, one message to a line, as MCP does.
/// So the program can refuse what is open and what comes later once it has lost
/// the host, and stays alive to do it.
#[derive(Clone, PartialEq, Eq)]
pub struct SideChannel {
    /// By its whole path, so that neither `PATH` nor a project's folder chooses
    /// it.
    pub program: OsString,
    /// Nothing secret, since other users of the machine can read arguments.
    pub args: Vec<OsString>,
    /// What the program needs in its environment, which may be secret. It goes
    /// into [`LaunchSpec::set_env`].
    pub set_env: Vec<(String, String)>,
}

/// Shows the names of `set_env` and no value.
impl std::fmt::Debug for SideChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SideChannel")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("set_env", &names(&self.set_env))
            .finish()
    }
}

/// One provider and transport.
pub trait Provider {
    /// What this adapter supports, before a process has reported its version.
    fn capabilities(&self) -> CapabilityRecord;

    /// Whether the host must serve a [`SideChannel`] for each run.
    fn needs_side_channel(&self) -> bool {
        false
    }

    /// Starting and resuming may need different arguments, so the request is
    /// part of the launch. `side` is present when `needs_side_channel` is true.
    /// `None` means there is no process to start, and the host connects the byte
    /// stream some other way.
    fn launch(&self, open: &OpenSession, side: Option<&SideChannel>) -> Option<LaunchSpec>;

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
///
/// An adapter that has no receipt says [`Body::OpSent`], and for an answer
/// [`RequestClose::AfterAnswer`], along with the bytes it wants written. Both are
/// true only once everything written before them has left the host. The host
/// reports them then, and neither of them if a write fails.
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
    /// Write these bytes to the [`SideChannel`], after all earlier ones, and
    /// flush.
    WriteSide(Vec<u8>),
    /// Close the side channel for good. [`Input::SideClosed`] follows, unless the
    /// process exits first: then only [`Input::Exited`] comes.
    CloseSide,
    /// Send [`Input::Wake`] with this number, once, after this long. An adapter has
    /// no clock. Nothing takes this back: an adapter that has nothing left to do
    /// for a number does nothing with it.
    WakeAfter {
        number: u64,
        after: Duration,
    },
    /// End the provider's process at once, with what it started as far as the host
    /// reaches that, without waiting for anything to finish. The host writes nothing
    /// more to it, and [`Input::Exited`] follows. A command that the provider was
    /// running may go on.
    Kill,
    Event(Event),
}

/// What reached the host from the provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// Any slice of standard output or the stream. Boundaries carry no meaning.
    Stdout(Vec<u8>),
    /// Any slice of the [`SideChannel`]. Boundaries carry no meaning.
    Side(Vec<u8>),
    /// The side channel is closed, at either end or because a write to it failed,
    /// or nothing has connected to it within the host's limit. At most once, and it
    /// never opens again in this run.
    ///
    /// A provider that ends closes it too, and often a moment before its exit can
    /// be seen. So a host first waits briefly for the exit, and if there is one
    /// sends [`Input::Exited`] alone.
    SideClosed,
    /// The time asked for with [`Output::WakeAfter`] is over. The host first hands
    /// over everything it had read from the provider by then, so that what is
    /// already there is not taken for missing. It does not come after
    /// [`Input::Exited`].
    Wake(u64),
    /// The process has exited, or the stream has closed, and its output has been
    /// read to the end. Nothing from the side channel follows.
    Exited(Exit),
}
