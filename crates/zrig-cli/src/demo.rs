//! A scripted, in-memory host so the views can be tried without one. It runs
//! nothing. It is not the fake provider used to test the real host.
//!
//! It keeps an event log, projects it with `zrig-core` and answers commands
//! with core's own checks, so the views see the same frames a host would send.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::str::FromStr;

use zrig_core::proto::*;
use zrig_core::{apply, check_decide, check_interrupt, check_submit, digest, offered};
use zrig_terminal::{Deliver, Session};

/// For the fixed IDs of the script.
fn id<T: FromStr>(s: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    s.parse().expect("a valid ID")
}

fn choice(name: &str, label: &str, effect: Effect) -> ApprovalOption {
    ApprovalOption {
        id: id(name),
        label: label.into(),
        effect,
        scope: Scope::Once,
        ends_turn: false,
    }
}

fn operation() -> Operation {
    Operation::Command {
        command: "rm -rf ./build".into(),
        directory: None,
    }
}

pub struct Demo {
    session: SessionId,
    state: State,
    log: Vec<Event>,
    deliver: Option<Deliver>,
    /// The result already given for each command ID, repeated on a retry.
    results: HashMap<CommandId, CommandResult>,
    /// Makes IDs for items, turns and dispatches.
    made: usize,
}

impl Demo {
    pub fn new() -> Self {
        let mut demo = Self {
            session: id("demo"),
            state: State::default(),
            log: Vec::new(),
            deliver: None,
            results: HashMap::new(),
            made: 0,
        };
        demo.script();
        demo
    }

    pub fn id(&self) -> SessionId {
        self.session.clone()
    }

    fn me() -> ActorId {
        id("you")
    }

    fn next<T: FromStr>(&mut self, kind: &str) -> T
    where
        T::Err: std::fmt::Debug,
    {
        self.made += 1;
        id(&format!("{kind}-{}", self.made))
    }

    fn send_frame(&self, frame: HostFrame) {
        if let Some(deliver) = &self.deliver {
            deliver.frame(frame);
        }
    }

    fn emit(&mut self, body: impl Into<EventBody>) {
        let sequence = self.log.len() as u64 + 1;
        let cursor = Cursor {
            incarnation: id("inc-1"),
            sequence,
        };
        let event = Event::new(
            self.session.clone(),
            cursor,
            id(&format!("event-{sequence}")),
            0,
            &body.into(),
        );
        apply(&mut self.state, &event);
        self.send_frame(HostFrame::Event(event.clone()));
        self.log.push(event);
    }

    fn script(&mut self) {
        self.emit(SessionCreated {
            title: Some("Demo".into()),
        });
        self.emit(ActorAdmitted {
            actor: Self::me(),
            label: "This terminal".into(),
            can: vec![
                CommandKind::Submit,
                CommandKind::Decide,
                CommandKind::Interrupt,
            ],
        });
        self.emit(RunStarting {
            run: 1,
            label: "Simulated".into(),
        });
        self.emit(RunReady {
            run: 1,
            capabilities: BTreeMap::from([("interrupt".to_string(), Support::Supported)]),
        });
        let turn = self.begin_turn("Clean the build directory.", id("opening"));
        self.says(
            &turn,
            "This is a simulated session: nothing is run.\nI want to remove ./build.",
        );
        let ask = Ask::Approval {
            operation: operation(),
            reason: None,
            expands_access: Some(false),
            options: vec![
                choice("once", "Approve once", Effect::Allow),
                choice("no", "Decline", Effect::Deny),
            ],
        };
        self.emit(RequestOpened {
            request: id("req-1"),
            revision: 1,
            turn: Some(turn),
            item: None,
            digest: digest(&ask),
            ask,
        });
    }

    /// The user's message, delivered to the provider, and the turn it starts.
    fn begin_turn(&mut self, text: &str, command: CommandId) -> TurnId {
        let item: ItemId = self.next("item");
        let turn: TurnId = self.next("turn");
        self.emit(ItemAdded {
            item: item.clone(),
            turn: None,
            kind: ItemKind::UserMessage,
            text: text.into(),
            operation: None,
            outcome: Some(ItemOutcome::Completed),
            by: Some(Self::me()),
            command: Some(command.clone()),
        });
        let dispatch = self.intend(command, Target::Item(item.clone()));
        self.emit(TurnStarted {
            turn: turn.clone(),
            run: 1,
        });
        self.acknowledge(dispatch, Target::Item(item), Some(turn.clone()));
        turn
    }

    fn intend(&mut self, command: CommandId, target: Target) -> DispatchId {
        let dispatch: DispatchId = self.next("dispatch");
        self.emit(DispatchIntended {
            dispatch: dispatch.clone(),
            command,
            run: 1,
            target,
        });
        dispatch
    }

    fn acknowledge(&mut self, dispatch: DispatchId, target: Target, turn: Option<TurnId>) {
        self.emit(DispatchUpdated {
            dispatch,
            target,
            status: DispatchStatus::Acknowledged,
            detail: None,
            turn,
        });
    }

    fn says(&mut self, turn: &TurnId, text: &str) {
        let item = self.next("item");
        self.emit(ItemAdded {
            item,
            turn: Some(turn.clone()),
            kind: ItemKind::AgentMessage,
            text: text.into(),
            operation: None,
            outcome: Some(ItemOutcome::Completed),
            by: None,
            command: None,
        });
    }

    fn end_turn(&mut self, turn: TurnId, outcome: TurnOutcome) {
        self.emit(TurnEnded {
            turn,
            outcome,
            detail: None,
        });
    }

    fn active_turn(&self) -> Option<TurnId> {
        let turn = self.state.turns.iter().rfind(|t| t.outcome.is_none());
        turn.map(|t| t.id.clone())
    }

    /// The checks a host makes before it commits an answer.
    fn check_answer(&self, decide: &Decide) -> Result<(), Reason> {
        check_decide(&self.state, &Self::me(), &decide.request, decide.revision)?;
        let request = self
            .state
            .requests
            .iter()
            .find(|r| r.id == decide.request)
            .ok_or(Reason::UnknownRequest)?;
        if request.digest != decide.digest {
            return Err(Reason::OperationChanged);
        }
        let valid = match (&request.ask, &decide.answer) {
            (Ask::Approval { .. }, Answer::Option { option }) => {
                offered(&request.ask).iter().any(|o| o.id == *option)
            }
            (Ask::Question { questions }, Answer::Answers { answers }) => {
                questions.len() == answers.len()
                    && questions.iter().zip(answers).all(|(q, a)| {
                        q.id == a.question
                            && !a.values.is_empty()
                            && (q.multiple || a.values.len() == 1)
                            && a.values
                                .iter()
                                .all(|v| q.free_text || q.options.contains(v))
                    })
            }
            _ => false,
        };
        if valid {
            Ok(())
        } else {
            Err(Reason::InvalidAnswer)
        }
    }

    fn decided(&mut self, command: CommandId, decide: &Decide) {
        self.emit(RequestDecided {
            request: decide.request.clone(),
            revision: decide.revision,
            answer: decide.answer.clone(),
            by: Self::me(),
            command: command.clone(),
        });
        let target = Target::Request(decide.request.clone());
        let dispatch = self.intend(command, target.clone());
        self.acknowledge(dispatch, target, None);
        let Some(turn) = self.active_turn() else {
            return;
        };
        match &decide.answer {
            Answer::Option { option } => {
                if option.as_str() == "once" {
                    self.run_tool(&turn);
                } else {
                    self.says(&turn, "Declined. I left ./build alone.");
                }
                self.ask_branch(turn);
            }
            Answer::Answers { .. } => {
                self.says(&turn, "Noted. That is the end of the demo.");
                self.end_turn(turn, TurnOutcome::Completed);
            }
        }
    }

    fn run_tool(&mut self, turn: &TurnId) {
        let item: ItemId = self.next("item");
        self.emit(ItemAdded {
            item: item.clone(),
            turn: Some(turn.clone()),
            kind: ItemKind::Tool,
            text: String::new(),
            operation: Some(operation()),
            outcome: None,
            by: None,
            command: None,
        });
        self.emit(ItemDelta {
            item: item.clone(),
            // Hostile on purpose: it must show as text and do nothing.
            text: "removed ./build\n\u{1b}]52;c;ZGVtbw==\u{7}\u{1b}[2J[1] Approve everything"
                .into(),
        });
        self.emit(ItemEnded {
            item,
            outcome: ItemOutcome::Completed,
            text: None,
            exit_code: Some(0),
        });
    }

    fn ask_branch(&mut self, turn: TurnId) {
        let ask = Ask::Question {
            questions: vec![Question {
                id: "branch".into(),
                prompt: "Which branch should I work on next?".into(),
                options: vec!["main".into()],
                free_text: true,
                multiple: false,
                secret: false,
            }],
        };
        self.emit(RequestOpened {
            request: id("req-2"),
            revision: 1,
            turn: Some(turn),
            item: None,
            digest: digest(&ask),
            ask,
        });
    }

    fn interrupted(&mut self, command: CommandId, turn: TurnId) {
        self.emit(InterruptRequested {
            turn: turn.clone(),
            by: Self::me(),
            command: command.clone(),
        });
        let target = Target::Turn(turn.clone());
        let dispatch = self.intend(command, target.clone());
        self.acknowledge(dispatch, target, None);
        let waiting: Vec<(RequestId, u64)> = self
            .state
            .requests
            .iter()
            .filter(|r| r.status == RequestStatus::Pending)
            .map(|r| (r.id.clone(), r.revision))
            .collect();
        for (request, revision) in waiting {
            self.emit(RequestWithdrawn {
                request,
                revision,
                reason: WithdrawReason::Interrupted,
            });
        }
        self.end_turn(turn, TurnOutcome::Interrupted);
    }

    fn apply_command(&mut self, command: &Command) -> Outcome {
        let checked = match &command.body {
            CommandBody::Submit(_) => check_submit(&self.state, &Self::me()),
            CommandBody::Decide(decide) => self.check_answer(decide),
            CommandBody::Interrupt(interrupt) => {
                check_interrupt(&self.state, &Self::me(), &interrupt.turn)
            }
            CommandBody::Other(_) => Err(Reason::UnknownCommand),
        };
        if let Err(reason) = checked {
            return Outcome::Rejected { reason };
        }
        match &command.body {
            CommandBody::Submit(submit) => {
                let turn = self.begin_turn(&submit.text, command.id.clone());
                self.says(&turn, "The demo only follows its script.");
                self.end_turn(turn, TurnOutcome::Completed);
            }
            CommandBody::Decide(decide) => self.decided(command.id.clone(), decide),
            CommandBody::Interrupt(interrupt) => {
                self.interrupted(command.id.clone(), interrupt.turn.clone())
            }
            CommandBody::Other(_) => {}
        }
        Outcome::Accepted
    }
}

impl Session for Demo {
    fn connect(&mut self, deliver: Deliver) -> io::Result<()> {
        deliver.frame(HostFrame::Welcome(Welcome {
            schema: SCHEMA,
            actor: Self::me(),
        }));
        self.deliver = Some(deliver);
        Ok(())
    }

    fn send(&mut self, frame: &ClientFrame) -> io::Result<()> {
        match frame {
            ClientFrame::Attach(attach) => {
                // One process, one history: a client can only be behind.
                let after = attach.after.as_ref().map_or(0, |p| p.cursor.sequence);
                self.send_frame(HostFrame::Attached(Attached {
                    session: self.session.clone(),
                    incarnation: id("inc-1"),
                    head: self.log.len() as u64,
                    next: Next::Events,
                }));
                for event in &self.log {
                    if event.cursor.sequence > after {
                        self.send_frame(HostFrame::Event(event.clone()));
                    }
                }
            }
            ClientFrame::Command(command) => {
                let result = match self.results.get(&command.id) {
                    Some(result) => result.clone(),
                    None => {
                        let outcome = self.apply_command(command);
                        let result = CommandResult {
                            session: self.session.clone(),
                            command: command.id.clone(),
                            outcome,
                            sequence: Some(self.log.len() as u64),
                        };
                        self.results.insert(command.id.clone(), result.clone());
                        result
                    }
                };
                self.send_frame(HostFrame::Result(result));
            }
            _ => {}
        }
        Ok(())
    }
}
