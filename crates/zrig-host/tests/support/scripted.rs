//! The scripted provider as a real process. The program that starts the host is also
//! the provider: it starts a copy of itself that calls [`play`].
#![allow(dead_code)]

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use zrig_provider::*;
use zrig_provider_fake::OnInterrupt;
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{About, Act, Ask, AskItem, Plan, Process, Step};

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

/// Plays `plan` on standard input and output until the process has to exit, and returns
/// its exit code. `record` gets a line for the start, for every operation that arrives
/// and for every command that takes effect. It is the provider's own count of them.
pub fn play(plan: Plan, record: Option<PathBuf>) -> io::Result<i32> {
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
        let wait = Duration::from_micros(wait.unwrap_or(3_600_000_000));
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
