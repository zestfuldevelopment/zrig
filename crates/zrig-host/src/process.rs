//! Runs the provider's process for a host.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::pin::pin;
use std::process::{ExitStatus, Stdio};
use std::task::Poll;
use std::thread::JoinHandle;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until, timeout};
use zrig_core::{Call, Session, Signal, Task};
use zrig_proto::RunEnd;
use zrig_provider::{CapabilityRecord, Exit, Input, LaunchSpec, OpenSession, Provider, RunId};
use zrig_store::Disk;

use crate::find::Folders;
use crate::host::{self, Host, HostError};
use crate::logic;
use crate::program::Program;
use crate::run::{Act, Bridge, Limits, Run, Seen};
use crate::serve::{Inputs, Server};

/// How long to wait for the rest of the output once the process has exited. A
/// process that it started can still hold the pipe open.
const LAST_OUTPUT: Duration = Duration::from_secs(1);

/// How much longer than a provider may take to exit, a stop waits for its thread.
const STOP_MARGIN: Duration = Duration::from_secs(5);

const READ: usize = 16 * 1024;

/// How to run a provider.
pub struct Setup<P, F> {
    pub provider: P,
    /// Makes the bridge of each run, from what the provider says about itself.
    pub bridge: F,
    pub open: OpenSession,
    /// What people see as the provider's name.
    pub label: String,
    pub limits: Limits,
}

enum Order {
    Task(Task),
    Stop,
}

/// A running host with a provider.
///
/// The provider has a thread of its own, which waits when the host has too much to
/// do. The provider's output pipe then fills up and slows the provider down. The
/// host never waits for the provider.
pub struct Hosted {
    server: Server<logic::Run>,
    label: String,
    orders: mpsc::UnboundedSender<Order>,
    thread: Option<JoinHandle<()>>,
    done: Option<oneshot::Receiver<()>>,
    /// How long a stop waits for the provider's thread.
    patience: Duration,
}

impl Hosted {
    /// Starts the host as [`Server::start`] does, and asks for a run.
    pub async fn start<D, P, B, F>(
        host: Host<Session, D>,
        directory: &Path,
        loopback: bool,
        setup: Setup<P, F>,
    ) -> io::Result<Self>
    where
        D: Disk + Send + 'static,
        P: Provider + Send + 'static,
        B: Bridge,
        F: FnMut(RunId, &CapabilityRecord) -> B + Send + 'static,
    {
        let (orders, received) = mpsc::unbounded_channel();
        let tasks = orders.clone();
        let server = Server::start(host, directory, loopback, move |task| {
            // Fails only once the provider's thread has stopped.
            let _ = tasks.send(Order::Task(task));
        })
        .await?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let inputs = server.inputs();
        let label = setup.label.clone();
        let exit = Duration::from_millis(setup.limits.exit);
        let patience = exit + LAST_OUTPUT + STOP_MARGIN;
        let (finished, done) = oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("zrig-provider".into())
            .spawn(move || {
                runtime.block_on(provide(setup, received, inputs));
                // On Windows, a read that a child of the provider holds up may still be
                // going on. Dropping the runtime would wait for it.
                runtime.shutdown_background();
                let _ = finished.send(());
            })?;
        let hosted = Self {
            server,
            label,
            orders,
            thread: Some(thread),
            done: Some(done),
            patience,
        };
        hosted.start_run();
        Ok(hosted)
    }

    /// Asks for a run. Nothing happens if one is live.
    pub fn start_run(&self) {
        let label = self.label.clone();
        let start = logic::Run::Start { label };
        self.server.inputs().send(host::Input::Provider(start));
    }

    /// The host, for its port and for admissions and revocations.
    pub fn server(&self) -> &Server<logic::Run> {
        &self.server
    }

    /// Waits until the host fails. The process must then exit.
    pub async fn failed(&mut self) -> HostError {
        self.server.failed().await
    }

    /// Stops the provider, records how it ended, and then stops the host.
    ///
    /// An adapter that is stuck does not hold this up for more than a few seconds. Its
    /// thread then ends with this process, and so does the provider's input. The next
    /// start of the host records that the run was lost.
    pub async fn stop(mut self) -> Result<(), HostError> {
        let _ = self.orders.send(Order::Stop);
        let mut finished = true;
        if let Some(done) = self.done.take() {
            finished = timeout(self.patience, done).await.is_ok();
        }
        if let Some(thread) = self.thread.take_if(|_| finished) {
            // It has nothing left to do.
            let _ = thread.join();
        }
        self.server.stop().await
    }
}

/// One run after another, until the host stops.
async fn provide<P, B, F>(
    mut setup: Setup<P, F>,
    mut orders: mpsc::UnboundedReceiver<Order>,
    inputs: Inputs<logic::Run>,
) where
    P: Provider,
    B: Bridge,
    F: FnMut(RunId, &CapabilityRecord) -> B,
{
    while let Some(Order::Task(task)) = orders.recv().await {
        // Any other task is for a run that has ended, which settled it.
        let Task::StartRun { run } = task else {
            continue;
        };
        // Out here, so that it is still known after a panic.
        let mut stopping = false;
        let host_goes_on = {
            let run = provide_run(&mut setup, run, &mut orders, &inputs, &mut stopping);
            let mut provided = pin!(run);
            // A bug in an adapter must not leave a run that never ends.
            std::future::poll_fn(|cx| {
                let polled = catch_unwind(AssertUnwindSafe(|| provided.as_mut().poll(cx)));
                polled.map_or(Poll::Ready(None), |polled| polled.map(Some))
            })
            .await
        };
        // The process has been stopped by now.
        let host_goes_on = host_goes_on.unwrap_or_else(|| {
            let signal = Signal::Ended {
                reason: RunEnd::Lost,
                exit_code: None,
                detail: Some("zrig had an internal error, so the provider was stopped.".into()),
            };
            inputs.send(host::Input::Provider(logic::Run::Signal { run, signal }))
        });
        if stopping || !host_goes_on {
            return;
        }
    }
}

/// Returns whether the host is still there. `stopping` is set once it wants to stop.
async fn provide_run<P, B, F>(
    setup: &mut Setup<P, F>,
    number: u64,
    orders: &mut mpsc::UnboundedReceiver<Order>,
    inputs: &Inputs<logic::Run>,
    stopping: &mut bool,
) -> bool
where
    P: Provider,
    B: Bridge,
    F: FnMut(RunId, &CapabilityRecord) -> B,
{
    let report = |signal| {
        let run = number;
        inputs.send(host::Input::Provider(logic::Run::Signal { run, signal }))
    };
    let (mut child, program) = match launch(&setup.provider, &setup.open) {
        Ok((child, program)) => (Provided(child), program),
        Err(detail) => {
            return report(Signal::Ended {
                reason: RunEnd::NotStarted,
                exit_code: None,
                detail: Some(detail),
            });
        }
    };
    let stdin = child.0.stdin.take().expect("it is piped");
    let mut stdout = child.0.stdout.take().expect("it is piped");
    let (to_write, writes) = mpsc::unbounded_channel();
    let (tell, mut written) = mpsc::unbounded_channel();
    tokio::spawn(write(stdin, writes, tell));

    let began = Instant::now();
    let now = || u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
    let connection = setup.provider.connect(RunId(number), &setup.open);
    let bridge = (setup.bridge)(RunId(number), &setup.provider.capabilities());
    let mut run = Run::start(connection, bridge, setup.limits, now());
    let mut buffer = vec![0; READ];
    let mut reading = true;
    let mut exit: Option<Exit> = None;
    // When to stop waiting for the other one of its exit and the end of its output.
    let mut give_up: Option<Instant> = None;
    loop {
        while let Some(act) = run.next_act() {
            match act {
                Act::Write(bytes) => drop(to_write.send(Some(bytes))),
                Act::CloseInput => drop(to_write.send(None)),
                // Only a provider with a callback gets here, and none is started.
                Act::Reply { .. } => {}
                Act::Kill => kill(&mut child.0),
                Act::Report(signal) => {
                    if !report(signal) {
                        // The host has stopped, so nobody can steer it any more.
                        kill(&mut child.0);
                        return false;
                    }
                }
            }
        }
        if run.has_ended() {
            return true;
        }
        if let Some(exit) = exit.filter(|_| !reading) {
            run.seen(now(), Seen::Input(Input::Exited(exit)));
            continue;
        }
        let wake = run.wake().map(|at| began + Duration::from_millis(at));
        tokio::select! {
            order = orders.recv() => match order {
                Some(Order::Task(task)) => {
                    if task_run(&task) == number {
                        if lets_go_on(&task) && program.has_changed() {
                            run.program_changed(now());
                        }
                        run.task(now(), task);
                    }
                }
                Some(Order::Stop) => {
                    *stopping = true;
                    run.stop(now());
                }
                None => {
                    // The host is gone without a word, and nobody can steer it.
                    kill(&mut child.0);
                    return false;
                }
            },
            Some(done) = written.recv() => {
                run.seen(now(), if done { Seen::Written } else { Seen::WriteFailed });
            }
            read = stdout.read(&mut buffer), if reading => match read {
                Ok(0) | Err(_) => {
                    reading = false;
                    give_up = Some(Instant::now() + Duration::from_millis(setup.limits.exit));
                }
                Ok(read) => {
                    // This can open the session, and then the message goes out.
                    if run.is_holding() && program.has_changed() {
                        run.program_changed(now());
                    }
                    let bytes = buffer[..read].to_vec();
                    run.seen(now(), Seen::Input(Input::Stdout(bytes)));
                }
            },
            status = child.0.wait(), if exit.is_none() => {
                exit = Some(Exit { code: status.ok().and_then(|status: ExitStatus| status.code()) });
                give_up = Some(Instant::now() + LAST_OUTPUT);
            }
            () = sleep_until(wake.unwrap_or(began)), if wake.is_some() => run.tick(now()),
            () = sleep_until(give_up.unwrap_or(began)), if give_up.is_some() => {
                give_up = None;
                reading = false;
                if exit.is_none() {
                    kill(&mut child.0);
                }
            }
        }
    }
}

/// Whether the provider can act on this. An answer counts, and a request can stay open
/// for hours. An interrupt does not, and the session has ended the turn's requests by
/// then.
fn lets_go_on(task: &Task) -> bool {
    matches!(
        task,
        Task::Dispatch {
            call: Call::Submit { .. } | Call::Answer { .. },
            ..
        }
    )
}

fn task_run(task: &Task) -> u64 {
    match task {
        Task::StartRun { run }
        | Task::Dispatch { run, .. }
        | Task::Decline { run, .. }
        | Task::Withdraw { run, .. } => *run,
    }
}

fn launch(provider: &impl Provider, open: &OpenSession) -> Result<(Child, Program), String> {
    if provider.needs_callback() {
        return Err("This host cannot run a provider that calls back yet.".into());
    }
    let Some(spec) = provider.launch(open, None) else {
        return Err("This host can only run a provider that has a process.".into());
    };
    let folders = Folders::from_env(&spec.cwd);
    let found = folders.find(&spec.program);
    let program = found.map_err(|error| format!("Cannot start the provider. {error}"))?;
    let noted = Program::note(&program);
    match spawn(&program, &spec, &folders) {
        Ok(child) => Ok((child, noted)),
        Err(error) => Err(format!("Cannot start {}: {error}", program.display())),
    }
}

/// The provider's `PATH` has absolute folders only. It may be a script whose interpreter
/// is looked up there.
fn spawn(program: &Path, spec: &LaunchSpec, folders: &Folders) -> io::Result<Child> {
    let mut command = Command::new(program);
    let passed = spec.pass_env.iter().filter_map(|name| {
        let is_path = name == "PATH" || cfg!(windows) && name.eq_ignore_ascii_case("PATH");
        let value = if is_path {
            folders.path()
        } else {
            std::env::var_os(name)
        };
        Some((name, value?))
    });
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(passed)
        .envs(spec.set_env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // Its own group, so that its children can be stopped with it, and so that
    // Ctrl-C in the host's terminal does not reach it.
    #[cfg(unix)]
    command.process_group(0);
    // Without it, a command script looks in the working directory before `PATH`.
    #[cfg(windows)]
    command.env("NoDefaultCurrentDirectoryInExePath", "1");
    command.spawn()
}

/// Stops the process when nobody drives it any more.
struct Provided(Child);

impl Drop for Provided {
    fn drop(&mut self) {
        kill(&mut self.0);
    }
}

/// Does nothing once its exit was seen. On Windows, processes that it started go on.
fn kill(child: &mut Child) {
    #[cfg(unix)]
    if let Some(group) = child
        .id()
        .and_then(|id| rustix::process::Pid::from_raw(i32::try_from(id).ok()?))
    {
        // There is an ID only until its exit was seen, so it is still this process.
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
    }
    let _ = child.start_kill();
}

/// Writes in order. `None` closes the input.
async fn write(
    mut stdin: ChildStdin,
    mut writes: mpsc::UnboundedReceiver<Option<Vec<u8>>>,
    tell: mpsc::UnboundedSender<bool>,
) {
    while let Some(Some(bytes)) = writes.recv().await {
        let done = async {
            stdin.write_all(&bytes).await?;
            stdin.flush().await
        };
        let done = done.await.is_ok();
        if tell.send(done).is_err() || !done {
            return;
        }
    }
}
