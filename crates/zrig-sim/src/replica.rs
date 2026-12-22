//! The real client replica from `zrig-core`, under faults and hostile frames.
//!
//! A generated history is grouped into commits. While it is generated, a
//! separate [`Truth`] records which actions are really possible after each
//! event. It is written from the protocol's rules, not from the replica's code.
//! After every frame, what the replica offers is compared with it.

use std::collections::BTreeMap;

use serde_json::json;
use zrig_core::proto::*;
use zrig_core::{Delivery, Replica, Sync, apply};

use crate::rng::Rng;

macro_rules! rules {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum Rule { $($(#[$doc])* $name),* }
        impl Rule {
            pub const ALL: &'static [Rule] = &[$(Rule::$name),*];
        }
    };
}
pub(crate) use rules;

rules! {
    /// After a conflict nothing is offered until the client has started again
    /// from nothing, whatever arrives in between (RIG-EVT-002).
    StaysStopped,
    /// The state never comes from the middle of a commit.
    WholeCommits,
    /// No decision is offered on an ended or interrupted turn or an ended run.
    LiveTurnOnly,
    /// No decision is offered on a request that expands access, or might.
    NoExpandedAccess,
    /// A pending request is always shown, with a reason if it is not offered.
    ShownWithReason,
    /// Another event at a position the client holds stops the client, also at
    /// the edge of a snapshot. Ignoring it is not enough.
    SeesConflicts,
    /// A snapshot or attach answer that cannot be right is not acted on: a
    /// wrong schema or incarnation, or one that is behind the client.
    RejectsForeign,
    /// Exactly the possible actions are offered.
    TrueActions,
    /// The state equals ordered replay up to its cursor, after every frame
    /// (RIG-EVT-002).
    Converges,
    /// A client that does what its sync status asks for gets back to live. On an
    /// ordered link it is live once everything it was sent has arrived.
    Recovers,
}

/// The first breach of each rule, by rule.
pub type Breaches = BTreeMap<Rule, String>;

const SESSION: &str = "s";
const INCARNATION: &str = "i";
const VIEWER: &str = "viewer";
const OWNER: &str = "owner";

macro_rules! make {
    ($kind:ident, $($text:tt)*) => {
        $kind::new(format!($($text)*)).expect("generated IDs are valid")
    };
}

#[derive(Clone, Debug)]
struct Pending {
    revision: u64,
    turn: TurnId,
    expands: Option<bool>,
    answerable: bool,
}

/// What is really possible, for the viewer.
#[derive(Clone, Debug, Default)]
struct Truth {
    revoked: bool,
    /// An unknown event that may not be skipped was seen.
    frozen: bool,
    run: Option<(u64, bool)>,
    can_interrupt: bool,
    turn: Option<TurnId>,
    interrupted: bool,
    undelivered: bool,
    requests: BTreeMap<RequestId, Pending>,
}

impl Truth {
    fn acts(&self) -> bool {
        !self.revoked && !self.frozen
    }

    fn allows(&self, action: &Action) -> Result<(), (Rule, &'static str)> {
        let ready = matches!(self.run, Some((_, true)));
        let no = |why| Err((Rule::TrueActions, why));
        if !self.acts() {
            return no("the viewer cannot act at all");
        }
        match action {
            Action::Submit if ready && self.turn.is_none() && !self.undelivered => Ok(()),
            Action::Submit => no("submit is not possible now"),
            Action::Interrupt { turn }
                if ready
                    && self.can_interrupt
                    && !self.interrupted
                    && self.turn.as_ref() == Some(turn) =>
            {
                Ok(())
            }
            Action::Interrupt { .. } => no("interrupt is not possible now"),
            Action::Decide { request, revision } => match self.requests.get(request) {
                Some(p) if p.revision == *revision => {
                    if self.turn.as_ref() != Some(&p.turn) || self.interrupted || !ready {
                        Err((Rule::LiveTurnOnly, "its turn or run is over or interrupted"))
                    } else if p.expands != Some(false) {
                        Err((Rule::NoExpandedAccess, "it expands access, or might"))
                    } else if p.answerable {
                        Ok(())
                    } else {
                        no("the request cannot be answered here")
                    }
                }
                _ => no("the request is not pending at this revision"),
            },
        }
    }

    /// Every action that should be offered.
    fn expected(&self) -> Vec<Action> {
        let turns = self
            .turn
            .iter()
            .map(|t| Action::Interrupt { turn: t.clone() });
        let requests = self.requests.iter().map(|(id, p)| Action::Decide {
            request: id.clone(),
            revision: p.revision,
        });
        std::iter::once(Action::Submit)
            .chain(turns)
            .chain(requests)
            .filter(|a| self.allows(a).is_ok())
            .collect()
    }
}

/// A generated session log.
struct History {
    events: Vec<Event>,
    /// Truth after each event. Index 0 is before the first.
    truth: Vec<Truth>,
    /// Sequence of the last event of each commit.
    commits: Vec<u64>,
    now: Truth,
    next: u64,
}

impl History {
    fn generate(rng: &mut Rng) -> Self {
        let mut h = Self {
            events: vec![],
            truth: vec![Truth::default()],
            commits: vec![],
            now: Truth::default(),
            next: 1,
        };
        h.push(SessionCreated { title: None });
        for actor in [OWNER, VIEWER] {
            h.push(ActorAdmitted {
                actor: make!(ActorId, "{actor}"),
                label: actor.into(),
                can: vec![
                    CommandKind::Submit,
                    CommandKind::Decide,
                    CommandKind::Interrupt,
                ],
            });
        }
        h.commit();
        for _ in 0..rng.range(5, 60) {
            h.grow(rng);
            h.commit();
        }
        h
    }

    fn name(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn push(&mut self, body: impl Into<EventBody>) {
        let sequence = self.events.len() as u64 + 1;
        let cursor = Cursor {
            incarnation: make!(IncarnationId, "{INCARNATION}"),
            sequence,
        };
        let (session, id) = (make!(SessionId, "{SESSION}"), make!(EventId, "e{sequence}"));
        self.add(Event::new(session, cursor, id, sequence, &body.into()));
    }

    fn add(&mut self, event: Event) {
        self.events.push(event);
        self.truth.push(self.now.clone());
    }

    fn commit(&mut self) {
        let end = self.events.len() as u64;
        if self.commits.last() != Some(&end) {
            self.commits.push(end);
        }
    }

    /// One commit's worth of something plausible.
    fn grow(&mut self, rng: &mut Rng) {
        // A host that forgets to withdraw requests must not mislead a client.
        let careless = rng.chance(15);
        let n = self.name();
        let Some((run, ready)) = self.now.run else {
            let run = n;
            self.now.run = Some((run, false));
            return self.push(RunStarting {
                run,
                label: "fake".into(),
            });
        };
        if !ready {
            self.now.run = Some((run, true));
            self.now.can_interrupt = rng.chance(80);
            let support = if self.now.can_interrupt {
                Support::Supported
            } else {
                Support::Unknown
            };
            let capabilities = [("interrupt".to_owned(), support)].into();
            return self.push(RunReady { run, capabilities });
        }
        match (rng.range(0, 100), self.now.turn.clone()) {
            (0..2, _) => self.unknown(rng.chance(80)),
            (2..4, _) if !self.now.revoked => {
                self.now.revoked = true;
                self.push(ActorRevoked {
                    actor: make!(ActorId, "{VIEWER}"),
                });
            }
            (4..9, turn) => {
                if !careless {
                    self.end_turn(turn, TurnOutcome::Lost);
                }
                self.now.run = None;
                self.now.undelivered = false;
                self.push(RunEnded {
                    run,
                    reason: RunEnd::Exited,
                    exit_code: None,
                    detail: None,
                });
                // The turn cannot be open once a new run may start.
                if careless {
                    self.commit();
                    let turn = self.now.turn.clone();
                    self.end_turn(turn, TurnOutcome::Lost);
                }
            }
            (_, None) => self.start_turn(n, run),
            (9..20, Some(turn)) if careless => {
                self.now.turn = None;
                self.now.interrupted = false;
                self.push(TurnEnded {
                    turn,
                    outcome: TurnOutcome::Completed,
                    detail: None,
                });
                self.commit();
                self.withdraw(WithdrawReason::TurnEnded);
            }
            (9..20, turn) => self.end_turn(turn, TurnOutcome::Completed),
            (20..30, Some(turn)) if !self.now.interrupted => self.interrupt(n, turn, careless),
            (30..60, Some(turn)) if !self.now.interrupted => self.ask(n, turn, rng),
            (60..80, _) if !self.now.requests.is_empty() => self.settle_request(n, rng),
            (_, Some(turn)) => self.push(ItemAdded {
                item: make!(ItemId, "i{n}"),
                turn: Some(turn),
                kind: ItemKind::AgentMessage,
                text: "text".into(),
                operation: None,
                outcome: Some(ItemOutcome::Completed),
                by: None,
                command: None,
            }),
        }
    }

    fn unknown(&mut self, skippable: bool) {
        self.now.frozen |= !skippable;
        let sequence = self.events.len() as u64 + 1;
        let event = json!({
            "schema": SCHEMA, "session": SESSION, "id": format!("e{sequence}"), "at": 0,
            "cursor": {"incarnation": INCARNATION, "sequence": sequence},
            "kind": "future.kind", "skippable": skippable, "body": {},
        });
        let event = serde_json::from_str(&event.to_string()).expect("a valid envelope");
        self.add(event);
    }

    fn start_turn(&mut self, n: u64, run: u64) {
        let (item, dispatch) = (make!(ItemId, "i{n}"), make!(DispatchId, "d{n}"));
        let command = make!(CommandId, "c{n}");
        self.push(ItemAdded {
            item: item.clone(),
            turn: None,
            kind: ItemKind::UserMessage,
            text: "go".into(),
            operation: None,
            outcome: Some(ItemOutcome::Completed),
            by: Some(make!(ActorId, "{OWNER}")),
            command: Some(command.clone()),
        });
        self.now.undelivered = true;
        self.push(DispatchIntended {
            dispatch: dispatch.clone(),
            command,
            run,
            target: Target::Item(item.clone()),
        });
        self.commit();
        let turn = make!(TurnId, "t{n}");
        self.now.turn = Some(turn.clone());
        self.now.interrupted = false;
        self.push(TurnStarted {
            turn: turn.clone(),
            run,
        });
        self.now.undelivered = false;
        self.push(DispatchUpdated {
            dispatch,
            target: Target::Item(item),
            status: DispatchStatus::Acknowledged,
            detail: None,
            turn: Some(turn),
        });
    }

    fn withdraw(&mut self, reason: WithdrawReason) {
        while let Some((request, p)) = self.now.requests.pop_first() {
            self.push(RequestWithdrawn {
                request,
                revision: p.revision,
                reason: reason.clone(),
            });
        }
    }

    fn end_turn(&mut self, turn: Option<TurnId>, outcome: TurnOutcome) {
        self.withdraw(WithdrawReason::TurnEnded);
        if let Some(turn) = turn {
            self.now.turn = None;
            self.now.interrupted = false;
            self.push(TurnEnded {
                turn,
                outcome,
                detail: None,
            });
        }
    }

    fn interrupt(&mut self, n: u64, turn: TurnId, careless: bool) {
        self.now.interrupted = true;
        self.push(InterruptRequested {
            turn,
            by: make!(ActorId, "{OWNER}"),
            command: make!(CommandId, "c{n}"),
        });
        if careless {
            self.commit();
        }
        self.withdraw(WithdrawReason::Interrupted);
    }

    fn ask(&mut self, n: u64, turn: TurnId, rng: &mut Rng) {
        // Sometimes replace a pending request by its next revision.
        let old = self.now.requests.iter().next();
        let (request, revision) = match old {
            Some((id, p)) if rng.chance(40) => (id.clone(), p.revision + 1),
            _ => (make!(RequestId, "r{n}"), 1),
        };
        let (ask, expands, answerable) = if rng.chance(70) {
            let expands = [None, Some(true), Some(false), Some(false)][rng.range(0, 4) as usize];
            let options = if rng.chance(90) {
                [("allow", Effect::Allow), ("deny", Effect::Deny)]
                    .map(|(id, effect)| ApprovalOption {
                        id: make!(OptionId, "{id}"),
                        label: id.into(),
                        effect,
                        scope: Scope::Once,
                        ends_turn: false,
                    })
                    .into()
            } else {
                vec![]
            };
            let answerable = !options.is_empty();
            let ask = Ask::Approval {
                operation: Operation::Tool {
                    name: "tool".into(),
                    input: String::new(),
                },
                reason: None,
                expands_access: expands,
                options,
            };
            (ask, expands, answerable)
        } else {
            let secret = rng.chance(20);
            let question = Question {
                id: "q".into(),
                prompt: "?".into(),
                options: vec![],
                free_text: true,
                multiple: false,
                secret,
            };
            // A question grants nothing.
            let questions = vec![question];
            (Ask::Question { questions }, Some(false), !secret)
        };
        let pending = Pending {
            revision,
            turn: turn.clone(),
            expands,
            answerable,
        };
        self.now.requests.insert(request.clone(), pending);
        self.push(RequestOpened {
            request,
            revision,
            turn: Some(turn),
            item: None,
            ask,
            digest: format!("sha256:{n}"),
        });
    }

    fn settle_request(&mut self, n: u64, rng: &mut Rng) {
        let Some((request, p)) = self.now.requests.pop_first() else {
            return;
        };
        let revision = p.revision;
        if p.answerable && !self.now.interrupted && rng.chance(60) {
            self.push(RequestDecided {
                request,
                revision,
                answer: Answer::Option {
                    option: make!(OptionId, "deny"),
                },
                by: make!(ActorId, "{OWNER}"),
                command: make!(CommandId, "c{n}"),
            });
        } else {
            self.push(RequestWithdrawn {
                request,
                revision,
                reason: WithdrawReason::Provider,
            });
        }
    }

    fn replay(&self, upto: u64) -> State {
        let mut state = State::default();
        for event in &self.events[..upto as usize] {
            apply(&mut state, event);
        }
        state
    }

    fn snapshot(&self, at: u64) -> Snapshot {
        let last = &self.events[at as usize - 1];
        Snapshot {
            schema: SCHEMA,
            session: last.session.clone(),
            cursor: last.cursor.clone(),
            event: Some(last.id.clone()),
            state: self.replay(at),
        }
    }
}

/// A frame on its way, and whether it starts a client again from nothing.
#[derive(Clone)]
struct InFlight {
    frame: HostFrame,
    restarts: bool,
    /// Which of the client's attaches this answers, counted from 1.
    answers: Option<u64>,
}

struct Client<'a> {
    history: &'a History,
    replica: Replica,
    viewer: ActorId,
    /// How many commits the host has made.
    committed: usize,
    attached: bool,
    ordered: bool,
    asked: u64,
    /// The answer to the latest attach has arrived, with the snapshot if one
    /// follows. Until then the client may ignore events.
    answered: bool,
    /// `attached` for the latest attach has arrived.
    told: bool,
    link: Vec<InFlight>,
    /// A conflict was reported and the client has not started again since.
    stopped: bool,
    /// What ended the client's stop without a new start.
    cleared_by: String,
    breaches: Breaches,
    trail: Vec<String>,
}

/// How frames reach the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// As a healthy stream socket delivers them.
    Ordered,
    /// Frames are also lost, repeated and reordered (RIG-EVT-002).
    Faulty,
}

/// Percentages for one seed.
#[derive(Clone, Copy, Debug)]
struct Rates {
    lose: u64,
    repeat: u64,
    reorder: u64,
    attack: u64,
    cut: u64,
}

/// Run one seed. Returns the first breach of each rule.
pub fn run(seed: u64, link: Link) -> Breaches {
    let mut rng = Rng::new(seed);
    let history = History::generate(&mut rng);
    let mut client = Client {
        history: &history,
        replica: Replica::new(make!(SessionId, "{SESSION}")),
        viewer: make!(ActorId, "{VIEWER}"),
        committed: 1,
        attached: false,
        ordered: link == Link::Ordered,
        asked: 0,
        answered: false,
        told: false,
        link: vec![],
        stopped: false,
        cleared_by: String::new(),
        breaches: Breaches::new(),
        trail: vec![],
    };
    // Each seed has its own mix, as in the session simulator.
    let mut some = |max| {
        if rng.chance(50) { rng.range(1, max) } else { 0 }
    };
    let mut rates = Rates {
        lose: some(15),
        repeat: some(25),
        reorder: some(30),
        attack: some(15) * 4,
        cut: some(30),
    };
    if link == Link::Ordered {
        (rates.lose, rates.repeat, rates.reorder) = (0, 0, 0);
    }
    client.attach(&mut rng);
    for _ in 0..history.commits.len() * 8 {
        client.step(&mut rng, rates);
    }
    client.finish(&mut rng, link);
    client.breaches
}

impl Client<'_> {
    fn head(&self) -> u64 {
        self.history.commits[self.committed - 1]
    }

    fn breach(&mut self, rule: Rule, detail: String) {
        let trail = &self.trail[self.trail.len().saturating_sub(16)..];
        let text = || format!("{detail}\n    after: {}", trail.join("\n           "));
        self.breaches.entry(rule).or_insert_with(text);
    }

    fn send(&mut self, frame: HostFrame, restarts: bool) {
        self.link.push(InFlight {
            frame,
            restarts,
            answers: None,
        });
    }

    /// The client asks to attach. The host answers at once, behind whatever is
    /// already on its way.
    fn attach(&mut self, rng: &mut Rng) {
        let attach = self.replica.attach();
        self.trail
            .push(format!("client attaches {:?}", attach.after));
        self.attached = true;
        self.answered = false;
        self.told = false;
        let known = attach.after.as_ref().is_none_or(|p| {
            let at = p.cursor.sequence as usize;
            p.cursor.incarnation.as_str() == INCARNATION
                && at <= self.head() as usize
                && self.history.events[at - 1].id == p.event
        });
        let head = self.head();
        let next = match known {
            false => Next::Diverged,
            true if rng.chance(25) => Next::Snapshot,
            true => Next::Events,
        };
        let restarts = attach.after.is_none();
        let answer = Attached {
            session: attach.session,
            incarnation: make!(IncarnationId, "{INCARNATION}"),
            head,
            next,
        };
        self.asked += 1;
        self.link.push(InFlight {
            frame: HostFrame::Attached(answer),
            restarts: restarts && next == Next::Events,
            answers: Some(self.asked),
        });
        if next == Next::Events {
            let from = attach.after.map_or(0, |p| p.cursor.sequence);
            self.send_events(from, head);
        } else {
            let snapshot = self.history.snapshot(head);
            self.link.push(InFlight {
                frame: HostFrame::Snapshot(snapshot),
                restarts: true,
                answers: Some(self.asked),
            });
        }
    }

    fn send_events(&mut self, from: u64, to: u64) {
        for event in &self.history.events[from as usize..to as usize] {
            let frame = HostFrame::Event(event.clone());
            self.link.push(InFlight {
                frame,
                restarts: false,
                answers: None,
            });
        }
    }

    fn step(&mut self, rng: &mut Rng, rates: Rates) {
        match rng.range(0, 100) {
            0..12 => self.commit(rng),
            12..18 if self.needs_attach() => self.attach(rng),
            // An impatient client asks again, so a stale answer is on its way.
            18 => self.attach(rng),
            19..21 if rng.chance(rates.cut) => self.disconnect(),
            21..26 if rng.chance(rates.attack) => self.attack(rng),
            _ if self.link.is_empty() => {}
            _ => {
                let late = rng.chance(rates.reorder);
                let at = if late {
                    rng.range(0, self.link.len().min(12) as u64) as usize
                } else {
                    0
                };
                let item = if rng.chance(rates.repeat) {
                    self.link[at].clone()
                } else {
                    self.link.remove(at)
                };
                if !rng.chance(rates.lose) {
                    self.deliver(item);
                }
                let waits = self.link.is_empty() && self.attached && !self.needs_attach();
                if waits && self.ordered && !self.stopped && *self.replica.sync() != Sync::Live {
                    let detail = format!(
                        "in {:?}, and everything sent has arrived",
                        self.replica.sync()
                    );
                    self.breach(Rule::Recovers, detail);
                }
            }
        }
    }

    fn commit(&mut self, rng: &mut Rng) {
        if self.committed == self.history.commits.len() {
            return;
        }
        let from = self.head();
        self.committed += 1;
        if !self.attached {
            return;
        }
        let to = self.head();
        self.send_events(from, to);
        if rng.chance(40) {
            self.send(result(to), false);
        }
    }

    fn needs_attach(&self) -> bool {
        matches!(
            self.replica.sync(),
            Sync::Gap { .. } | Sync::Resync { .. } | Sync::Closed { .. }
        )
    }

    fn disconnect(&mut self) {
        self.trail.push("disconnect".into());
        if matches!(self.replica.sync(), Sync::Resync { .. }) {
            self.cleared_by = "disconnect".into();
        }
        self.replica.disconnected();
        self.link.clear();
        self.attached = false;
        self.check();
    }

    /// Give the replica something a correct host would never send, or would
    /// not send now.
    fn attack(&mut self, rng: &mut Rng) {
        let applied = self.replica.cursor().map_or(0, |c| c.sequence);
        if !self.attached || applied == 0 {
            return;
        }
        let at = self.history.commits[rng.range(0, self.committed as u64) as usize];
        let mut snapshot = self.history.snapshot(at);
        let answer = |incarnation, head| {
            HostFrame::Attached(Attached {
                session: make!(SessionId, "{SESSION}"),
                incarnation: make!(IncarnationId, "{incarnation}"),
                head,
                next: Next::Events,
            })
        };
        let before = self.replica.sync().clone();
        let (frame, rule) = match rng.range(0, 7) {
            0 | 1 => {
                // Another event where this one is already applied.
                let mut forged = self.history.events[applied as usize - 1].clone();
                forged.id = make!(EventId, "forged");
                (HostFrame::Event(forged), Some(Rule::SeesConflicts))
            }
            2 => {
                snapshot.cursor.incarnation = make!(IncarnationId, "other");
                (HostFrame::Snapshot(snapshot), Some(Rule::RejectsForeign))
            }
            3 => {
                snapshot.schema = SCHEMA + 99;
                (HostFrame::Snapshot(snapshot), Some(Rule::RejectsForeign))
            }
            4 if at < applied => (HostFrame::Snapshot(snapshot), Some(Rule::RejectsForeign)),
            5 if at < applied => (answer(INCARNATION, at), Some(Rule::RejectsForeign)),
            6 => (answer("other", at), Some(Rule::RejectsForeign)),
            // Correct in itself. It only must not end a stop.
            _ => (result(at), None),
        };
        let what = describe(&frame);
        let delivery = self.deliver(InFlight {
            frame,
            restarts: false,
            answers: None,
        });
        let now = self.replica.sync();
        let live = before != Sync::Live && *now == Sync::Live;
        if rule == Some(Rule::SeesConflicts) && self.answered && !self.stopped {
            // Not taken from what the replica reports: this was a conflict.
            self.stopped = true;
            if !matches!(now, Sync::Resync { .. }) {
                let detail = format!("{what} left the client {now:?}, {delivery:?}");
                self.breach(Rule::SeesConflicts, detail);
            }
            self.check();
        }
        let taken = matches!(delivery, Delivery::Applied(_) | Delivery::Duplicate);
        if let Some(rule) = rule
            && (taken || live)
        {
            let detail = format!("{what} was taken as {delivery:?}, from {before:?}");
            self.breach(rule, detail);
        }
    }

    fn deliver(&mut self, item: InFlight) -> Delivery {
        let what = describe(&item.frame);
        let cause = what.split(' ').next().unwrap_or_default().to_owned();
        let was_stopped = matches!(self.replica.sync(), Sync::Resync { .. });
        let next = match &item.frame {
            HostFrame::Attached(attached) => Some(attached.next),
            _ => None,
        };
        let delivery = self.replica.receive(item.frame);
        let sync = self.replica.sync().clone();
        self.trail.push(format!("{what} -> {delivery:?}, {sync:?}"));
        if item.answers == Some(self.asked) {
            // A snapshot that overtook `attached` is no answer yet.
            self.answered |= next.map_or(self.told, |next| next == Next::Events);
            self.told |= next.is_some();
        }
        if item.restarts {
            self.stopped = false;
        }
        if delivery == Delivery::Stopped && matches!(sync, Sync::Resync { .. }) {
            self.stopped = true;
        }
        if self.stopped && was_stopped && !matches!(sync, Sync::Resync { .. }) {
            self.cleared_by = cause;
        }
        self.check();
        delivery
    }

    fn check(&mut self) {
        let controls = self.replica.controls(&self.viewer);
        let offered = controls.actions;
        if self.stopped {
            if !offered.is_empty() {
                let detail = format!(
                    "{offered:?} offered after a conflict, cleared by: {}",
                    self.cleared_by
                );
                self.breach(Rule::StaysStopped, detail);
            }
            return; // Nothing else is meaningful until it starts again.
        }
        let Some(cursor) = self.replica.cursor() else {
            return;
        };
        let at = cursor.sequence;
        if at > 0 && !self.history.commits.contains(&at) {
            let detail = format!("the state is from event {at}, inside a commit");
            self.breach(Rule::WholeCommits, detail);
            return; // What is possible is only defined between commits.
        }
        if *self.replica.state() != self.history.replay(at) {
            let detail = format!("the state at event {at} is unlike replay");
            self.breach(Rule::Converges, detail);
        }
        let truth = &self.history.truth[at as usize];
        let shown = |id: &RequestId| {
            let mut all = offered
                .iter()
                .chain(controls.blocked.iter().map(|b| &b.action));
            all.any(|a| matches!(a, Action::Decide { request, .. } if request == id))
        };
        if let Some(hidden) = truth.requests.keys().find(|id| !shown(id)) {
            let detail = format!("{hidden} is pending at event {at} and not shown");
            self.breach(Rule::ShownWithReason, detail);
        }
        let wrong = offered
            .iter()
            .find_map(|a| Some((a, truth.allows(a).err()?)));
        if let Some((action, (rule, why))) = wrong {
            self.breach(rule, format!("{action:?} offered at event {at}, but {why}"));
        } else if *self.replica.sync() == Sync::Live {
            let expected = truth.expected();
            if let Some(missing) = expected.iter().find(|a| !offered.contains(a)) {
                let detail = format!("{missing:?} not offered at event {at}");
                self.breach(Rule::TrueActions, detail);
            }
        }
    }

    /// Stop the faults and let the client do what its status asks.
    fn finish(&mut self, rng: &mut Rng, link: Link) {
        while self.committed < self.history.commits.len() {
            self.commit(rng);
        }
        if link == Link::Faulty {
            // A client cannot know that the last frames were lost.
            self.disconnect();
        }
        for _ in 0..20 {
            while !self.link.is_empty() {
                let item = self.link.remove(0);
                self.deliver(item);
            }
            if !self.needs_attach() {
                break;
            }
            self.attach(rng);
        }
        let at = self.replica.cursor().map_or(0, |c| c.sequence);
        if *self.replica.sync() != Sync::Live {
            let detail = format!("stuck in {:?} at event {at}", self.replica.sync());
            self.breach(Rule::Recovers, detail);
        } else if at != self.head() || *self.replica.state() != self.history.replay(at) {
            let detail = format!("live at event {at} of {}, unlike replay", self.head());
            self.breach(Rule::Converges, detail);
        }
    }
}

fn result(sequence: u64) -> HostFrame {
    HostFrame::Result(CommandResult {
        session: make!(SessionId, "{SESSION}"),
        command: make!(CommandId, "c1"),
        outcome: Outcome::Accepted,
        sequence: Some(sequence),
    })
}

fn describe(frame: &HostFrame) -> String {
    match frame {
        HostFrame::Event(e) => format!("event {} {} {}", e.cursor.sequence, e.id, e.kind),
        HostFrame::Snapshot(s) => format!(
            "snapshot at {} of {}, schema {}",
            s.cursor.sequence, s.cursor.incarnation, s.schema
        ),
        HostFrame::Attached(a) => {
            format!("attached {} {:?} head {}", a.incarnation, a.next, a.head)
        }
        HostFrame::Result(r) => format!("result at {:?}", r.sequence),
        other => format!("{other:?}"),
    }
}
