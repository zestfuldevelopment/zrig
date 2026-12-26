//! One client's side of a session: the core replica. It keeps the commands that
//! were sent and says what became of each, so there is no list of them here, and
//! no session state is derived.

use std::io;

use zrig_core::proto::*;
use zrig_core::{Delivery, Replica, Settled, Sync, check_decide};

/// Something that happened to our commands, for the person to hear about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Our answer to this request was not the one committed.
    Lost(RequestId),
    Rejected(Reason),
    /// Not evaluated: nothing happened.
    Refused(CommandBody, Reason),
    /// Nobody knows what became of it. It may have had its effect.
    Unknown(CommandBody),
}

/// What a frame from the host leads to.
#[derive(Debug, Default)]
pub struct Reaction {
    pub send: Vec<ClientFrame>,
    /// What became of commands, each with the sequence of the newest step there
    /// was when it was sent, if that step is part of this history.
    pub notes: Vec<(Note, Option<u64>)>,
    /// Text of the messages the host turned down, to give back to their author.
    pub returned: Vec<String>,
    /// The host did not confirm where this client was, so the session is loaded
    /// again, and nothing from before holds for what comes.
    pub unconfirmed: bool,
}

/// The sequence of the newest tool, request or message.
pub(crate) fn newest(state: &State) -> u64 {
    let items = state.items.iter().map(|i| i.sequence);
    let requests = state.requests.iter().map(|r| r.sequence);
    items.chain(requests).max().unwrap_or(0)
}

pub struct Client {
    replica: Replica,
    actor: Option<ActorId>,
    /// The host has the position that the latest attach named.
    confirmed: bool,
    dropped: bool,
    /// For each open command, the newest step there was when it was sent.
    sent: Vec<(CommandId, u64)>,
    stopped: bool,
    new_id: Box<dyn FnMut() -> CommandId>,
}

impl Client {
    /// `new_id` must return a new random ID each time: the replica makes no
    /// command with one that was used before.
    pub fn new(session: SessionId, new_id: impl FnMut() -> CommandId + 'static) -> Self {
        Self {
            replica: Replica::new(session),
            actor: None,
            confirmed: false,
            dropped: false,
            sent: Vec::new(),
            stopped: false,
            new_id: Box::new(new_id),
        }
    }

    /// For a view of a session that has no host, as it was stored. It takes the same way as
    /// from a host that then closes. Nothing is offered, and nothing can be sent. `None` if
    /// this version cannot make sense of it. `me` is who the host takes such a view to be.
    pub fn stopped(mut stored: Snapshot, me: ActorId) -> Option<Self> {
        let nobody = || unreachable!("a stopped session offers no command");
        let mut client = Self::new(stored.session.clone(), nobody);
        client.stopped = true;
        client.actor = Some(me);
        let attach = client.replica.attach().attach;
        stored.attach = attach;
        let attached = Attached {
            session: stored.session.clone(),
            attach,
            incarnation: stored.cursor.incarnation.clone(),
            head: stored.cursor.sequence,
            next: Next::Snapshot,
        };
        let reason = CloseReason::HostStopping;
        for frame in [
            HostFrame::Attached(attached),
            HostFrame::Snapshot(stored),
            HostFrame::Closed(Closed { reason }),
        ] {
            client.receive(frame);
        }
        client.cursor().is_some().then_some(client)
    }

    /// Whether this is a session without a host.
    pub fn is_stopped(&self) -> bool {
        self.stopped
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

    /// Commands whose outcome this client has not learned. Leaving now, it
    /// never will.
    pub fn unsettled(&self) -> impl Iterator<Item = &Command> {
        self.replica.unsettled()
    }

    pub fn awaiting_decision(&self, request: &RequestId) -> bool {
        self.unsettled()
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
                | Reason::UnsupportedRequest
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
                .unsettled()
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
        if let HostFrame::Welcome(welcome) = &frame {
            self.actor = Some(welcome.actor.clone());
            out.send.push(self.ask());
            return out;
        }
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
            out.unconfirmed = !confirmed;
            if !confirmed {
                // Where a command was sent has no meaning from here on.
                self.sent.clear();
            }
        }
        let again = self.replica.resend().into_iter();
        out.send.extend(again.map(ClientFrame::Command));
        self.hear(&mut out);
        out
    }

    /// Takes from the replica what became of commands, and notes what the
    /// person has to hear.
    pub(crate) fn hear(&mut self, out: &mut Reaction) {
        for Settled { command, outcome } in self.replica.settled() {
            let sent = self.sent.iter().position(|(id, _)| *id == command.id);
            let sent = sent.map(|at| self.sent.swap_remove(at).1);
            let note = match &outcome {
                Some(Outcome::Accepted) => continue,
                Some(Outcome::Rejected { reason }) => match (reason, &command.body) {
                    (Reason::AlreadyDecided, CommandBody::Decide(d)) => {
                        Note::Lost(d.request.clone())
                    }
                    _ => Note::Rejected(reason.clone()),
                },
                Some(Outcome::Refused { reason }) => {
                    Note::Refused(command.body.clone(), reason.clone())
                }
                None => Note::Unknown(command.body.clone()),
            };
            // What may have run is not offered for sending again.
            if outcome.is_some()
                && let CommandBody::Submit(submit) = command.body
            {
                out.returned.push(submit.text);
            }
            out.notes.push((note, sent));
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
        self.sent.retain(|(id, _)| *id != command.id);
        match self.replica.forget(&command.id)?.body {
            CommandBody::Submit(submit) => Some(Some(submit.text)),
            _ => Some(None),
        }
    }

    fn command(&mut self, body: CommandBody) -> Option<ClientFrame> {
        let actor = self.actor.as_ref()?;
        let command = self.replica.command(actor, (self.new_id)(), body)?;
        self.sent
            .push((command.id.clone(), newest(self.replica.state())));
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

    /// The turn that runs, as far as the last state says. None once the host has
    /// closed for good: nothing more is coming, and leaving is all there is.
    pub fn running_turn(&self) -> Option<&Turn> {
        let over = matches!(self.sync(), Sync::Closed { reason } if reason.is_final());
        let latest = self.state().turns.last().filter(|_| !over);
        latest.filter(|turn| turn.outcome.is_none())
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// RIG-CMD-001: the replica holds a command only until it is settled, and
    /// the client takes each as it is.
    #[test]
    fn rig_cmd_001_nothing_is_left_in_the_replica_once_a_command_is_settled() {
        let answers = [
            json!({"status": "refused", "reason": "overloaded"}),
            // Accepted, and the state does not show it: unknown.
            json!({"status": "accepted", "sequence": 1}),
        ];
        for mut answer in answers {
            let session = "ses_1".parse().unwrap();
            let mut client = Client::new(session, || "cmd_1".parse().unwrap());
            let actor = json!({"id": "me", "label": "Me", "can": ["submit"],
                "revoked": false, "fence": "e1"});
            let host = [
                json!({"kind": "welcome", "body": {"schema": 0, "actor": "me"}}),
                json!({"kind": "attached", "body": {"session": "ses_1", "attach": 1,
                    "incarnation": "inc_1", "head": 1, "next": "snapshot"}}),
                json!({"kind": "snapshot", "body": {"schema": 0, "session": "ses_1", "attach": 1,
                    "cursor": {"incarnation": "inc_1", "sequence": 1}, "event": "e1",
                    "state": {"actors": [actor], "run": {"id": 1, "label": "Fake provider",
                        "status": "ready", "capabilities": {}}, "turns": [], "items": [],
                        "requests": [], "unsupported": []}}}),
            ];
            for frame in host {
                client.receive(serde_json::from_value(frame).unwrap());
            }
            client.submit("hello".into()).expect("sending is offered");
            assert_eq!(client.unsettled().count(), 1);

            answer["session"] = json!("ses_1");
            answer["command"] = json!("cmd_1");
            let frame = json!({"kind": "result", "body": answer});
            let reaction = client.receive(serde_json::from_value(frame).unwrap());
            assert_eq!(reaction.notes.len(), 1);
            assert_eq!(client.unsettled().count(), 0);
            assert!(client.replica.settled().is_empty());
        }
    }
}
