//! The commands of a client, until it is known what became of them.

use zrig_proto::*;

/// What became of a command. Each one is reported once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settled {
    pub command: Command,
    /// `None` means that nobody knows. The command may have had its effect. Show that,
    /// and let the person look before they do it again.
    pub outcome: Option<Outcome>,
}

/// The rules of "Unanswered commands" in the contract.
#[derive(Clone, Debug, Default)]
pub(crate) struct Outbox {
    /// The oldest first.
    sent: Vec<Sent>,
    settled: Vec<Settled>,
}

#[derive(Clone, Debug)]
struct Sent {
    by: ActorId,
    command: Command,
    copies: Copies,
    /// What the host answered, and the last event that it knew of. The answer counts
    /// once the replica has all events up to there, because they can still contradict
    /// it.
    answer: Option<(u64, Outcome)>,
}

/// Which copies of a command the host may have got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Copies {
    /// One, on this connection.
    One,
    /// The connection is lost that had the last one.
    Lost,
    /// Another one, on this connection. An earlier one may have run.
    More,
    /// The receipt that would stop a second dispatch may be gone. So this is never sent
    /// again, whatever happens. Only the state can still show what became of it.
    Doubtful,
}

impl Outbox {
    pub fn add(&mut self, by: ActorId, command: Command) {
        self.sent.push(Sent {
            by,
            command,
            copies: Copies::One,
            answer: None,
        });
    }

    pub fn unsettled(&self) -> impl Iterator<Item = &Command> {
        self.sent.iter().map(|sent| &sent.command)
    }

    pub fn forget(&mut self, id: &CommandId) -> Option<Command> {
        let at = self.sent.iter().position(|sent| sent.command.id == *id)?;
        Some(self.sent.remove(at).command)
    }

    /// The host's answer, given when it had the events up to `sequence`.
    pub fn answered(&mut self, id: &CommandId, sequence: u64, outcome: Outcome) {
        let mut sent = self.sent.iter_mut();
        let Some(sent) = sent.find(|sent| sent.command.id == *id) else {
            return;
        };
        // A refusal speaks only for the copy that it answers. Another one may have run.
        if matches!(outcome, Outcome::Refused { .. }) && sent.copies != Copies::One {
            sent.copies = Copies::Doubtful;
        } else {
            sent.answer = Some((sequence, outcome));
        }
    }

    /// The host does not have the position that the client named. It may have lost the
    /// receipts too, and nothing that it has said about a command counts any more.
    pub fn doubt(&mut self) {
        for sent in &mut self.sent {
            (sent.copies, sent.answer) = (Copies::Doubtful, None);
        }
    }

    pub fn disconnected(&mut self) {
        for sent in &mut self.sent {
            if sent.copies != Copies::Doubtful {
                sent.copies = Copies::Lost;
            }
        }
    }

    /// Nothing more comes from this host.
    pub fn give_up(&mut self) {
        let commands = self.sent.drain(..).map(|sent| sent.command);
        self.settled.extend(commands.map(|command| Settled {
            command,
            outcome: None,
        }));
    }

    /// `state` has the events up to `applied`. `is_all` says that the host has committed
    /// no others.
    pub fn compare(&mut self, state: &State, applied: u64, is_all: bool) {
        for sent in std::mem::take(&mut self.sent) {
            let outcome = match &sent.answer {
                _ if shows(state, &sent.by, &sent.command) => Some(Outcome::Accepted),
                // Nothing removes from the state what a command did. So the log has gone
                // back since this answer, or the replica could not use the event.
                Some((sequence, Outcome::Accepted)) if *sequence <= applied => None,
                Some((sequence, outcome)) if *sequence <= applied => Some(outcome.clone()),
                _ if sent.copies == Copies::Doubtful && is_all => None,
                _ => {
                    self.sent.push(sent);
                    continue;
                }
            };
            let command = sent.command;
            self.settled.push(Settled { command, outcome });
        }
    }

    /// The host has the position that the client named after the connection was lost, so
    /// it has the receipts too.
    pub fn resend(&mut self) -> Vec<Command> {
        let open = |sent: &&mut Sent| sent.copies == Copies::Lost && sent.answer.is_none();
        let open = self.sent.iter_mut().filter(open);
        let copies = open.map(|sent| {
            sent.copies = Copies::More;
            sent.command.clone()
        });
        copies.collect()
    }

    pub fn settled(&mut self) -> Vec<Settled> {
        std::mem::take(&mut self.settled)
    }
}

/// Whether the effect of the command is in the state. Then it was accepted.
fn shows(state: &State, actor: &ActorId, command: &Command) -> bool {
    let is_it = |by: &ActorId, id: &CommandId| by == actor && *id == command.id;
    match &command.body {
        CommandBody::Submit(_) => state.items.iter().any(|item| {
            let origin = item.by.as_ref().zip(item.command.as_ref());
            origin.is_some_and(|(by, id)| is_it(by, id))
        }),
        CommandBody::Decide(_) => {
            let decisions = state.requests.iter().filter_map(|r| r.decision.as_ref());
            decisions.into_iter().any(|d| is_it(&d.by, &d.command))
        }
        CommandBody::Interrupt(_) => {
            let interrupts = state.turns.iter().flat_map(|turn| &turn.interrupts);
            interrupts.into_iter().any(|i| is_it(&i.by, &i.command))
        }
        CommandBody::Other(_) => false,
    }
}
