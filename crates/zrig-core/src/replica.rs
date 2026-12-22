//! A client's copy of one session.

use crate::project;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use zrig_proto::*;

/// How many applied events are kept to compare with later duplicates.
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
    /// goes back, a commit without an end and a frame that cannot be read.
    Invalid,
}

/// What happened to one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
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
    /// The event at the cursor.
    last: Option<EventId>,
    /// Whether the host may continue from the cursor. Once this is false, only a
    /// start from nothing can help, whatever arrives and however often the
    /// connection drops.
    continues: bool,

    /// The highest sequence known to be committed.
    head: u64,
    /// The highest sequence that should have arrived by now, because the host
    /// has sent it or a later one, or a result that comes after it.
    due: u64,
    /// The last applied events, by sequence.
    recent: BTreeMap<u64, Event>,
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
            last: None,
            continues: false,
            head: 0,
            due: 0,
            recent: BTreeMap::new(),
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
        let after = match (&self.cursor, &self.last) {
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

    /// The host sent a frame that cannot be read. It may have been an event, so
    /// the state cannot be continued.
    pub fn unreadable(&mut self) -> Delivery {
        if matches!(self.phase, Phase::Closed(_)) {
            return Delivery::Ignored;
        }
        let delivery = self.stop(ResyncReason::Invalid);
        self.settle();
        delivery
    }

    pub fn receive(&mut self, frame: HostFrame) -> Delivery {
        // Final. A device that is paired again starts with a new replica.
        if matches!(self.phase, Phase::Closed(CloseReason::Revoked)) {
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
            HostFrame::Result(result) if result.session == self.session => {
                // It comes after the events up to its sequence, so any that are
                // not here were lost.
                if let (Phase::Events, Some(sequence)) = (&self.phase, result.sequence) {
                    self.expect(sequence);
                }
                Delivery::Ignored
            }
            HostFrame::Closed(closed) => {
                self.close(closed.reason);
                Delivery::Stopped
            }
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

    fn replace(&mut self, cursor: Cursor, last: Option<EventId>, state: State) {
        self.state = state;
        self.cursor = Some(cursor);
        self.last = last;
        self.continues = true;
        self.recent.clear();
        self.held.clear();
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
        self.continues = named && attached.next != Next::Diverged;
        if let (true, Some(cursor)) = (self.continues, &self.cursor) {
            if cursor.incarnation != attached.incarnation {
                return self.stop(ResyncReason::Incarnation);
            }
            if attached.head < cursor.sequence {
                return self.stop(ResyncReason::Invalid);
            }
        }
        self.head = attached.head;
        // Whatever came before is sent again, an unfinished commit included.
        self.due = 0;
        self.held.clear();
        if attached.next != Next::Events {
            self.phase = Phase::Snapshot(attached.incarnation);
        } else if self.continues {
            self.phase = Phase::Events;
        } else {
            let start = Cursor {
                incarnation: attached.incarnation,
                sequence: 0,
            };
            self.replace(start, None, State::default());
        }
        Delivery::Ignored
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
        let known = if sequence == self.applied() {
            self.last.as_ref()
        } else {
            self.held.get(&sequence).map(|event| &event.id)
        };
        if self.continues && known.is_some_and(|known| *known != snapshot.event) {
            return self.stop(ResyncReason::Conflict);
        }
        self.head = sequence;
        self.replace(snapshot.cursor, Some(snapshot.event), snapshot.state);
        Delivery::Applied(0)
    }

    fn event(&mut self, event: Event) -> Delivery {
        let (Phase::Events, Some(cursor)) = (&self.phase, &self.cursor) else {
            return Delivery::Ignored;
        };
        if event.cursor.incarnation != cursor.incarnation {
            return self.stop(ResyncReason::Incarnation);
        }
        let (applied, sequence) = (cursor.sequence, event.cursor.sequence);
        // After a snapshot, the ID of its last event is all there is to compare.
        if (sequence == applied) != (self.last.as_ref() == Some(&event.id)) {
            return self.stop(ResyncReason::Conflict);
        }
        for known in self.recent.values().chain(self.held.values()) {
            let same_place = known.cursor.sequence == sequence;
            if same_place && *known == event {
                return Delivery::Duplicate;
            }
            if same_place || known.id == event.id {
                return self.stop(ResyncReason::Conflict);
            }
        }
        if sequence <= applied {
            // Too old to compare.
            return Delivery::Duplicate;
        }
        self.expect(sequence);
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
                        self.last = Some(event.id.clone());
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
        while self.recent.len() > RECENT {
            self.recent.pop_first();
        }
        if count == 0 {
            Delivery::Held
        } else {
            Delivery::Applied(count)
        }
    }
}
