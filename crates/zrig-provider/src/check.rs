use crate::{Ask, Body, Event, ItemId, OpId, RequestId, RunId, Sandbox, TurnId};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

/// Checks one run's events against the rules in the crate documentation.
///
/// A fake provider may break the rules on purpose to test the host. This then
/// says which rule it broke.
#[derive(Debug, Default)]
pub struct Checker {
    run: Option<RunId>,
    ended: bool,
    // The value says whether the entry is still open.
    turns: BTreeMap<TurnId, bool>,
    items: BTreeMap<ItemId, bool>,
    requests: BTreeMap<RequestId, bool>,
    /// Every choice and field ID a request has used.
    answers: BTreeMap<RequestId, BTreeSet<String>>,
    /// The value says whether the operation is still unsettled.
    operations: BTreeMap<OpId, bool>,
    sandbox: Option<Sandbox>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation(pub String);

impl Checker {
    /// Call before each [`Connection::operate`](crate::Connection::operate).
    /// Without it, an operation that never settles would go unnoticed and its
    /// settlement is a violation.
    pub fn operated(&mut self, op: &OpId) -> Result<(), Violation> {
        match self.operations.insert(op.clone(), true) {
            None => Ok(()),
            Some(_) => Err(Violation(format!("operation ID used twice: {op}"))),
        }
    }

    pub fn observe(&mut self, event: &Event) -> Result<(), Violation> {
        let fail = |text: String| Err(Violation(text));
        if self.ended && !matches!(event.body, Body::OpRejected { .. }) {
            return fail(format!("event after the run ended: {:?}", event.body));
        }
        if *self.run.get_or_insert(event.run) != event.run {
            return fail(format!("event from another run: {:?}", event.run));
        }
        match &event.body {
            Body::SessionReady { sandbox, .. } => {
                self.sandbox = Some(*sandbox);
                Ok(())
            }
            Body::Usage { turn, .. } if !self.turns.contains_key(turn) => {
                fail(format!("usage for an unknown turn: {turn}"))
            }
            Body::TurnStarted { turn } => open(&mut self.turns, turn),
            Body::TurnEnded { turn, .. } => close(&mut self.turns, turn),
            Body::ItemStarted { turn, item, .. } => {
                if !self.turns.contains_key(turn) {
                    return fail(format!("item in an unknown turn: {turn}"));
                }
                open(&mut self.items, item)
            }
            Body::ItemOutput { item, .. } if self.items.get(item) != Some(&true) => {
                fail(format!("output for an item that is not open: {item}"))
            }
            Body::ItemEnded { item, .. } => close(&mut self.items, item),
            Body::RequestOpened(request) => {
                let access = request.approval().map(|approval| approval.expands_access);
                match (access.flatten(), self.sandbox) {
                    (Some(false), None | Some(Sandbox::Unknown))
                    | (Some(true), Some(Sandbox::Inactive)) => {
                        return fail(format!(
                            "access does not fit the sandbox: {} {:?}",
                            request.id, self.sandbox
                        ));
                    }
                    _ => {}
                }
                // Opening it again while it is open replaces it.
                if self.requests.get(&request.id) != Some(&true) {
                    open(&mut self.requests, &request.id)?;
                }
                let ids: Vec<_> = match &request.ask {
                    Ask::Approval(approval) => {
                        approval.choices.iter().map(|choice| &choice.id.0).collect()
                    }
                    Ask::Question { fields } => fields.iter().map(|field| &field.id).collect(),
                };
                let used = self.answers.entry(request.id.clone()).or_default();
                for id in ids {
                    if !used.insert(id.clone()) {
                        return fail(format!("answer ID used twice: {} {id}", request.id));
                    }
                }
                Ok(())
            }
            Body::RequestClosed { request, .. } => close(&mut self.requests, request),
            Body::OpAcknowledged { op, .. }
            | Body::OpSent { op }
            | Body::OpRejected { op, .. }
            | Body::OpUnresolved { op } => match self.operations.get_mut(op) {
                Some(unsettled @ true) => {
                    *unsettled = false;
                    Ok(())
                }
                Some(false) => fail(format!("operation settled twice: {op}")),
                None => fail(format!("settled an operation that was never sent: {op}")),
            },
            Body::RunEnded { .. } => {
                self.ended = true;
                still_open("operation", &self.operations)?;
                still_open("turn", &self.turns)?;
                still_open("item", &self.items)?;
                still_open("request", &self.requests)
            }
            _ => Ok(()),
        }
    }
}

fn open<K: Ord + Clone + Debug>(map: &mut BTreeMap<K, bool>, key: &K) -> Result<(), Violation> {
    match map.insert(key.clone(), true) {
        None => Ok(()),
        Some(_) => Err(Violation(format!("opened twice: {key:?}"))),
    }
}

fn close<K: Ord + Debug>(map: &mut BTreeMap<K, bool>, key: &K) -> Result<(), Violation> {
    match map.get_mut(key) {
        Some(is_open) if *is_open => {
            *is_open = false;
            Ok(())
        }
        Some(_) => Err(Violation(format!("closed twice: {key:?}"))),
        None => Err(Violation(format!("closed but never opened: {key:?}"))),
    }
}

fn still_open<K: Debug>(what: &str, map: &BTreeMap<K, bool>) -> Result<(), Violation> {
    match map.iter().find(|(_, is_open)| **is_open) {
        None => Ok(()),
        Some((key, _)) => Err(Violation(format!(
            "{what} still open when the run ended: {key:?}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Exit, ItemEnd, ItemKind, TurnEnd};

    fn check(bodies: Vec<Body>) -> Result<(), Violation> {
        let mut checker = Checker::default();
        checker.operated(&"o".into())?;
        checker.observe(&Event {
            run: RunId(1),
            body: Body::OpSent { op: "o".into() },
        })?;
        bodies.into_iter().try_for_each(|body| {
            checker.observe(&Event {
                run: RunId(1),
                body,
            })
        })
    }

    fn started() -> Vec<Body> {
        vec![
            Body::TurnStarted { turn: "t".into() },
            Body::ItemStarted {
                turn: "t".into(),
                item: "i".into(),
                kind: ItemKind::Message,
            },
        ]
    }

    fn turn_end() -> Body {
        Body::TurnEnded {
            turn: "t".into(),
            end: TurnEnd::Interrupted,
        }
    }

    fn item_end() -> Body {
        Body::ItemEnded {
            item: "i".into(),
            end: ItemEnd::Completed,
            exit_code: None,
            text: None,
        }
    }

    fn run_end() -> Body {
        Body::RunEnded {
            exit: Exit { code: Some(0) },
            resumable: None,
        }
    }

    #[test]
    fn an_item_may_outlive_its_turn() {
        let mut events = started();
        events.extend([turn_end(), item_end(), run_end()]);
        assert_eq!(check(events), Ok(()));
    }

    #[test]
    fn each_rule_can_fail() {
        for (extra, expected) in [
            (vec![turn_end(), run_end()], "item still open"),
            (vec![item_end(), run_end()], "turn still open"),
            (vec![item_end(), item_end()], "closed twice"),
            (
                vec![Body::RequestClosed {
                    request: "r".into(),
                    close: crate::RequestClose::RunEnded,
                }],
                "never opened",
            ),
            (vec![Body::TurnStarted { turn: "t".into() }], "opened twice"),
            (
                vec![item_end(), turn_end(), run_end(), run_end()],
                "after the run ended",
            ),
            (
                vec![
                    item_end(),
                    Body::ItemOutput {
                        item: "i".into(),
                        text: "x".into(),
                    },
                ],
                "not open",
            ),
            (vec![Body::OpUnresolved { op: "o".into() }], "settled twice"),
        ] {
            let mut events = started();
            events.extend(extra);
            let violation = check(events).expect_err(expected);
            assert!(violation.0.contains(expected), "{violation:?}");
        }
    }

    #[test]
    fn an_open_request_can_be_replaced_with_new_answer_ids() {
        let request = |choice: &str| {
            Body::RequestOpened(crate::Request {
                id: "r".into(),
                turn: None,
                item: None,
                reason: None,
                ask: Ask::Approval(crate::Approval {
                    subject: crate::Subject::Command {
                        command: "make".into(),
                        cwd: None,
                    },
                    expands_access: None,
                    choices: vec![crate::Choice {
                        id: choice.into(),
                        label: "Allow once".into(),
                        allows: true,
                        scope: crate::Scope::Once,
                        ends_turn: false,
                    }],
                }),
            })
        };
        let close = || Body::RequestClosed {
            request: "r".into(),
            close: crate::RequestClose::WithoutAnswer,
        };
        assert_eq!(
            check(vec![request("1"), request("2"), close(), run_end()]),
            Ok(())
        );
        for (events, expected) in [
            (vec![request("1"), request("1")], "used twice"),
            (vec![request("1"), close(), request("2")], "opened twice"),
        ] {
            let violation = check(events).expect_err(expected);
            assert!(violation.0.contains(expected), "{violation:?}");
        }
    }

    #[test]
    fn access_must_fit_the_reported_sandbox() {
        let events = |sandbox: Option<Sandbox>, expands_access| {
            let ready = sandbox.map(|sandbox| Body::SessionReady {
                session: None,
                resumed: false,
                provider_version: None,
                sandbox,
            });
            let request = Body::RequestOpened(crate::Request {
                id: "r".into(),
                turn: None,
                item: None,
                reason: None,
                ask: Ask::Approval(crate::Approval {
                    subject: crate::Subject::Command {
                        command: "make".into(),
                        cwd: None,
                    },
                    expands_access,
                    choices: Vec::new(),
                }),
            });
            check(ready.into_iter().chain([request]).collect()).is_ok()
        };
        for (sandbox, no, yes) in [
            (None, false, true),
            (Some(Sandbox::Unknown), false, true),
            (Some(Sandbox::Active), true, true),
            (Some(Sandbox::Inactive), true, false),
        ] {
            assert_eq!(events(sandbox, Some(false)), no, "{sandbox:?}");
            assert_eq!(events(sandbox, Some(true)), yes, "{sandbox:?}");
            assert!(events(sandbox, None), "{sandbox:?}");
        }
    }

    #[test]
    fn a_question_may_be_open_whatever_the_sandbox_state() {
        for sandbox in [Sandbox::Unknown, Sandbox::Active, Sandbox::Inactive] {
            let ready = Body::SessionReady {
                session: None,
                resumed: false,
                provider_version: None,
                sandbox,
            };
            let question = crate::Request {
                id: "q".into(),
                turn: None,
                item: None,
                reason: None,
                ask: Ask::Question {
                    fields: vec![crate::Field {
                        id: "colour".into(),
                        prompt: "Which colour?".into(),
                        options: vec!["Red".into(), "Blue".into()],
                        allows_other: false,
                        multiple: false,
                        secret: false,
                    }],
                },
            };
            // There is no access to judge, so a host has no reason to refuse.
            assert_eq!(question.approval(), None);
            let events = vec![ready, Body::RequestOpened(question)];
            assert!(check(events).is_ok(), "{sandbox:?}");
        }
    }

    #[test]
    fn usage_belongs_to_a_turn_of_this_run() {
        let usage = Body::Usage {
            turn: "old".into(),
            input_tokens: None,
            cached_input_tokens: None,
            output_tokens: None,
        };
        assert!(check(vec![usage]).is_err());
    }

    #[test]
    fn every_operation_must_settle() {
        let event = |body| Event {
            run: RunId(1),
            body,
        };
        let rejected = |op: &str| {
            event(Body::OpRejected {
                op: op.into(),
                reason: crate::Rejection::NotReady,
                message: String::new(),
            })
        };
        let mut checker = Checker::default();
        checker.operated(&"lost".into()).expect("new");
        assert!(checker.operated(&"lost".into()).is_err());
        assert!(checker.observe(&rejected("never sent")).is_err());
        let violation = checker.observe(&event(run_end())).expect_err("lost");
        assert!(
            violation.0.contains("operation still open"),
            "{violation:?}"
        );

        // An operation sent too late is rejected, and nothing else may follow.
        let mut checker = Checker::default();
        checker.observe(&event(run_end())).expect("end");
        checker.operated(&"late".into()).expect("new");
        assert_eq!(checker.observe(&rejected("late")), Ok(()));
        assert!(checker.observe(&event(turn_end())).is_err());
    }
}
