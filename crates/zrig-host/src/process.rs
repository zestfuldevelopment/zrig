//! Runs provider processes for a host.

use std::io;
use std::process::Stdio;
use std::sync::mpsc as std_mpsc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until, timeout};
use zrig_core::{Signal, Task};
use zrig_proto::RunEnd;
use zrig_provider::{Exit, Input, LaunchSpec, OpenSession, Provider, RunId};

use crate::host;
use crate::logic;
use crate::run::{Act, Bridge, Patience, Run, Seen};
use crate::serve::Inputs;

/// How long to wait for the end of the output once the process has exited. A
/// process that it started may still hold the pipe open.
const LAST_OUTPUT: Duration = Duration::from_secs(1);

const READ: usize = 16 * 1024;

enum Order {
    Task(Task),
    Stop,
}

/// Starts a provider process for each [`Task::StartRun`], and hands it the tasks
/// of its run.
///
/// Each run has a thread of its own. It waits when the host has too much to do,
/// and then the provider's output pipe fills up and slows the provider down. The
/// host never waits for a run.
pub struct Runs<P, F> {
    provider: P,
    bridge: F,
    open: OpenSession,
    patience: Patience,
    inputs: std_mpsc::Receiver<Inputs<logic::Run>>,
    live: Option<Live>,
}

struct Live {
    run: u64,
    orders: mpsc::UnboundedSender<Order>,
    thread: std::thread::JoinHandle<()>,
}
