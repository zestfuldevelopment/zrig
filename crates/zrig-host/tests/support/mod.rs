//! A driver, clients and stand-in session logic for host tests.

// Each test binary uses a part of this.
#![allow(dead_code)]

pub mod running;
pub mod script;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use zrig_core::{Delivery, Replica, Sync, apply, check_decide, check_submit};
use zrig_host::host::{Cause, ConnId, Decision, Host, HostError, Ids, Input, Limits, Logic, Reply};
use zrig_proto::*;
use zrig_store::Disk;

/// Just enough of the session logic to exercise the host. The real one belongs
/// to zrig-core.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct StandIn {
    state: State,
    receipts: BTreeMap<CommandId, (ActorId, String, Outcome, u64)>,
    /// Recorded by the commit that is being applied.
    recorded: Option<CommandId>,
    pending: Vec<(DispatchId, Target)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    StartRun(u64),
    /// With the answer, if it delivers a decision.
    Dispatch(DispatchId, Target, Option<Answer>),
    /// Nobody may allow this, so the provider is told no.
    Decline(RequestId),
}

impl Logic for StandIn {
    type Provider = Vec<EventBody>;
    type Effect = Task;

    fn new() -> Self {
        Self::default()
    }

    fn load(saved: &RawValue) -> Result<Self, String> {
        serde_json::from_str(saved.get()).map_err(|error| error.to_string())
    }

    fn save(&self) -> Result<Box<RawValue>, String> {
        serde_json::value::to_raw_value(self).map_err(|error| error.to_string())
    }

    fn state(&self) -> &State {
        &self.state
    }

    fn apply(&mut self, event: &Event) {
        apply(&mut self.state, event);
        match event.decode().unwrap() {
            EventBody::CommandRecorded(e) => {
                self.recorded = Some(e.command.clone());
                let receipt = (e.actor, e.digest, e.outcome, 0);
                self.receipts.insert(e.command, receipt);
            }
            EventBody::DispatchIntended(e) => self.pending.push((e.dispatch, e.target)),
            EventBody::DispatchUpdated(e) => self.pending.retain(|(id, _)| *id != e.dispatch),
            _ => {}
        }
        if event.ends_commit
            && let Some(id) = self.recorded.take()
        {
            self.receipts.get_mut(&id).unwrap().3 = event.cursor.sequence;
        }
    }

    fn decide(&self, cause: Cause<Self::Provider>, ids: &mut Ids) -> Decision<Task> {
        let mut decision = Decision::default();
        match cause {
            Cause::Created => {
                decision.events.push(SessionCreated { title: None }.into());
                decision.events.push(
                    RunStarting {
                        run: 1,
                        label: "fake".into(),
                    }
                    .into(),
                );
                decision.effects.push(Task::StartRun(1));
            }
            Cause::Restarted { .. } => {
                decision.events.push(SessionRestarted {}.into());
                for (dispatch, target) in &self.pending {
                    let (dispatch, target) = (dispatch.clone(), target.clone());
                    let status = DispatchStatus::Unresolved;
                    let update = DispatchUpdated {
                        dispatch,
                        target,
                        status,
                        detail: None,
                        turn: None,
                    };
                    decision.events.push(update.into());
                }
            }
            Cause::Admit { actor, label, can } => {
                decision
                    .events
                    .push(ActorAdmitted { actor, label, can }.into());
            }
            Cause::Revoke { actor } => decision.events.push(ActorRevoked { actor }.into()),
            Cause::Provider(events) => {
                for event in events {
                    let declined = declined(&event);
                    decision.events.push(event);
                    if let Some(withdrawn) = declined {
                        let request = withdrawn.request.clone();
                        decision.effects.push(Task::Decline(request));
                        decision.events.push(withdrawn.into());
                    }
                }
            }
            Cause::Tick => {}
            Cause::Command {
                actor,
                command,
                digest,
            } => return self.command(actor, command, digest, ids),
        }
        decision
    }
}

/// What closes a request that nobody may allow.
fn declined(event: &EventBody) -> Option<RequestWithdrawn> {
    let EventBody::RequestOpened(opened) = event else {
        return None;
    };
    let Ask::Approval { access, .. } = &opened.ask else {
        return None;
    };
    let within = access.as_ref().is_some_and(Access::is_within);
    (!within).then(|| RequestWithdrawn {
        request: opened.request.clone(),
        revision: opened.revision,
        reason: WithdrawReason::ExpandsAccess,
    })
}

impl StandIn {
    fn command(
        &self,
        actor: ActorId,
        command: Command,
        digest: String,
        ids: &mut Ids,
    ) -> Decision<Task> {
        let mut decision = Decision::default();
        if let Some((by, earlier, outcome, at)) = self.receipts.get(&command.id) {
            let same = *by == actor && *earlier == digest;
            let refused = Outcome::Refused {
                reason: Reason::IdReused,
            };
            decision.reply = Some(Reply {
                outcome: if same { outcome.clone() } else { refused },
                recorded: same.then_some(*at),
            });
            return decision;
        }
        let checked = match &command.body {
            CommandBody::Submit(_) => check_submit(&self.state, &actor),
            CommandBody::Decide(d) => check_decide(&self.state, &actor, &d.request, d.revision),
            CommandBody::Interrupt(_) | CommandBody::Other(_) => Err(Reason::Unsupported),
        };
        let outcome = match checked {
            Err(reason) => Outcome::Rejected { reason },
            Ok(()) => {
                let id = command.id.clone();
                let target = match &command.body {
                    CommandBody::Decide(d) => {
                        let decided = RequestDecided {
                            request: d.request.clone(),
                            revision: d.revision,
                            answer: d.answer.clone(),
                            by: actor.clone(),
                            command: id.clone(),
                        };
                        decision.events.push(decided.into());
                        Target::Request(d.request.clone())
                    }
                    CommandBody::Submit(submit) => {
                        let item = ItemId::new(ids.text()).unwrap();
                        let added = ItemAdded {
                            item: item.clone(),
                            turn: None,
                            kind: ItemKind::UserMessage,
                            text: submit.text.clone(),
                            operation: None,
                            outcome: Some(ItemOutcome::Completed),
                            by: Some(actor.clone()),
                            command: Some(id.clone()),
                        };
                        decision.events.push(added.into());
                        Target::Item(item)
                    }
                    CommandBody::Interrupt(_) | CommandBody::Other(_) => unreachable!(),
                };
                let dispatch = DispatchId::new(ids.text()).unwrap();
                let answer = match &command.body {
                    CommandBody::Decide(decide) => Some(decide.answer.clone()),
                    _ => None,
                };
                let task = Task::Dispatch(dispatch.clone(), target.clone(), answer);
                decision.effects.push(task);
                let intent = DispatchIntended {
                    dispatch,
                    command: id,
                    run: 1,
                    target,
                };
                decision.events.push(intent.into());
                Outcome::Accepted
            }
        };
        let recorded = CommandRecorded {
            actor,
            command: command.id,
            digest,
            outcome: outcome.clone(),
        };
        // After what the command caused, and before the dispatch, so that it is
        // not the end of the commit.
        let at = usize::from(outcome == Outcome::Accepted);
        decision.events.insert(at, recorded.into());
        decision.reply = Some(Reply {
            outcome,
            recorded: None,
        });
        decision
    }
}

/// Predictable identifiers that differ between seeds.
pub fn ids(seed: u64) -> Ids {
    let mut count = 0_u64;
    Ids::new(move || {
        count += 1;
        let mut bytes = [0; 16];
        bytes[..8].copy_from_slice(&seed.to_be_bytes());
        bytes[8..].copy_from_slice(&count.to_be_bytes());
        bytes
    })
}

pub fn actor(name: &str) -> ActorId {
    ActorId::new(name).unwrap()
}

/// A client: a connection and the replica that survives it.
pub struct Client {
    pub conn: ConnId,
    pub actor: ActorId,
    pub replica: Replica,
    /// Everything received, in order.
    pub frames: Vec<HostFrame>,
    /// Does not read while set.
    pub stalled: bool,
}

impl Client {
    pub fn results(&self) -> Vec<&CommandResult> {
        self.frames
            .iter()
            .filter_map(|frame| match frame {
                HostFrame::Result(result) => Some(result),
                _ => None,
            })
            .collect()
    }

    pub fn events(&self) -> Vec<&Event> {
        self.frames
            .iter()
            .filter_map(|frame| match frame {
                HostFrame::Event(event) => Some(event),
                _ => None,
            })
            .collect()
    }
}

/// What a client that shows this sends. Also for commands that the replica itself
/// would not make, to see what the host does with them.
pub fn made_from(replica: &Replica, actor: &ActorId, id: &str, body: CommandBody) -> Command {
    let mut actors = replica.state().actors.iter();
    let fence = actors.find(|known| known.id == *actor).unwrap();
    Command {
        schema: SCHEMA,
        session: replica.session().clone(),
        incarnation: replica.cursor().unwrap().incarnation.clone(),
        fence: fence.fence.clone(),
        id: CommandId::new(id).unwrap(),
        body,
    }
}

/// Drives a host the way the process does, with every client in one place.
pub struct World<D: Disk, L: Logic = StandIn> {
    pub host: Host<L, D>,
    pub clients: BTreeMap<&'static str, Client>,
    pub effects: Vec<L::Effect>,
    next_conn: u64,
}

impl<D: Disk> World<D> {
    pub fn open(disk: D, seed: u64, limits: Limits) -> Result<Self, HostError> {
        Self::open_with(disk, seed, limits)
    }

    pub fn provider(&mut self, events: Vec<EventBody>) -> Result<(), HostError> {
        self.input(Input::Provider(events))
    }
}

impl<D: Disk, L: Logic> World<D, L> {
    /// With any session logic.
    pub fn open_with(disk: D, seed: u64, limits: Limits) -> Result<Self, HostError> {
        let host = Host::open(disk, ids(seed), limits, 1000)?;
        Ok(Self {
            host,
            clients: BTreeMap::new(),
            effects: Vec::new(),
            next_conn: 0,
        })
    }

    pub fn input(&mut self, input: Input<L::Provider>) -> Result<(), HostError> {
        self.host.input(1000, input)
    }

    pub fn admit(&mut self, name: &str) -> Result<(), HostError> {
        let can = vec![
            CommandKind::Submit,
            CommandKind::Decide,
            CommandKind::Interrupt,
        ];
        self.input(Input::Admit {
            actor: actor(name),
            label: name.into(),
            can,
            key: None,
        })
    }

    /// Connects or reconnects. The replica continues where it was.
    pub fn connect(&mut self, name: &'static str) -> Result<(), HostError> {
        self.next_conn += 1;
        let conn = ConnId(self.next_conn);
        let session = self.host.session().clone();
        let client = self.clients.entry(name).or_insert_with(|| Client {
            conn,
            actor: actor(name),
            replica: Replica::new(session),
            frames: Vec::new(),
            stalled: false,
        });
        client.conn = conn;
        let attach = ClientFrame::Attach(client.replica.attach());
        let hello = Hello {
            schemas: vec![SCHEMA],
            client: "test".into(),
        };
        self.input(Input::Connected {
            conn,
            actor: actor(name),
        })?;
        self.send(name, &ClientFrame::Hello(hello))?;
        self.send(name, &attach)
    }

    pub fn disconnect(&mut self, name: &str) -> Result<(), HostError> {
        let client = self.clients.get_mut(name).unwrap();
        client.replica.disconnected();
        let conn = client.conn;
        self.input(Input::Disconnected { conn })
    }

    pub fn send(&mut self, name: &str, frame: &ClientFrame) -> Result<(), HostError> {
        let conn = self.clients[name].conn;
        self.input(Input::Frame {
            conn,
            body: serde_json::to_vec(frame).unwrap(),
        })
    }

    pub fn command(&self, name: &str, id: &str, body: CommandBody) -> Command {
        let client = &self.clients[name];
        made_from(&client.replica, &client.actor, id, body)
    }

    /// Commits, then delivers everything to every client that reads.
    pub fn pump(&mut self) -> Result<(), HostError> {
        self.host.commit()?;
        while let Some(effect) = self.host.next_effect() {
            self.effects.push(effect);
        }
        for client in self.clients.values_mut().filter(|client| !client.stalled) {
            while let Some(body) = self.host.next_frame(client.conn) {
                let frame: HostFrame = serde_json::from_slice(&body).unwrap();
                // A revoked replica takes nothing more, not even another `closed`.
                let reason = CloseReason::Revoked;
                let revoked = *client.replica.sync() == Sync::Closed { reason };
                let delivery = client.replica.receive(frame.clone());
                let expected_stop = matches!(frame, HostFrame::Closed(_)) && !revoked;
                assert_eq!(delivery == Delivery::Stopped, expected_stop, "{frame:?}");
                client.frames.push(frame);
            }
        }
        Ok(())
    }

    /// Every connected client that reads shows exactly what the host has.
    pub fn assert_converged(&self, names: &[&str]) {
        let shown: Vec<_> = names
            .iter()
            .map(|name| &self.clients[name].replica)
            .collect();
        for (name, replica) in names.iter().zip(&shown) {
            assert_eq!(replica.sync(), &Sync::Live, "{name}");
            assert_eq!(replica.state(), shown[0].state(), "{name}");
            assert_eq!(replica.cursor(), shown[0].cursor(), "{name}");
        }
    }
}

pub fn ready() -> Vec<EventBody> {
    vec![
        RunReady {
            run: 1,
            capabilities: BTreeMap::new(),
            sandbox: None,
            approver: None,
            provider: None,
        }
        .into(),
    ]
}

pub fn turn_with_tool() -> Vec<EventBody> {
    let turn = TurnId::new("t1").unwrap();
    let operation = Operation::Command {
        command: "make".into(),
        directory: None,
    };
    vec![
        TurnStarted {
            turn: turn.clone(),
            run: 1,
        }
        .into(),
        ItemAdded {
            item: ItemId::new("tool").unwrap(),
            turn: Some(turn),
            kind: ItemKind::Tool,
            text: String::new(),
            operation: Some(operation),
            outcome: None,
            by: None,
            command: None,
        }
        .into(),
    ]
}

pub fn output(text: &str) -> Vec<EventBody> {
    vec![
        ItemDelta {
            item: ItemId::new("tool").unwrap(),
            text: text.into(),
        }
        .into(),
    ]
}

pub fn approval() -> Vec<EventBody> {
    approval_with(Some(Access::NoMarker))
}

pub fn approval_with(access: Option<Access>) -> Vec<EventBody> {
    vec![
        RequestOpened {
            request: RequestId::new("r1").unwrap(),
            revision: 1,
            turn: Some(TurnId::new("t1").unwrap()),
            item: None,
            ask: ask(access),
            digest: "d1".into(),
        }
        .into(),
    ]
}

pub fn ask(access: Option<Access>) -> Ask {
    let option = |id: &str, effect| ApprovalOption {
        id: OptionId::new(id).unwrap(),
        label: id.into(),
        effect,
        scope: Scope::Once,
        ends_turn: false,
    };
    Ask::Approval {
        operation: Operation::Command {
            command: "make install".into(),
            directory: None,
        },
        reason: None,
        access,
        options: vec![
            option("yes", zrig_proto::Effect::Allow),
            option("no", zrig_proto::Effect::Deny),
        ],
    }
}

pub fn answer(option: &str) -> CommandBody {
    CommandBody::Decide(Decide {
        request: RequestId::new("r1").unwrap(),
        revision: 1,
        digest: "d1".into(),
        answer: Answer::Option {
            option: OptionId::new(option).unwrap(),
        },
    })
}

pub fn submit(text: &str) -> CommandBody {
    CommandBody::Submit(Submit { text: text.into() })
}
