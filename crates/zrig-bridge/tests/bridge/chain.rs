//! A session with the scripted provider behind it, without I/O.
//!
//! Everything between a person and the provider process is real: the session logic, the
//! bridge and the adapter. The process and the time are simulated.

use std::collections::VecDeque;

use zrig_core::Input;
use zrig_core::proto::{CommandBody, Outcome};
use zrig_provider::{
    ApprovalPosture, Body, Checker, Connection, Input as ProviderInput, OpenSession, Output,
    Provider, RunId,
};
use zrig_provider_fake::Micros;
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{Plan, Process};

use crate::check::Passed;
use crate::link::{Host, Link, Operations};

pub struct Chain {
    pub link: Link,
    pub process: Process,
    connection: Box<dyn Connection>,
    checker: Checker,
    now: Micros,
}

impl Chain {
    /// A session whose first run has started.
    pub fn start(fake: Fake, plan: Plan) -> Self {
        Self::next_run(Host::new(), fake, plan)
    }

    /// Goes on with a session whose last run has ended.
    pub fn next_run(host: Host, fake: Fake, plan: Plan) -> Self {
        let open = OpenSession {
            cwd: "/work".into(),
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let spec = fake.launch(&open, None).expect("it has a process");
        let link = Link::new(host, &fake.capabilities());
        let mut chain = Self {
            process: Process::launch(plan, &spec, 0),
            connection: fake.connect(RunId(link.run), &open),
            link,
            checker: Checker::default(),
            now: 0,
        };
        let mut out = Vec::new();
        chain.connection.start(&mut out);
        chain.outputs(out);
        chain
    }

    pub fn host(&self) -> &Host {
        &self.link.host
    }

    fn outputs(&mut self, out: Vec<Output>) {
        let mut out = VecDeque::from(out);
        while let Some(output) = out.pop_front() {
            match output {
                Output::Write(bytes) => self.process.write(self.now, &bytes),
                Output::CloseInput => self.process.close_input(self.now),
                Output::WriteSide(_)
                | Output::CloseSide
                | Output::WakeAfter { .. }
                | Output::Kill => panic!("no side channel was offered"),
                Output::Event(event) => {
                    self.checker.observe(&event).expect("event rules");
                    let record = self.connection.capabilities();
                    let operations = self.link.event(event.body, record);
                    out.extend(self.operate(operations));
                }
            }
        }
    }

    fn operate(&mut self, operations: Operations) -> Vec<Output> {
        let mut out = Vec::new();
        for (op, operation) in operations {
            self.checker.operated(&op).expect("a new operation");
            self.connection.operate(op, operation, &mut out);
        }
        out
    }

    fn does(&mut self, operations: Operations) {
        let out = self.operate(operations);
        self.outputs(out);
        self.read();
    }

    /// Takes what the provider has written so far.
    fn read(&mut self) {
        let bytes = self.process.read(self.now);
        self.receive(ProviderInput::Stdout(bytes));
        let ended = |passed: &Passed| matches!(passed, Passed::Event(Body::RunEnded { .. }));
        if let Some(exit) = self.process.exit()
            && !self.link.passed.iter().any(ended)
        {
            let rest = self.process.read(self.now);
            self.receive(ProviderInput::Stdout(rest));
            self.receive(ProviderInput::Exited(exit));
        }
    }

    fn receive(&mut self, input: ProviderInput) {
        let mut out = Vec::new();
        self.connection.receive(input, &mut out);
        self.outputs(out);
    }

    /// Lets the provider do the next thing that it has planned. `false` when it only
    /// waits.
    pub fn next(&mut self) -> bool {
        let Some(wake) = self.process.next_wake() else {
            return false;
        };
        self.now = self.now.max(wake);
        self.read();
        true
    }

    /// Lets the provider go on until the view shows something.
    pub fn until(&mut self, what: &str, shows: impl Fn(&Host) -> bool) {
        while !shows(self.host()) {
            assert!(self.next(), "never seen: {what}");
        }
    }

    /// Lets the provider go on until it only waits.
    pub fn rest(&mut self) {
        while self.next() {}
    }

    /// `name` makes this command from what the view shows now.
    pub fn send(&mut self, name: &str, body: CommandBody) -> Outcome {
        let command = self.link.host.command(name, body);
        self.deliver(command)
    }

    /// A command that was made earlier arrives.
    pub fn deliver(&mut self, command: Input) -> Outcome {
        let (outcome, operations) = self.link.deliver(command);
        self.does(operations);
        outcome
    }

    /// Everything that was on its way to the session arrives.
    pub fn arrive(&mut self) {
        let operations = self.link.arrive();
        self.does(operations);
    }

    /// The provider dies.
    pub fn crash(&mut self) {
        self.process.kill(self.now);
        self.read();
    }

    /// Asks the provider to exit, and lets it.
    pub fn shut_down(&mut self) {
        let shutdown = self.link.shutdown();
        self.does(vec![shutdown]);
        self.rest();
    }
}
