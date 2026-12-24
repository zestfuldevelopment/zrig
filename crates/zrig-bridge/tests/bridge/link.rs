//! The session logic and the bridge, joined as a host joins them. No I/O.

use zrig_bridge::Bridge;
use zrig_core::proto::*;
use zrig_core::{Input, Session, Signal, Start, Step, Task, apply};
use zrig_provider::{Body, CapabilityRecord, OpId, Operation as ProviderOperation, RunId};

use crate::check::{Passed, check};

/// The session logic with its log, and a view that gets nothing but the events.
pub struct Host {
    pub session: Session,
    pub log: Vec<Event>,
    pub view: State,
    ids: u32,
}

impl Host {
    /// A phone and a laptop. No run has started.
    pub fn new() -> Self {
        let mut host = Self {
            session: Session::new(),
            log: Vec::new(),
            view: State::default(),
            ids: 0,
        };
        host.step(Input::Created);
        for name in ["phone", "laptop"] {
            let can = ["submit", "decide", "interrupt"];
            host.step(Input::Admit {
                actor: actor(name),
                label: name.to_owned(),
                can: can.into_iter().map(CommandKind::from).collect(),
            });
        }
        host
    }

    pub fn step(&mut self, input: Input) -> Step {
        let ids = &mut self.ids;
        let step = self.session.decide(input, &mut || {
            *ids += 1;
            format!("id-{ids}")
        });
        for (index, body) in step.events.iter().enumerate() {
            let sequence = self.log.len() as u64 + 1;
            let event = Event::new(
                SessionId::new("ses_1").unwrap(),
                Cursor {
                    incarnation: IncarnationId::new("inc_1").unwrap(),
                    sequence,
                },
                EventId::new(format!("evt-{sequence}")).unwrap(),
                0,
                body,
                index + 1 == step.events.len(),
            );
            self.session.apply(&event);
            apply(&mut self.view, &event);
            self.log.push(event);
        }
        // In a run that is not ready, nobody could answer a request or stop a turn.
        let going_on = self.view.turns.iter().any(|turn| turn.outcome.is_none());
        if going_on || !self.pending().is_empty() {
            let run = self.view.run.as_ref();
            assert_eq!(run.unwrap().status, RunStatus::Ready);
        }
        step
    }

    /// Asks for a run and returns its number.
    pub fn start_run(&mut self) -> u64 {
        self.start(false)
    }

    /// The same, and whether the provider is to go on with its own session.
    pub fn start(&mut self, continues: bool) -> u64 {
        let label = "Provider".to_owned();
        let step = self.step(Input::StartRun(Start {
            label,
            continues,
            ..Start::default()
        }));
        let [Task::StartRun { run, .. }] = step.tasks[..] else {
            panic!("{:?}", step.tasks);
        };
        run
    }

    /// A command as `name` makes it from what the view shows now.
    pub fn command(&mut self, name: &str, body: CommandBody) -> Input {
        self.ids += 1;
        let known = self.view.actors.iter().find(|a| a.id == actor(name));
        let command = Command {
            schema: SCHEMA,
            session: SessionId::new("ses_1").unwrap(),
            incarnation: IncarnationId::new("inc_1").unwrap(),
            fence: known.unwrap().fence.clone(),
            id: CommandId::new(format!("cmd-{}", self.ids)).unwrap(),
            body,
        };
        Input::Command {
            actor: actor(name),
            digest: serde_json::to_string(&command).unwrap(),
            command,
        }
    }

    /// The requests that someone could answer now.
    pub fn pending(&self) -> Vec<&Request> {
        let requests = self.view.requests.iter();
        let pending = requests.filter(|request| request.status == RequestStatus::Pending);
        pending.collect()
    }
}

pub fn actor(name: &str) -> ActorId {
    ActorId::new(name).unwrap()
}

pub fn say(text: &str) -> CommandBody {
    let text = text.to_owned();
    CommandBody::Submit(Submit { text })
}

/// The answer that chooses the first option with this effect.
pub fn choose(request: &Request, effect: Effect) -> CommandBody {
    let Ask::Approval { options, .. } = &request.ask else {
        panic!("it is a question");
    };
    let option = options.iter().find(|option| option.effect == effect);
    let option = option.expect("it is offered").id.clone();
    decide(request, Answer::Option { option })
}

pub fn decide(request: &Request, answer: Answer) -> CommandBody {
    CommandBody::Decide(Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer,
    })
}

/// Something that can happen at any moment.
#[derive(Clone, Copy, Debug)]
pub enum Does {
    Allow,
    Deny,
    Interrupt,
    Say,
    Exit,
    Crash,
}

/// The command of someone who does this, if the view offers it.
pub fn wants(host: &Host, does: Does) -> Option<CommandBody> {
    let effect = match does {
        Does::Allow => Effect::Allow,
        Does::Deny => Effect::Deny,
        Does::Say => return Some(say("And that")),
        Does::Interrupt => {
            let mut turns = host.view.turns.iter().rev();
            let turn = turns.find(|turn| turn.outcome.is_none())?.id.clone();
            return Some(CommandBody::Interrupt(Interrupt { turn }));
        }
        Does::Exit | Does::Crash => return None,
    };
    let request = *host.pending().first()?;
    Some(match &request.ask {
        Ask::Approval { .. } => choose(request, effect),
        Ask::Question { questions } => {
            let answers = questions.iter().map(|question| QuestionAnswer {
                question: question.id.clone(),
                values: vec!["Yes".into()],
            });
            let answers = answers.collect();
            decide(request, Answer::Answers { answers })
        }
    })
}

/// What the adapter has to do now.
pub type Operations = Vec<(OpId, ProviderOperation)>;

/// One run, from the session logic to the edge of the adapter.
pub struct Link {
    pub host: Host,
    pub bridge: Bridge,
    pub run: u64,
    /// What the adapter reported and what it was asked to do.
    pub passed: Vec<Passed>,
    /// While this is set, the bridge is ahead: what it says is still on its way to the
    /// session.
    pub slow: bool,
    held: Vec<Signal>,
    /// How many tasks came too late: dispatches, and what the host wanted by itself.
    pub too_late: (u32, u32),
}

impl Link {
    /// The next run of a session starts and takes messages at once.
    pub fn new(host: Host, provider: &CapabilityRecord) -> Self {
        let mut link = Self::opening(host, provider);
        link.held = link.bridge.started();
        assert_eq!(link.hear(), []);
        link
    }

    /// The next run of a session starts. Its provider still owes an answer.
    pub fn opening(mut host: Host, provider: &CapabilityRecord) -> Self {
        let run = host.start_run();
        Self {
            host,
            bridge: Bridge::new(RunId(run), provider),
            run,
            passed: Vec::new(),
            slow: false,
            held: Vec::new(),
            too_late: (0, 0),
        }
    }

    /// The adapter reports something.
    pub fn event(&mut self, body: Body, record: &CapabilityRecord) -> Operations {
        self.passed.push(Passed::Event(body.clone()));
        let run = RunId(self.run);
        let event = zrig_provider::Event { run, body };
        self.held.extend(self.bridge.event(event, record));
        self.hear()
    }

    /// `name` makes this command from what the view shows now.
    pub fn send(&mut self, name: &str, body: CommandBody) -> (Outcome, Operations) {
        let command = self.host.command(name, body);
        self.deliver(command)
    }

    /// A command that was made earlier arrives.
    pub fn deliver(&mut self, command: Input) -> (Outcome, Operations) {
        let step = self.host.step(command);
        let reply = step.reply.expect("a command gets an answer");
        let mut operations = self.tasks(step.tasks);
        operations.extend(self.hear());
        (reply.outcome, operations)
    }

    /// Everything that was on its way to the session arrives.
    pub fn arrive(&mut self) -> Operations {
        self.slow = false;
        self.hear()
    }

    fn hear(&mut self) -> Operations {
        let mut operations = Vec::new();
        while !self.slow && !self.held.is_empty() {
            let (run, signal) = (self.run, self.held.remove(0));
            let step = self.host.step(Input::Signal { run, signal });
            operations.extend(self.tasks(step.tasks));
        }
        operations
    }

    fn tasks(&mut self, tasks: Vec<Task>) -> Operations {
        let mut operations = Vec::new();
        for task in tasks {
            let late = match task {
                Task::Dispatch { .. } => &mut self.too_late.0,
                Task::Decline { .. } | Task::Withdraw { .. } => &mut self.too_late.1,
                Task::StartRun { .. } => panic!("the run has started"),
            };
            let (operation, signals) = self.bridge.task(task);
            self.held.extend(signals);
            if let Some((op, operation)) = operation {
                let passed = Passed::Operation(op.clone(), operation.clone());
                self.passed.push(passed);
                operations.push((op, operation));
            } else {
                *late += 1;
            }
        }
        operations
    }

    pub fn shutdown(&mut self) -> (OpId, ProviderOperation) {
        let (op, operation) = self.bridge.shutdown();
        let passed = Passed::Operation(op.clone(), operation.clone());
        self.passed.push(passed);
        (op, operation)
    }

    /// The log and the view show what has passed.
    pub fn check(&self) {
        assert!(self.held.is_empty(), "something is still on its way");
        check(&self.host, self.run, &self.passed);
    }
}
