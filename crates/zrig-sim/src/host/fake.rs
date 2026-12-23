//! A provider for the real session logic. It knows what it has said itself and what
//! it was told, and nothing of the session. So it can tell when the two disagree
//! about what it waits for.

use zrig_core::{Asked, Name, Signal};

use super::*;

/// One version of what is asked under a name. The provider counts them from 1.
pub(super) type Version = (Name, u64);

struct Asking {
    version: u64,
    ask: Ask,
    turn: Option<Name>,
    /// It waits for an answer to this version.
    open: bool,
    answered: bool,
}

/// One run. It dies with the host.
pub(super) struct Fake {
    pub run: u64,
    ready: bool,
    pub ended: bool,
    turns: u64,
    active: Option<Name>,
    items: u64,
    requests: BTreeMap<Name, Asking>,
}

impl Fake {
    pub fn new(run: u64) -> Self {
        Self {
            run,
            ready: false,
            ended: false,
            turns: 0,
            active: None,
            items: 0,
            requests: BTreeMap::new(),
        }
    }

    /// The turn that it works on, or a new one.
    pub fn turn(&mut self) -> Name {
        *self.active.get_or_insert_with(|| {
            self.turns += 1;
            Name(self.turns)
        })
    }

    /// Every version that it waits for.
    pub fn waits(&self) -> impl Iterator<Item = Version> {
        let open = self.requests.iter().filter(|(_, r)| r.open);
        open.map(|(name, r)| (*name, r.version))
    }

    /// The version that a task reaches, if it may be handed over: the request is open
    /// and still asks this.
    pub fn takes(&mut self, asked: &Asked, answered: bool) -> Option<Version> {
        let request = self.requests.get_mut(&asked.name).filter(|r| r.open)?;
        if zrig_core::digest(&request.ask) != asked.digest {
            return None;
        }
        (request.open, request.answered) = (false, answered);
        Some((asked.name, request.version))
    }

    /// Asks the same as before under a name for which it still waits, for another item.
    /// An answer may be on its way.
    pub fn repeat(&mut self) -> Option<(u64, Signal, Option<Version>)> {
        let mut open = self.requests.iter_mut().rev().filter(|(_, r)| r.open);
        let (name, request) = open.next()?;
        request.version += 1;
        // It may name an item before it starts it.
        self.items += 1;
        let signal = Signal::RequestOpened {
            request: *name,
            turn: request.turn,
            item: Some(Name(self.items)),
            ask: request.ask.clone(),
        };
        Some((self.run, signal, Some((*name, request.version))))
    }

    /// What it does next. For a request also the version.
    pub fn act(&mut self, roll: u64) -> Option<(u64, Signal, Option<Version>)> {
        let (kind, more) = (roll % 24, roll / 24);
        let run = self.run;
        let say = |signal| Some((run, signal, None));
        if !self.ready {
            self.ready = true;
            return say(ready(more));
        }
        match kind {
            0 | 1 => {
                let turn = self.active.take()?;
                let of_it = |r: &&mut Asking| r.turn == Some(turn);
                let requests = self.requests.values_mut();
                requests.filter(of_it).for_each(|r| r.open = false);
                say(Signal::TurnEnded {
                    turn,
                    outcome: [TurnOutcome::Completed, TurnOutcome::Failed][more as usize % 2],
                    detail: None,
                })
            }
            2..=9 => {
                let last = self.requests.last_key_value();
                let old = last.filter(|_| kind > 6).map(|(name, r)| (*name, r));
                let (name, version, before) = match old {
                    // It changes what it asks, or asks again under the same name.
                    Some((name, r)) => (name, r.version + 1, Some(r.ask.clone())),
                    None => (Name(self.requests.len() as u64 + 1), 1, None),
                };
                // Often the same once more, such as a second call of a tool.
                let same = before.filter(|_| (more / 7).is_multiple_of(3));
                let turn = match more % 8 {
                    // One that has ended, or none.
                    0 => Some(Name(self.turns).min(Name(1))).filter(|t| t.0 > 0),
                    1 => None,
                    _ => Some(self.active?),
                };
                // Sometimes only the turn or the item is another one.
                let item = Name(more / 21 % (self.items + 2));
                let item = (1..=self.items).contains(&item.0).then_some(item);
                let ask = same.unwrap_or_else(|| ask(more / 8));
                let request = Asking {
                    version,
                    ask: ask.clone(),
                    turn,
                    open: true,
                    answered: false,
                };
                self.requests.insert(name, request);
                let signal = Signal::RequestOpened {
                    request: name,
                    turn,
                    item,
                    ask,
                };
                Some((run, signal, Some((name, version))))
            }
            10 | 11 => {
                let (name, request) = self.requests.iter_mut().next_back()?;
                request.open = false;
                say(Signal::RequestClosed {
                    request: *name,
                    after_answer: request.answered,
                })
            }
            12..=14 => {
                let turn = self.turn();
                say(Signal::TurnStarted { turn })
            }
            15 | 16 => {
                self.items += 1;
                say(Signal::ItemStarted {
                    item: Name(self.items),
                    turn: self.active,
                    kind: ItemKind::Tool,
                    text: String::new(),
                    operation: None,
                })
            }
            // Sometimes for an item that it never started.
            17 => say(Signal::ItemOutput {
                item: Name(more % (self.items + 1) + 1),
                text: "x".repeat((more % 90) as usize),
            }),
            18 | 19 => say(Signal::ItemEnded {
                item: Name(more % (self.items + 1) + 1),
                outcome: ItemOutcome::Completed,
                text: more.is_multiple_of(2).then(|| "done".into()),
                exit_code: None,
            }),
            20 => say(Signal::Notice {
                text: "note".into(),
            }),
            21 => say(ready(more)),
            22 if more.is_multiple_of(3) => {
                self.ended = true;
                say(Signal::Ended {
                    reason: RunEnd::Exited,
                    exit_code: Some(1),
                    detail: None,
                })
            }
            // Something that an earlier run said too late.
            _ => {
                let turn = Name(self.turns + 1);
                Some((run - 1, Signal::TurnStarted { turn }, None))
            }
        }
    }
}

fn ready(more: u64) -> Signal {
    let support = |n: u64| match more / n % 8 {
        0 => Support::Unsupported,
        1 => Support::Unknown,
        _ => Support::Supported,
    };
    Signal::Ready {
        capabilities: [("interrupt", 1), ("command_approval", 8)]
            .map(|(name, n)| (name.to_owned(), support(n)))
            .into(),
        sandbox: Some(if (more / 64).is_multiple_of(4) {
            Sandbox::Inactive
        } else {
            Sandbox::Active
        }),
        approver: Some(Approver::User),
        provider: None,
    }
}

fn ask(roll: u64) -> Ask {
    let access = [
        Some(Access::NeverSandboxed),
        Some(Access::NoMarker),
        Some(Access::NoSandbox),
        Some(Access::ProbedCase),
        Some(Access::NoMarker),
        Some(Access::Expands),
        None,
        Some(Access::NoMarker),
    ];
    let option = |id: &str, effect, scope| ApprovalOption {
        id: make!(OptionId, "{id}"),
        label: id.into(),
        effect,
        scope,
        ends_turn: false,
    };
    use zrig_core::proto::Effect::{Allow, Deny};
    let mut options = vec![
        option("allow", Allow, Scope::Once),
        option("always", Allow, Scope::Persistent),
    ];
    if !(roll / 64).is_multiple_of(4) {
        options.push(option("deny", Deny, Scope::Once));
    }
    Ask::Approval {
        operation: Operation::Command {
            command: format!("make {}", roll / 8 % 8),
            directory: None,
        },
        reason: None,
        access: access[roll as usize % 8].clone(),
        options,
    }
}
