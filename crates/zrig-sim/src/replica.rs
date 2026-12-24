//! The real client replica from `zrig-core`, under faults and hostile frames.
//!
//! A generated history is grouped into commits. While it is generated, a
//! separate `Truth` records which actions are really possible after each
//! event. It is written from the protocol's rules, not from the replica's code.
//! After every frame, what the replica offers is compared with it.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde_json::json;
use zrig_core::proto::*;
use zrig_core::{Delivery, Replica, Sync, apply, digest};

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
    /// Nothing that expands access, or might, can be allowed. A basis counts only
    /// while it fits the sandbox of the run. The host declines what nobody can allow, so
    /// no answer is offered. Only if the basis is new to the client, the host may know it
    /// and wait, so the client offers the denial (RIG-AUTH-003).
    NoExpandedAccess,
    /// No answer is offered to a request that asks for something the client does not
    /// know, because nobody has seen that (RIG-AUTH-003).
    KnowsAllOfIt,
    /// A pending request is always shown, with a reason if it is not offered.
    ShownWithReason,
    /// Another event at a position the client holds stops the client, also at
    /// the edge of a snapshot. Ignoring it is not enough.
    SeesConflicts,
    /// The client compares every frame with all that the host has said since the
    /// history began, also with what it never applied: events that were held, or
    /// ignored while a snapshot was due, and ends that a result, a snapshot or an
    /// attach answer named. An attach that the host confirms does not change that.
    /// Any contradiction stops it (RIG-EVT-002).
    Remembers,
    /// A snapshot or attach answer that cannot be right is not acted on: a
    /// wrong schema or incarnation, or one that is behind the client.
    RejectsForeign,
    /// A commit that the host confirms but does not mark as ended stops the
    /// client, in whichever order the two arrive. Nothing else could help it.
    SeesOpenCommit,
    /// The client is never live below a position that the host has named since
    /// it answered the latest attach.
    KeepsUp,
    /// After a frame that cannot be read, the client attaches without a position
    /// until it has started again.
    StartsAfresh,
    /// Unanswered commands may be sent again only if the host has confirmed the
    /// position that the latest attach named (RIG-CMD-001, RIG-EVT-005).
    ResendsOnlyConfirmed,
    /// A new command names the fence and incarnation of the state it is made
    /// from. There is none while the client is not live (RIG-EVT-005).
    NamesFence,
    /// Exactly the possible actions are offered.
    TrueActions,
    /// An interrupt that nobody has checked is offered like one that was seen to work,
    /// so a view has to be able to tell them apart (RIG-PRV-004).
    ShowsUnchecked,
    /// The state equals ordered replay up to its cursor, after every frame
    /// (RIG-EVT-002).
    Converges,
    /// A client that does what its sync status asks for gets back to live. On an
    /// ordered link it is live once everything it was sent has arrived.
    Recovers,
}

/// The first breach of each rule, by rule.
pub type Breaches = BTreeMap<Rule, String>;
/// After how many frames the client was in each situation. A rule shows nothing where its
/// case does not occur.
pub type Counts = BTreeMap<&'static str, u64>;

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
    /// Without one it lasts until the run ends.
    turn: Option<TurnId>,
    /// A question grants nothing, so it has no access to judge.
    question: bool,
    access: Option<Access>,
    answerable: bool,
    /// It has something that the client does not know.
    newer: bool,
}

impl Pending {
    fn has_new_basis(&self) -> bool {
        matches!(self.access, Some(Access::Other(_)))
    }
}

/// The table in the contract. What is not in it proves nothing.
fn counts(access: Option<&Access>, sandbox: Option<&Sandbox>) -> bool {
    match access {
        Some(Access::ProbedCase) => sandbox == Some(&Sandbox::Active),
        // A state that the client does not know counts as unknown.
        Some(Access::NoMarker) => sandbox != Some(&Sandbox::Inactive),
        Some(Access::NoSandbox) => sandbox == Some(&Sandbox::Inactive),
        Some(Access::NeverSandboxed) => true,
        _ => false,
    }
}

/// What is really possible, for the viewer.
#[derive(Clone, Debug, Default)]
struct Truth {
    revoked: bool,
    /// An unknown event that may not be skipped was seen.
    frozen: bool,
    run: Option<(u64, bool)>,
    sandbox: Option<Sandbox>,
    /// The event that the viewer's commands have to name.
    fence: Option<EventId>,
    /// What the run says about interrupts. Only a clear no rules one out, and only a
    /// clear yes promises anything.
    interrupt: Option<Support>,
    turn: Option<TurnId>,
    interrupted: bool,
    /// The latest interrupt, until the host says that the turn goes on.
    waits: Option<DispatchId>,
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
                    && self.interrupt != Some(Support::Unsupported)
                    && self.waits.is_none()
                    && self.turn.as_ref() == Some(turn) =>
            {
                Ok(())
            }
            Action::Interrupt { .. } => no("interrupt is not possible now"),
            Action::Decide { request, revision } => match self.requests.get(request) {
                Some(p) if p.revision == *revision => {
                    let of_turn = p.turn.is_some();
                    let over = of_turn && (self.turn != p.turn || self.interrupted);
                    if over || !ready {
                        Err((Rule::LiveTurnOnly, "its turn or run is over or interrupted"))
                    } else if !p.question
                        && !p.has_new_basis()
                        && !counts(p.access.as_ref(), self.sandbox.as_ref())
                    {
                        Err((Rule::NoExpandedAccess, "it expands access, or might"))
                    } else if p.newer {
                        Err((Rule::KnowsAllOfIt, "the client does not know all of it"))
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

    /// The options of an approval that can be answered.
    fn options(&self, request: &RequestId) -> &'static [&'static str] {
        match self.requests.get(request) {
            Some(p) if p.question => &[],
            Some(p) if p.has_new_basis() => &["deny"],
            _ => &["allow", "deny"],
        }
    }

    /// What the client has to make of this request.
    fn case(&self, request: &RequestId, revision: u64) -> &'static str {
        let is_new = self.requests[request].has_new_basis();
        let request = request.clone();
        match self.allows(&Action::Decide { request, revision }) {
            Err((_, why)) => why,
            Ok(()) if is_new => "only a no is possible",
            Ok(()) if matches!(self.sandbox, Some(Sandbox::Other(_))) => {
                "an answer is possible, and the client does not know the sandbox state"
            }
            Ok(()) => "an answer is possible",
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
    /// The turn that ended last in this run.
    old_turn: Option<TurnId>,
    next: u64,
    /// How often the log was continued from a copy. It keeps event IDs unique.
    copies: u64,
}

impl History {
    fn generate(rng: &mut Rng) -> Self {
        let mut h = Self {
            events: vec![],
            truth: vec![Truth::default()],
            commits: vec![],
            now: Truth::default(),
            old_turn: None,
            next: 1,
            copies: 0,
        };
        h.push(SessionCreated { title: None });
        for actor in [OWNER, VIEWER] {
            if actor == VIEWER {
                h.now.fence = Some(h.next_id());
            }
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

    /// Go on from the first `keep` commits in another way. With `fence` the host
    /// first writes one for the viewer, because its client has seen more.
    fn continued(&self, keep: usize, fence: bool, rng: &mut Rng) -> Self {
        let end = self.commits[keep - 1] as usize;
        let mut h = Self {
            events: self.events[..end].to_vec(),
            truth: self.truth[..=end].to_vec(),
            commits: self.commits[..keep].to_vec(),
            now: self.truth[end].clone(),
            old_turn: None,
            next: self.next + 1000,
            copies: self.copies + 1,
        };
        if fence {
            h.fence(VIEWER);
            h.commit();
        }
        // The host was restarted, so its provider is gone.
        if let Some((run, _)) = h.now.run {
            h.end_run(run);
            h.commit();
        }
        for _ in 0..rng.range(2, 20) {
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
        let (session, id) = (make!(SessionId, "{SESSION}"), self.next_id());
        // The last event of a commit is marked once the commit is complete.
        self.add(Event::new(
            session,
            cursor,
            id,
            sequence,
            &body.into(),
            false,
        ));
    }

    fn add(&mut self, event: Event) {
        self.events.push(event);
        self.truth.push(self.now.clone());
    }

    fn commit(&mut self) {
        let end = self.events.len() as u64;
        if self.commits.last() != Some(&end) {
            self.commits.push(end);
            if let Some(last) = self.events.last_mut() {
                last.ends_commit = true;
            }
        }
    }

    /// One commit's worth of something plausible.
    fn grow(&mut self, rng: &mut Rng) {
        // A host need not say that a request was closed with its turn.
        let careless = rng.chance(15);
        let n = self.name();
        let Some((run, ready)) = self.now.run else {
            let run = n;
            self.now.run = Some((run, false));
            self.now.interrupt = None;
            return self.push(RunStarting {
                run,
                label: "fake".into(),
                directory: None,
                mode: None,
                continues: run.is_multiple_of(2),
            });
        };
        if !ready {
            self.now.run = Some((run, true));
            return self.ready(run, rng);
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
                    self.end_turn(turn, TurnOutcome::Lost, false);
                }
                self.end_run(run);
            }
            // A provider may ask for a turn that is over, or for none. This host
            // forgets to withdraw the first kind.
            (9..14, None) if self.old_turn.is_some() => {
                let turn = self.old_turn.clone();
                self.ask(n, turn, rng);
            }
            (14..18, _) => self.ask(n, None, rng),
            // The limits change, and this host forgets the open approvals.
            (85..91, _) => self.ready(run, rng),
            (91..94, _) => self.fence([OWNER, VIEWER][rng.range(0, 2) as usize]),
            (60..70, None) if !self.now.requests.is_empty() => self.settle_request(n, rng),
            (_, None) => self.start_turn(n, run),
            (9..20, turn) => self.end_turn(turn, TurnOutcome::Completed, careless),
            (20..30, Some(turn)) => match self.now.waits.take() {
                None => self.interrupt(n, run, turn, careless),
                Some(dispatch) => self.push(InterruptDelayed { turn, dispatch }),
            },
            (30..60, Some(turn)) if !self.now.interrupted || careless => {
                self.ask(n, Some(turn), rng);
            }
            (60..80, _) if !self.now.requests.is_empty() => self.settle_request(n, rng),
            (_, Some(turn)) => self.push(ItemAdded {
                item: make!(ItemId, "i{n}"),
                turn: Some(turn),
                kind: ItemKind::AgentMessage,
                text: "text".into(),
                operation: None,
                outcome: Some(ItemOutcome::Completed),
                resets_at: None,
                by: None,
                command: None,
            }),
        }
    }

    /// It closes whatever is left, without further events.
    fn end_run(&mut self, run: u64) {
        self.now.run = None;
        self.now.undelivered = false;
        self.now.turn = None;
        (self.now.interrupted, self.now.waits) = (false, None);
        self.now.requests.clear();
        self.now.sandbox = None;
        self.old_turn = None;
        self.push(RunEnded {
            run,
            reason: RunEnd::Exited,
            exit_code: None,
            detail: None,
        });
    }

    fn ready(&mut self, run: u64, rng: &mut Rng) {
        let support = match rng.range(0, 10) {
            0 | 1 => Support::Unsupported,
            2 | 3 => Support::Unknown,
            _ => Support::Supported,
        };
        self.now.interrupt = Some(support.clone());
        let newer = Sandbox::Other("from_the_future".to_owned());
        let states = [
            None,
            Some(Sandbox::Active),
            Some(Sandbox::Inactive),
            Some(newer),
        ];
        self.now.sandbox = states[rng.range(0, 4) as usize].clone();
        let approvers = [None, Some(Approver::User), Some(Approver::Provider)];
        self.push(RunReady {
            run,
            capabilities: [("interrupt".to_owned(), support)].into(),
            sandbox: self.now.sandbox.clone(),
            approver: approvers[rng.range(0, 3) as usize].clone(),
            provider: None,
            // Only a run that was asked to go on can confirm it.
            continues: run.is_multiple_of(2),
        });
    }

    fn fence(&mut self, actor: &str) {
        if actor == VIEWER {
            self.now.fence = Some(self.next_id());
        }
        self.push(ActorFenced {
            actor: make!(ActorId, "{actor}"),
        });
    }

    fn next_id(&self) -> EventId {
        make!(EventId, "e{}-{}", self.copies, self.events.len() + 1)
    }

    fn unknown(&mut self, skippable: bool) {
        self.now.frozen |= !skippable;
        let sequence = self.events.len() as u64 + 1;
        let event = json!({
            "schema": SCHEMA, "session": SESSION, "id": self.next_id(), "at": 0,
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
            resets_at: None,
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
        (self.now.interrupted, self.now.waits) = (false, None);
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

    /// Remove the requests of the active turn.
    fn close_requests(&mut self) -> Vec<(RequestId, u64)> {
        let turn = self.now.turn.clone();
        let of_turn = |p: &Pending| p.turn.is_some() && p.turn == turn;
        let mut closed = vec![];
        self.now.requests.retain(|request, p| {
            if of_turn(p) {
                closed.push((request.clone(), p.revision));
            }
            !of_turn(p)
        });
        closed
    }

    /// The turn or the interrupt has closed these already, so saying it again
    /// changes nothing.
    fn withdraw(&mut self, closed: Vec<(RequestId, u64)>, reason: &WithdrawReason) {
        for (request, revision) in closed {
            self.push(RequestWithdrawn {
                request,
                revision,
                reason: reason.clone(),
            });
        }
    }

    fn end_turn(&mut self, turn: Option<TurnId>, outcome: TurnOutcome, careless: bool) {
        let Some(turn) = turn else { return };
        let closed = self.close_requests();
        self.now.turn = None;
        (self.now.interrupted, self.now.waits) = (false, None);
        self.old_turn = Some(turn.clone());
        self.push(TurnEnded {
            turn,
            outcome,
            detail: None,
        });
        if !careless {
            self.withdraw(closed, &WithdrawReason::TurnEnded);
        }
    }

    fn interrupt(&mut self, n: u64, run: u64, turn: TurnId, careless: bool) {
        let closed = self.close_requests();
        let (command, dispatch) = (make!(CommandId, "c{n}"), make!(DispatchId, "d{n}"));
        (self.now.interrupted, self.now.waits) = (true, Some(dispatch.clone()));
        self.push(InterruptRequested {
            turn: turn.clone(),
            by: make!(ActorId, "{OWNER}"),
            command: command.clone(),
        });
        self.push(DispatchIntended {
            dispatch,
            command,
            run,
            target: Target::Turn(turn),
        });
        if !careless {
            self.withdraw(closed, &WithdrawReason::Interrupted);
        }
    }

    fn ask(&mut self, n: u64, turn: Option<TurnId>, rng: &mut Rng) {
        // Sometimes replace a pending request by its next revision.
        let mut open = self.now.requests.iter();
        let old = open.find(|(_, p)| p.turn == turn);
        let (request, revision) = match old {
            Some((id, p)) if rng.chance(40) => (id.clone(), p.revision + 1),
            _ => (make!(RequestId, "r{n}"), 1),
        };
        let (ask, question, access, answerable) = if rng.chance(70) {
            let access = match rng.range(0, 10) {
                0 => None,
                1 => Some(Access::Expands),
                2 => Some(Access::from("future_basis")),
                3 | 4 => Some(Access::NoSandbox),
                5 | 6 => Some(Access::NoMarker),
                7 => Some(Access::NeverSandboxed),
                _ => Some(Access::ProbedCase),
            };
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
                access: access.clone(),
                options,
            };
            (ask, false, access, answerable)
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
            let questions = vec![question];
            (Ask::Question { questions }, true, None, !secret)
        };
        let newer = rng.chance(15);
        let pending = Pending {
            revision,
            turn: turn.clone(),
            question,
            access,
            answerable,
            newer,
        };
        self.now.requests.insert(request.clone(), pending);
        let opened = RequestOpened {
            request,
            revision,
            turn,
            item: None,
            digest: digest(&ask),
            ask,
        };
        if newer {
            self.push_newer(opened, n, rng);
        } else {
            self.push(opened);
        }
    }

    /// The host knows a member somewhere in the request that the client drops. Its digest
    /// covers that too, so it is another one.
    fn push_newer(&mut self, mut opened: RequestOpened, n: u64, rng: &mut Rng) {
        opened.digest = format!("sha256:{n:064x}");
        self.push(opened);
        let event = self.events.last_mut().expect("it was just added");
        let mut newer = serde_json::to_value(&*event).expect("it was made here");
        let ask = &mut newer["body"]["ask"];
        let places = ["", "/operation", "/options/0", "/questions/0"];
        let mut places: Vec<_> = places
            .into_iter()
            .filter(|place| ask.pointer(place).is_some())
            .collect();
        let place = places.swap_remove(rng.range(0, places.len() as u64) as usize);
        let members = ask.pointer_mut(place).expect("it is there");
        members["from_the_future"] = json!(n);
        *event = serde_json::from_value(newer).expect("a member more is no error");
    }

    fn settle_request(&mut self, n: u64, rng: &mut Rng) {
        let Some((request, p)) = self.now.requests.pop_first() else {
            return;
        };
        let revision = p.revision;
        let over = p.turn.is_some() && (p.turn != self.now.turn || self.now.interrupted);
        if p.answerable && !over && rng.chance(60) {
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
            attach: 0,
            schema: SCHEMA,
            session: last.session.clone(),
            cursor: last.cursor.clone(),
            event: last.id.clone(),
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
    /// The host does not continue from the client's position.
    fresh: bool,
}

struct Client {
    /// The log of the host.
    history: Rc<History>,
    /// The log that the client's state comes from. It differs from a host that
    /// was restored, until the client has started again.
    shown: Rc<History>,
    replica: Replica,
    viewer: ActorId,
    /// How many commits the host has made.
    committed: usize,
    attached: bool,
    number: u64,
    ordered: bool,
    asked: u64,
    /// The answer to the latest attach has arrived, with the snapshot if one
    /// follows. Until then the client may ignore events.
    answered: bool,
    /// `attached` for the latest attach has arrived.
    told: bool,
    /// The latest attach named a position.
    from_position: bool,
    /// The host does not continue from the position the client had.
    fresh: bool,
    /// The highest position the host has named since then.
    named: u64,
    /// Events that the client applied one by one since it last started from
    /// nothing. No history here is longer than what a client must remember.
    seen: BTreeSet<u64>,
    /// An attach was answered on this connection, so frames count.
    listens: bool,
    /// Every event that the host sent in this history, whatever became of it.
    said: BTreeMap<u64, Event>,
    /// Every place where it said that a commit ends.
    ends: BTreeSet<u64>,
    /// How often it had attached when it stopped, and when it last got a frame
    /// that it could not read. Only an answer to a later attach ends either.
    stopped_at: u64,
    unread_at: Option<u64>,
    link: Vec<InFlight>,
    /// A conflict was reported and the client has not started again since.
    stopped: bool,
    /// What ended the client's stop without a new start.
    cleared_by: String,
    breaches: Breaches,
    counts: Counts,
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

/// Run one seed. Returns the first breach of each rule, and what occurred.
pub fn run(seed: u64, link: Link) -> (Breaches, Counts) {
    let mut rng = Rng::new(seed);
    let history = Rc::new(History::generate(&mut rng));
    let mut client = Client {
        history: Rc::clone(&history),
        shown: Rc::clone(&history),
        replica: Replica::new(make!(SessionId, "{SESSION}")),
        viewer: make!(ActorId, "{VIEWER}"),
        committed: 1,
        attached: false,
        number: 0,
        ordered: link == Link::Ordered,
        asked: 0,
        answered: false,
        told: false,
        from_position: false,
        fresh: true,
        named: 0,
        seen: BTreeSet::new(),
        listens: false,
        said: BTreeMap::new(),
        ends: BTreeSet::new(),
        stopped_at: 0,
        unread_at: None,
        link: vec![],
        stopped: false,
        cleared_by: String::new(),
        breaches: Breaches::new(),
        counts: Counts::new(),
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
    (client.breaches, client.counts)
}

impl Client {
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
            fresh: false,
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
        self.from_position = attach.after.is_some();
        self.named = 0;
        if self.unread_at.is_some() && attach.after.is_some() {
            let detail = format!("attaches at {:?} after an unreadable frame", attach.after);
            self.breach(Rule::StartsAfresh, detail);
        }
        let known = attach.after.as_ref().is_none_or(|p| {
            let at = p.cursor.sequence as usize;
            p.cursor.incarnation.as_str() == INCARNATION
                && at <= self.head() as usize
                && self.history.events[at - 1].id == p.event
        });
        if known && attach.after.is_some() {
            // Whatever the client holds is in both.
            self.shown = Rc::clone(&self.history);
        }
        if !known {
            let history = self.history.continued(self.committed, true, rng);
            self.history = Rc::new(history);
            self.committed += 1;
        }
        let head = self.head();
        let next = match known {
            false => Next::Diverged,
            true if rng.chance(25) => Next::Snapshot,
            true => Next::Events,
        };
        let restarts = attach.after.is_none();
        let fresh = restarts || next == Next::Diverged;
        self.number = attach.attach;
        let answer = Attached {
            attach: attach.attach,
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
            fresh,
        });
        if next == Next::Events {
            let from = attach.after.map_or(0, |p| p.cursor.sequence);
            self.send_events(from, head);
        } else {
            let mut snapshot = self.history.snapshot(head);
            snapshot.attach = attach.attach;
            if rng.chance(15) && self.committed < self.history.commits.len() {
                // This host goes on before it sends the snapshot, which is then
                // too old.
                self.committed += 1;
                self.send(result(self.head()), false);
            }
            self.link.push(InFlight {
                frame: HostFrame::Snapshot(snapshot),
                restarts: true,
                answers: Some(self.asked),
                fresh,
            });
        }
    }

    fn send_events(&mut self, from: u64, to: u64) {
        let history = Rc::clone(&self.history);
        for event in &history.events[from as usize..to as usize] {
            let frame = HostFrame::Event(event.clone());
            self.link.push(InFlight {
                frame,
                restarts: false,
                answers: None,
                fresh: false,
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
            21 if rng.chance(rates.cut) => self.restore(rng),
            22..26 if rng.chance(rates.attack) => self.attack(rng),
            26 if rng.chance(rates.attack) => self.open_commit(rng),
            27 if self.attached && rng.chance(rates.attack) => self.unreadable(),
            28 | 29 if rng.chance(rates.attack) => self.contradict(rng),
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

    /// The host starts again on an older copy of its log (RIG-EVT-005).
    fn restore(&mut self, rng: &mut Rng) {
        self.disconnect();
        self.committed = rng.range(1, self.committed as u64 + 1) as usize;
        self.trail.push(format!("restored to {}", self.head()));
        self.history = Rc::new(self.history.continued(self.committed, false, rng));
    }

    fn disconnect(&mut self) {
        self.trail.push("disconnect".into());
        if matches!(self.replica.sync(), Sync::Resync { .. }) {
            self.cleared_by = "disconnect".into();
        }
        self.replica.disconnected();
        self.link.clear();
        self.attached = false;
        self.listens = false;
        self.check();
    }

    fn stop(&mut self) {
        self.stopped = true;
        self.stopped_at = self.asked;
        self.listens = false;
    }

    fn unreadable(&mut self) {
        let delivery = self.replica.unreadable();
        let sync = self.replica.sync();
        self.trail
            .push(format!("unreadable -> {delivery:?}, {sync:?}"));
        self.unread_at = Some(self.asked);
        self.stop();
        self.check();
    }

    /// The next commit, whose last event does not say so, and a result that
    /// names its end.
    fn open_commit(&mut self, rng: &mut Rng) {
        let at = self.replica.cursor().map_or(0, |c| c.sequence);
        if !Rc::ptr_eq(&self.shown, &self.history) {
            return;
        }
        let next = self.history.commits.iter().find(|end| **end > at);
        let Some(&end) = next.filter(|_| at > 0 && *self.replica.sync() == Sync::Live) else {
            return;
        };
        let events = &self.history.events[at as usize..end as usize];
        let mut frames: Vec<_> = events.iter().cloned().map(HostFrame::Event).collect();
        if let Some(HostFrame::Event(last)) = frames.last_mut() {
            last.ends_commit = false;
        }
        let first = rng.chance(50);
        frames.insert(if first { 0 } else { frames.len() }, result(end));
        for frame in frames {
            self.deliver(InFlight {
                frame,
                restarts: false,
                answers: None,
                fresh: false,
            });
        }
        let now = self.replica.sync().clone();
        if !matches!(now, Sync::Resync { .. }) {
            let detail = format!("commit {end} is confirmed and not ended: {now:?}, {first}");
            self.breach(Rule::SeesOpenCommit, detail);
        }
        self.stop();
        self.check();
    }

    /// Contradict one thing that the host has said.
    fn contradict(&mut self, rng: &mut Rng) {
        if !self.listens || self.stopped {
            return;
        }
        let mut places: BTreeSet<u64> = self.said.keys().chain(&self.ends).copied().collect();
        // Often something that the client has not applied.
        let applied = self.replica.cursor().map_or(0, |c| c.sequence);
        let ahead = places.split_off(&(applied + 1));
        if !ahead.is_empty() && (places.is_empty() || rng.chance(50)) {
            places = ahead;
        }
        let any = rng.range(0, places.len() as u64) as usize;
        let Some(&at) = places.iter().nth(any) else {
            return;
        };
        let said = self.said.get(&at).cloned();
        let ends = self.ends.contains(&at);
        let real = self.history.events.get(at as usize - 1).cloned();
        let frame = match (rng.range(0, 5), said, real) {
            (0, Some(mut event), _) => {
                event.id = make!(EventId, "forged");
                HostFrame::Event(event)
            }
            (1, Some(mut event), _) => {
                event.at += 1;
                HostFrame::Event(event)
            }
            // The same event at another place.
            (2, Some(mut event), _) => {
                event.cursor.sequence += rng.range(1, 4);
                HostFrame::Event(event)
            }
            (3, Some(event), _) if !event.ends_commit => result(at),
            (_, _, Some(mut event)) if ends => {
                event.ends_commit = false;
                HostFrame::Event(event)
            }
            _ => return,
        };
        let what = describe(&frame);
        let before = self.replica.sync().clone();
        let delivery = self.deliver(InFlight {
            frame,
            restarts: false,
            answers: None,
            fresh: false,
        });
        let now = self.replica.sync().clone();
        if !matches!(now, Sync::Resync { .. }) {
            let detail = format!(
                "{what} contradicts event {at}, said to end a commit: {ends}. The client was \
                 {before:?} and is {now:?}, {delivery:?}"
            );
            self.breach(Rule::Remembers, detail);
        }
        self.stop();
        self.check();
    }

    /// Give the replica something a correct host would never send, or would
    /// not send now.
    fn attack(&mut self, rng: &mut Rng) {
        let applied = self.replica.cursor().map_or(0, |c| c.sequence);
        if !self.attached || applied == 0 || !Rc::ptr_eq(&self.shown, &self.history) {
            return;
        }
        let at = self.history.commits[rng.range(0, self.committed as u64) as usize];
        let mut snapshot = self.history.snapshot(at);
        let number = self.number;
        snapshot.attach = number;
        let answer = |incarnation, head| {
            HostFrame::Attached(Attached {
                attach: number,
                session: make!(SessionId, "{SESSION}"),
                incarnation: make!(IncarnationId, "{incarnation}"),
                head,
                next: Next::Events,
            })
        };
        let before = self.replica.sync().clone();
        // A client that waits for an answer and named no position cannot tell a
        // wrong one from the right one.
        let known = self.told || self.from_position;
        let any = rng.range(0, self.seen.len().max(1) as u64) as usize;
        let seen = self.seen.iter().nth(any).copied();
        let (frame, rule) = match (rng.range(0, 10), seen) {
            (0 | 1, _) => {
                // Another event where this one is already applied.
                let mut forged = self.history.events[applied as usize - 1].clone();
                forged.id = make!(EventId, "forged");
                (HostFrame::Event(forged), Some(Rule::SeesConflicts))
            }
            (7 | 8, Some(seen)) => {
                // Also further back, and with the same ID.
                let mut forged = self.history.events[seen as usize - 1].clone();
                if rng.chance(50) {
                    forged.id = make!(EventId, "forged");
                } else {
                    forged.at += 1;
                }
                (HostFrame::Event(forged), Some(Rule::SeesConflicts))
            }
            (9, Some(seen)) if at > applied && !self.fresh => {
                // It names an event that the client has at another position.
                snapshot.event = self.history.events[seen as usize - 1].id.clone();
                (HostFrame::Snapshot(snapshot), Some(Rule::RejectsForeign))
            }
            (2, _) => {
                snapshot.cursor.incarnation = make!(IncarnationId, "other");
                (HostFrame::Snapshot(snapshot), Some(Rule::RejectsForeign))
            }
            (3, _) => {
                snapshot.schema = SCHEMA + 99;
                (HostFrame::Snapshot(snapshot), Some(Rule::RejectsForeign))
            }
            (4, _) if at < applied => (HostFrame::Snapshot(snapshot), Some(Rule::RejectsForeign)),
            (5, _) if at < applied && known => {
                (answer(INCARNATION, at), Some(Rule::RejectsForeign))
            }
            (6, _) if known => (answer("other", at), Some(Rule::RejectsForeign)),
            // Correct in itself. It only must not end a stop.
            _ => (result(at), None),
        };
        let what = describe(&frame);
        let delivery = self.deliver(InFlight {
            frame,
            restarts: false,
            answers: None,
            fresh: false,
        });
        let now = self.replica.sync();
        let live = before != Sync::Live && *now == Sync::Live;
        if rule == Some(Rule::SeesConflicts) && self.answered && !self.stopped {
            // Not taken from what the replica reports: this was a conflict.
            self.stopped = true;
            self.stopped_at = self.asked;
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
        let named = match &item.frame {
            HostFrame::Event(e) => Some((Some(&e.cursor.incarnation), e.cursor.sequence)),
            HostFrame::Snapshot(s) => Some((Some(&s.cursor.incarnation), s.cursor.sequence)),
            // Only the first answer to an attach counts.
            HostFrame::Attached(a) if item.answers.is_some() => {
                Some((Some(&a.incarnation), a.head))
            }
            HostFrame::Result(r) => r.sequence.map(|sequence| (None, sequence)),
            _ => None,
        };
        let named = named
            .filter(|(of, _)| of.is_none_or(|i| i.as_str() == INCARNATION))
            .map_or(0, |(_, sequence)| sequence);
        let frame = item.frame.clone();
        let delivery = self.replica.receive(item.frame);
        let sync = self.replica.sync().clone();
        self.trail.push(format!("{what} -> {delivery:?}, {sync:?}"));
        if let Delivery::Attached { confirmed } = delivery {
            let latest = item.answers == Some(self.asked) && !self.told;
            let known = self.from_position && next.is_some_and(|n| n != Next::Diverged);
            if !latest || confirmed != known {
                let detail = format!("{what} -> {delivery:?}, known: {known}, latest: {latest}");
                self.breach(Rule::ResendsOnlyConfirmed, detail);
            }
        }
        if delivery != Delivery::Stopped {
            let first = item.answers == Some(self.asked) && !self.told;
            self.remember(frame, first);
        }
        if item.answers == Some(self.asked) {
            // A snapshot that overtook `attached` is no answer yet.
            self.answered |= next.map_or(self.told, |next| next == Next::Events);
            self.told |= next.is_some();
            self.fresh = item.fresh;
            if self.answered && item.restarts {
                self.stopped &= self.asked <= self.stopped_at;
                self.unread_at = self.unread_at.filter(|at| self.asked <= *at);
            }
            if self.answered && item.fresh {
                self.seen.clear();
            }
            // A client may turn the snapshot down and keep what it shows.
            let begins =
                matches!(delivery, Delivery::Attached { .. }) && next == Some(Next::Events);
            if item.fresh && (begins || delivery == Delivery::Applied(0)) {
                self.shown = Rc::clone(&self.history);
            }
        }
        if self.told {
            self.named = self.named.max(named);
        }
        if let Delivery::Applied(count) = delivery {
            let at = self.replica.cursor().map_or(0, |c| c.sequence);
            self.seen.extend(at - count as u64 + 1..=at);
        }
        if delivery == Delivery::Stopped && matches!(sync, Sync::Resync { .. }) {
            self.stop();
        }
        if self.stopped && was_stopped && !matches!(sync, Sync::Resync { .. }) {
            self.cleared_by = cause;
        }
        self.check();
        delivery
    }

    /// Notes what the host has said with a frame that did not stop the client.
    fn remember(&mut self, frame: HostFrame, first_answer: bool) {
        match frame {
            HostFrame::Attached(a) if first_answer => {
                if !self.from_position || a.next == Next::Diverged {
                    // A new history. Nothing before counts against it.
                    self.said.clear();
                    self.ends.clear();
                }
                self.listens = !self.stopped || self.asked > self.stopped_at;
                self.ends.insert(a.head);
            }
            _ if !self.listens => {}
            HostFrame::Event(event) => {
                self.said.entry(event.cursor.sequence).or_insert(event);
            }
            HostFrame::Result(r) => self.ends.extend(r.sequence),
            HostFrame::Snapshot(s) if s.attach == self.number && self.told => {
                self.ends.insert(s.cursor.sequence);
            }
            _ => {}
        }
    }

    /// A command the viewer would make now has to fit the state on the screen.
    fn check_command(&mut self) {
        let body = CommandBody::Submit(Submit { text: "go".into() });
        // The replica keeps each command, and takes an ID only once.
        let mut replica = self.replica.clone();
        let command = replica.command(&self.viewer, make!(CommandId, "new"), body);
        let at = self.replica.cursor().map_or(0, |c| c.sequence);
        let live = *self.replica.sync() == Sync::Live && !self.stopped;
        let history = Rc::clone(&self.shown);
        let truth = &history.truth[at as usize];
        let detail = match command {
            Some(_) if !live => format!("made a command in {:?}", self.replica.sync()),
            Some(_) if truth.revoked => "made a command without access".into(),
            Some(c) if Some(&c.fence) != truth.fence.as_ref() => {
                format!("names {} at event {at}, not {:?}", c.fence, truth.fence)
            }
            Some(c) if c.incarnation.as_str() != INCARNATION => {
                format!("names incarnation {}", c.incarnation)
            }
            None if live && at > 0 && !truth.revoked => format!("no command at event {at}"),
            _ => return,
        };
        self.breach(Rule::NamesFence, detail);
    }

    fn check(&mut self) {
        self.check_command();
        let status = match self.replica.sync() {
            Sync::Live => "live",
            Sync::CatchingUp { .. } => "catching up",
            Sync::Gap { .. } => "events are missing",
            Sync::Resync { .. } => "the state cannot be continued",
            Sync::Closed { .. } => "the connection is gone",
        };
        *self.counts.entry(status).or_default() += 1;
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
        let history = Rc::clone(&self.shown);
        if at > 0 && !history.commits.contains(&at) {
            let detail = format!("the state is from event {at}, inside a commit");
            self.breach(Rule::WholeCommits, detail);
            return; // What is possible is only defined between commits.
        }
        if *self.replica.state() != history.replay(at) {
            let detail = format!("the state at event {at} is unlike replay");
            self.breach(Rule::Converges, detail);
        }
        if *self.replica.sync() == Sync::Live && at < self.named {
            let detail = format!("live at event {at}, but the host has named {}", self.named);
            self.breach(Rule::KeepsUp, detail);
        }
        let truth = &history.truth[at as usize];
        let run = self.replica.state().run.as_ref();
        let interrupts = run.and_then(|run| run.capabilities.get("interrupt"));
        if truth.run.is_some() && interrupts != truth.interrupt.as_ref() {
            let said = &truth.interrupt;
            let detail = format!("interrupts are {said:?} at event {at}, shown {interrupts:?}");
            self.breach(Rule::ShowsUnchecked, detail);
        }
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
        let options = |action: &Action| {
            let Action::Decide { request, .. } = action else {
                return None;
            };
            let mut requests = self.replica.state().requests.iter();
            let shown = zrig_core::offered(&requests.rfind(|r| r.id == *request)?.ask);
            let shown: Vec<_> = shown.iter().map(|option| option.id.as_str()).collect();
            let right = truth.options(request);
            (shown != right).then_some((Rule::NoExpandedAccess, "with other options"))
        };
        let wrong = offered
            .iter()
            .find_map(|a| Some((a, truth.allows(a).err().or_else(|| options(a))?)));
        if let Some((action, (rule, why))) = wrong {
            self.breach(rule, format!("{action:?} offered at event {at}, but {why}"));
        } else if *self.replica.sync() == Sync::Live {
            let expected = truth.expected();
            if let Some(missing) = expected.iter().find(|a| !offered.contains(a)) {
                let detail = format!("{missing:?} not offered at event {at}");
                self.breach(Rule::TrueActions, detail);
            }
            for (request, pending) in &truth.requests {
                let case = truth.case(request, pending.revision);
                *self.counts.entry(case).or_default() += 1;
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
