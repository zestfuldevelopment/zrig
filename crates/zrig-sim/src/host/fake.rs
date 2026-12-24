//! A provider for the real session logic. It knows what it has said itself and what
//! it was told, and nothing of the session. So it can tell when the two disagree
//! about what it waits for.

use zrig_core::{Asked, Name, Signal, Start};

use super::*;

struct Asking {
    version: u64,
    ask: Ask,
    turn: Option<Name>,
    /// It waits for an answer to this version.
    open: bool,
    /// The dispatch that answered this version.
    answered: Option<DispatchId>,
}

/// One run. It dies with the host.
pub(super) struct Fake {
    /// Every process has another one. A run number can come again after a restore.
    pub start: u64,
    pub run: u64,
    ready: bool,
    /// It has said why it cannot start, and ends next.
    fails: bool,
    /// It has said that it goes on with its session, also if nobody has asked it to.
    goes_on: bool,
    pub ended: bool,
    turns: u64,
    active: Option<Name>,
    /// It has said what this turn has used, and ends it next.
    counted: Option<Name>,
    items: u64,
    requests: BTreeMap<Name, Asking>,
    /// The dispatch whose request it has just closed.
    pub closed: Option<DispatchId>,
}

impl Fake {
    pub fn new(start: u64, run: u64) -> Self {
        Self {
            start,
            run,
            ready: false,
            fails: false,
            goes_on: false,
            ended: false,
            turns: 0,
            active: None,
            counted: None,
            items: 0,
            requests: BTreeMap::new(),
            closed: None,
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
    pub fn waits(&self) -> impl Iterator<Item = Asked> {
        let open = self.requests.iter().filter(|(_, r)| r.open);
        open.map(|(name, r)| Asked {
            name: *name,
            version: r.version,
        })
    }

    /// Whether a task may be handed over: the request is open, and this is its latest
    /// version. `answered` is the dispatch of a person's answer.
    pub fn takes(&mut self, asked: Asked, answered: Option<DispatchId>) -> bool {
        let request = self.requests.get_mut(&asked.name);
        let Some(request) = request.filter(|r| r.open && r.version == asked.version) else {
            return false;
        };
        (request.open, request.answered) = (false, answered);
        true
    }

    /// Whether this is the answer to something that it asked.
    pub fn has_answer(&self, dispatch: &DispatchId) -> bool {
        let mut requests = self.requests.values();
        requests.any(|r| r.answered.as_ref() == Some(dispatch))
    }

    /// It did not take this answer, so it goes on waiting for one to the same version.
    pub fn refuses(&mut self, dispatch: &DispatchId) -> bool {
        let mut requests = self.requests.values_mut();
        let Some(request) = requests.find(|r| r.answered.as_ref() == Some(dispatch)) else {
            return false;
        };
        (request.open, request.answered) = (true, None);
        true
    }

    /// Asks the same as before under a name for which it still waits, for another item.
    /// An answer may be on its way.
    pub fn repeat(&mut self) -> Option<(u64, Signal)> {
        let mut open = self.requests.iter_mut().rev().filter(|(_, r)| r.open);
        let (name, request) = open.next()?;
        request.version += 1;
        // It may name an item before it starts it.
        self.items += 1;
        let signal = Signal::RequestOpened {
            request: Asked {
                name: *name,
                version: request.version,
            },
            turn: request.turn,
            item: Some(Name(self.items)),
            ask: request.ask.clone(),
        };
        Some((self.run, signal))
    }

    /// Some confirm their session at once and some later. None takes it back.
    fn says_ready(&mut self, more: u64) -> Signal {
        self.goes_on |= (more / 256).is_multiple_of(2);
        ready(more, self.goes_on)
    }

    /// What it does next.
    pub fn act(&mut self, roll: u64) -> Option<(u64, Signal)> {
        let (kind, more) = (roll % 24, roll / 24);
        let run = self.run;
        let say = |signal| Some((run, signal));
        if self.fails {
            self.ended = true;
            return say(exited());
        }
        if !self.ready {
            // Some cannot start, and say why.
            self.fails = more.is_multiple_of(16);
            if self.fails {
                let text = "cannot start".into();
                return say(match more / 16 % 4 {
                    // Most say a limit, because a notice can come from elsewhere too.
                    0 => Signal::Notice { text },
                    _ => Signal::Limit {
                        text,
                        resets_at: None,
                    },
                });
            }
            self.ready = true;
            return say(self.says_ready(more));
        }
        match kind {
            0 | 1 => {
                let turn = self.active?;
                // Most say what a turn has used before they end it.
                if self.counted != Some(turn) && !(more / 2).is_multiple_of(4) {
                    self.counted = Some(turn);
                    let usage = used(more / 8);
                    return say(Signal::Usage { turn, usage });
                }
                self.active = None;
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
                let item = if same.is_some() && (more / 5).is_multiple_of(2) {
                    self.items += 1;
                    Some(Name(self.items))
                } else {
                    item
                };
                let ask = same.unwrap_or_else(|| ask(more / 8));
                let request = Asking {
                    version,
                    ask: ask.clone(),
                    turn,
                    open: true,
                    answered: None,
                };
                self.requests.insert(name, request);
                let signal = Signal::RequestOpened {
                    request: Asked { name, version },
                    turn,
                    item,
                    ask,
                };
                Some((run, signal))
            }
            10 | 11 => {
                // First one that was answered, as a provider does with its answers.
                let answered = self.requests.iter().rev();
                let answered = answered.filter(|(_, r)| r.answered.is_some());
                let name = answered.map(|(name, _)| *name).next();
                let name = name.or(self.requests.keys().next_back().copied())?;
                let request = self.requests.get_mut(&name)?;
                request.open = false;
                self.closed = request.answered.take();
                say(Signal::RequestClosed {
                    request: name,
                    after_answer: self.closed.is_some(),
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
            // Also for one that has ended, and then often in another way.
            18 | 19 => {
                let (outcome, stopped_by) = ending(more / 64);
                say(Signal::ItemEnded {
                    item: Name(more % (self.items + 1) + 1),
                    outcome,
                    stopped_by,
                    text: more.is_multiple_of(2).then(|| "done".into()),
                    exit_code: (more / 1024).is_multiple_of(2).then_some((more % 3) as i64),
                })
            }
            20 => say(match more % 4 {
                0 => Signal::Notice {
                    text: "note".into(),
                },
                1 => Signal::Limit {
                    text: "limit".into(),
                    resets_at: (more / 4).is_multiple_of(2).then_some(more % 1_000),
                },
                // At any time, and sometimes for a turn that it never started.
                _ => Signal::Usage {
                    turn: Name(more / 4 % (self.turns + 1) + 1),
                    usage: used(more / 64),
                },
            }),
            21 => say(self.says_ready(more)),
            22 if more.is_multiple_of(3) => {
                self.ended = true;
                say(exited())
            }
            // Something that an earlier run said too late.
            _ if more.is_multiple_of(4) => {
                let (turn, usage) = (Name(self.turns.max(1)), used(more / 4));
                Some((run - 1, Signal::Usage { turn, usage }))
            }
            _ => {
                let turn = Name(self.turns + 1);
                Some((run - 1, Signal::TurnStarted { turn }))
            }
        }
    }
}

/// How somebody starts it: in a folder and a mode that are known or not, and with its own
/// session or a new one.
pub fn start(roll: u64) -> Start {
    let modes = [None, Some("edits"), Some("sandbox"), Some("another")];
    Start {
        label: "fake".into(),
        directory: (roll / 8)
            .is_multiple_of(2)
            .then(|| format!("~/{}", roll % 97)),
        mode: modes[(roll / 2 % 4) as usize].map(RunMode::from),
        continues: roll.is_multiple_of(2),
    }
}

/// All that a turn has used so far. Numbers can be missing, zero, or larger than any
/// reader takes.
fn used(roll: u64) -> Usage {
    let number = |n: u64| match roll / n % 32 {
        0 | 1 => None,
        2 => Some(u64::MAX),
        small => Some((small - 3) * 100),
    };
    Usage {
        input_tokens: number(1),
        cached_input_tokens: number(32),
        output_tokens: number(32 * 32),
        estimated_cost_usd_micros: number(32 * 32 * 32),
        partial: (roll / (32 * 32 * 32 * 32)).is_multiple_of(8),
    }
}

fn exited() -> Signal {
    Signal::Ended {
        reason: RunEnd::Exited,
        exit_code: Some(1),
        detail: None,
    }
}

/// Every outcome of the protocol, some of them with what stopped the item.
fn ending(roll: u64) -> (ItemOutcome, Option<StoppedBy>) {
    match roll % 11 {
        0 | 1 => (ItemOutcome::Completed, None),
        2 => (ItemOutcome::Failed, None),
        3 => (ItemOutcome::Cancelled, None),
        4 => (ItemOutcome::Cancelled, Some(StoppedBy::Person)),
        5 => (ItemOutcome::Cancelled, Some(StoppedBy::TimeLimit)),
        6 => (ItemOutcome::Cancelled, Some(StoppedBy::Unknown)),
        7 => (ItemOutcome::NotRun, None),
        8 => (ItemOutcome::NotRun, Some(StoppedBy::Person)),
        9 => (ItemOutcome::Ended, None),
        _ => (ItemOutcome::Unresolved, None),
    }
}

fn ready(more: u64, continues: bool) -> Signal {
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
        continues,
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
    if (roll / 256).is_multiple_of(2) {
        // It holds for longer than this once, so the host may not choose it.
        options.push(option("never", Deny, Scope::Session));
    }
    if !(roll / 64).is_multiple_of(4) {
        options.push(option("deny", Deny, Scope::Once));
    }
    if (roll / 512).is_multiple_of(8) {
        // A denial can then have the ID of a grant, and so can another grant.
        let taken = options[(roll / 4096) as usize % options.len()].id.clone();
        let effect = [Deny, Allow][(roll / 32768) as usize % 2];
        options.push(option(taken.as_str(), effect, Scope::Once));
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
