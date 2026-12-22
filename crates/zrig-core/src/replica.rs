//! A client's copy of one session.

use crate::project;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zrig_proto::*;

/// How many applied events, and how many ends of snapshots, are kept to compare
/// with what arrives later.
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
    /// position that the attach named. Only then may the client send its
    /// unanswered commands again. Otherwise it never sends these again, and shows
    /// their outcome as unknown.
    Attached {
        confirmed: bool,
    },
    /// The state moved forward by this many events, or to a snapshot.
    Applied(usize),
    Duplicate,
    /// Kept until the events before it and the rest of its commit arrive.
    Held,
    /// Nothing was applied or kept.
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
    /// Sequences where a commit ends, because the host said so. Those up to the
    /// cursor no longer matter.
    ends: BTreeSet<u64>,
    /// The last events up to the cursor, by sequence.
    recent: BTreeMap<u64, Event>,
    /// Where the last snapshots ended. Only the ID of the event there is known.
    snapshots: BTreeMap<u64, EventId>,
    /// Events after the cursor, by sequence. They wait for an earlier event or
    /// for the end of their commit.
    held: BTreeMap<u64, Event>,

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
            ends: BTreeSet::new(),
            recent: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            held: BTreeMap::new(),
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
            HostFrame::Result(result) if result.session == self.session => match result.sequence {
                Some(sequence) => self.committed(sequence),
                None => Delivery::Ignored,
            },
            HostFrame::Closed(closed) => self.closed(closed.reason),
            _ => Delivery::Ignored,
        };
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

    /// A new command that `actor` makes from what the replica shows. A retry sends
    /// the same command again and does not come here. `None` unless the replica is
    /// live and the actor has access.
    pub fn command(&self, actor: &ActorId, id: CommandId, body: CommandBody) -> Option<Command> {
        let cursor = self.cursor.as_ref().filter(|_| self.sync == Sync::Live)?;
        let mut actors = self.state.actors.iter();
        let actor = actors.find(|known| known.id == *actor && !known.revoked)?;
        Some(Command {
            schema: SCHEMA,
            session: self.session.clone(),
            incarnation: cursor.incarnation.clone(),
            fence: actor.fence.clone(),
            id,
            body,
        })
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
        while self.held.contains_key(&next) {
            next += 1;
        }
        next
    }

    fn expect(&mut self, sequence: u64) {
        self.head = self.head.max(sequence);
        self.due = self.due.max(sequence);
    }

    /// A result says that a commit ends at `sequence`. It comes after the events up
    /// to there, so any that are not here were lost.
    fn committed(&mut self, sequence: u64) -> Delivery {
        match self.phase {
            Phase::Closed(_) | Phase::Stopped(_) => return Delivery::Ignored,
            Phase::Snapshot(_) | Phase::Events => self.expect(sequence),
        }
        let event = self.event_at(sequence);
        if event.is_some_and(|event| !event.ends_commit) {
            return self.stop(ResyncReason::Invalid);
        }
        self.ends.insert(sequence);
        Delivery::Ignored
    }

    fn event_at(&self, sequence: u64) -> Option<&Event> {
        let recent = self.recent.get(&sequence);
        recent.or_else(|| self.held.get(&sequence))
    }

    fn id_at(&self, sequence: u64) -> Option<&EventId> {
        let event = self.event_at(sequence).map(|event| &event.id);
        event.or_else(|| self.snapshots.get(&sequence))
    }

    /// Whether everything known allows this event ID at this sequence.
    fn agrees(&self, sequence: u64, id: &EventId) -> bool {
        let events = self.recent.iter().chain(&self.held);
        let ids = events.map(|(at, event)| (at, &event.id));
        ids.chain(&self.snapshots)
            .all(|(at, known)| (*at == sequence) == (known == id))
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
        self.ends.clear();
        self.state = state;
        self.cursor = Some(cursor);
        self.continues = true;
        self.phase = Phase::Events;
    }

    fn attached(&mut self, attached: Attached) -> Delivery {
        if attached.attach != self.attach {
            return Delivery::Ignored;
        }
        let Some(named) = self.asked.take() else {
            return Delivery::Ignored;
        };
        // `diverged` says that the host does not have the position.
        let confirmed = named && attached.next != Next::Diverged;
        self.continues = confirmed;
        if let (true, Some(cursor)) = (self.continues, &self.cursor) {
            if cursor.incarnation != attached.incarnation {
                return self.stop(ResyncReason::Incarnation);
            }
            // It never goes back while the incarnation stays, so events were lost.
            if attached.head < self.head {
                return self.stop(ResyncReason::Invalid);
            }
        }
        self.head = attached.head;
        // Whatever came before is sent again, an unfinished commit included.
        self.due = 0;
        self.held.clear();
        if !confirmed {
            // Nothing from another history counts against this one.
            self.recent.clear();
            self.snapshots.clear();
        }
        if attached.next != Next::Events {
            self.phase = Phase::Snapshot(attached.incarnation);
        } else if self.continues {
            self.phase = Phase::Events;
        } else {
            let start = Cursor {
                incarnation: attached.incarnation,
                sequence: 0,
            };
            self.replace(start, State::default());
        }
        self.ends.insert(attached.head);
        Delivery::Attached { confirmed }
    }

    fn snapshot(&mut self, snapshot: Snapshot) -> Delivery {
        let incarnation = match (&self.phase, &self.cursor) {
            (Phase::Snapshot(incarnation), _) => incarnation,
            (Phase::Events, Some(cursor)) => &cursor.incarnation,
            _ => return Delivery::Ignored,
        };
        if snapshot.attach != self.attach || self.asked.is_some() {
            return Delivery::Ignored;
        }
        if snapshot.cursor.incarnation != *incarnation {
            return self.stop(ResyncReason::Incarnation);
        }
        let sequence = snapshot.cursor.sequence;
        if snapshot.schema != SCHEMA || sequence == 0 || sequence < self.head {
            return self.stop(ResyncReason::Invalid);
        }
        if !self.agrees(sequence, &snapshot.event) {
            return self.stop(ResyncReason::Conflict);
        }
        let event = self.event_at(sequence);
        if event.is_some_and(|event| !event.ends_commit) {
            return self.stop(ResyncReason::Invalid);
        }
        // The host has named nothing after `sequence`, so the snapshot covers
        // everything that was held.
        self.recent.append(&mut self.held);
        self.head = sequence;
        self.replace(snapshot.cursor, snapshot.state);
        self.snapshots.insert(sequence, snapshot.event);
        self.forget_old();
        Delivery::Applied(0)
    }

    fn event(&mut self, event: Event) -> Delivery {
        let sequence = event.cursor.sequence;
        let incarnation = match (&self.phase, &self.cursor) {
            (Phase::Snapshot(incarnation), _) => incarnation,
            (Phase::Events, Some(cursor)) => &cursor.incarnation,
            _ => return Delivery::Ignored,
        };
        if event.cursor.incarnation != *incarnation {
            return self.stop(ResyncReason::Incarnation);
        }
        if matches!(self.phase, Phase::Snapshot(_)) {
            // It comes again after the snapshot, which must not be older.
            self.expect(sequence);
            return Delivery::Ignored;
        }
        if !self.agrees(sequence, &event.id) {
            return self.stop(ResyncReason::Conflict);
        }
        match self.event_at(sequence) {
            Some(known) if *known == event => return Delivery::Duplicate,
            Some(_) => return self.stop(ResyncReason::Conflict),
            // A snapshot had it, or it is too old to compare.
            None if sequence <= self.applied() => return Delivery::Duplicate,
            None => self.expect(sequence),
        }
        if !event.ends_commit && self.ends.contains(&sequence) {
            return self.stop(ResyncReason::Invalid);
        }
        if self.held.len() >= HELD && sequence != self.missing() {
            return Delivery::Ignored;
        }
        self.held.insert(sequence, event);
        self.apply_commits()
    }

    /// Apply every commit that is here from its first event to its last.
    fn apply_commits(&mut self) -> Delivery {
        let mut count = 0;
        let mut next = self.applied() + 1;
        let mut open = 0;
        while let Some(event) = self.held.get(&next) {
            open += 1;
            if event.ends_commit {
                for _ in 0..open {
                    if let Some((sequence, event)) = self.held.pop_first() {
                        project::apply(&mut self.state, &event);
                        self.cursor = Some(event.cursor.clone());
                        self.recent.insert(sequence, event);
                    }
                }
                count += open;
                open = 0;
            } else if open == MAX_COMMIT {
                return self.stop(ResyncReason::Invalid);
            }
            next += 1;
        }
        if count == 0 {
            return Delivery::Held;
        }
        self.ends = self.ends.split_off(&(self.applied() + 1));
        self.forget_old();
        Delivery::Applied(count)
    }

    fn forget_old(&mut self) {
        while self.recent.len() > RECENT {
            self.recent.pop_first();
        }
        while self.snapshots.len() > RECENT {
            self.snapshots.pop_first();
        }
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
        replica.receive(HostFrame::Attached(Attached {
            session: session.clone(),
            attach,
            incarnation: cursor(0).incarnation,
            head: 1,
            next: Next::Events,
        }));
        let last = 4 * RECENT as u64;
        for sequence in (1..last).step_by(2) {
            replica.receive(event(sequence));
            replica.receive(snapshot(attach, sequence + 1));
        }
        assert_eq!(replica.recent.len(), RECENT);
        assert_eq!(replica.snapshots.len(), RECENT);
        for sequence in last + 1..=last + 9 {
            replica.receive(result(sequence));
            replica.receive(event(sequence));
            assert!(replica.ends.is_empty(), "{:?}", replica.ends);
        }
        assert!(replica.held.is_empty());
        assert_eq!(replica.sync, Sync::Live);
    }
}
