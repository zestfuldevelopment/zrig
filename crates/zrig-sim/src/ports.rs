//! The boundary between a host and the world it runs in.
//!
//! A host is a single-threaded state machine. Everything it does to the
//! outside goes through [`Ports`], so the simulator can fail or kill it at any
//! of those calls. After a kill every call is ignored and the host is dropped.

use crate::disk::IoError;
use crate::fact::{Entry, Fact, Op, Outcome};
use zrig_provider_fake::{Call, Emitted, Micros};

pub type Conn = u64;
pub type Device = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToHost {
    /// Send everything after `seq`. `id` is the event the client has there.
    Resume {
        seq: u64,
        id: u64,
    },
    Command {
        cmd: u64,
        op: Op,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToClient {
    Event {
        seq: u64,
        id: u64,
        fact: Fact,
    },
    Result {
        cmd: u64,
        outcome: Outcome,
    },
    /// The cursor is not in this log. Drop everything and start again.
    Reset,
}

pub trait Ports {
    fn now(&self) -> Micros;
    fn random(&mut self) -> u64;
    fn log_read(&mut self) -> Vec<u8>;
    fn log_write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), IoError>;
    fn log_truncate(&mut self, len: usize) -> Result<(), IoError>;
    fn log_sync(&mut self) -> Result<(), IoError>;
    /// False while the client is not reading and its buffer is full. The host
    /// gets `writable` later.
    fn can_send(&self, conn: Conn) -> bool;
    fn send(&mut self, conn: Conn, message: ToClient);
    fn close(&mut self, conn: Conn);
    fn start_run(&mut self, run: u64);
    fn dispatch(&mut self, run: u64, call: Call);
}

/// The host has to stop. The process exits and may be restarted.
#[derive(Debug, PartialEq, Eq)]
pub struct Fatal;

impl From<IoError> for Fatal {
    fn from(_: IoError) -> Self {
        Fatal
    }
}

pub type Step = Result<(), Fatal>;

/// A host under test.
pub trait Host: Sized {
    type Config: Clone;
    fn open(config: &Self::Config, ports: &mut dyn Ports) -> Result<Self, Fatal>;
    /// `device` is the authenticated actor for everything on `conn`.
    fn connect(&mut self, ports: &mut dyn Ports, conn: Conn, device: Device) -> Step;
    fn message(&mut self, ports: &mut dyn Ports, conn: Conn, message: ToHost) -> Step;
    fn writable(&mut self, ports: &mut dyn Ports, conn: Conn) -> Step;
    fn closed(&mut self, conn: Conn);
    fn provider(&mut self, ports: &mut dyn Ports, run: u64, emitted: Emitted) -> Step;
    /// Called regularly. A host that batches syncs finishes them here.
    fn tick(&mut self, ports: &mut dyn Ports) -> Step;
    /// Translate a log image for the checker.
    fn decode(image: &[u8]) -> Vec<Entry>;
}

/// Request and item numbers are local to a provider run. This makes them
/// unique within the session.
pub fn global(run: u64, local: u64) -> u64 {
    run << 32 | local
}

pub fn split(global: u64) -> (u64, u64) {
    (global >> 32, global & 0xFFFF_FFFF)
}
