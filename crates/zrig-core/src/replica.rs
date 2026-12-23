//! A client's copy of one session.

use crate::outbox::{Outbox, Settled};
use crate::project;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zrig_proto::*;

/// How many events up to the cursor, and how many ends of commits, are kept to
/// compare with what arrives later.
const RECENT: usize = 256;
/// How many events are held while an earlier one is missing. Beyond this they
/// are dropped and arrive again after the client attaches again.
const HELD: usize = 1024;

/// How the replica stands relative to the host. Actions are offered only in
/// [`Sync::Live`].
///
/// `Gap` and `Resync` ask the client to send [`Replica::attach`] once. Both turn
/// into `CatchingUp` when it does, so a client needs no memory of having asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Sync {
    /// Everything the host is known to have committed has been applied.
    Live,
    /// Waiting for a snapshot, or for events up to `head`.
    CatchingUp { head: u64 },
    /// The events from `missing` on were lost. Attach again.
    Gap { missing: u64 },
    /// The state cannot be continued. Attach again, which starts from nothing.
    Resync { reason: ResyncReason },
    /// The connection is gone. `Disconnected` is the client's own observation.
    /// Every other reason came from the host.
    Closed { reason: CloseReason },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResyncReason {
    /// One sequence with two events, or one event ID at two sequences.
    Conflict,
    /// Something from another incarnation than the one attached to.
    Incarnation,
    /// The host broke the contract in another way. Examples are a snapshot that
    /// goes back, a commit without its end and a frame that cannot be read.
    Invalid,
}

/// What happened to one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The latest attach was answered. `confirmed` says that the host has the
    /// position that the attach named. See [`Replica::resend`] for what this means
    /// for commands.
    Attached {
        confirmed: bool,
    },
    /// The state moved forward by this many events, or to a snapshot.
    Applied(usize),
    Duplicate,
    /// Kept until the events before it and the rest of its commit arrive.
    Held,
    /// Nothing was applied and nothing waits to be. What the frame said may still
    /// count against a later one.
    Ignored,
    /// The replica stopped. See [`Replica::sync`].
    Stopped,
}

/// Everything a view shows, in the form the golden fixtures compare.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Left out before the first attach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Cursor>,
    pub sync: Sync,
    pub state: State,
    #[serde(flatten)]
    pub controls: Controls,
}

/// What the replica takes from the host.
#[derive(Clone, Debug)]
enum Phase {
    /// Nothing, until an attach is answered.
    Closed(CloseReason),
    /// The same. The state cannot be continued.
    Stopped(ResyncReason),
    /// A snapshot of this incarnation, which is due.
    Snapshot(IncarnationId),
    /// Events that follow the cursor, or a newer snapshot.
    Events,
}

#[derive(Clone, Debug)]
pub struct Replica {
    session: SessionId,
    phase: Phase,
    /// The number of the latest attach.
    attach: u64,
    /// While the latest attach has no answer: whether it named a position.
    asked: Option<bool>,

    /// Always between two commits.
    state: State,
    cursor: Option<Cursor>,
    /// Whether the host may continue from the cursor. Once this is false, only a
    /// start from nothing can help, whatever arrives and however often the
    /// connection drops.
    continues: bool,

    /// The highest sequence known to be committed.
    head: u64,
    /// The highest sequence that should have arrived by now, because the host
    /// has sent it or a later one, or a result that comes after it.
    due: u64,
    /// The events that the host sent in this history, by sequence, whether they
    /// were applied or not. A history goes on for as long as the host confirms the
    /// position that an attach names.
    events: BTreeMap<u64, Event>,
    /// Where the host said in this history that a commit ends, in a result, in a
    /// snapshot or as the head. A snapshot also names the event there.
    ends: BTreeMap<u64, Option<EventId>>,
    /// Which events after the cursor came since the last attach was answered. They
    /// wait for an earlier one or for the end of their commit. Any others after
    /// the cursor only serve to compare.
    held: BTreeSet<u64>,

    outbox: Outbox,
    sync: Sync,
}

impl Replica {
    pub fn new(session: SessionId) -> Self {
        let reason = CloseReason::Disconnected;
        Self {
            session,
            phase: Phase::Closed(reason.clone()),
            attach: 0,
            asked: None,
            state: State::default(),
            cursor: None,
            continues: false,
            head: 0,
            due: 0,
            events: BTreeMap::new(),
            ends: BTreeMap::new(),
            held: BTreeSet::new(),
            outbox: Outbox::default(),
            sync: Sync::Closed { reason },
        }
    }

    pub fn session(&self) -> &SessionId {
        &self.session
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn cursor(&self) -> Option<&Cursor> {
        self.cursor.as_ref()
    }

    pub fn sync(&self) -> &Sync {
        &self.sync
    }

    /// The frame that starts or recovers delivery. Send it once. From here on
    /// only the answer to this attach counts, not one to an earlier attach.
    pub fn attach(&mut self) -> Attach {
        // Only a snapshot can help after an event that this version does not
        // know and may not skip.
        let continues = self.continues && !project::is_frozen(&self.state);
        let after = match (&self.cursor, self.id_at(self.applied())) {
            (Some(cursor), Some(event)) if continues => Some(Position {
                cursor: cursor.clone(),
                event: event.clone(),
            }),
            _ => None,
        };
        self.attach += 1;
        self.asked = Some(after.is_some());
        self.settle();
        Attach {
            session: self.session.clone(),
            attach: self.attach,
            after,
        }
    }

    /// The connection dropped without a `closed` frame.
    pub fn disconnected(&mut self) {
        match self.phase {
            Phase::Closed(_) => self.asked = None,
            _ => self.close(CloseReason::Disconnected),
        }
        self.settle();
    }

    /// The host sent a frame that cannot be read. It may have been an event or the
    /// answer to an attach, so the state cannot be continued.
    pub fn unreadable(&mut self) -> Delivery {
        let closed = match &self.phase {
            Phase::Closed(_) if self.asked.is_none() => return Delivery::Ignored,
            Phase::Closed(reason) if reason.is_final() => Some(reason.clone()),
            _ => None,
        };
        let delivery = self.stop(ResyncReason::Invalid);
        if let Some(reason) = closed {
            self.close(reason);
        }
        self.settle();
        delivery
    }

    pub fn receive(&mut self, frame: HostFrame) -> Delivery {
        if self.is_revoked() {
            return Delivery::Ignored;
        }
        let delivery = match frame {
            HostFrame::Attached(attached) if attached.session == self.session => {
                self.attached(attached)
            }
            HostFrame::Snapshot(snapshot) if snapshot.session == self.session => {
                self.snapshot(snapshot)
            }
            HostFrame::Event(event) if event.session == self.session => self.event(event),
            HostFrame::Result(result) if result.session == self.session => self.result(result),
            HostFrame::Closed(closed) => Ok(self.closed(closed.reason)),
            _ => Ok(Delivery::Ignored),
        };
        let delivery = delivery.unwrap_or_else(|reason| self.stop(reason));
        self.forget_old();
        self.settle();
        delivery
    }

    /// What `actor` can do here and now.
    pub fn controls(&self, actor: &ActorId) -> Controls {
        let reason = match self.sync {
            Sync::Live => return project::controls(&self.state, actor),
            Sync::CatchingUp { .. } => Reason::CatchingUp,
            Sync::Gap { .. } => Reason::Gap,
            Sync::Resync { .. } => Reason::Resync,
            Sync::Closed { .. } => Reason::Closed,
        };
        project::list(&self.state, |_| Err(reason.clone()))
    }

    /// A new command that `actor` makes from what the replica shows, for the client to
    /// send. `None` unless the replica is live and the actor has access.
    ///
    /// An ID is for one command, so take a new random one each time. `None` also if this
    /// replica has used it before, or the actor has as far as the state shows.
    ///
    /// The replica keeps it until it knows what became of it. After every call that
    /// takes something from the host, see [`Self::resend`] and [`Self::settled`].
    pub fn command(
        &mut self,
        actor: &ActorId,
        id: CommandId,
        body: CommandBody,
    ) -> Option<Command> {
        let cursor = self.cursor.as_ref().filter(|_| self.sync == Sync::Live)?;
        let mut actors = self.state.actors.iter();
        let known = actors.find(|known| known.id == *actor && !known.revoked)?;
        let command = Command {
            schema: SCHEMA,
            session: self.session.clone(),
            incarnation: cursor.incarnation.clone(),
            fence: known.fence.clone(),
            id,
            body,
        };
        let is_new = self.outbox.add(&self.state, actor.clone(), command.clone());
        is_new.then_some(command)
    }

    /// The commands whose outcome is still to come, the oldest first. Whoever leaves now
    /// does not learn it.
    pub fn unsettled(&self) -> impl Iterator<Item = &Command> {
        self.outbox.unsettled()
    }

    /// The commands to send again on this connection, once. There are some only after a
    /// lost connection, and only if the host still has the receipts that stop a second
    /// dispatch.
    pub fn resend(&mut self) -> Vec<Command> {
        // An attach on this connection has to be answered. If the host did not confirm the
        // position, that has left every command in doubt.
        match self.incarnation() {
            Some(_) => self.outbox.resend(),
            None => Vec::new(),
        }
    }

    /// What became of commands since the last call. They are kept until someone asks.
    pub fn settled(&mut self) -> Vec<Settled> {
        self.outbox.settled()
    }

    /// Takes back a command that never left the client, for example because it is too
    /// large to send.
    pub fn forget(&mut self, id: &CommandId) -> Option<Command> {
        self.outbox.forget(id)
    }

    pub fn checkpoint(&self, actor: &ActorId) -> Checkpoint {
        Checkpoint {
            cursor: self.cursor.clone(),
            sync: self.sync.clone(),
            state: self.state.clone(),
            controls: self.controls(actor),
        }
    }

    fn applied(&self) -> u64 {
        self.cursor.as_ref().map_or(0, |cursor| cursor.sequence)
    }

    /// The first sequence after the cursor that is not here.
    fn missing(&self) -> u64 {
        let mut next = self.applied() + 1;
        while self.held.contains(&next) {
            next += 1;
        }
        next
    }

    /// Everything up to `sequence` was committed and should be here by now.
    fn expect(&mut self, sequence: u64) -> Result<(), ResyncReason> {
        if sequence == 0 {
            // The first event has sequence 1.
            return Err(ResyncReason::Invalid);
        }
        self.head = self.head.max(sequence);
        self.due = self.due.max(sequence);
        Ok(())
    }

    /// The incarnation that events and snapshots must have now. `None` when neither
    /// counts.
    fn incarnation(&self) -> Option<&IncarnationId> {
        match (&self.phase, &self.cursor) {
            (Phase::Snapshot(incarnation), _) => Some(incarnation),
            (Phase::Events, Some(cursor)) => Some(&cursor.incarnation),
            _ => None,
        }
    }

    fn id_at(&self, sequence: u64) -> Option<&EventId> {
        let event = self.events.get(&sequence).map(|event| &event.id);
        event.or_else(|| self.ends.get(&sequence)?.as_ref())
    }

    /// Whether everything the host said allows this event ID at this sequence.
    fn agrees(&self, sequence: u64, id: &EventId) -> bool {
        let events = self.events.iter().map(|(at, event)| (at, &event.id));
        let ends = self.ends.iter();
        let ends = ends.filter_map(|(at, known)| Some((at, known.as_ref()?)));
        events
            .chain(ends)
            .all(|(at, known)| (*at == sequence) == (known == id))
    }

    /// The host says that a commit ends at `sequence`, and maybe with which event.
    fn ends_at(&mut self, sequence: u64, id: Option<EventId>) -> Result<(), ResyncReason> {
        if id.as_ref().is_some_and(|id| !self.agrees(sequence, id)) {
            return Err(ResyncReason::Conflict);
        }
        let event = self.events.get(&sequence);
        if event.is_some_and(|event| !event.ends_commit) {
            return Err(ResyncReason::Invalid);
        }
        let known = self.ends.entry(sequence).or_default();
        *known = known.take().or(id);
        Ok(())
    }

    /// Keep what still matters: what is held, and the last of what was said up to
    /// the cursor. Events after it that are not held have a limit too.
    fn forget_old(&mut self) {
        let next = self.applied() + 1;
        self.held = self.held.split_off(&next);
        keep_last(&mut self.events, next);
        keep_last(&mut self.ends, next);
        if self.held.is_empty()
            && let Some((&far, _)) = self.events.range(next..).nth(HELD)
        {
            self.events.split_off(&far);
        }
    }

    /// Work out the sync status after anything changed.
    fn settle(&mut self) {
        let head = self.head;
        self.sync = match &self.phase {
            Phase::Closed(reason) => Sync::Closed {
                reason: reason.clone(),
            },
            Phase::Stopped(reason) if self.asked.is_none() => Sync::Resync { reason: *reason },
            Phase::Stopped(_) | Phase::Snapshot(_) => Sync::CatchingUp { head },
            Phase::Events => {
                let missing = self.missing();
                if missing <= self.due && self.asked.is_none() {
                    Sync::Gap { missing }
                } else if self.applied() < head {
                    Sync::CatchingUp { head }
                } else {
                    Sync::Live
                }
            }
        };
        if matches!(self.phase, Phase::Events) {
            let (applied, is_all) = (self.applied(), self.sync == Sync::Live);
            self.outbox.compare(&self.state, applied, is_all);
        }
    }

    /// Final. A device that is paired again starts with a new replica.
    fn is_revoked(&self) -> bool {
        matches!(self.phase, Phase::Closed(CloseReason::Revoked))
    }

    fn closed(&mut self, reason: CloseReason) -> Delivery {
        // A final reason stays until an attach is answered or another one comes.
        let stays = matches!(&self.phase, Phase::Closed(known) if known.is_final());
        if stays && !reason.is_final() {
            self.asked = None;
            return Delivery::Ignored;
        }
        self.close(reason);
        Delivery::Stopped
    }

    fn close(&mut self, reason: CloseReason) {
        self.outbox.disconnected();
        if reason.is_final() {
            self.outbox.give_up();
        }
        self.phase = Phase::Closed(reason);
        self.asked = None;
    }

    fn stop(&mut self, reason: ResyncReason) -> Delivery {
        self.phase = Phase::Stopped(reason);
        self.asked = None;
        self.continues = false;
        Delivery::Stopped
    }

    /// Go on from another state than the one that events led to.
    fn replace(&mut self, cursor: Cursor, state: State) {
        self.state = state;
        self.cursor = Some(cursor);
        self.continues = true;
        self.phase = Phase::Events;
    }

    fn attached(&mut self, attached: Attached) -> Result<Delivery, ResyncReason> {
        if attached.attach != self.attach {
            return Ok(Delivery::Ignored);
        }
        let Some(named) = self.asked.take() else {
            return Ok(Delivery::Ignored);
        };
        // `diverged` says that the host does not have the position.
        let confirmed = named && attached.next != Next::Diverged;
        self.continues = confirmed;
        if !confirmed {
            // Nothing from another history counts against this one.
            self.events.clear();
            self.ends.clear();
        } else if let Some(cursor) = &self.cursor {
            if cursor.incarnation != attached.incarnation {
                return Err(ResyncReason::Incarnation);
            }
            // It never goes back while the incarnation stays, so events were lost.
            if attached.head < self.head {
                return Err(ResyncReason::Invalid);
            }
        }
        self.head = attached.head;
        // Whatever was held is sent again, an unfinished commit included. From
        // here on it only serves to compare.
        self.due = 0;
        self.held.clear();
        if attached.next != Next::Events {
            self.phase = Phase::Snapshot(attached.incarnation);
        } else if confirmed {
            self.phase = Phase::Events;
        } else {
            let start = Cursor {
                incarnation: attached.incarnation,
                sequence: 0,
            };
            self.replace(start, State::default());
        }
        self.ends_at(attached.head, None)?;
        if !confirmed {
            self.outbox.doubt();
        }
        Ok(Delivery::Attached { confirmed })
    }

    /// The answer to a command. One that was recorded says that a commit ends there. It
    /// comes after the events up to there, so any that are not here were lost.
    fn result(&mut self, result: CommandResult) -> Result<Delivery, ResyncReason> {
        if self.incarnation().is_none() {
            return Ok(Delivery::Ignored);
        }
        let refused = matches!(result.outcome, Outcome::Refused { .. });
        let sequence = match result.sequence {
            Some(sequence) if !refused => {
                self.ends_at(sequence, None)?;
                self.expect(sequence)?;
                sequence
            }
            // It names no event. So whatever the host had said before has to be here.
            None if refused => self.head,
            _ => return Err(ResyncReason::Invalid),
        };
        self.outbox
            .answered(&result.command, sequence, result.outcome);
        Ok(Delivery::Ignored)
    }

    fn snapshot(&mut self, snapshot: Snapshot) -> Result<Delivery, ResyncReason> {
        let Some(incarnation) = self.incarnation() else {
            return Ok(Delivery::Ignored);
        };
        if snapshot.attach != self.attach || self.asked.is_some() {
            return Ok(Delivery::Ignored);
        }
        if snapshot.cursor.incarnation != *incarnation {
            return Err(ResyncReason::Incarnation);
        }
        let sequence = snapshot.cursor.sequence;
        if snapshot.schema != SCHEMA || sequence == 0 || sequence < self.head {
            return Err(ResyncReason::Invalid);
        }
        self.ends_at(sequence, Some(snapshot.event))?;
        // The host has named nothing after `sequence`, so the snapshot covers
        // everything that was held.
        self.head = sequence;
        self.replace(snapshot.cursor, snapshot.state);
        Ok(Delivery::Applied(0))
    }

    fn event(&mut self, event: Event) -> Result<Delivery, ResyncReason> {
        let Some(incarnation) = self.incarnation() else {
            return Ok(Delivery::Ignored);
        };
        if event.cursor.incarnation != *incarnation {
            return Err(ResyncReason::Incarnation);
        }
        let sequence = event.cursor.sequence;
        let known = self.events.get(&sequence);
        if !self.agrees(sequence, &event.id) || known.is_some_and(|known| *known != event) {
            return Err(ResyncReason::Conflict);
        }
        if !event.ends_commit && self.ends.contains_key(&sequence) {
            return Err(ResyncReason::Invalid);
        }
        self.expect(sequence)?;

        let delivery = if matches!(self.phase, Phase::Snapshot(_)) {
            // It comes again after the snapshot, which must not be older.
            Delivery::Ignored
        } else if sequence <= self.applied() || self.held.contains(&sequence) {
            Delivery::Duplicate
        } else if self.held.len() >= HELD && sequence != self.missing() {
            return Ok(Delivery::Ignored);
        } else {
            self.held.insert(sequence);
            Delivery::Held
        };
        self.events.entry(sequence).or_insert(event);
        match delivery {
            Delivery::Held => self.apply_commits(),
            delivery => Ok(delivery),
        }
    }

    /// Apply every commit that is here from its first event to its last.
    fn apply_commits(&mut self) -> Result<Delivery, ResyncReason> {
        let before = self.applied();
        for next in before + 1..self.missing() {
            let event = self.events.get(&next);
            if event.is_some_and(|event| event.ends_commit) {
                let commit = self.events.range(self.applied() + 1..=next);
                for (_, event) in commit {
                    project::apply(&mut self.state, event);
                    self.cursor = Some(event.cursor.clone());
                }
            } else if next - self.applied() == MAX_COMMIT as u64 {
                return Err(ResyncReason::Invalid);
            }
        }
        Ok(match self.applied() - before {
            0 => Delivery::Held,
            count => Delivery::Applied(count as usize),
        })
    }
}

/// Drops all but the last entries before `next`.
fn keep_last<T>(said: &mut BTreeMap<u64, T>, next: u64) {
    if let Some((&old, _)) = said.range(..next).rev().nth(RECENT) {
        *said = said.split_off(&(old + 1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RIG-EVT-002: what is kept to compare later frames with has a limit, however
    /// long the session and however many snapshots and results come.
    #[test]
    fn what_is_kept_for_comparison_has_a_limit() {
        let session = SessionId::new("ses_1").unwrap();
        let cursor = |sequence| Cursor {
            incarnation: IncarnationId::new("inc_1").unwrap(),
            sequence,
        };
        let id = |sequence: u64| EventId::new(format!("e{sequence}")).unwrap();
        let event = |sequence| {
            let body = SessionRestarted {}.into();
            let (cursor, id) = (cursor(sequence), id(sequence));
            HostFrame::Event(Event::new(session.clone(), cursor, id, 0, &body, true))
        };
        let result = |sequence| {
            HostFrame::Result(CommandResult {
                session: session.clone(),
                command: CommandId::new("cmd_1").unwrap(),
                outcome: Outcome::Accepted,
                sequence: Some(sequence),
            })
        };
        let attached = |attach, head| {
            HostFrame::Attached(Attached {
                session: session.clone(),
                attach,
                incarnation: cursor(0).incarnation,
                head,
                next: Next::Events,
            })
        };
        let snapshot = |attach, sequence| {
            HostFrame::Snapshot(Snapshot {
                schema: SCHEMA,
                session: session.clone(),
                attach,
                cursor: cursor(sequence),
                event: id(sequence),
                state: State::default(),
            })
        };

        let mut replica = Replica::new(session.clone());
        let attach = replica.attach().attach;
        replica.receive(attached(attach, 1));
        let last = 3 * RECENT as u64;
        for sequence in (1..last).step_by(3) {
            // One event is applied and one is held until a snapshot covers both.
            replica.receive(event(sequence));
            replica.receive(event(sequence + 2));
            assert_eq!(replica.held.len(), 1);
            replica.receive(snapshot(attach, sequence + 2));
            assert!(replica.held.is_empty());
            assert!(replica.events.len() <= RECENT);
            assert!(replica.ends.len() <= RECENT);
        }
        for sequence in 1..=last {
            replica.receive(result(sequence));
            assert_eq!(replica.ends.len(), RECENT);
        }
        for sequence in last + 1..=last + 9 {
            replica.receive(result(sequence));
            replica.receive(event(sequence));
            assert_eq!(replica.events.len(), RECENT);
            assert_eq!(replica.ends.len(), RECENT);
        }
        assert!(replica.held.is_empty());
        assert_eq!(replica.sync, Sync::Live);

        // What was held before an attach only serves to compare. Here every attach
        // finds other events held.
        let applied = last + 9;
        for round in 1..=5 {
            let head = applied + 9000 * round;
            for sequence in 0..HELD as u64 {
                replica.receive(event(head - sequence));
            }
            assert_eq!(replica.held.len(), HELD);
            let attach = replica.attach().attach;
            replica.receive(attached(attach, head));
            assert!(replica.held.is_empty());
            assert_eq!(replica.events.len(), RECENT + HELD);
        }
    }
}
