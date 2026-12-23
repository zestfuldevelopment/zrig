//! A session with the scripted provider behind it, without I/O.
//!
//! Everything between a person and the provider process is real: the session logic, the
//! bridge and the adapter. The process and the time are simulated.

use std::collections::VecDeque;

use zrig_bridge::Bridge;
use zrig_core::proto::*;
use zrig_core::{Input, Session, Signal, Step, Task, apply};
use zrig_provider::{
    ApprovalPosture, Body, Checker, Connection, Input as ProviderInput, OpId, OpenSession,
    Operation as ProviderOperation, Output, Provider, RunId,
};
use zrig_provider_fake::Micros;
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{Plan, Process};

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
        assert_eq!(self.view.unsupported, []);
        assert_eq!(&self.view, self.session.state());
        step
    }

    /// Asks for a run and returns its number.
    pub fn start_run(&mut self) -> u64 {
        let label = "Provider".to_owned();
        let step = self.step(Input::StartRun { label });
        let [Task::StartRun { run }] = step.tasks[..] else {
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

enum Work {
    Output(Output),
    Signal(Signal),
    Task(Task),
}

pub struct Chain {
    pub host: Host,
    pub bridge: Bridge,
    pub process: Process,
    pub run: u64,
    connection: Box<dyn Connection>,
    checker: Checker,
    now: Micros,
    work: VecDeque<Work>,
    /// Signals wait here while [`slow`](Self::slow) is set. The bridge has seen what
    /// they come from, and the session has not.
    held: VecDeque<Signal>,
    pub slow: bool,
    /// Everything that the adapter was asked to do.
    pub operations: Vec<(OpId, ProviderOperation)>,
    /// Everything that the adapter reported.
    pub reported: Vec<Body>,
}

impl Chain {
    /// A session whose first run has started.
    pub fn start(fake: Fake, plan: Plan) -> Self {
        Self::next_run(Host::new(), fake, plan)
    }

    /// Goes on with a session whose last run has ended.
    pub fn next_run(mut host: Host, fake: Fake, plan: Plan) -> Self {
        let run = host.start_run();
        let open = OpenSession {
            cwd: "/work".into(),
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let spec = fake.launch(&open, None).expect("it has a process");
        let mut chain = Self {
            host,
            bridge: Bridge::new(RunId(run), &fake.capabilities()),
            process: Process::launch(plan, &spec, 0),
            run,
            connection: fake.connect(RunId(run), &open),
            checker: Checker::default(),
            now: 0,
            work: VecDeque::new(),
            held: VecDeque::new(),
            slow: false,
            operations: Vec::new(),
            reported: Vec::new(),
        };
        let mut out = Vec::new();
        chain.connection.start(&mut out);
        chain.work.extend(out.into_iter().map(Work::Output));
        let started = chain.bridge.started();
        chain.work.extend(started.into_iter().map(Work::Signal));
        chain.settle();
        chain
    }

    /// Does everything that follows, in the order in which it came up.
    fn settle(&mut self) {
        while let Some(work) = self.work.pop_front() {
            match work {
                Work::Output(output) => self.output(output),
                Work::Signal(signal) if self.slow => self.held.push_back(signal),
                Work::Signal(signal) => {
                    let run = self.run;
                    let step = self.host.step(Input::Signal { run, signal });
                    self.work.extend(step.tasks.into_iter().map(Work::Task));
                }
                Work::Task(task) => {
                    let (operation, signals) = self.bridge.task(task);
                    self.work.extend(signals.into_iter().map(Work::Signal));
                    if let Some((op, operation)) = operation {
                        self.operate(op, operation);
                    }
                }
            }
        }
    }

    fn output(&mut self, output: Output) {
        match output {
            Output::Write(bytes) => self.process.write(self.now, &bytes),
            Output::CloseInput => self.process.close_input(self.now),
            Output::CallbackReply { .. } => panic!("no callback was made"),
            Output::Event(event) => {
                self.checker.observe(&event).expect("event rules");
                self.reported.push(event.body.clone());
                let signals = self.bridge.event(event, self.connection.capabilities());
                self.work.extend(signals.into_iter().map(Work::Signal));
            }
        }
    }

    fn operate(&mut self, op: OpId, operation: ProviderOperation) {
        self.checker.operated(&op).expect("a new operation");
        self.operations.push((op.clone(), operation.clone()));
        let mut out = Vec::new();
        self.connection.operate(op, operation, &mut out);
        self.work.extend(out.into_iter().map(Work::Output));
    }

    fn receive(&mut self, input: ProviderInput) {
        let mut out = Vec::new();
        self.connection.receive(input, &mut out);
        self.work.extend(out.into_iter().map(Work::Output));
        self.settle();
    }

    /// Lets the provider do the next thing that it has planned.
    fn next(&mut self) {
        let wake = self.process.next_wake();
        self.now = self
            .now
            .max(wake.expect("the provider has something to do"));
        let bytes = self.process.read(self.now);
        self.receive(ProviderInput::Stdout(bytes));
        self.look_for_exit();
    }

    fn look_for_exit(&mut self) {
        if let Some(exit) = self.process.exit()
            && !matches!(self.reported.last(), Some(Body::RunEnded { .. }))
        {
            let rest = self.process.read(self.now);
            self.receive(ProviderInput::Stdout(rest));
            self.receive(ProviderInput::Exited(exit));
        }
    }

    /// Lets the provider go on until the view shows something.
    pub fn until(&mut self, what: &str, shows: impl Fn(&Host) -> bool) {
        for _ in 0..1000 {
            if shows(&self.host) {
                return;
            }
            assert!(self.process.next_wake().is_some(), "never seen: {what}");
            self.next();
        }
        panic!("never seen: {what}");
    }

    /// Lets the provider go on until it only waits.
    pub fn rest(&mut self) {
        while self.process.next_wake().is_some() {
            self.next();
        }
    }

    /// `name` makes this command from what the view shows now.
    pub fn send(&mut self, name: &str, body: CommandBody) -> Outcome {
        let command = self.host.command(name, body);
        self.deliver(command)
    }

    /// A command that was made earlier arrives.
    pub fn deliver(&mut self, command: Input) -> Outcome {
        let step = self.host.step(command);
        self.work.extend(step.tasks.into_iter().map(Work::Task));
        self.settle();
        // What the provider says to that at once.
        let bytes = self.process.read(self.now);
        self.receive(ProviderInput::Stdout(bytes));
        self.look_for_exit();
        step.reply.expect("a command gets an answer").outcome
    }

    /// Everything that was on its way to the session arrives.
    pub fn arrive(&mut self) {
        self.slow = false;
        self.work.extend(self.held.drain(..).map(Work::Signal));
        self.settle();
    }

    /// Asks the provider to exit, and lets it.
    pub fn shut_down(&mut self) {
        let (op, operation) = self.bridge.shutdown();
        self.operate(op, operation);
        self.settle();
        self.rest();
        self.look_for_exit();
    }
}
