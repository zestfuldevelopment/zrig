//! One client's side of a session: the core replica, and the commands sent
//! and not yet answered. No session state is derived here.

use std::io;

use zrig_core::proto::*;
use zrig_core::{Replica, Sync, check_decide};

/// Something that happened to our commands, for the person to hear about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Our answer to this request was not the one committed.
    Lost(RequestId),
    Rejected(Reason),
    /// Not evaluated: nothing happened.
    Refused(Reason),
    /// This many commands will never get a result.
    Unknown(usize),
}

/// What a frame from the host leads to.
#[derive(Debug, Default)]
pub struct Reaction {
    pub send: Vec<ClientFrame>,
    pub notes: Vec<Note>,
    /// Text of a message the host turned down, to give back to its author.
    pub returned: Option<String>,
}

pub struct Client {
    replica: Replica,
    actor: Option<ActorId>,
    outbox: Vec<Command>,
    /// A new connection has to repeat what is still unanswered.
    resend: bool,
    /// The number of the attach whose answer is still to come.
    asking: Option<u64>,
    dropped: bool,
    new_id: Box<dyn FnMut() -> CommandId>,
}

impl Client {
    /// `new_id` must return an ID never used before in this session.
    pub fn new(session: SessionId, new_id: impl FnMut() -> CommandId + 'static) -> Self {
        Self {
            replica: Replica::new(session),
            actor: None,
            outbox: Vec::new(),
            resend: false,
            asking: None,
            dropped: false,
            new_id: Box::new(new_id),
        }
    }

    pub fn session(&self) -> &SessionId {
        self.replica.session()
    }

    pub fn state(&self) -> &State {
        self.replica.state()
    }

    pub fn sync(&self) -> &Sync {
        self.replica.sync()
    }

    pub fn cursor(&self) -> Option<&Cursor> {
        self.replica.cursor()
    }

    /// Who the host takes this connection to be.
    pub fn actor(&self) -> Option<&ActorId> {
        self.actor.as_ref()
    }

    pub fn awaiting(&self) -> &[Command] {
        &self.outbox
    }

    pub fn awaiting_decision(&self, request: &RequestId) -> bool {
        self.outbox
            .iter()
            .any(|c| matches!(&c.body, CommandBody::Decide(d) if d.request == *request))
    }

    /// What the core says is allowed and why not.
    pub fn controls(&self) -> Controls {
        match &self.actor {
            Some(actor) => self.replica.controls(actor),
            None => Controls::default(),
        }
    }

    /// Why core would take no answer to this request from anyone, whatever the
    /// state of the connection.
    pub fn unanswerable(&self, request: &Request) -> Option<Reason> {
        let actor = self.actor.as_ref()?;
        match check_decide(self.state(), actor, &request.id, request.revision) {
            Err(
                reason @ (Reason::ExpandsAccess
                | Reason::NotAnswerable
                | Reason::Unsupported
                | Reason::Interrupted
                | Reason::TurnEnded
                | Reason::UnknownTurn),
            ) => Some(reason),
            _ => None,
        }
    }

    /// The only source of offered actions, for both modes: what the core
    /// allows, less what is already on its way. Never built from text.
    pub fn offered(&self) -> Vec<Action> {
        let mut actions = self.controls().actions;
        actions.retain(|action| match action {
            Action::Submit => true,
            Action::Interrupt { turn } => !self
                .outbox
                .iter()
                .any(|c| matches!(&c.body, CommandBody::Interrupt(i) if i.turn == *turn)),
            Action::Decide { request, .. } => !self.awaiting_decision(request),
        });
        actions
    }

    /// Nothing has arrived yet and nothing has gone wrong.
    pub fn connecting(&self) -> bool {
        !self.dropped
            && self.cursor().is_none()
            && matches!(
                self.sync(),
                Sync::CatchingUp { .. }
                    | Sync::Closed {
                        reason: CloseReason::Disconnected
                    }
            )
    }

    /// The connection dropped without a `closed` frame.
    pub fn disconnected(&mut self) {
        self.dropped = true;
        self.asking = None;
        self.replica.disconnected();
    }

    /// The host sent a frame that could not be read. It may have been an event,
    /// so the next attach starts from nothing. The connection has to be dropped.
    pub fn unreadable(&mut self) {
        self.asking = None;
        self.replica.unreadable();
    }

    fn ask(&mut self) -> ClientFrame {
        let attach = self.replica.attach();
        self.asking = Some(attach.attach);
        ClientFrame::Attach(attach)
    }

    /// The attach to send when events were lost or the state cannot be
    /// continued. Call it after taking frames; it answers once for each cause.
    pub fn recover(&mut self) -> Option<ClientFrame> {
        matches!(self.sync(), Sync::Gap { .. } | Sync::Resync { .. }).then(|| self.ask())
    }

    pub fn receive(&mut self, frame: HostFrame) -> Reaction {
        let mut out = Reaction::default();
        match &frame {
            HostFrame::Welcome(welcome) => {
                self.actor = Some(welcome.actor.clone());
                self.resend = true;
                out.send.push(self.ask());
                return out;
            }
            HostFrame::Attached(attached) if attached.session == *self.session() => {
                let incarnation = attached.incarnation.clone();
                let diverged = attached.next == Next::Diverged;
                let expected = self.asking == Some(attached.attach);
                self.replica.receive(frame.clone());
                // An answer to an earlier attach, or one the replica could not
                // use, says nothing about what became of our commands.
                if !expected || matches!(self.sync(), Sync::Resync { .. }) {
                    return out;
                }
                self.asking = None;
                // Without the record of the first attempt a repeat could run twice.
                let before = self.outbox.len();
                self.outbox
                    .retain(|c| !diverged && c.incarnation == incarnation);
                let dropped = before - self.outbox.len();
                if dropped > 0 {
                    out.notes.push(Note::Unknown(dropped));
                }
                if std::mem::take(&mut self.resend) {
                    out.send
                        .extend(self.outbox.iter().cloned().map(ClientFrame::Command));
                }
                return out;
            }
            HostFrame::Result(result) if result.session == *self.session() => {
                let result = result.clone();
                self.replica.receive(frame);
                self.settle(result, &mut out);
                return out;
            }
            HostFrame::Closed(closed) => {
                self.asking = None;
                let last = matches!(
                    closed.reason,
                    CloseReason::Revoked
                        | CloseReason::Unauthorized
                        | CloseReason::UnsupportedSchema
                );
                if last && !self.outbox.is_empty() {
                    out.notes.push(Note::Unknown(self.outbox.len()));
                    self.outbox.clear();
                }
            }
            _ => {}
        }
        self.replica.receive(frame);
        out
    }

    /// What to do about a frame that could not be handed over. `None` leaves it
    /// to be sent again. A command that can never be sent is forgotten, and the
    /// text of a message is returned for its author.
    pub fn unsent(&mut self, frame: &ClientFrame, error: &io::Error) -> Option<Option<String>> {
        let ClientFrame::Command(command) = frame else {
            return None;
        };
        if error.kind() != io::ErrorKind::InvalidInput {
            return None;
        }
        let at = self.outbox.iter().position(|c| c.id == command.id)?;
        match self.outbox.remove(at).body {
            CommandBody::Submit(submit) => Some(Some(submit.text)),
            _ => Some(None),
        }
    }

    fn settle(&mut self, result: CommandResult, out: &mut Reaction) {
        let Some(at) = self.outbox.iter().position(|c| c.id == result.command) else {
            return;
        };
        let command = self.outbox.remove(at);
        let note = match result.outcome {
            Outcome::Accepted => return,
            Outcome::Rejected { reason } => match (&reason, &command.body) {
                (Reason::AlreadyDecided, CommandBody::Decide(d)) => Note::Lost(d.request.clone()),
                _ => Note::Rejected(reason),
            },
            Outcome::Refused { reason } => Note::Refused(reason),
        };
        if let CommandBody::Submit(submit) = command.body {
            out.returned = Some(submit.text);
        }
        out.notes.push(note);
    }

    fn command(&mut self, body: CommandBody) -> Option<ClientFrame> {
        let command = Command {
            schema: SCHEMA,
            session: self.session().clone(),
            incarnation: self.cursor()?.incarnation.clone(),
            id: (self.new_id)(),
            body,
        };
        self.outbox.push(command.clone());
        Some(ClientFrame::Command(command))
    }

    /// `None` when the action is not offered now.
    pub fn submit(&mut self, text: String) -> Option<ClientFrame> {
        if !self.offered().contains(&Action::Submit) {
            return None;
        }
        self.command(CommandBody::Submit(Submit { text }))
    }

    /// `revision` and `digest` are those of the request as it was shown.
    pub fn decide(
        &mut self,
        request: RequestId,
        revision: u64,
        digest: String,
        answer: Answer,
    ) -> Option<ClientFrame> {
        let wanted = Action::Decide {
            request: request.clone(),
            revision,
        };
        if !self.offered().contains(&wanted) {
            return None;
        }
        self.command(CommandBody::Decide(Decide {
            request,
            revision,
            digest,
            answer,
        }))
    }

    /// Interrupts the latest turn that can be interrupted.
    pub fn interrupt(&mut self) -> Option<ClientFrame> {
        let turn = self
            .offered()
            .into_iter()
            .rev()
            .find_map(|action| match action {
                Action::Interrupt { turn } => Some(turn),
                _ => None,
            })?;
        self.command(CommandBody::Interrupt(Interrupt { turn }))
    }
}
