//! Runs the provider's process for a host.

use std::fmt;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::thread::JoinHandle;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
#[cfg(unix)]
use tokio::process::Child;
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until, timeout};
use zrig_core::{Call, Session, Signal, Start, Task};
use zrig_proto::{RunEnd, RunMode};
use zrig_provider::{
    ApprovalPosture, CapabilityRecord, Exit, Input, LaunchSpec, OpenSession, Provider, RunId,
};
use zrig_store::Disk;

use crate::find::Folders;
use crate::host::{self, Host, HostError};
#[cfg(unix)]
use crate::left::{EVERY, Mark, Whole};
use crate::listen::is_inside;
use crate::logic;
use crate::program::{Exactly, Program};
use crate::run::{Act, Bridge, Limits, Run, Seen};
use crate::serve::{Inputs, Server};

/// How long to wait for the rest of the output once the process has exited. A
/// process that it started can still hold the pipe open.
const LAST_OUTPUT: Duration = Duration::from_secs(1);

/// What is closing down when its provider has exited may take this long.
#[cfg(windows)]
const GRACE: Duration = Duration::from_secs(1);

/// How much longer than a provider may take to exit, a stop waits for its thread.
/// On Unix, ending what a provider has started can take eight seconds of this.
const STOP_MARGIN: Duration = Duration::from_secs(12);

/// The provider's exit code, the names of what was ended outside its session, and an
/// error if something may still be running.
type Finished = (Option<i32>, Option<Vec<String>>, Result<(), Vec<String>>);

/// Windows has no looks, see [`Provided::look`].
#[cfg(windows)]
const EVERY: Duration = Duration::from_secs(1);

const READ: usize = 16 * 1024;

/// How to run a provider.
pub struct Setup<P, F> {
    pub provider: P,
    /// Makes the bridge of each run, from what the provider says about itself.
    pub bridge: F,
    pub open: OpenSession,
    /// What people see as the provider's name.
    pub label: String,
    /// Where the provider works, as people read it: every view gets it. The provider gets
    /// `open.cwd`.
    pub directory: Option<String>,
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
    /// What every run begins with.
    start: Start,
    orders: mpsc::UnboundedSender<Order>,
    thread: Option<JoinHandle<()>>,
    done: Option<oneshot::Receiver<()>>,
    latest: Shared,
    /// How long a stop waits for the provider's thread.
    patience: Duration,
}

/// How the last run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Over {
    pub run: u64,
    pub reason: RunEnd,
    pub exit_code: Option<i64>,
    /// Why, as far as the host knows. If it does not, [`Run::warning`], which may still be
    /// about something else.
    pub said: Option<String>,
    /// Something that the provider had started may still be running.
    pub left: bool,
    /// What the session says of that, with the names that the host has.
    pub left_words: Option<String>,
    /// What this host found as the provider's program when it started the run. Another
    /// process may look in other folders.
    pub program: Option<PathBuf>,
}

/// What the provider's thread and those who ask for runs both know.
#[derive(Default)]
struct Latest {
    /// Set once the host has been told of the end, until another run is asked for.
    over: Option<Over>,
    /// The program that the next run was agreed to with. Any will do if there is none.
    agreed: Option<Exactly>,
    /// Of the run that is live or that ended last.
    program: Option<PathBuf>,
    /// [`Run::warning`] of the run that ends now.
    warning: Option<String>,
    /// [`Over::left`] of that run.
    left: bool,
    left_words: Option<String>,
}

type Shared = Arc<Mutex<Latest>>;

/// Nothing is ever left half done in there, not even by a panic.
fn latest(shared: &Shared) -> MutexGuard<'_, Latest> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Asks a host for another run. It doesn't keep the host going.
#[derive(Clone)]
pub struct Runs {
    inputs: Inputs<logic::Run>,
    start: Start,
    latest: Shared,
}

impl fmt::Debug for Runs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runs").finish_non_exhaustive()
    }
}

impl Runs {
    /// Nothing happens if a run is live or if the host has stopped.
    fn start(&self) {
        let start = logic::Run::Start(self.start.clone());
        self.inputs.send(host::Input::Provider(start));
    }

    /// How the last run ended. `None` while one is live or about to start.
    pub fn over(&self) -> Option<Over> {
        latest(&self.latest).over.clone()
    }

    /// Asks for the run that somebody agreed to after `run` had ended, with exactly this
    /// program. False if that is not how things are any more: another run has been asked
    /// for since. If the program is another one by then, the run ends without a start.
    pub fn start_after(&self, run: u64, program: Exactly) -> bool {
        let mut latest = latest(&self.latest);
        if latest.over.take_if(|over| over.run == run).is_none() {
            return false;
        }
        latest.agreed = Some(program);
        // Under the lock, so that nobody else asks in between. The host has the end of the
        // last run already.
        self.start();
        true
    }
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
        Self::start_agreed(host, directory, loopback, setup, None).await
    }

    /// Like [`Hosted::start`]. The first run starts only with the program that was
    /// `agreed` to, if one is named.
    pub async fn start_agreed<D, P, B, F>(
        host: Host<Session, D>,
        directory: &Path,
        loopback: bool,
        setup: Setup<P, F>,
        agreed: Option<Exactly>,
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
        let latest = Arc::new(Mutex::new(Latest {
            agreed,
            ..Latest::default()
        }));
        let reports = Reports {
            inputs: server.inputs(),
            latest: Arc::clone(&latest),
        };
        let start = Start {
            label: setup.label.clone(),
            directory: setup.directory.clone(),
            mode: mode(setup.open.approvals),
            continues: setup.open.resume.is_some(),
        };
        // Whoever can write in one of these can pass for the person (RIG-AUTH-003).
        let own = [directory.canonicalize()?, server.shown().to_path_buf()];
        let exit = Duration::from_millis(setup.limits.exit);
        let patience = exit + LAST_OUTPUT + STOP_MARGIN;
        let (finished, done) = oneshot::channel();
        let thread = std::thread::Builder::new()
            .name("zrig-provider".into())
            .spawn(move || {
                runtime.block_on(provide(setup, received, reports, &own));
                // On Windows, a read that a child of the provider holds up may still be
                // going on. Dropping the runtime would wait for it.
                runtime.shutdown_background();
                let _ = finished.send(());
            })?;
        let hosted = Self {
            server,
            start,
            orders,
            thread: Some(thread),
            done: Some(done),
            latest,
            patience,
        };
        hosted.start_run();
        Ok(hosted)
    }

    /// Asks for a run. Nothing happens if one is live.
    pub fn start_run(&self) {
        self.runs().start();
    }

    /// For whoever asks for a run later, from any thread.
    pub fn runs(&self) -> Runs {
        Runs {
            inputs: self.server.inputs(),
            start: self.start.clone(),
            latest: Arc::clone(&self.latest),
        }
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

/// Tells the host what a run does, and everybody else when it has ended.
struct Reports {
    inputs: Inputs<logic::Run>,
    latest: Shared,
}

impl Reports {
    /// Returns whether the host is still there.
    fn send(&self, run: u64, signal: Signal) -> bool {
        let over = match &signal {
            Signal::Ended {
                reason,
                exit_code,
                detail,
            } => Some((reason.clone(), *exit_code, detail.clone())),
            _ => None,
        };
        let input = host::Input::Provider(logic::Run::Signal { run, signal });
        let host_goes_on = self.inputs.send(input);
        // After the host has it: whoever sees this may ask for the next run at once.
        if let Some((reason, exit_code, detail)) = over {
            let mut latest = latest(&self.latest);
            latest.over = Some(Over {
                run,
                reason,
                exit_code,
                said: detail.or_else(|| latest.warning.take()),
                left: latest.left,
                left_words: latest.left_words.take(),
                program: latest.program.clone(),
            });
        }
        host_goes_on
    }
}

/// One run after another, until the host stops.
async fn provide<P, B, F>(
    mut setup: Setup<P, F>,
    mut orders: mpsc::UnboundedReceiver<Order>,
    reports: Reports,
    own: &[PathBuf],
) where
    P: Provider,
    B: Bridge,
    F: FnMut(RunId, &CapabilityRecord) -> B,
{
    while let Some(Order::Task(task)) = orders.recv().await {
        // Any other task is for a run that has ended, which settled it.
        let Task::StartRun { run, .. } = task else {
            continue;
        };
        // Out here, so that it is still known after a panic.
        let mut stopping = false;
        let host_goes_on = {
            let run = provide_run(&mut setup, run, &mut orders, &reports, &mut stopping, own);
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
            reports.send(run, signal)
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
    reports: &Reports,
    stopping: &mut bool,
    own: &[PathBuf],
) -> bool
where
    P: Provider,
    B: Bridge,
    F: FnMut(RunId, &CapabilityRecord) -> B,
{
    let report = |signal| reports.send(number, signal);
    let agreed = {
        let mut latest = latest(&reports.latest);
        latest.over = None;
        latest.warning = None;
        latest.left_words = None;
        latest.left = false;
        latest.agreed.take()
    };
    let mut found = None;
    let launched = launch(&setup.provider, &setup.open, agreed, own, &mut found);
    latest(&reports.latest).program = found;
    let (mut child, program) = match launched {
        Ok(launched) => launched,
        Err(detail) => {
            return report(Signal::Ended {
                reason: RunEnd::NotStarted,
                exit_code: None,
                detail: Some(detail),
            });
        }
    };
    // Until somebody has looked.
    latest(&reports.latest).left = true;
    let (stdin, mut stdout) = child.pipes();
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
    let mut exited = false;
    // When to stop waiting for the other one of its exit and the end of its output.
    let mut give_up: Option<Instant> = None;
    // When to look next at what hangs on the provider. There is a reason to while a turn
    // runs, while something does, and when a command starts or ends.
    let mut in_turn = false;
    let mut look_at: Option<Instant> = None;
    loop {
        while let Some(act) = run.next_act() {
            match act {
                Act::Write(bytes) => drop(to_write.send(Some(bytes))),
                Act::CloseInput => {
                    // It may exit right away, and its children then have other parents.
                    child.look();
                    drop(to_write.send(None));
                }
                // Only a provider with a callback gets here, and none is started.
                Act::Reply { .. } => {}
                Act::Kill => child.kill(),
                Act::Report(signal) => {
                    match signal {
                        Signal::Ended { .. } => {
                            latest(&reports.latest).warning = run.warning().map(Into::into);
                        }
                        Signal::TurnStarted { .. } => {
                            in_turn = true;
                            look_at = Some(Instant::now());
                        }
                        Signal::TurnEnded { .. } => in_turn = false,
                        Signal::ItemStarted { .. } | Signal::ItemEnded { .. } => {
                            look_at = Some(Instant::now());
                        }
                        _ => {}
                    }
                    if !report(signal) {
                        // The host has stopped, so nobody can steer it any more.
                        child.kill();
                        return false;
                    }
                }
            }
        }
        if run.has_ended() {
            return true;
        }
        if look_at.is_some_and(|at| at <= Instant::now()) {
            let is_under = child.look();
            look_at = (in_turn || is_under).then(|| Instant::now() + EVERY);
        }
        if exited && !reading {
            // Nothing that it leaves behind goes on.
            let (code, apart, left) = child.finish().await;
            #[cfg(unix)]
            let left = left.and_then(|()| {
                let sign = run.session().and_then(|it| setup.provider.sign(it));
                let is_there = sign.is_some_and(|sign| crate::left::is_left(&sign));
                if is_there { Err(Vec::new()) } else { Ok(()) }
            });
            latest(&reports.latest).left = left.is_err();
            if let Some(names) = apart {
                run.has_ended_apart(&names);
            }
            if let Err(names) = left {
                let words = run.leaves_something(&names);
                latest(&reports.latest).left_words = Some(words);
            }
            run.seen(now(), Seen::Input(Input::Exited(Exit { code })));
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
                    child.look();
                    run.stop(now());
                }
                None => {
                    // The host is gone without a word, and nobody can steer it.
                    child.kill();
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
            () = child.exited(), if !exited => {
                exited = true;
                give_up = Some(Instant::now() + LAST_OUTPUT);
            }
            () = sleep_until(wake.unwrap_or(began)), if wake.is_some() => run.tick(now()),
            // The look itself is above.
            () = sleep_until(look_at.unwrap_or(began)), if look_at.is_some() => {}
            () = sleep_until(give_up.unwrap_or(began)), if give_up.is_some() => {
                give_up = None;
                reading = false;
                if !exited {
                    child.kill();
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

/// The modes that this host starts, with what people see of them. One without a name is
/// refused (RIG-AUTH-003). There is no arm for the rest, so that a new posture does not
/// compile here before somebody has decided about it.
fn mode(approvals: ApprovalPosture) -> Option<RunMode> {
    match approvals {
        ApprovalPosture::AskFirst => Some(RunMode::Edits),
        ApprovalPosture::AskToEdit => Some(RunMode::ReadsAndEdits),
        // The user's own configuration decides, and the host does not read it.
        ApprovalPosture::ProviderDefault => None,
    }
}

fn task_run(task: &Task) -> u64 {
    match task {
        Task::StartRun { run, .. }
        | Task::Dispatch { run, .. }
        | Task::Decline { run, .. }
        | Task::Withdraw { run, .. } => *run,
    }
}

/// Notes in `found` which program it is. It is not started if somebody `agreed` to another.
fn launch(
    provider: &impl Provider,
    open: &OpenSession,
    agreed: Option<Exactly>,
    own: &[PathBuf],
    found: &mut Option<PathBuf>,
) -> Result<(Provided, Program), String> {
    // Whatever the adapter says: no view could show what the provider may do unasked.
    if mode(open.approvals).is_none() {
        return Err(
            "Nothing was started: zrig does not know this session's mode as a safe one. The \
             provider could act in it without asking you."
                .into(),
        );
    }
    // An adapter that does not know a posture may treat it like the user's own configuration,
    // and that can let anything run unasked.
    if !provider.can_run(open.approvals) {
        return Err(
            "Nothing was started: zrig can't keep to this session's mode with this provider on \
             this computer."
                .into(),
        );
    }
    if provider.needs_callback() {
        return Err("This host cannot run a provider that calls back yet.".into());
    }
    #[cfg_attr(windows, expect(unused_mut))]
    let Some(mut spec) = provider.launch(open, None) else {
        return Err("This host can only run a provider that has a process.".into());
    };
    if let Some(own) = own.iter().find(|own| is_inside(own, &spec.cwd)) {
        return Err(format!(
            "Nothing was started: zrig keeps files of its own inside this project, in {}. A \
             command of the provider could write there and pass for you. Use a folder that \
             has only the project in it.",
            own.display()
        ));
    }
    let folders = Folders::from_env(&spec.cwd);
    let program = folders.find(&spec.program);
    let program = program.map_err(|error| format!("Cannot start the provider. {error}"))?;
    *found = Some(program.clone());
    let noted = Program::note(&program);
    if agreed.is_some_and(|agreed| !noted.is(&agreed)) {
        return Err(format!(
            "{} is not the program that was there when somebody agreed to start it. It may \
             have been updated in between, so nothing was started.",
            program.display()
        ));
    }
    #[cfg(unix)]
    let spawned = Mark::new().and_then(|mark| {
        let (name, value) = mark.variable();
        spec.args.splice(..0, provider.hand_on(name, value));
        spawn(&program, &spec, &folders, mark)
    });
    #[cfg(windows)]
    let spawned = spawn(&program, &spec, &folders);
    match spawned {
        Ok(child) => Ok((child, noted)),
        Err(error) => Err(format!("Cannot start {}: {error}", program.display())),
    }
}

/// The provider's `PATH` has absolute folders only. It may be a script whose interpreter
/// is looked up there.
fn spawn(
    program: &Path,
    spec: &LaunchSpec,
    folders: &Folders,
    #[cfg(unix)] mark: Mark,
) -> io::Result<Provided> {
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
    // Without it, a command script looks in the working directory before `PATH`.
    #[cfg(windows)]
    command.env("NoDefaultCurrentDirectoryInExePath", "1");
    #[cfg(unix)]
    return Provided::start(command, mark);
    #[cfg(windows)]
    Provided::start(command)
}

/// The provider's process, and with it what it starts. All of it is stopped when nobody
/// drives it any more.
struct Provided {
    #[cfg(unix)]
    process: Child,
    /// Comes when any child of this process has ended.
    #[cfg(unix)]
    ended: tokio::signal::unix::Signal,
    /// The provider with everything that it starts. Gone once all of that was ended.
    #[cfg(unix)]
    whole: Option<Whole>,
    /// It has exited, and nobody has killed it.
    #[cfg(unix)]
    by_itself: bool,
    /// The provider's job object, with the provider's own process in it.
    #[cfg(windows)]
    job: Box<dyn process_wrap::tokio::ChildWrapper>,
}

#[cfg(unix)]
impl Provided {
    fn start(mut command: Command, mark: Mark) -> io::Result<Self> {
        use process_wrap::tokio::{CommandWrap, ProcessSession};
        // Before the start, so that no end is missed.
        let ended = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::child())?;
        let (name, value) = mark.variable();
        command.env(name, value);
        // Its own session, and with it its own group, so that its children can be found and
        // stopped with it, and so that Ctrl-C in the host's terminal does not reach it.
        let mut command = CommandWrap::from(command);
        let child = command.wrap(ProcessSession).spawn()?.into_inner();
        let child: Box<dyn std::any::Any> = child;
        let process = *child.downcast::<Child>().expect("only one thing wraps it");
        let mut provided = Self {
            process,
            ended,
            whole: None,
            by_itself: false,
        };
        provided.whole = provided.id().map(|id| mark.started(id));
        Ok(provided)
    }

    fn pipes(&mut self) -> (ChildStdin, ChildStdout) {
        let pipes = (self.process.stdin.take(), self.process.stdout.take());
        (pipes.0.expect("it is piped"), pipes.1.expect("it is piped"))
    }

    /// Waits until the provider itself has exited. Its exit status is not collected yet:
    /// until then nobody else can get its ID, which is the ID of its group too. So
    /// [`Self::finish`] reaches the right processes.
    async fn exited(&mut self) {
        use rustix::process::{WaitId, WaitIdOptions, waitid};
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        while let Some(id) = self.id() {
            // It is a child of this process, so an error can only mean that it is gone.
            match waitid(WaitId::Pid(id), options) {
                Ok(None) => {}
                Ok(Some(status)) => {
                    self.by_itself = status.exited();
                    return;
                }
                Err(_) => return,
            }
            self.ended.recv().await;
        }
    }

    /// Looks at what hangs on the provider. True if another look is soon due.
    fn look(&mut self) -> bool {
        self.whole.as_mut().is_some_and(Whole::look)
    }

    /// Stops what the provider has left behind once it has exited, and only then collects
    /// its exit status. Returns its code, if it has one, the names of what it has ended
    /// outside the provider's session, and what of the rest may still be running.
    async fn finish(&mut self) -> Finished {
        if !self.by_itself {
            self.kill();
        }
        // It has exited, so nothing waits for this thread but the end of the run.
        let whole = self.whole.take();
        let ended = whole.map(|mut it| it.end_all(self.by_itself));
        let (apart, left) = ended.map_or((None, Ok(())), |it| (it.apart, it.left));
        // Its own group, also if nobody could look.
        self.kill();
        let status = self.process.wait().await.ok();
        (status.and_then(|status| status.code()), apart, left)
    }

    /// Does nothing once the exit status was collected.
    fn kill(&mut self) {
        // While it still runs, its children have it as their parent.
        self.look();
        if let Some(group) = self.id() {
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        let _ = self.process.start_kill();
    }

    /// Its ID, and its group's. There is one only until its exit status was collected, so
    /// it is still this process.
    fn id(&self) -> Option<rustix::process::Pid> {
        let id = i32::try_from(self.process.id()?).ok()?;
        rustix::process::Pid::from_raw(id)
    }
}

#[cfg(windows)]
impl Provided {
    /// The process starts paused and runs once it is in the job, so everything that it
    /// starts is in there too. Windows ends the job when its handle closes, also if this
    /// process crashes.
    fn start(command: Command) -> io::Result<Self> {
        use process_wrap::tokio::{CommandWrap, JobObject, KillOnDrop};
        let mut command = CommandWrap::from(command);
        let job = command.wrap(KillOnDrop).wrap(JobObject).spawn()?;
        Ok(Self { job })
    }

    fn pipes(&mut self) -> (ChildStdin, ChildStdout) {
        let pipes = (self.job.stdin().take(), self.job.stdout().take());
        (pipes.0.expect("it is piped"), pipes.1.expect("it is piped"))
    }

    /// Waits until the provider itself has exited. The job's own `wait` would also wait
    /// for everything that the provider has started.
    async fn exited(&mut self) {
        // The status is kept, and `finish` gets it again.
        let _ = self.job.inner_mut().wait().await;
    }

    /// The job holds all that the provider starts, so there is nothing to look for.
    fn look(&mut self) -> bool {
        false
    }

    /// Stops what the provider has left behind once it has exited. Returns its exit code,
    /// and whether the rest was ended too. Windows does not say what that was.
    async fn finish(&mut self) -> Finished {
        // What is closing down gets a moment. This ends once nothing is left in the job.
        let _ = timeout(GRACE, self.job.wait()).await;
        let is_all = self.job.start_kill().map_err(|_| Vec::new());
        let status = self.job.inner_mut().wait().await.ok();
        (status.and_then(|status| status.code()), None, is_all)
    }

    fn kill(&mut self) {
        let _ = self.job.start_kill();
    }
}

impl Drop for Provided {
    fn drop(&mut self) {
        self.kill();
        #[cfg(unix)]
        if let Some(mut whole) = self.whole.take() {
            // Nobody is left to hear of it.
            let _ = whole.end_all(false);
        }
    }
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
