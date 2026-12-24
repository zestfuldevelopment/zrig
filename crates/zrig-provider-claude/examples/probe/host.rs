//! A host for one adapter connection: it runs the process, serves the side
//! channel and records what passes between them.

use crate::bridge;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};
use zrig_provider::{
    Answer, ApprovalPosture, Body, Checker, ChoiceId, Connection, Exit, Input, LaunchSpec, OpId,
    OpenSession, Operation, Output, Provider, ProviderSessionId, Request, RunId, SideChannel,
    TurnId,
};
use zrig_provider_claude::{ClaudeCode, TESTED_HOST, TESTED_VERSION, resolve_path};

pub const MODEL: &str = "haiku";

enum From {
    Stdout(Vec<u8>),
    Side(Vec<u8>),
    SideClosed,
    Wake(u64),
    Closed,
}

/// The side channel's connection, once the program has made it.
type SideStream = Arc<Mutex<Option<TcpStream>>>;

/// Takes the first connection and no other, and passes on its lines.
fn serve_side(send: Sender<From>) -> (SideChannel, SideStream) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = listener.local_addr().expect("an address").to_string();
    let stream = SideStream::default();
    let taken = stream.clone();
    thread::spawn(move || {
        let Ok((accepted, _)) = listener.accept() else {
            return;
        };
        drop(listener);
        let writer = accepted.try_clone().expect("a second handle");
        *taken.lock().unwrap_or_else(PoisonError::into_inner) = Some(writer);
        let mut reader = BufReader::new(accepted);
        loop {
            let mut line = Vec::new();
            match reader.read_until(b'\n', &mut line) {
                Ok(1..) if send.send(From::Side(line)).is_ok() => {}
                _ => break,
            }
        }
        let _ = send.send(From::SideClosed);
    });
    let program = std::env::current_exe().expect("this program");
    let side = SideChannel {
        program: program.into(),
        args: vec![bridge::ARGUMENT.into(), address.into()],
        set_env: Vec::new(),
    };
    (side, stream)
}

/// The command for `spec`, with nothing inherited beyond what it names.
pub fn command(spec: &LaunchSpec) -> Command {
    let mut command = Command::new(&spec.program);
    command.args(&spec.args).current_dir(&spec.cwd).env_clear();
    for name in &spec.pass_env {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command.envs(spec.set_env.iter().map(|(k, v)| (k, v)));
    command
}

/// Adds `settings` to the launch without losing what the adapter passes there:
/// a second `--settings` may replace the first.
pub fn add_settings(spec: &mut LaunchSpec, settings: &str) {
    let added: Value = serde_json::from_str(settings).expect("settings");
    let ours = spec.args.iter_mut().find_map(|arg| {
        let json = arg.to_str()?.strip_prefix("--settings=")?.to_owned();
        Some((arg, serde_json::from_str::<Value>(&json).expect("settings")))
    });
    let Some((arg, mut merged)) = ours else {
        spec.args.push(format!("--settings={added}").into());
        return;
    };
    for (key, value) in added.as_object().expect("settings object") {
        merged[key] = value.clone();
    }
    *arg = format!("--settings={merged}").into();
}

pub struct Options {
    pub resume: Option<ProviderSessionId>,
    /// Loads no settings files, so a probe does not depend on the user's.
    pub isolated: bool,
    /// Saves the session, for a probe that resumes it.
    pub persists: bool,
    /// Changes the launch, to probe behavior the adapter guards against.
    pub edit: fn(&mut LaunchSpec),
    /// Set over whatever the launch passes on.
    pub env: Vec<(String, String)>,
    /// Claude Code's configuration directory, where it is not the user's.
    pub config_dir: Option<PathBuf>,
    /// Has the adapter judge as on the probed version and host, to show what
    /// it would say once these are recorded as probed.
    pub as_probed: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            resume: None,
            isolated: true,
            persists: false,
            edit: |_| {},
            env: Vec::new(),
            config_dir: None,
            as_probed: false,
        }
    }
}

pub struct Host {
    pub child: Child,
    pub stdin: Option<ChildStdin>,
    input: Receiver<From>,
    /// For the thread that waits out what the adapter asked to be woken after.
    wake: Sender<From>,
    pub connection: Box<dyn Connection>,
    checker: Checker,
    side: SideStream,
    pub events: Vec<Body>,
    /// Events already looked at by `wait`.
    seen: usize,
    next_op: u32,
    pub exited: Option<Exit>,
    as_probed: bool,
}

/// The line, with the version a run says it is replaced by the probed one.
fn probed_version(line: Vec<u8>) -> Vec<u8> {
    let mut said = parsed(&line);
    if said["type"] != "system" || said["subtype"] != "init" {
        return line;
    }
    said["claude_code_version"] = json!(TESTED_VERSION);
    format!("{said}\n").into_bytes()
}

/// Everything recorded across the runs of one probe.
#[derive(Default)]
pub struct Trace(pub Vec<Value>);

fn parsed(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes)
        .unwrap_or_else(|_| json!(String::from_utf8_lossy(bytes).into_owned()))
}

impl Host {
    pub fn start(dir: &Path, run: u64, options: Options, trace: &mut Trace) -> Self {
        let resumed = options.resume.is_some();
        let open = OpenSession {
            cwd: PathBuf::from(dir),
            resume: options.resume,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let mut provider = ClaudeCode {
            model: Some(MODEL.into()),
            resolve: resolve_path,
            ..ClaudeCode::default()
        };
        if options.as_probed {
            provider.host = TESTED_HOST.into();
        }
        if let Some(dir) = options.config_dir {
            provider.config_dirs = vec![dir.clone()];
            provider.user_dir = Some(dir);
        }
        let (send, input) = channel();
        let wake = send.clone();
        let (side, stream) = serve_side(send.clone());
        let mut spec = provider.launch(&open, Some(&side)).expect("a command");
        if options.isolated {
            let at = spec.args.iter().position(|a| a == "--setting-sources");
            spec.args[at.expect("a settings flag") + 1] = "".into();
        }
        if !options.persists {
            spec.args.push("--no-session-persistence".into());
        }
        (options.edit)(&mut spec);
        spec.set_env.extend(options.env);
        let mut child = command(&spec)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("claude starts");
        let stdout = child.stdout.take().expect("piped");
        thread::spawn(move || {
            let mut stdout = BufReader::new(stdout);
            loop {
                let mut line = Vec::new();
                match stdout.read_until(b'\n', &mut line) {
                    Ok(1..) if send.send(From::Stdout(line)).is_ok() => {}
                    _ => break,
                }
            }
            let _ = send.send(From::Closed);
        });
        trace
            .0
            .push(json!({"open": {"run": run, "resumed": resumed}}));
        let mut host = Self {
            stdin: child.stdin.take(),
            child,
            input,
            wake,
            connection: provider.connect(RunId(run), &open),
            checker: Checker::default(),
            side: stream,
            events: Vec::new(),
            seen: 0,
            next_op: 1,
            exited: None,
            as_probed: options.as_probed,
        };
        let mut out = Vec::new();
        host.connection.start(&mut out);
        host.perform(out, trace);
        host
    }

    fn perform(&mut self, outputs: Vec<Output>, trace: &mut Trace) {
        for output in outputs {
            match output {
                Output::Write(bytes) => {
                    trace.0.push(json!({"host": parsed(&bytes)}));
                    if let Some(stdin) = &mut self.stdin {
                        // A broken pipe shows up as the exit that follows.
                        let _ = stdin.write_all(&bytes).and_then(|()| stdin.flush());
                    }
                }
                Output::CloseInput => {
                    trace.0.push(json!({"close_input": true}));
                    self.stdin = None;
                }
                Output::WriteSide(bytes) => {
                    trace.0.push(json!({"reply": parsed(&bytes)}));
                    let mut side = self.side.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(side) = side.as_mut() {
                        // A broken connection shows up as its closing.
                        let _ = side.write_all(&bytes);
                    }
                }
                Output::CloseSide => {
                    trace.0.push(json!({"close_side": true}));
                    let mut side = self.side.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(side) = side.take() {
                        let _ = side.shutdown(Shutdown::Both);
                    }
                }
                Output::Kill => {
                    trace.0.push(json!({"kill": true}));
                    let _ = self.child.kill();
                }
                Output::WakeAfter { number, after } => {
                    let send = self.wake.clone();
                    thread::spawn(move || {
                        thread::sleep(after);
                        // The probe may be over by then.
                        let _ = send.send(From::Wake(number));
                    });
                }
                Output::Event(event) => {
                    self.checker.observe(&event).expect("event rules");
                    self.events.push(event.body);
                }
            }
        }
    }

    pub fn operate(&mut self, operation: Operation, trace: &mut Trace) -> OpId {
        let op = OpId(format!("op-{}", self.next_op));
        self.next_op += 1;
        trace.0.push(json!({"op": op, "operation": operation}));
        let mut out = Vec::new();
        self.checker.operated(&op).expect("new operation");
        self.connection.operate(op.clone(), operation, &mut out);
        self.perform(out, trace);
        op
    }

    pub fn say(&mut self, text: &str, trace: &mut Trace) {
        self.operate(Operation::Submit { text: text.into() }, trace);
    }

    pub fn choose(&mut self, request: &Request, choice: &str, trace: &mut Trace) -> OpId {
        let answer = Answer::Choice(ChoiceId(choice.into()));
        let request = request.id.clone();
        self.operate(Operation::Answer { request, answer }, trace)
    }

    /// Feeds the adapter one input, or returns false after `wait` with none.
    pub fn pump(&mut self, wait: Duration, trace: &mut Trace) -> bool {
        if self.exited.is_some() {
            return false;
        }
        let Ok(from) = self.input.recv_timeout(wait) else {
            return false;
        };
        let input = match from {
            From::Stdout(line) => {
                trace.0.push(json!({"provider": parsed(&line)}));
                Input::Stdout(if self.as_probed {
                    probed_version(line)
                } else {
                    line
                })
            }
            From::Side(line) => {
                trace.0.push(json!({"side": parsed(&line)}));
                Input::Side(line)
            }
            From::SideClosed => {
                // A process that ends takes the program with it, and its exit is
                // then what happened.
                for _ in 0..20 {
                    if !matches!(self.child.try_wait(), Ok(None)) {
                        return true;
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                trace.0.push(json!({"side_closed": true}));
                Input::SideClosed
            }
            From::Wake(number) => {
                trace.0.push(json!({"wake": number}));
                Input::Wake(number)
            }
            From::Closed => {
                let code = self.child.wait().expect("child is waitable").code();
                trace.0.push(json!({"exit": {"code": code}}));
                let exit = Exit { code };
                self.exited = Some(exit);
                Input::Exited(exit)
            }
        };
        let mut out = Vec::new();
        self.connection.receive(input, &mut out);
        self.perform(out, trace);
        true
    }

    /// Processes input until an event not yet looked at matches.
    pub fn wait<T>(
        &mut self,
        seconds: u64,
        trace: &mut Trace,
        wanted: impl Fn(&Body) -> Option<T>,
    ) -> Option<T> {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        loop {
            while self.seen < self.events.len() {
                self.seen += 1;
                if let Some(found) = wanted(&self.events[self.seen - 1]) {
                    return Some(found);
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if !self.pump(left, trace) {
                return None;
            }
        }
    }

    /// Processes whatever arrives for this long.
    pub fn idle(&mut self, seconds: u64, trace: &mut Trace) {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        while self.pump(deadline.saturating_duration_since(Instant::now()), trace) {}
    }

    pub fn request(&mut self, trace: &mut Trace) -> Option<Request> {
        self.wait(120, trace, |body| match body {
            Body::RequestOpened(request) => Some(request.clone()),
            _ => None,
        })
    }

    pub fn turn_started(&mut self, trace: &mut Trace) -> Option<TurnId> {
        self.wait(120, trace, |body| match body {
            Body::TurnStarted { turn } => Some(turn.clone()),
            _ => None,
        })
    }

    /// The end of the turn, and the text of its messages so far.
    pub fn turn_ended(&mut self, trace: &mut Trace) -> String {
        let end = self.wait(180, trace, |body| match body {
            Body::TurnEnded { end, .. } => Some(format!("{end:?}")),
            _ => None,
        });
        let text: Vec<&str> = self
            .events
            .iter()
            .filter_map(|body| match body {
                Body::ItemEnded {
                    text: Some(text), ..
                } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        let last: String = text.last().unwrap_or(&"").chars().take(60).collect();
        format!(
            "{}, last item {last:?}",
            end.unwrap_or_else(|| "no end".into())
        )
    }

    /// Shuts down as a host would.
    pub fn close(&mut self, trace: &mut Trace) -> Option<i32> {
        if self.exited.is_none() {
            self.operate(Operation::Shutdown, trace);
            self.idle(30, trace);
        }
        self.exited.and_then(|exit| exit.code)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stdin = None;
        if self.exited.is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
