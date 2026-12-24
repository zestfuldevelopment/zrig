//! A host for demonstrations. It is the real one, with the real session logic. The
//! provider follows a script and runs nothing.
//!
//! The provider is a process of its own. The program that starts the host is also the
//! provider: it starts a copy of itself, and [`play_if_asked`] makes that copy play.

use std::ffi::OsString;
use std::fmt;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use zrig_bridge::Bridge;
use zrig_client::auth::Key;
use zrig_core::Session;
use zrig_proto::{ActorId, CommandKind, SessionId};
use zrig_provider::*;
use zrig_provider_fake::OnInterrupt;
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{About, Act, Ask, AskItem, Plan, Process, Step, Told};
use zrig_store::{FsDisk, StoreError};

use crate::host::{self, Host, HostError, Ids};
use crate::process::{Hosted, Setup};
use crate::{listen, run};

const PROVIDER: &str = "--play-the-provider";

/// What the phone may do.
pub const PHONE_CAN: [CommandKind; 3] = [
    CommandKind::Submit,
    CommandKind::Decide,
    CommandKind::Interrupt,
];

/// What a phone needs to connect to `127.0.0.1`. It has the key, so only the user may
/// read it.
#[derive(Debug, Serialize)]
pub struct Phone {
    pub port: Option<u16>,
    pub device_id: ActorId,
    pub key: Key,
    pub session: SessionId,
}

#[derive(Debug)]
pub enum Error {
    /// A host runs in this directory already.
    InUse,
    Other(Box<dyn std::error::Error + Send + Sync>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse => f.write_str("a host runs in this directory already"),
            Self::Other(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl<E: Into<Box<dyn std::error::Error + Send + Sync>>> From<E> for Failure {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

/// Anything that can go wrong. [`Error`] is an error itself, so `?` cannot make one from
/// every other error.
struct Failure(Box<dyn std::error::Error + Send + Sync>);

/// Call this first in `main`. In a process that was started as the provider, it plays
/// and exits. In any other, it does nothing.
pub fn play_if_asked() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|first| first != PROVIDER) {
        return;
    }
    let record = args.next().map(PathBuf::from);
    let pace = args.next().and_then(|pace| pace.to_str()?.parse().ok());
    let plan = plan(Duration::from_millis(pace.unwrap_or(1000)));
    std::process::exit(play(plan, record).unwrap_or(1));
}

/// Serves the session in `directory` until Ctrl-C or SIGTERM, and starts one if there is
/// none. `ready` runs once clients can attach. The script waits for `pace` before each
/// step. What the provider counts goes to `<directory>.provider.txt`.
pub fn serve(directory: &Path, pace: Duration, ready: impl FnOnce(&Phone)) -> Result<(), Error> {
    serve_until(directory, pace, std::future::pending::<()>(), ready)
}

/// Like [`serve`], and stops in the same way once `stop` is done. Its result does not
/// matter, so the receiver of a channel stops the host also when its sender is dropped.
pub fn serve_until(
    directory: &Path,
    pace: Duration,
    stop: impl Future,
    ready: impl FnOnce(&Phone),
) -> Result<(), Error> {
    let disk = match FsDisk::open(directory) {
        Ok(disk) => disk,
        Err(StoreError::InUse(_)) => return Err(Error::InUse),
        Err(error) => return Err(Error::Other(error.into())),
    };
    serve_from(disk, directory, pace, stop, ready).map_err(|Failure(error)| Error::Other(error))
}

fn serve_from(
    disk: FsDisk,
    directory: &Path,
    pace: Duration,
    stop: impl Future,
    ready: impl FnOnce(&Phone),
) -> Result<(), Failure> {
    let now = u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    let ids = Ids::new(|| {
        let random = listen::random().expect("the system has random numbers");
        random.0[..16].try_into().expect("16 bytes")
    });
    let mut host: Host<Session, _> = Host::open(disk, ids, host::Limits::default(), now)?;
    let phone = ActorId::new("phone")?;
    let known = host.keys().get(&phone).copied();
    let key = match known {
        Some(key) => key,
        None => {
            let key = Key(listen::random()?);
            let admit = host::Input::Admit {
                actor: phone.clone(),
                label: "Phone".into(),
                can: PHONE_CAN.to_vec(),
                key: Some(key),
            };
            host.input(now, admit)?;
            host.commit()?;
            key
        }
    };
    let session = host.session().clone();
    let directory = std::path::absolute(directory)?;
    let record = directory.with_added_extension("provider.txt");
    let pace = pace.as_millis().to_string();
    let setup = Setup {
        provider: Scripted {
            program: std::env::current_exe()?,
            args: vec![PROVIDER.into(), record.into(), pace.into()],
            env: vec![],
            confirms: true,
        },
        bridge: Bridge::new,
        open: OpenSession {
            cwd: std::env::current_dir()?,
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        },
        label: "Scripted provider".into(),
        limits: run::Limits::default(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let failed: Option<HostError> = runtime.block_on(async {
        // Before anyone can know of this host, so that a stop is never missed.
        let signal = asked_to_stop()?;
        let mut hosted = Hosted::start(host, &directory, true, setup).await?;
        ready(&Phone {
            port: hosted.server().port(),
            device_id: phone,
            key,
            session,
        });
        tokio::select! {
            failed = hosted.failed() => return Ok::<_, Failure>(Some(failed)),
            () = signal => {}
            _ = stop => {}
        }
        hosted.stop().await?;
        Ok(None)
    })?;
    match failed {
        Some(failed) => Err(failed.into()),
        None => Ok(()),
    }
}

/// Listens from now on.
#[cfg(unix)]
fn asked_to_stop() -> io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

#[cfg(windows)]
fn asked_to_stop() -> io::Result<impl Future<Output = ()>> {
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        interrupt.recv().await;
    })
}

/// The adapter of the scripted provider, for a process that is `program`.
pub struct Scripted {
    pub program: PathBuf,
    /// What makes `program` call [`play`].
    pub args: Vec<OsString>,
    pub env: Vec<(String, String)>,
    /// Whether the process confirms what it gets. Its plan has to say the same.
    pub confirms: bool,
}

impl Scripted {
    fn adapter(&self) -> Fake {
        Fake {
            confirms: self.confirms,
            can_interrupt: true,
            can_resume: true,
        }
    }
}

impl Provider for Scripted {
    fn capabilities(&self) -> CapabilityRecord {
        self.adapter().capabilities()
    }
    fn launch(&self, open: &OpenSession, callback: Option<&Callback>) -> Option<LaunchSpec> {
        let mut spec = self.adapter().launch(open, callback)?;
        spec.program = self.program.clone().into();
        spec.args.splice(0..0, self.args.iter().cloned());
        // Windows starts nothing without it.
        spec.pass_env.push("SystemRoot".into());
        spec.set_env.extend(self.env.iter().cloned());
        Some(spec)
    }
    fn connect(&self, run: RunId, open: &OpenSession) -> Box<dyn Connection> {
        self.adapter().connect(run, open)
    }
}

/// Every message gets the same turn: some text, a command that takes a while with more
/// text meanwhile, and a command that needs an approval. Nothing is really run.
pub fn plan(pace: Duration) -> Plan {
    let pace = u64::try_from(pace.as_micros()).unwrap_or(u64::MAX);
    let step = |delay, act| Step { delay, act };
    let text = |text: &str| Act::Text(text.into());
    Plan {
        session: Some("scripted".into()),
        sandbox: Sandbox::Active,
        approver: Approver::User,
        confirms: true,
        on_interrupt: OnInterrupt::Ack {
            after: 50_000,
            late: 0,
        },
        start_after: 10_000,
        exit_after: 0,
        resumes_instead: None,
        blank_receipt: None,
        turns: vec![vec![
            step(pace, text("I'll run the tests first.")),
            step(
                pace,
                Act::Run {
                    command: "make test".into(),
                    takes: 4 * pace,
                },
            ),
            step(pace, text("The tests are running.")),
            step(pace, text("Half of them are done.")),
            step(pace, text("The last ones are running.")),
            step(
                2 * pace,
                Act::Ask(Ask {
                    about: About::Command,
                    command: "make install".into(),
                    expands: Some(false),
                    item: AskItem::Open,
                    during: vec![],
                    outlives: None,
                    again: None,
                }),
            ),
            step(pace, text("That was the last step.")),
        ]],
    }
}

/// How often a provider that is told what to do looks whether it was.
const ASK_AGAIN: Duration = Duration::from_millis(10);

/// Plays `plan` on standard input and output until the process has to exit, and returns
/// its exit code. `record` gets a line for the start, for every operation that arrives
/// and for every command that takes effect. It is the provider's own count of them.
pub fn play(plan: Plan, record: Option<PathBuf>) -> io::Result<i32> {
    play_told(plan, record, None)
}

/// The same for a provider that somebody tells what to do while it runs. `told` is asked
/// again and again, and returns each thing once.
pub fn play_told(
    plan: Plan,
    record: Option<PathBuf>,
    mut told: Option<&mut dyn FnMut() -> Option<Told>>,
) -> io::Result<i32> {
    let mut record = match record {
        Some(path) => Some(OpenOptions::new().create(true).append(true).open(path)?),
        None => None,
    };
    let mut note = |text: String| match &mut record {
        // One write, so that a line is there completely or not at all.
        Some(file) => file.write_all(format!("{text}\n").as_bytes()),
        None => Ok(()),
    };
    note("started".into())?;
    let mut args = std::env::args_os();
    let resume = args.find(|arg| arg == "--resume").and(args.next());
    let spec = LaunchSpec {
        program: "scripted".into(),
        args: resume
            .into_iter()
            .flat_map(|session| ["--resume".into(), session])
            .collect(),
        cwd: ".".into(),
        pass_env: vec![],
        set_env: vec![],
    };
    let (tell, input) = channel();
    // It ends with the process.
    std::thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut buffer = [0; 4096];
        while let Ok(read) = stdin.read(&mut buffer) {
            if tell.send(buffer[..read].to_vec()).is_err() || read == 0 {
                return;
            }
        }
    });
    let began = Instant::now();
    let now = || u64::try_from(began.elapsed().as_micros()).unwrap_or(u64::MAX);
    let mut process = Process::launch(plan, &spec, 0);
    let (mut received, mut effects) = (0, 0);
    let mut open = true;
    loop {
        while let Some(what) = told.as_mut().and_then(|told| told()) {
            process.tell(now(), what);
        }
        let output = process.read(now());
        for id in &process.received()[received..] {
            note(format!("received {id}"))?;
        }
        for command in &process.effects()[effects..] {
            note(format!("ran {command}"))?;
        }
        (received, effects) = (process.received().len(), process.effects().len());
        let mut stdout = io::stdout().lock();
        stdout.write_all(&output)?;
        stdout.flush()?;
        drop(stdout);
        if let Some(exit) = process.exit() {
            return Ok(exit.code.unwrap_or(1));
        }
        let wait = process.next_wake().map(|at| at.saturating_sub(now()));
        let mut wait = Duration::from_micros(wait.unwrap_or(3_600_000_000));
        if told.is_some() {
            wait = wait.min(ASK_AGAIN);
        }
        if !open {
            std::thread::sleep(wait);
            continue;
        }
        match input.recv_timeout(wait) {
            Ok(bytes) if !bytes.is_empty() => process.write(now(), &bytes),
            Err(RecvTimeoutError::Timeout) => {}
            Ok(_) | Err(RecvTimeoutError::Disconnected) => {
                open = false;
                process.close_input(now());
            }
        }
    }
}
