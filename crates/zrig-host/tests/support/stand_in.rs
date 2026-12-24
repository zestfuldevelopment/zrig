//! Stand-in session logic, for tests of what the real one never does: a commit that is
//! too long for a client, and logic that breaks the host's rules. The example
//! `stand_in` runs it too. All other tests use the real logic.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use zrig_core::{apply, check_decide, check_submit};
use zrig_host::host::{Cause, Decision, Ids, Logic, Reply};
use zrig_proto::*;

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
                        directory: None,
                        mode: None,
                        continues: false,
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
                            resets_at: None,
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

pub fn ready() -> Vec<EventBody> {
    vec![
        RunReady {
            run: 1,
            capabilities: BTreeMap::new(),
            sandbox: None,
            approver: None,
            provider: None,
            continues: false,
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
            resets_at: None,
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

pub fn approval_with(access: Option<Access>) -> Vec<EventBody> {
    let ask = super::ask(access);
    vec![
        RequestOpened {
            request: RequestId::new("r1").unwrap(),
            revision: 1,
            turn: Some(TurnId::new("t1").unwrap()),
            item: None,
            digest: zrig_core::digest(&ask),
            ask,
        }
        .into(),
    ]
}
