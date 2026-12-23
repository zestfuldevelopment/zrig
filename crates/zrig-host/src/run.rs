//! One run of a provider, without I/O or clock.
//!
//! Whoever drives it starts the process, moves the bytes and says what time it is.
//! The driver does what [`Run::next_act`] returns, in that order.

use std::collections::{BTreeMap, VecDeque};

use zrig_core::{Signal, Task};
use zrig_proto::{DispatchId, DispatchStatus, RunEnd};
use zrig_provider::{CallbackReply, Connection, Event, Exit, Input, OpId, Operation, Output};

/// Translates between one connection and the session logic. It calls neither.
pub trait Bridge {
    /// The connection has started, so it takes messages.
    fn started(&mut self) -> Vec<Signal>;
    fn event(&mut self, event: Event) -> Vec<Signal>;
    /// Without an operation, the signals say what became of the task.
    fn task(&mut self, task: Task) -> (Option<(OpId, Operation)>, Vec<Signal>);
    fn shutdown(&mut self) -> (OpId, Operation);
}

/// In milliseconds.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    /// How long a dispatch may go without news. It is then unresolved, and what
    /// the provider says later still counts.
    pub news: u64,
    /// How long the provider may take to exit after it was asked to.
    pub exit: u64,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            news: 30_000,
            exit: 5_000,
        }
    }
}

/// What the driver has seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    /// Bytes from the provider, or a request to the callback.
    /// [`Input::Exited`] is the last one, after the output was read to its end.
    Input(Input),
    /// The oldest [`Act::Write`] that has no answer yet is done.
    Written,
    /// It failed. Nothing more can be written.
    WriteFailed,
}

/// What the driver has to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Write and flush, after all earlier ones. This may take long, and reading
    /// must go on meanwhile. Then say [`Seen::Written`] or [`Seen::WriteFailed`].
    Write(Vec<u8>),
    /// After all earlier writes.
    CloseInput,
    Reply {
        id: u64,
        reply: CallbackReply,
    },
    /// Stop the process now, without waiting for writes.
    Kill,
    /// For the session.
    Report(Signal),
}

pub struct Run<B> {
    connection: Box<dyn Connection>,
    bridge: B,
    patience: Patience,
    now: u64,
    acts: VecDeque<Act>,
    /// Writes handed out so far, and those that are done.
    writes: u64,
    written: u64,
    /// Reports that a dispatch was sent, each with the number of writes that
    /// have to be done before it is true.
    unsent: VecDeque<(u64, Signal)>,
    broken: bool,
    /// When to give up waiting for news.
    waiting: BTreeMap<DispatchId, u64>,
    stopping: bool,
    kill_at: Option<u64>,
    ended: bool,
}

impl<B: Bridge> Run<B> {
    /// Call this once the process has started, or its stream is connected.
    pub fn start(connection: Box<dyn Connection>, bridge: B, patience: Patience, now: u64) -> Self {
        let mut run = Self {
            connection,
            bridge,
            patience,
            now,
            acts: VecDeque::new(),
            writes: 0,
            written: 0,
            unsent: VecDeque::new(),
            broken: false,
            waiting: BTreeMap::new(),
            stopping: false,
            kill_at: None,
            ended: false,
        };
        let mut out = Vec::new();
        run.connection.start(&mut out);
        run.perform(out);
        let signals = run.bridge.started();
        run.report(signals);
        run
    }

    /// Every task belongs to this run.
    pub fn task(&mut self, now: u64, task: Task) {
        self.now = now;
        if self.ended {
            // The end of the run has settled it.
            return;
        }
        if let Task::Dispatch { dispatch, .. } = &task {
            let until = now.saturating_add(self.patience.news);
            self.waiting.insert(dispatch.clone(), until);
        }
        let (operation, signals) = self.bridge.task(task);
        self.report(signals);
        if let Some((op, operation)) = operation {
            self.operate(op, operation);
        }
    }

    pub fn seen(&mut self, now: u64, seen: Seen) {
        self.now = now;
        match seen {
            Seen::Written => {
                self.written += 1;
                while let Some((_, signal)) = self
                    .unsent
                    .pop_front_if(|(writes, _)| *writes <= self.written)
                {
                    self.publish(signal);
                }
            }
            Seen::WriteFailed => {
                // Whether any of it arrived is not known. The end of the run
                // leaves these unresolved.
                self.unsent.clear();
                self.broken = true;
                self.kill_soon();
            }
            Seen::Input(input) => {
                let exited = matches!(input, Input::Exited(_)).then(|| exit_code(&input));
                let mut out = Vec::new();
                if !self.ended {
                    self.connection.receive(input, &mut out);
                }
                self.perform(out);
                if let Some(exit_code) = exited {
                    // The adapter has said so already, unless it has a bug.
                    self.report(vec![Signal::Ended {
                        reason: RunEnd::Exited,
                        exit_code,
                        detail: None,
                    }]);
                }
            }
        }
    }

    /// Asks the provider to exit. [`has_ended`](Self::has_ended) says when it has.
    pub fn stop(&mut self, now: u64) {
        self.now = now;
        if self.ended || std::mem::replace(&mut self.stopping, true) {
            return;
        }
        self.kill_soon();
        let (op, operation) = self.bridge.shutdown();
        self.operate(op, operation);
    }

    /// When to call [`tick`](Self::tick), if nothing else happens before.
    pub fn wake(&self) -> Option<u64> {
        let news = self.waiting.values().copied();
        news.chain(self.kill_at).min()
    }

    pub fn tick(&mut self, now: u64) {
        self.now = now;
        if self.kill_at.is_some_and(|at| at <= now) {
            self.kill_at = None;
            self.acts.push_back(Act::Kill);
        }
        let late = self.waiting.iter().filter(|(_, until)| **until <= now);
        let late: Vec<DispatchId> = late.map(|(dispatch, _)| dispatch.clone()).collect();
        for dispatch in late {
            self.publish(Signal::Dispatch {
                dispatch,
                status: DispatchStatus::Unresolved,
                detail: Some("The provider has not answered in time.".into()),
                turn: None,
            });
        }
    }

    pub fn next_act(&mut self) -> Option<Act> {
        self.acts.pop_front()
    }

    /// Whether the end of the run was reported. Nothing follows it.
    pub fn has_ended(&self) -> bool {
        self.ended
    }

    fn kill_soon(&mut self) {
        let at = self.now.saturating_add(self.patience.exit);
        self.kill_at = Some(self.kill_at.map_or(at, |before| before.min(at)));
    }

    fn operate(&mut self, op: OpId, operation: Operation) {
        let mut out = Vec::new();
        self.connection.operate(op, operation, &mut out);
        self.perform(out);
    }

    fn perform(&mut self, out: Vec<Output>) {
        for output in out {
            match output {
                Output::Write(bytes) if !self.broken => {
                    self.writes += 1;
                    self.acts.push_back(Act::Write(bytes));
                }
                Output::Write(_) => {}
                Output::CloseInput => {
                    // It should exit now, whoever wanted this.
                    self.kill_soon();
                    self.acts.push_back(Act::CloseInput);
                }
                Output::CallbackReply { id, reply } => {
                    self.acts.push_back(Act::Reply { id, reply });
                }
                Output::Event(event) => {
                    let signals = self.bridge.event(event);
                    self.report(signals);
                }
            }
        }
    }

    fn report(&mut self, signals: Vec<Signal>) {
        for signal in signals {
            let sent = matches!(
                signal,
                Signal::Dispatch {
                    status: DispatchStatus::Sent,
                    ..
                }
            );
            if sent && self.broken {
                continue;
            }
            if sent && self.written < self.writes {
                self.unsent.push_back((self.writes, signal));
            } else {
                self.publish(signal);
            }
        }
    }

    fn publish(&mut self, signal: Signal) {
        if self.ended {
            return;
        }
        match &signal {
            Signal::Dispatch { dispatch, .. } => {
                self.waiting.remove(dispatch);
            }
            Signal::Ended { .. } => {
                self.ended = true;
                self.waiting.clear();
                self.unsent.clear();
                self.kill_at = None;
            }
            _ => {}
        }
        self.acts.push_back(Act::Report(signal));
    }
}

fn exit_code(input: &Input) -> Option<i64> {
    match input {
        Input::Exited(Exit { code }) => code.map(i64::from),
        _ => None,
    }
}
