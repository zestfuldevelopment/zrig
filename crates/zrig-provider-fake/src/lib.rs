//! A scripted provider with no I/O, threads or wall clock.
//!
//! The caller owns time. Submit work with [`FakeProvider::call`], ask when the
//! provider next has something to say with [`FakeProvider::next_wake`], and
//! collect it with [`FakeProvider::poll`]. The same script and the same calls
//! at the same times always give the same output.
//!
//! [`process`] and [`adapter`] are the same idea behind the `zrig-provider`
//! interface. The process owns time and speaks JSON lines. The adapter has no
//! clock, like every adapter.

pub mod adapter;
pub mod process;
mod wire;

use std::collections::VecDeque;

/// Simulated time in microseconds.
pub type Micros = u64;

/// One thing the provider does during a turn, after `delay`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub delay: Micros,
    pub action: Action,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Stream one text delta.
    Text(String),
    ToolStart(String),
    ToolEnd {
        ok: bool,
    },
    /// Ask and wait. With `unanswered`, do that if there is no answer in time.
    Ask {
        kind: AskKind,
        options: Vec<String>,
        unanswered: Option<(Micros, Unanswered)>,
    },
    /// Emit the previous item again, unchanged.
    RepeatLast,
    /// Emit bytes that are not a valid provider message.
    Malformed(Vec<u8>),
    /// Exit without ending the turn.
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// Replace the request by its next revision.
    Revise,
    /// End the turn and say nothing about the request.
    EndTurn,
    /// Exit without ending the turn.
    Exit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AskKind {
    Approval,
    Question,
    /// Wants an answer that nobody else may see.
    Secret,
}

/// What the provider does when interrupted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnInterrupt {
    /// Acknowledge after `after`, then emit `late` more text items anyway.
    Ack { after: Micros, late: u8 },
    /// Never acknowledge. An open request counts as declined and the turn
    /// carries on.
    Ignore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// Played from the start for each prompt.
    pub steps: Vec<Step>,
    pub on_interrupt: OnInterrupt,
}

/// An operation sent to the provider. `id` is chosen by the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub id: u64,
    pub op: Op,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Prompt(String),
    Decide {
        request: u64,
        revision: u32,
        option: u8,
        secret: Option<String>,
    },
    Interrupt,
}

/// Output with the prompt it belongs to: the ID of the call that started the
/// turn. Late output keeps the turn it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emitted {
    pub turn: u64,
    pub output: Output,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Received {
        call: u64,
    },
    Text {
        item: u64,
        text: String,
    },
    ToolStarted {
        item: u64,
        name: String,
    },
    ToolFinished {
        item: u64,
        ok: bool,
    },
    Request {
        request: u64,
        revision: u32,
        kind: AskKind,
        options: Vec<String>,
    },
    InterruptAcked,
    TurnEnded,
    Malformed(Vec<u8>),
    Exited,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Running,
    Waiting { request: u64, revision: u32 },
    Exited,
}

#[derive(Debug)]
pub struct FakeProvider {
    script: Script,
    phase: Phase,
    turn: u64,
    pc: usize,
    /// When the current step or revision is due.
    due: Option<Micros>,
    ack_at: Option<Micros>,
    /// Output still to come for turns that are over: when, and which turn.
    late: Vec<(Micros, u64)>,
    next_item: u64,
    open_tool: Option<u64>,
    last: Option<Emitted>,
    ready: VecDeque<Emitted>,
    received: Vec<Call>,
}

/// Gap between items emitted after an acknowledged interrupt.
const LATE_GAP: Micros = 300;

impl FakeProvider {
    pub fn new(script: Script) -> Self {
        Self {
            script,
            phase: Phase::Idle,
            turn: 0,
            pc: 0,
            due: None,
            ack_at: None,
            late: vec![],
            next_item: 1,
            open_tool: None,
            last: None,
            ready: VecDeque::new(),
            received: Vec::new(),
        }
    }

    /// Every call that reached the provider, in order. Repeats are kept: this
    /// is the evidence for counting dispatches.
    pub fn received(&self) -> &[Call] {
        &self.received
    }

    pub fn has_exited(&self) -> bool {
        self.phase == Phase::Exited
    }

    /// Hand the provider an operation. Returns false if it has exited.
    pub fn call(&mut self, now: Micros, call: Call) -> bool {
        if self.has_exited() {
            return false;
        }
        if matches!(call.op, Op::Prompt(_)) && self.phase == Phase::Idle {
            self.turn = call.id;
        }
        self.push(Output::Received { call: call.id });
        match &call.op {
            Op::Prompt(_) => {
                if self.phase == Phase::Idle {
                    self.phase = Phase::Running;
                    self.pc = 0;
                    self.arm(now);
                }
            }
            Op::Decide {
                request, revision, ..
            } => {
                let current = Phase::Waiting {
                    request: *request,
                    revision: *revision,
                };
                if self.phase == current {
                    self.phase = Phase::Running;
                    self.pc += 1;
                    self.arm(now);
                }
            }
            Op::Interrupt => {
                if self.phase != Phase::Idle {
                    match self.script.on_interrupt {
                        OnInterrupt::Ack { after, .. } => {
                            self.ack_at.get_or_insert(now + after);
                        }
                        // The host has withdrawn any open request, so treat it
                        // as declined and carry on.
                        OnInterrupt::Ignore => {
                            if matches!(self.phase, Phase::Waiting { .. }) {
                                self.phase = Phase::Running;
                                self.pc += 1;
                                self.arm(now);
                            }
                        }
                    }
                }
            }
        }
        self.received.push(call);
        true
    }

    /// Stop at once, as if the process was killed. Undelivered output is lost.
    pub fn kill(&mut self) {
        self.exit();
        self.ready.clear();
    }

    fn exit(&mut self) {
        self.phase = Phase::Exited;
        self.due = None;
        self.ack_at = None;
        self.late.clear();
    }

    /// The earliest time at which [`poll`](Self::poll) returns something.
    pub fn next_wake(&self, now: Micros) -> Option<Micros> {
        if !self.ready.is_empty() {
            return Some(now);
        }
        let late = self.late.first().map(|(at, _)| *at);
        [self.due, self.ack_at, late].into_iter().flatten().min()
    }

    /// Take everything due by `now`.
    pub fn poll(&mut self, now: Micros) -> Vec<Emitted> {
        while !self.has_exited() {
            let Some(next) = [self.due, self.ack_at, self.late.first().map(|(at, _)| *at)]
                .into_iter()
                .flatten()
                .min()
                .filter(|next| *next <= now)
            else {
                break;
            };
            if self.ack_at == Some(next) {
                self.ack(next);
            } else if self.due == Some(next) {
                self.advance(next);
            } else {
                // Output the provider sends although that turn is over.
                let (_, turn) = self.late.remove(0);
                let item = self.item();
                let text = "late".into();
                let output = Output::Text { item, text };
                self.ready.push_back(Emitted { turn, output });
            }
        }
        self.ready.drain(..).collect()
    }

    fn arm(&mut self, now: Micros) {
        self.due = Some(now + self.script.steps.get(self.pc).map_or(0, |s| s.delay));
    }

    fn ack(&mut self, now: Micros) {
        self.ack_at = None;
        self.phase = Phase::Idle;
        self.due = None;
        self.open_tool = None;
        self.push(Output::InterruptAcked);
        if let OnInterrupt::Ack { late, .. } = self.script.on_interrupt {
            let turn = self.turn;
            let times = (1..=u64::from(late)).map(|n| (now + n * LATE_GAP, turn));
            self.late.extend(times);
            self.late.sort_unstable();
        }
    }

    fn item(&mut self) -> u64 {
        let item = self.next_item;
        self.next_item += 1;
        item
    }

    fn emit(&mut self, output: Output) {
        self.push(output);
        self.last = self.ready.back().cloned();
    }

    fn push(&mut self, output: Output) {
        let turn = self.turn;
        self.ready.push_back(Emitted { turn, output });
    }

    fn advance(&mut self, now: Micros) {
        match self.phase {
            Phase::Waiting { request, revision } => {
                self.due = None;
                if let Some(Step {
                    action:
                        Action::Ask {
                            kind,
                            options,
                            unanswered,
                        },
                    ..
                }) = self.script.steps.get(self.pc).cloned()
                {
                    match unanswered {
                        Some((_, Unanswered::EndTurn)) => return self.end_turn(),
                        Some((_, Unanswered::Exit)) => {
                            self.exit();
                            return self.push(Output::Exited);
                        }
                        _ => {}
                    }
                    self.phase = Phase::Waiting {
                        request,
                        revision: revision + 1,
                    };
                    self.emit(Output::Request {
                        request,
                        revision: revision + 1,
                        kind,
                        options,
                    });
                }
            }
            Phase::Running => self.play(now),
            Phase::Idle | Phase::Exited => self.due = None,
        }
    }

    fn end_turn(&mut self) {
        self.phase = Phase::Idle;
        self.due = None;
        // A turn that finishes first makes the interrupt moot.
        self.ack_at = None;
        self.push(Output::TurnEnded);
    }

    fn play(&mut self, now: Micros) {
        let Some(step) = self.script.steps.get(self.pc).cloned() else {
            return self.end_turn();
        };
        match step.action {
            Action::Text(text) => {
                let item = self.item();
                self.emit(Output::Text { item, text });
            }
            Action::ToolStart(name) => {
                let item = self.item();
                self.open_tool = Some(item);
                self.emit(Output::ToolStarted { item, name });
            }
            Action::ToolEnd { ok } => {
                if let Some(item) = self.open_tool.take() {
                    self.emit(Output::ToolFinished { item, ok });
                }
            }
            Action::Ask {
                kind,
                options,
                unanswered,
            } => {
                let request = self.item();
                self.phase = Phase::Waiting {
                    request,
                    revision: 1,
                };
                self.due = unanswered.map(|(after, _)| now + after);
                self.emit(Output::Request {
                    request,
                    revision: 1,
                    kind,
                    options,
                });
                return;
            }
            Action::RepeatLast => {
                if let Some(last) = self.last.clone() {
                    self.ready.push_back(last);
                }
            }
            Action::Malformed(bytes) => self.push(Output::Malformed(bytes)),
            Action::Exit => {
                self.exit();
                self.push(Output::Exited);
                return;
            }
        }
        self.pc += 1;
        self.arm(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(action: Action) -> Step {
        Step { delay: 100, action }
    }

    fn ask(revise_after: Option<Micros>) -> Step {
        step(Action::Ask {
            kind: AskKind::Approval,
            options: vec!["allow".into(), "deny".into()],
            unanswered: revise_after.map(|after| (after, Unanswered::Revise)),
        })
    }

    fn start(steps: Vec<Step>, on_interrupt: OnInterrupt) -> FakeProvider {
        let mut p = FakeProvider::new(Script {
            steps,
            on_interrupt,
        });
        assert!(p.call(
            0,
            Call {
                id: 1,
                op: Op::Prompt("go".into())
            }
        ));
        p
    }

    fn outputs(p: &mut FakeProvider, now: Micros) -> Vec<Output> {
        p.poll(now).into_iter().map(|e| e.output).collect()
    }

    const ACK: OnInterrupt = OnInterrupt::Ack { after: 50, late: 2 };

    #[test]
    fn streams_then_waits_for_an_answer() {
        let mut p = start(vec![step(Action::Text("a".into())), ask(None)], ACK);
        let out = outputs(&mut p, 10_000);
        assert!(matches!(
            out.last(),
            Some(Output::Request { revision: 1, .. })
        ));
        assert_eq!(p.next_wake(10_000), None, "waits until answered");
        p.call(
            10_000,
            Call {
                id: 2,
                op: Op::Decide {
                    request: 2,
                    revision: 1,
                    option: 0,
                    secret: None,
                },
            },
        );
        assert_eq!(outputs(&mut p, 20_000).last(), Some(&Output::TurnEnded));
    }

    #[test]
    fn answer_to_an_old_revision_does_not_resume_the_turn() {
        let mut p = start(vec![ask(Some(100))], ACK);
        assert_eq!(outputs(&mut p, 1_000).len(), 3, "receipt and two revisions");
        let stale = Op::Decide {
            request: 1,
            revision: 1,
            option: 0,
            secret: None,
        };
        p.call(1_000, Call { id: 2, op: stale });
        assert_eq!(outputs(&mut p, 5_000), [Output::Received { call: 2 }]);
    }

    #[test]
    fn acknowledged_interrupt_is_followed_by_late_output() {
        let mut p = start(vec![ask(None)], ACK);
        outputs(&mut p, 1_000);
        p.call(
            1_000,
            Call {
                id: 2,
                op: Op::Interrupt,
            },
        );
        let out = outputs(&mut p, 5_000);
        assert_eq!(out[1], Output::InterruptAcked);
        assert_eq!(out.len(), 4, "receipt, acknowledgement and two late items");
    }

    #[test]
    fn a_new_prompt_does_not_cancel_late_output() {
        let mut p = start(vec![step(Action::Text("a".into()))], ACK);
        let op = Op::Interrupt;
        p.call(1, Call { id: 2, op });
        outputs(&mut p, 51);
        let op = Op::Prompt("next".into());
        p.call(52, Call { id: 3, op });
        let out = p.poll(5_000);
        assert_eq!(out[0].turn, 3, "a receipt belongs to the turn it starts");
        let late = |e: &&Emitted| matches!(&e.output, Output::Text { text, .. } if text == "late");
        let turns: Vec<u64> = out.iter().filter(late).map(|e| e.turn).collect();
        assert_eq!(turns, [1, 1]);
    }

    #[test]
    fn ignored_interrupt_lets_the_turn_finish() {
        let mut p = start(vec![step(Action::Text("a".into()))], OnInterrupt::Ignore);
        p.call(
            10,
            Call {
                id: 2,
                op: Op::Interrupt,
            },
        );
        let out = outputs(&mut p, 5_000);
        assert!(!out.contains(&Output::InterruptAcked));
        assert_eq!(out.last(), Some(&Output::TurnEnded));
    }

    #[test]
    fn exits_mid_turn_and_refuses_later_calls() {
        let mut p = start(
            vec![step(Action::Exit), step(Action::Text("x".into()))],
            ACK,
        );
        assert_eq!(outputs(&mut p, 5_000).last(), Some(&Output::Exited));
        assert!(!p.call(
            5_000,
            Call {
                id: 2,
                op: Op::Interrupt
            }
        ));
        assert_eq!(p.received().len(), 1);
    }

    #[test]
    fn a_turn_or_process_can_end_while_a_request_waits() {
        for (what, last) in [
            (Unanswered::EndTurn, Output::TurnEnded),
            (Unanswered::Exit, Output::Exited),
        ] {
            let steps = vec![step(Action::Ask {
                kind: AskKind::Approval,
                options: vec!["allow".into()],
                unanswered: Some((500, what)),
            })];
            let mut p = start(steps, OnInterrupt::Ignore);
            let outputs: Vec<_> = p.poll(10_000).into_iter().map(|e| e.output).collect();
            assert!(matches!(outputs[outputs.len() - 2], Output::Request { .. }));
            assert_eq!(outputs[outputs.len() - 1], last);
        }
    }
}
