//! A client's copy of one session.

use crate::project;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use zrig_proto::*;

/// How many applied events are kept to compare with later duplicates.
const RECENT: usize = 256;
/// How many events are held while an earlier one is missing. Beyond this they
/// are dropped and arrive again after the client attaches again.
const HELD: usize = 1024;

/// How the replica stands relative to the host. Actions are offered only in
/// [`Sync::Live`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Sync {
    /// Everything the host is known to have committed has been applied.
    Live,
    /// Waiting for events up to `head`, or for a snapshot.
    CatchingUp { head: u64 },
    /// A later event arrived first. Attach again to recover from `missing`.
    Gap { missing: u64 },
    /// The replica cannot go on. Attach again from nothing.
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
    /// An event from another incarnation.
    Incarnation,
}

/// What happened to one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// The state moved forward by this many events, or to a snapshot.
    Applied(usize),
    Duplicate,
    /// Kept until the missing events arrive.
    Held,
    /// No effect on this replica.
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

#[derive(Clone, Debug)]
pub struct Replica {
    session: SessionId,
    state: State,
    cursor: Option<Cursor>,
    last: Option<EventId>,
    head: u64,
    awaiting_snapshot: bool,
    sync: Sync,
    recent: VecDeque<Event>,
    held: BTreeMap<u64, Event>,
}

impl Replica {
    pub fn new(session: SessionId) -> Self {
        Self {
            session,
            state: State::default(),
            cursor: None,
            last: None,
            head: 0,
            awaiting_snapshot: false,
            sync: Sync::Closed {
                reason: CloseReason::Disconnected,
            },
            recent: VecDeque::new(),
            held: BTreeMap::new(),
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

    /// The frame that starts or recovers delivery.
    pub fn attach(&self) -> Attach {
        let after = match (&self.sync, &self.cursor, &self.last) {
            (Sync::Resync { .. }, ..) => None,
            (_, Some(cursor), Some(event)) => Some(Position {
                cursor: cursor.clone(),
                event: event.clone(),
            }),
            _ => None,
        };
        Attach {
            session: self.session.clone(),
            after,
        }
    }

    /// The connection dropped without a `closed` frame.
    pub fn disconnected(&mut self) {
        if !self.is_closed() {
            self.close(CloseReason::Disconnected);
        }
    }

    pub fn receive(&mut self, frame: HostFrame) -> Delivery {
        match frame {
            HostFrame::Attached(attached) if attached.session == self.session => {
                self.attached(attached)
            }
            HostFrame::Snapshot(snapshot) if snapshot.session == self.session => {
                self.snapshot(snapshot)
            }
            HostFrame::Event(event) if event.session == self.session => self.event(event),
            HostFrame::Result(result) if result.session == self.session => {
                // The host sends a result after the events up to its sequence,
                // so a later sequence means that the last events were lost.
                if let (Some(sequence), false) = (result.sequence, self.is_closed()) {
                    self.head = self.head.max(sequence);
                    self.settle();
                }
                Delivery::Ignored
            }
            HostFrame::Closed(closed) => {
                self.close(closed.reason);
                Delivery::Stopped
            }
            _ => Delivery::Ignored,
        }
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

    fn is_closed(&self) -> bool {
        matches!(self.sync, Sync::Closed { .. })
    }

    fn close(&mut self, reason: CloseReason) {
        self.held.clear();
        self.sync = Sync::Closed { reason };
    }

    fn stop(&mut self, reason: ResyncReason) -> Delivery {
        self.held.clear();
        self.sync = Sync::Resync { reason };
        Delivery::Stopped
    }

    /// Work out the sync status after anything changed.
    fn settle(&mut self) {
        let applied = self.applied();
        self.head = self.head.max(applied);
        self.sync = if self.awaiting_snapshot {
            Sync::CatchingUp { head: self.head }
        } else if !self.held.is_empty() {
            Sync::Gap {
                missing: applied + 1,
            }
        } else if applied < self.head {
            Sync::CatchingUp { head: self.head }
        } else {
            Sync::Live
        };
    }

    fn attached(&mut self, attached: Attached) -> Delivery {
        let continues = self.attach().after.is_some();
        self.held.clear();
        self.head = attached.head;
        self.awaiting_snapshot = attached.next != Next::Events;
        if !self.awaiting_snapshot {
            if !continues {
                self.reset(Cursor {
                    incarnation: attached.incarnation,
                    sequence: 0,
                });
            } else if self.cursor.as_ref().map(|c| &c.incarnation) != Some(&attached.incarnation) {
                return self.stop(ResyncReason::Incarnation);
            }
        }
        self.settle();
        Delivery::Ignored
    }

    fn reset(&mut self, cursor: Cursor) {
        self.state = State::default();
        self.cursor = Some(cursor);
        self.last = None;
        self.recent.clear();
    }

    fn snapshot(&mut self, snapshot: Snapshot) -> Delivery {
        if self.is_closed() {
            return Delivery::Ignored;
        }
        let sequence = snapshot.cursor.sequence;
        self.reset(snapshot.cursor);
        self.state = snapshot.state;
        self.last = snapshot.event;
        self.awaiting_snapshot = false;
        self.held.clear();
        self.head = self.head.max(sequence);
        self.settle();
        Delivery::Applied(0)
    }

    fn event(&mut self, event: Event) -> Delivery {
        if self.awaiting_snapshot || matches!(self.sync, Sync::Resync { .. } | Sync::Closed { .. })
        {
            return Delivery::Ignored;
        }
        let applied = self.applied();
        if self.cursor.as_ref().map(|c| &c.incarnation) != Some(&event.cursor.incarnation) {
            return self.stop(ResyncReason::Incarnation);
        }

        let sequence = event.cursor.sequence;
        for known in self.recent.iter().chain(self.held.values()) {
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
        self.head = self.head.max(sequence);
        if sequence > applied + 1 {
            if self.held.len() < HELD {
                self.held.insert(sequence, event);
            }
            self.sync = Sync::Gap {
                missing: applied + 1,
            };
            return Delivery::Held;
        }

        let mut count = 0;
        let mut next = Some(event);
        while let Some(event) = next {
            project::apply(&mut self.state, &event);
            self.last = Some(event.id.clone());
            self.cursor = Some(event.cursor.clone());
            next = self.held.remove(&(event.cursor.sequence + 1));
            if self.recent.len() == RECENT {
                self.recent.pop_front();
            }
            self.recent.push_back(event);
            count += 1;
        }
        self.settle();
        Delivery::Applied(count)
    }
}
