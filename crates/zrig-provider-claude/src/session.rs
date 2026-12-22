//! One `claude -p` process and its permission server.

use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::approval::{ApprovalEvent, Broker, CloseReason, Decision, NotPending, SERVER_NAME};
use crate::event::{self, Event};
use crate::framing::{Frame, LineFramer};
use crate::http;
use crate::launch::LaunchOptions;

const STDERR_TAIL_BYTES: usize = 8 * 1024;
const POLL: Duration = Duration::from_millis(20);
/// How long to wait for buffered output once the process has exited. A
/// descendant can hold the pipe open for longer.
const DRAIN: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq)]
pub enum SessionEvent {
    Provider(Event),
    Approval(ApprovalEvent),
    /// The process has gone. Nothing more follows.
    Exited {
        code: Option<i32>,
        /// Output ended in the middle of a line.
        truncated: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interrupt {
    /// SIGINT. Documented. The turn ends and then the process exits, so the
    /// session continues with `resume`. Unix only.
    Signal,
    /// An `interrupt` control request on stdin. The process stays alive.
    /// The wire format is **undocumented** and may change without notice.
    ControlMessage,
}

pub struct Session {
    child: Arc<Mutex<Child>>,
    stdin: Option<ChildStdin>,
    broker: Broker,
    events: Receiver<SessionEvent>,
    stderr: Arc<Mutex<Vec<u8>>>,
    interrupts: u64,
    _server: http::Server,
    _config: PrivateDir,
}

impl Session {
    pub fn start(options: &LaunchOptions) -> io::Result<Self> {
        let (sender, events) = mpsc::channel();
        let approvals = sender.clone();
        let broker = Broker::new(options.approval_timeout, move |event| {
            let _ = approvals.send(SessionEvent::Approval(event));
        });
        let token = random_hex()?;
        let handler = broker.clone();
        let server = http::Server::start(token.clone(), Arc::new(move |m| handler.handle(m)))?;

        let config = PrivateDir::create()?;
        let config_path = config.write(
            "mcp.json",
            &json!({"mcpServers": {SERVER_NAME: {
                "type": "http",
                "url": format!("http://{}/mcp", server.address()),
                // In a file, not an argument, which other users can list.
                "headers": {"Authorization": format!("Bearer {token}")},
                // Without this the CLI abandons the call after 60 seconds.
                "timeout": u64::try_from(options.approval_timeout.as_millis())
                    .unwrap_or(u64::MAX)
                    .saturating_add(60_000),
            }}})
            .to_string(),
        )?;
        let args = options
            .arguments(&config_path)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

        let mut child = Command::new(&options.program)
            .args(args)
            .current_dir(&options.cwd)
            .env_clear()
            .envs(&options.env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr_pipe = child.stderr.take().expect("stderr is piped");
        let child = Arc::new(Mutex::new(child));

        let stderr = Arc::new(Mutex::new(Vec::new()));
        keep_tail(stderr_pipe, stderr.clone());
        let (drained, on_drained) = mpsc::channel();
        read_events(stdout, sender.clone(), drained);
        watch_exit(child.clone(), broker.clone(), sender, on_drained);

        Ok(Self {
            child,
            stdin,
            broker,
            events,
            stderr,
            interrupts: 0,
            _server: server,
            _config: config,
        })
    }

    pub fn next_event(&self, timeout: Duration) -> Result<SessionEvent, RecvTimeoutError> {
        self.events.recv_timeout(timeout)
    }

    pub fn send_user(&mut self, text: &str) -> io::Result<()> {
        self.write_line(&json!({
            "type": "user",
            "message": {"role": "user", "content": text},
            "parent_tool_use_id": null,
        }))
    }

    pub fn respond(&self, tool_use_id: &str, decision: Decision) -> Result<(), NotPending> {
        self.broker.respond(tool_use_id, decision)
    }

    pub fn answer_questions(
        &self,
        tool_use_id: &str,
        answers: &[(&str, &[&str])],
    ) -> Result<(), NotPending> {
        self.broker.answer_questions(tool_use_id, answers)
    }

    /// Requests an interrupt. This does not mean the turn has stopped: watch
    /// for a turn end with [`event::Outcome::Interrupted`] (RIG-CMD-003).
    /// Pending permission requests are cancelled.
    pub fn interrupt(&mut self, how: Interrupt) -> io::Result<()> {
        match how {
            Interrupt::Signal => self.signal()?,
            Interrupt::ControlMessage => {
                self.interrupts += 1;
                let id = format!("zrig-interrupt-{}", self.interrupts);
                self.write_line(&json!({
                    "type": "control_request",
                    "request_id": id,
                    "request": {"subtype": "interrupt"},
                }))?;
            }
        }
        self.broker.cancel_all(CloseReason::Interrupted);
        Ok(())
    }

    /// Denies pending requests, then ends input and waits. Closing input alone
    /// is not enough: the CLI keeps a pending request alive and would still run
    /// the tool if it were allowed later. Kills the process after `grace`.
    pub fn close(mut self, grace: Duration) -> io::Result<ExitStatus> {
        self.broker.end();
        self.stdin = None;
        let deadline = Instant::now() + grace;
        loop {
            let mut child = lock(&self.child);
            if let Some(status) = child.try_wait()? {
                return Ok(status);
            }
            if Instant::now() >= deadline {
                child.kill()?;
                return child.wait();
            }
            drop(child);
            thread::sleep(POLL);
        }
    }

    /// The end of the CLI's stderr. It may hold private paths or content.
    pub fn stderr_tail(&self) -> String {
        String::from_utf8_lossy(&lock(&self.stderr)).into_owned()
    }

    fn write_line(&mut self, value: &serde_json::Value) -> io::Result<()> {
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "input is closed"))?;
        let mut line = value.to_string();
        line.push('\n');
        stdin.write_all(line.as_bytes())?;
        stdin.flush()
    }

    #[cfg(unix)]
    fn signal(&mut self) -> io::Result<()> {
        use rustix::process::{Pid, Signal, kill_process};
        let mut child = lock(&self.child);
        // While unreaped and locked, the process ID cannot be reused.
        if child.try_wait()?.is_none() {
            kill_process(Pid::from_child(&child), Signal::INT)?;
        }
        Ok(())
    }

    #[cfg(not(unix))]
    fn signal(&mut self) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "no documented interrupt signal on this host",
        ))
    }
}

impl Drop for Session {
    /// Kills the direct child only. Its descendants are not yet managed.
    fn drop(&mut self) {
        self.broker.end();
        let mut child = lock(&self.child);
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sends every event on `sender`, then reports on `drained` whether the output
/// ended mid-line.
fn read_events(
    mut stdout: impl Read + Send + 'static,
    sender: Sender<SessionEvent>,
    drained: Sender<bool>,
) {
    thread::spawn(move || {
        let mut framer = LineFramer::default();
        let mut chunk = [0; 16 * 1024];
        loop {
            let n = match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            for frame in framer.push(&chunk[..n]) {
                let events = match frame {
                    Frame::Line(line) => event::decode(&line),
                    Frame::Oversized { limit } => vec![Event::Malformed {
                        reason: "line over the size limit",
                        bytes: limit,
                    }],
                };
                for event in events {
                    let _ = sender.send(SessionEvent::Provider(event));
                }
            }
        }
        let _ = drained.send(framer.finish().is_some());
    });
}

fn watch_exit(
    child: Arc<Mutex<Child>>,
    broker: Broker,
    sender: Sender<SessionEvent>,
    drained: Receiver<bool>,
) {
    thread::spawn(move || {
        let code = loop {
            match lock(&child).try_wait() {
                Ok(Some(status)) => break status.code(),
                Ok(None) => {}
                Err(_) => break None,
            }
            thread::sleep(POLL);
        };
        let truncated = drained.recv_timeout(DRAIN).unwrap_or(true);
        broker.end();
        let _ = sender.send(SessionEvent::Exited { code, truncated });
    });
}

fn keep_tail(mut pipe: impl Read + Send + 'static, tail: Arc<Mutex<Vec<u8>>>) {
    thread::spawn(move || {
        let mut chunk = [0; 4096];
        while let Ok(n @ 1..) = pipe.read(&mut chunk) {
            let mut tail = lock(&tail);
            tail.extend_from_slice(&chunk[..n]);
            let excess = tail.len().saturating_sub(STDERR_TAIL_BYTES);
            tail.drain(..excess);
        }
    });
}

fn random_hex() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// A directory only this user can read, removed on drop.
struct PrivateDir(PathBuf);

impl PrivateDir {
    fn create() -> io::Result<Self> {
        let path = std::env::temp_dir().join(format!("zrig-claude-{}", &random_hex()?[..24]));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&path)?;
        Ok(Self(path))
    }

    fn write(&self, name: &str, content: &str) -> io::Result<PathBuf> {
        let path = self.0.join(name);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&path)?.write_all(content.as_bytes())?;
        Ok(path)
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
