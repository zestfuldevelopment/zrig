//! Duplicate and out-of-order delivery (RIG-EVT-002).
//!
//! One healthy stream cannot reorder, and the handshake binds the port, so
//! nothing can sit between a client and the host. Instead the events a client
//! was given are given again, to a fresh replica, in other orders. This says
//! what the replica does, and nothing about the wire.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use zrig_core::proto::{ActorId, HostFrame, SessionId, State};
use zrig_core::{Replica, Sync};

/// How many shuffled orders are tried.
pub const SHUFFLES: u64 = 200;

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
    /// The applied cursors after each of the four deliveries of the matrix row:
    /// the first, the third, the third again, the second.
    pub row: [u64; 4],
    pub shuffles: u64,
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
        let first = self.events.iter().position(ends_commit).unwrap_or(0);
        json!({"kind": "attached", "body": {"session": self.session, "attach": 1,
            "incarnation": self.incarnation, "head": first + 1, "next": "events"}})
    }

    fn deliver(&self, replica: &mut Replica, at: usize) {
        replica.receive(self.frames[at].clone());
    }

    /// The state at every cursor that ordered delivery reaches.
    fn ordered(&self) -> Result<BTreeMap<u64, State>, String> {
        let mut replica = self.attached()?;
        let mut states = BTreeMap::from([(0, replica.state().clone())]);
        for at in 0..self.len() {
            self.deliver(&mut replica, at);
            let cursor = applied(&replica);
            states.insert(cursor, replica.state().clone());
        }
        if applied(&replica) != self.len() as u64 {
            return Err(format!(
                "in order, the cursor stops at {}",
                applied(&replica)
            ));
        }
        Ok(states)
    }

    /// Delivers the events at the places in `order`, and holds the replica to
    /// ordered delivery after each one. Returns the cursor after each.
    fn follow(&self, ordered: &BTreeMap<u64, State>, order: &[usize]) -> Result<Vec<u64>, String> {
        let viewer: ActorId = serde_json::from_value(json!(self.viewer)).map_err(said)?;
        let mut replica = self.attached()?;
        let mut cursors = Vec::new();
        let mut last = 0;
        for &at in order {
            self.deliver(&mut replica, at);
            let cursor = applied(&replica);
            let what = format!("after event {}", at + 1);
            if cursor < last {
                return Err(format!("{what} the cursor went back to {cursor}"));
            }
            if ordered.get(&cursor) != Some(replica.state()) {
                return Err(format!(
                    "{what} the state differs from ordered delivery at {cursor}"
                ));
            }
            if *replica.sync() != Sync::Live && !replica.controls(&viewer).actions.is_empty() {
                return Err(format!(
                    "{what} an action is offered while the replica is behind"
                ));
            }
            last = cursor;
            cursors.push(cursor);
        }
        if last != self.len() as u64 || *replica.sync() != Sync::Live {
            return Err(format!(
                "ended at cursor {last} of {}, {:?}",
                self.len(),
                replica.sync()
            ));
        }
        Ok(cursors)
    }

    /// The order the matrix row gives, at the first place where three events in a
    /// row each end their commit. Returns it, and where its four deliveries are.
    fn row_order(&self) -> Result<(Vec<usize>, usize), String> {
        let alone = |at: usize| ends_commit(&self.events[at]);
        let start = (0..self.len().saturating_sub(2))
            .find(|&at| (at == 0 || alone(at - 1)) && (at..at + 3).all(alone))
            .ok_or("no three commits of one event each in a row")?;
        let mut order: Vec<usize> = (0..start).collect();
        order.extend([start, start + 2, start + 2, start + 1]);
        order.extend(start + 3..self.len());
        Ok((order, start))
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

    /// The matrix row, then the shuffles.
    pub fn redeliver(&self) -> Result<Shown, String> {
        let ordered = self.ordered()?;
        let (order, start) = self.row_order()?;
        let cursors = self.follow(&ordered, &order)?;
        let row: [u64; 4] = cursors[start..start + 4].try_into().map_err(said)?;
        // The row's 1, 1, 1 and 3, counted from where it starts.
        let base = start as u64;
        if row != [base + 1, base + 1, base + 1, base + 3] {
            return Err(format!("the row's cursors were {row:?}"));
        }
        for seed in 0..SHUFFLES {
            self.follow(&ordered, &self.shuffled(seed))
                .map_err(|error| format!("seed {seed}: {error}"))?;
        }
        Ok(Shown {
            events: self.len(),
            row,
            shuffles: SHUFFLES,
        })
    }

    /// The matrix row as a fixture in the form of `fixtures/protocol/v0`, with
    /// what this replica showed, for another implementation to be held to.
    pub fn fixture(&self) -> Result<Value, String> {
        let viewer: ActorId = serde_json::from_value(json!(self.viewer)).map_err(said)?;
        let (order, _) = self.row_order()?;
        let session: SessionId = serde_json::from_value(json!(self.session)).map_err(said)?;
        let mut replica = Replica::new(session);
        let attach = serde_json::to_value(replica.attach()).map_err(said)?;
        replica.receive(frame(self.answer())?);
        let mut steps = vec![json!({"attach": attach}), json!({"frame": self.answer()})];
        for at in order {
            self.deliver(&mut replica, at);
            let mut expect = serde_json::to_value(replica.checkpoint(&viewer)).map_err(said)?;
            expect["session"] = json!(self.session);
            expect["viewer"] = json!(self.viewer);
            steps.push(json!({"deliver": [self.events[at]["id"]]}));
            steps.push(json!({"expect": expect}));
        }
        Ok(
            json!({"name": "recorded-redelivery", "requirements": ["RIG-EVT-002"],
            "about": "A recorded log, delivered in the order the matrix row gives.",
            "events": self.events, "steps": steps}),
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
