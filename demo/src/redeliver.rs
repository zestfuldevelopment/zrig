//! Duplicate and out-of-order delivery (RIG-EVT-002).
//!
//! One healthy stream cannot reorder, and the handshake binds the port, so
//! nothing can sit between a client and the host. Instead the events a client
//! was given are given again, to a fresh replica, in other orders. This says
//! what the replica does, and nothing about the wire.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use zrig_core::proto::{ActorId, Controls, HostFrame, SessionId, State};
use zrig_core::{Replica, Sync};

/// How many shuffled orders are tried.
pub const SHUFFLES: u64 = 200;

/// The longest log taken. Core's replica holds no more events than this while
/// one is missing.
pub const LONGEST: usize = 1024;

/// The committed events of one session and incarnation, from the first.
pub struct Log {
    session: String,
    incarnation: String,
    viewer: String,
    events: Vec<Value>,
    /// Each event as the frame that delivers it.
    frames: Vec<HostFrame>,
}

/// What a redelivery showed.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    pub events: usize,
    /// The cursors after delivering events 1, 3, 3 and 2, the matrix row. None
    /// when the log cannot show it: its first three events are not each a whole
    /// commit.
    pub row: Option<[u64; 4]>,
    /// The same order on three later events, which is not the row: the sequence
    /// of the first of them, and the cursors.
    pub later: Option<(u64, [u64; 4])>,
    pub shuffles: u64,
}

/// What the events that have arrived allow, worked out from their sequences and
/// not from the replica.
struct Allowed {
    /// The end of the last commit that is here from its first event to its last.
    cursor: u64,
    /// The first sequence not here, when an event after it has arrived.
    gap: Option<u64>,
    /// Whether there is news of events that the cursor has not reached.
    behind: bool,
}

/// What the replica showed.
struct Seen {
    cursor: u64,
    sync: Sync,
    controls: Controls,
}

/// `ordered` is what ordered delivery offers at the same cursor.
fn judge(allowed: &Allowed, seen: &Seen, ordered: Option<&Controls>) -> Result<(), String> {
    if seen.cursor != allowed.cursor {
        return Err(format!(
            "the cursor is {} and what has arrived allows {}",
            seen.cursor, allowed.cursor
        ));
    }
    if let Some(missing) = allowed.gap
        && seen.sync != (Sync::Gap { missing })
    {
        return Err(format!(
            "event {missing} is missing and the replica says {:?}",
            seen.sync
        ));
    }
    if allowed.behind {
        if seen.sync == Sync::Live {
            return Err("the replica says it is live while it is behind".into());
        }
        if !seen.controls.actions.is_empty() {
            return Err("an action is offered while the replica is behind".into());
        }
    } else if seen.sync != Sync::Live || Some(&seen.controls) != ordered {
        return Err("caught up, and not offering what ordered delivery offers".into());
    }
    Ok(())
}

impl Log {
    /// `events` in order of sequence. `viewer` is the actor whose actions are
    /// looked at.
    pub fn new(events: Vec<Value>, viewer: &str) -> Result<Self, String> {
        let first = events.first().ok_or("no events")?;
        let session = text(first, "/session")?;
        let incarnation = text(first, "/cursor/incarnation")?;
        for (at, event) in events.iter().enumerate() {
            if text(event, "/session")? != session
                || text(event, "/cursor/incarnation")? != incarnation
            {
                return Err("more than one session or incarnation".into());
            }
            if event["cursor"]["sequence"].as_u64() != Some(at as u64 + 1) {
                return Err(format!("event {} is not sequence {}", at + 1, at + 1));
            }
        }
        if events.len() > LONGEST {
            return Err(format!("more than {LONGEST} events"));
        }
        if !events.last().is_some_and(ends_commit) {
            return Err("the last commit is unfinished".into());
        }
        let frames = events
            .iter()
            .map(|event| frame(json!({"kind": "event", "body": event})))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            session,
            incarnation,
            viewer: viewer.into(),
            events,
            frames,
        })
    }

    fn len(&self) -> usize {
        self.events.len()
    }

    /// A replica that has been answered and is waiting for events. The host
    /// named only the first commit, as if the rest came live.
    fn attached(&self) -> Result<Replica, String> {
        let session: SessionId = serde_json::from_value(json!(self.session)).map_err(said)?;
        let mut replica = Replica::new(session);
        replica.attach();
        replica.receive(frame(self.answer())?);
        Ok(replica)
    }

    fn answer(&self) -> Value {
        json!({"kind": "attached", "body": {"session": self.session, "attach": 1,
            "incarnation": self.incarnation, "head": self.head(), "next": "events"}})
    }

    fn deliver(&self, replica: &mut Replica, at: usize) {
        replica.receive(self.frames[at].clone());
    }

    fn viewer(&self) -> Result<ActorId, String> {
        serde_json::from_value(json!(self.viewer)).map_err(said)
    }

    /// The sequence the answer to the attach names: the first commit's end.
    fn head(&self) -> u64 {
        1 + self.events.iter().position(ends_commit).unwrap_or(0) as u64
    }

    /// The state and controls wherever ordered delivery ends a commit.
    fn ordered(&self) -> Result<BTreeMap<u64, (State, Controls)>, String> {
        let viewer = self.viewer()?;
        let mut replica = self.attached()?;
        let shown = |replica: &Replica| (replica.state().clone(), replica.controls(&viewer));
        let mut at_cursor = BTreeMap::from([(0, shown(&replica))]);
        for (at, event) in self.events.iter().enumerate() {
            self.deliver(&mut replica, at);
            if ends_commit(event) {
                at_cursor.insert(applied(&replica), shown(&replica));
            }
        }
        if applied(&replica) != self.len() as u64 {
            return Err(format!(
                "in order, the cursor stops at {}",
                applied(&replica)
            ));
        }
        Ok(at_cursor)
    }

    /// What having the events marked in `arrived` allows.
    fn allowed(&self, arrived: &[bool]) -> Allowed {
        let here = arrived.iter().take_while(|here| **here).count();
        let last = arrived
            .iter()
            .rposition(|here| *here)
            .map_or(0, |at| at + 1);
        let cursor = self.events[..here]
            .iter()
            .rposition(ends_commit)
            .map_or(0, |at| at as u64 + 1);
        Allowed {
            cursor,
            gap: (last > here).then_some(here as u64 + 1),
            behind: cursor < self.head().max(last as u64),
        }
    }

    /// Delivers the events at the places in `order`, and after each one holds
    /// the replica to what has arrived and to ordered delivery. Returns the
    /// cursor after each.
    fn follow(
        &self,
        ordered: &BTreeMap<u64, (State, Controls)>,
        order: &[usize],
    ) -> Result<Vec<u64>, String> {
        let viewer = self.viewer()?;
        let mut replica = self.attached()?;
        let mut arrived = vec![false; self.len()];
        let mut cursors = Vec::new();
        for &at in order {
            self.deliver(&mut replica, at);
            arrived[at] = true;
            let seen = Seen {
                cursor: applied(&replica),
                sync: replica.sync().clone(),
                controls: replica.controls(&viewer),
            };
            let what = format!("after event {}", at + 1);
            let in_order = ordered.get(&seen.cursor);
            judge(
                &self.allowed(&arrived),
                &seen,
                in_order.map(|(_, controls)| controls),
            )
            .map_err(|why| format!("{what}: {why}"))?;
            if in_order.map(|(state, _)| state) != Some(replica.state()) {
                return Err(format!(
                    "{what}: the state differs from ordered delivery at {}",
                    seen.cursor
                ));
            }
            cursors.push(seen.cursor);
        }
        if arrived.iter().any(|here| !here) {
            return Err("the order leaves events out".into());
        }
        Ok(cursors)
    }

    /// Whether the three events from `start` are each a whole commit.
    fn three_commits(&self, start: usize) -> bool {
        start + 3 <= self.len()
            && (start == 0 || ends_commit(&self.events[start - 1]))
            && self.events[start..start + 3].iter().all(ends_commit)
    }

    /// The first place after the start of the log where the order fits.
    fn later_start(&self) -> Option<usize> {
        (1..self.len()).find(|&start| self.three_commits(start))
    }

    /// The whole log, with the three events from `start` sent first, third,
    /// third, second.
    fn reordered(&self, start: usize) -> Vec<usize> {
        let mut order: Vec<usize> = (0..start).collect();
        order.extend([start, start + 2, start + 2, start + 1]);
        order.extend(start + 3..self.len());
        order
    }

    /// The cursors of the reordered three, held to what the row says of them.
    fn triple(
        &self,
        ordered: &BTreeMap<u64, (State, Controls)>,
        start: usize,
    ) -> Result<[u64; 4], String> {
        let cursors = self.follow(ordered, &self.reordered(start))?;
        let four: [u64; 4] = cursors[start..start + 4].try_into().map_err(said)?;
        // The row's 1, 1, 1 and 3, counted from where the three start.
        let base = start as u64;
        if four != [base + 1, base + 1, base + 1, base + 3] {
            return Err(format!("from event {} the cursors were {four:?}", base + 1));
        }
        Ok(four)
    }

    /// Every event one to three times, in an order that `seed` decides.
    fn shuffled(&self, seed: u64) -> Vec<usize> {
        let mut random = Random(seed);
        let mut order = Vec::new();
        for at in 0..self.len() {
            order.extend(std::iter::repeat_n(at, 1 + random.below(3)));
        }
        for last in (1..order.len()).rev() {
            order.swap(last, random.below(last + 1));
        }
        order
    }

    /// The matrix row where the log can show it, a later three, then the
    /// shuffles.
    pub fn redeliver(&self) -> Result<Shown, String> {
        let ordered = self.ordered()?;
        let row = self
            .three_commits(0)
            .then(|| self.triple(&ordered, 0))
            .transpose()?;
        let later = self
            .later_start()
            .map(|start| Ok::<_, String>((start as u64 + 1, self.triple(&ordered, start)?)))
            .transpose()?;
        for seed in 0..SHUFFLES {
            self.follow(&ordered, &self.shuffled(seed))
                .map_err(|error| format!("seed {seed}: {error}"))?;
        }
        Ok(Shown {
            events: self.len(),
            row,
            later,
            shuffles: SHUFFLES,
        })
    }

    /// A reordered delivery as a fixture in the form of `fixtures/protocol/v0`,
    /// with what this replica showed, for another implementation to be held to.
    /// It is the matrix row where the log can show it, and says so when not.
    pub fn fixture(&self) -> Result<Value, String> {
        let viewer = self.viewer()?;
        let (start, about) = match self.later_start() {
            _ if self.three_commits(0) => (
                0,
                "Events 1, 3, 3, 2, the order of the RIG-EVT-002 matrix row, then the rest in order."
                    .to_owned(),
            ),
            Some(start) => (
                start,
                format!(
                    "Not the matrix row, which this log cannot show. Events {0} to {1} are sent as {0}, {2}, {2}, {1}.",
                    start + 1,
                    start + 2,
                    start + 3
                ),
            ),
            None => return Err("no three commits of one event each in a row".into()),
        };
        let session: SessionId = serde_json::from_value(json!(self.session)).map_err(said)?;
        let mut replica = Replica::new(session);
        let attach = serde_json::to_value(replica.attach()).map_err(said)?;
        replica.receive(frame(self.answer())?);
        let mut steps = vec![json!({"attach": attach}), json!({"frame": self.answer()})];
        for at in self.reordered(start) {
            self.deliver(&mut replica, at);
            let mut expect = serde_json::to_value(replica.checkpoint(&viewer)).map_err(said)?;
            expect["session"] = json!(self.session);
            expect["viewer"] = json!(self.viewer);
            steps.push(json!({"deliver": [self.events[at]["id"]]}));
            steps.push(json!({"expect": expect}));
        }
        Ok(
            json!({"name": "recorded-redelivery", "requirements": ["RIG-EVT-002"],
            "about": about, "events": self.events, "steps": steps}),
        )
    }
}

/// Left out, it is false.
fn ends_commit(event: &Value) -> bool {
    event["ends_commit"] == json!(true)
}

fn applied(replica: &Replica) -> u64 {
    replica.cursor().map_or(0, |cursor| cursor.sequence)
}

fn frame(value: Value) -> Result<HostFrame, String> {
    serde_json::from_value(value).map_err(said)
}

fn text(value: &Value, pointer: &str) -> Result<String, String> {
    let found = value.pointer(pointer).and_then(Value::as_str);
    Ok(found
        .ok_or_else(|| format!("an event without {pointer}"))?
        .into())
}

fn said(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// SplitMix64, so that a seed gives the same order everywhere.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::{Allowed, Log, Seen, judge};
    use serde_json::{Value, json};
    use std::path::Path;
    use zrig_core::Sync;

    fn phone_approval() -> Log {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../fixtures/protocol/v0/approve-from-phone.json");
        let text = std::fs::read_to_string(path).expect("a shared fixture");
        let fixture: Value = serde_json::from_str(&text).expect("JSON");
        let events = fixture["events"].as_array().expect("events").clone();
        Log::new(events, "act_phone").expect("a log")
    }

    /// A viewer with something to do, then an event beyond a missing one. A
    /// replica that went on showing what it showed before must be caught.
    #[test]
    fn rig_evt_002_a_replica_that_overlooks_a_gap_is_caught() {
        let log = phone_approval();
        let ordered = log.ordered().expect("in order");
        let (&cursor, (_, controls)) = ordered
            .iter()
            .find(|(cursor, (_, controls))| {
                !controls.actions.is_empty() && (**cursor as usize) + 2 <= log.len()
            })
            .expect("a cursor at which the phone can act");
        let here = cursor as usize;
        let mut order: Vec<usize> = (0..here).collect();
        order.push(here + 1);

        let mut arrived = vec![false; log.len()];
        for &at in &order {
            arrived[at] = true;
        }
        let allowed: Allowed = log.allowed(&arrived);
        assert_eq!(allowed.cursor, cursor);
        assert_eq!(allowed.gap, Some(cursor + 1));
        let unchanged = Seen {
            cursor,
            sync: Sync::Live,
            controls: controls.clone(),
        };
        assert!(judge(&allowed, &unchanged, Some(controls)).is_err());

        // Core's replica at the same place: it names the gap and offers nothing.
        let mut replica = log.attached().expect("attached");
        for &at in &order {
            log.deliver(&mut replica, at);
        }
        assert_eq!(
            replica.sync(),
            &Sync::Gap {
                missing: cursor + 1
            }
        );
        let viewer = serde_json::from_value(json!("act_phone")).expect("an actor");
        assert!(replica.controls(&viewer).actions.is_empty());
    }
}
