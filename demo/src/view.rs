//! A simulated client: a connection to the host, the replica it feeds, and
//! every event it was sent.

use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};
use zrig_client::connect::{Connection, Incoming, Target};
use zrig_core::Replica;
use zrig_core::proto::{
    ActorId, ClientFrame, Command, CommandBody, CommandId, CommandResult, HostFrame, Outcome,
    SessionId, State,
};

/// How long anything that is waited for may take.
const PATIENCE: Duration = Duration::from_secs(30);

/// What a client keeps while it is away.
pub struct Left {
    pub replica: Replica,
    /// The events sent to it over every connection, in the order they arrived.
    pub events: Vec<Value>,
    /// How often it was sent a whole copy of the state instead.
    pub snapshots: usize,
    /// Commands that a step asks about, which may be turned down.
    contested: BTreeSet<CommandId>,
    /// What became of those, until the step has asked.
    answers: Vec<(CommandId, Option<Outcome>)>,
    /// The commands that the replica had sent again.
    pub resent: Vec<CommandId>,
    /// Every answer to a command that was read.
    pub replies: Vec<CommandResult>,
}

pub struct View {
    /// None while it is disconnected.
    connection: Option<Connection>,
    incoming: Receiver<Incoming>,
    actor: ActorId,
    pub had: Left,
}

impl View {
    pub fn attach(target: Target, actor: ActorId, session: SessionId) -> Result<Self, String> {
        let had = Left {
            replica: Replica::new(session),
            events: Vec::new(),
            snapshots: 0,
            contested: BTreeSet::new(),
            answers: Vec::new(),
            resent: Vec::new(),
            replies: Vec::new(),
        };
        Self::resume(target, actor, had)
    }

    /// Comes back with what it had.
    pub fn resume(target: Target, actor: ActorId, had: Left) -> Result<Self, String> {
        let (_, incoming) = channel();
        let mut view = Self {
            connection: None,
            incoming,
            actor,
            had,
        };
        view.reconnect(target)?;
        Ok(view)
    }

    /// Drops the connection, and keeps what it has.
    pub fn disconnect(&mut self) {
        self.connection = None;
        self.had.replica.disconnected();
    }

    pub fn reconnect(&mut self, target: Target) -> Result<(), String> {
        let (deliver, incoming) = channel();
        let connection = Connection::start(target, move |frame| deliver.send(frame).is_ok())
            .map_err(|error| format!("no connection: {error}"))?;
        (self.connection, self.incoming) = (Some(connection), incoming);
        Ok(())
    }

    /// Drops the connection, and returns what it has.
    pub fn leave(mut self) -> Left {
        self.disconnect();
        self.had
    }

    pub fn state(&self) -> &State {
        self.had.replica.state()
    }

    pub fn had_replica(&self) -> &Replica {
        &self.had.replica
    }

    /// Takes what the host sends until it has been quiet for `quiet`.
    pub fn drain(&mut self, quiet: Duration) -> Result<(), String> {
        while let Ok(incoming) = self.incoming.recv_timeout(quiet) {
            self.take(incoming)?;
        }
        Ok(())
    }

    /// The sequence of the last event applied.
    pub fn cursor(&self) -> u64 {
        self.had
            .replica
            .cursor()
            .map_or(0, |cursor| cursor.sequence)
    }

    /// Takes what the host sends until `ready`.
    pub fn until(&mut self, what: &str, ready: impl Fn(&Replica) -> bool) -> Result<(), String> {
        let deadline = Instant::now() + PATIENCE;
        while !ready(&self.had.replica) {
            self.next(deadline, what)?;
        }
        Ok(())
    }

    /// Takes one thing that the host sent.
    fn next(&mut self, deadline: Instant, what: &str) -> Result<(), String> {
        let wait = deadline.saturating_duration_since(Instant::now());
        let incoming = self
            .incoming
            .recv_timeout(wait)
            .map_err(|_| format!("{} waited in vain for {what}", self.actor.as_str()))?;
        self.take(incoming)
    }

    /// Sends a command made from what the replica shows.
    pub fn send(&mut self, body: CommandBody) -> Result<(), String> {
        let command = self.command(body)?;
        self.transmit(command)
    }

    /// Makes a command from what the replica shows now, to be delivered later or
    /// not at all. It may be turned down: [`Self::answered`] tells.
    pub fn prepare(&mut self, body: CommandBody) -> Result<Command, String> {
        let command = self.command(body)?;
        self.had.contested.insert(command.id.clone());
        Ok(command)
    }

    pub fn deliver(&mut self, command: &Command) -> Result<(), String> {
        self.transmit(command.clone())
    }

    /// What became of a prepared command. `None` if nobody knows.
    pub fn answered(&mut self, command: &Command) -> Result<Option<Outcome>, String> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let answers = &mut self.had.answers;
            if let Some(at) = answers.iter().position(|(id, _)| *id == command.id) {
                return Ok(answers.remove(at).1);
            }
            self.next(deadline, "an answer to its command")?;
        }
    }

    /// The host's answer to this command, from any connection.
    pub fn reply(&mut self, command: &Command) -> Result<CommandResult, String> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let mut replies = self.had.replies.iter();
            if let Some(reply) = replies.find(|reply| reply.command == command.id) {
                return Ok(reply.clone());
            }
            self.next(deadline, "a reply to its command")?;
        }
    }

    fn command(&mut self, body: CommandBody) -> Result<Command, String> {
        let id = uuid::Uuid::new_v4().to_string();
        let id = CommandId::new(id).map_err(|error| format!("{error:?}"))?;
        self.had
            .replica
            .command(&self.actor, id, body)
            .ok_or_else(|| "the replica is not live, or the actor has no access".into())
    }

    fn transmit(&mut self, command: Command) -> Result<(), String> {
        self.connection
            .as_ref()
            .ok_or("disconnected")?
            .send(&ClientFrame::Command(command))
            .map_err(|error| format!("not sent: {error}"))
    }

    /// Fails with one line for each command that was not accepted.
    fn heard(&mut self) -> Result<(), String> {
        let who = self.actor.as_str();
        let mut settled = self.had.replica.settled();
        settled.retain(|settled| {
            let asked = self.had.contested.remove(&settled.command.id);
            if asked {
                let answer = (settled.command.id.clone(), settled.outcome.clone());
                self.had.answers.push(answer);
            }
            !asked
        });
        let lines: Vec<String> = settled
            .into_iter()
            .filter_map(|settled| {
                let what = match settled.command.body {
                    CommandBody::Submit(_) => "message",
                    CommandBody::Decide(_) => "answer",
                    CommandBody::Interrupt(_) => "interrupt",
                    CommandBody::Other(_) => "command",
                };
                match settled.outcome {
                    Some(Outcome::Accepted) => None,
                    Some(Outcome::Rejected { reason }) => {
                        Some(format!("{who}'s {what} was rejected: {reason:?}"))
                    }
                    Some(Outcome::Refused { reason }) => Some(format!(
                        "{who}'s {what} was refused, nothing happened: {reason:?}"
                    )),
                    None => Some(format!("what became of {who}'s {what} is unknown")),
                }
            })
            .collect();
        if lines.is_empty() {
            Ok(())
        } else {
            Err(lines.join("\n"))
        }
    }

    fn take(&mut self, incoming: Incoming) -> Result<(), String> {
        let frame = match incoming {
            Incoming::Frame(frame) => *frame,
            Incoming::Unreadable => return Err("the host sent an unreadable frame".into()),
            Incoming::Disconnected => {
                self.had.replica.disconnected();
                return Ok(());
            }
        };
        match &frame {
            HostFrame::Welcome(_) => {
                let attach = self.had.replica.attach();
                self.connection
                    .as_ref()
                    .ok_or("disconnected")?
                    .send(&ClientFrame::Attach(attach))
                    .map_err(|error| format!("not attached: {error}"))?;
            }
            HostFrame::Event(event) => {
                let event = serde_json::to_value(event).map_err(|error| error.to_string())?;
                self.had.events.push(event);
            }
            HostFrame::Snapshot(_) => self.had.snapshots += 1,
            HostFrame::Result(result) => self.had.replies.push(result.clone()),
            _ => {}
        }
        self.had.replica.receive(frame);
        // Only after a lost connection, and only what the replica names.
        for command in self.had.replica.resend() {
            self.had.resent.push(command.id.clone());
            self.transmit(command)?;
        }
        self.heard()
    }
}
