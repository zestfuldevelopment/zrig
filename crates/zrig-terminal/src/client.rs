//! One client's side of a session: the core replica, and the commands sent
//! and not yet answered. No session state is derived here.

use std::io;

use zrig_core::proto::*;
use zrig_core::{Delivery, Replica, Sync, check_decide};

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
    /// Never to be sent again. What became of them is told once the state is
    /// current.
    doubtful: Vec<Command>,
    /// The host has the position that the latest attach named.
    confirmed: bool,
    /// A new connection has to repeat what is still unanswered.
    resend: bool,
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
            doubtful: Vec::new(),
            confirmed: false,
            resend: false,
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

    /// Commands whose outcome this client has not learned. Leaving now, it
    /// never will.
    pub fn unanswered(&self) -> usize {
        self.outbox.len() + self.doubtful.len()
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
        self.replica.disconnected();
    }

    /// The host sent a frame that could not be read. It may have been an event,
    /// so the next attach starts from nothing. The connection has to be dropped.
    pub fn unreadable(&mut self) {
        self.confirmed = false;
        self.replica.unreadable();
    }

    fn ask(&mut self) -> ClientFrame {
        self.confirmed = false;
        ClientFrame::Attach(self.replica.attach())
    }

    /// Whether unanswered commands may be sent again: the host has confirmed the
    /// position that the latest attach named (RIG-CMD-001).
    pub fn may_resend(&self) -> bool {
        self.confirmed
    }

    /// The attach to send when events were lost or the state cannot be
    /// continued. Call it after taking frames; it answers once for each cause.
    pub fn recover(&mut self) -> Option<ClientFrame> {
        matches!(self.sync(), Sync::Gap { .. } | Sync::Resync { .. }).then(|| self.ask())
    }

    pub fn receive(&mut self, frame: HostFrame) -> Reaction {
        let mut out = Reaction::default();
        let result = match &frame {
            HostFrame::Welcome(welcome) => {
                self.actor = Some(welcome.actor.clone());
                self.resend = true;
                out.send.push(self.ask());
                return out;
            }
            HostFrame::Result(result) if result.session == *self.session() => Some(result.clone()),
            HostFrame::Closed(closed) => {
                let unanswered = self.outbox.len() + self.doubtful.len();
                if closed.reason.is_final() && unanswered > 0 {
                    out.notes.push(Note::Unknown(unanswered));
                    self.outbox.clear();
                    self.doubtful.clear();
                }
                None
            }
            _ => None,
        };
        #[cfg(feature = "dump")]
        let (before, snapshot) = (
            self.cursor().cloned(),
            matches!(frame, HostFrame::Snapshot(_)),
        );
        let delivery = self.replica.receive(frame);
        #[cfg(feature = "dump")]
        if let Some(viewer) = &self.actor
            && (snapshot || self.replica.checkpoint(viewer).cursor != before)
        {
            crate::dump::write(&self.replica, self.session(), viewer);
        }
        if let Delivery::Attached { confirmed } = delivery {
            self.confirmed = confirmed;
            if !confirmed {
                // The receipt that would stop a second run may be gone.
                self.doubtful.append(&mut self.outbox);
            } else if std::mem::take(&mut self.resend) {
                out.send
                    .extend(self.outbox.iter().cloned().map(ClientFrame::Command));
            }
        }
        // A result that stops the replica contradicts what came before it, so
        // it settles nothing.
        if let Some(result) = result
            && delivery != Delivery::Stopped
        {
            self.settle(result, &mut out);
        }
        self.reconcile(&mut out);
        out
    }

    /// Once the state is current: a command it shows was accepted, and one that
    /// will not be sent again and is not there has an unknown outcome.
    fn reconcile(&mut self, out: &mut Reaction) {
        let (Sync::Live, Some(actor)) = (self.replica.sync(), &self.actor) else {
            return;
        };
        let state = self.replica.state();
        let shown = |command: &Command| {
            let (id, items) = (&command.id, state.items.iter());
            match &command.body {
                CommandBody::Submit(_) => items
                    .filter(|i| i.by.as_ref() == Some(actor))
                    .any(|i| i.command.as_ref() == Some(id)),
                CommandBody::Decide(_) => state
                    .requests
                    .iter()
                    .filter_map(|r| r.decision.as_ref())
                    .any(|d| d.by == *actor && d.command == *id),
                CommandBody::Interrupt(_) => state
                    .turns
                    .iter()
                    .flat_map(|t| &t.interrupts)
                    .any(|i| i.by == *actor && i.command == *id),
                CommandBody::Other(_) => false,
            }
        };
        self.outbox.retain(|command| !shown(command));
        self.doubtful.retain(|command| !shown(command));
        if !self.doubtful.is_empty() {
            out.notes.push(Note::Unknown(self.doubtful.len()));
            self.doubtful.clear();
        }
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
        let named = |c: &Command| c.id == result.command;
        let command = if let Some(at) = self.outbox.iter().position(named) {
            self.outbox.remove(at)
        } else if let Some(at) = self.doubtful.iter().position(named) {
            self.doubtful.remove(at)
        } else {
            return;
        };
        // These say nothing about an earlier copy, which may have run.
        if matches!(
            result.outcome,
            Outcome::Refused {
                reason: Reason::Fenced | Reason::WrongIncarnation
            }
        ) {
            self.doubtful.push(command);
            return;
        }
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
        let actor = self.actor.as_ref()?;
        let command = self.replica.command(actor, (self.new_id)(), body)?;
        self.outbox.push(command.clone());
        Some(ClientFrame::Command(command))
    }

    /// `None` when the action is not offered now, or the message is blank: a
    /// host refuses to read a blank one.
    pub fn submit(&mut self, text: String) -> Option<ClientFrame> {
        if text.trim().is_empty() || !self.offered().contains(&Action::Submit) {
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
