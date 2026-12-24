use crate::{
    Access, Ask, Basis, Body, Event, ItemId, OpId, ProviderSessionId, RequestId, RunId, Sandbox,
    TurnId,
};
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
    /// The requests that are approvals as last opened.
    approvals: BTreeSet<RequestId>,
    /// Every choice and field ID a request has used.
    answers: BTreeMap<RequestId, BTreeSet<String>>,
    /// The value says whether the operation is still unsettled.
    operations: BTreeMap<OpId, bool>,
    /// Set once the session is ready.
    sandbox: Option<Sandbox>,
    version: Option<String>,
    /// The session that a later run can continue.
    resumable: Option<ProviderSessionId>,
    /// Open approvals that were judged by limits that have changed.
    stale: BTreeSet<RequestId>,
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
            Body::RequestOpened(crate::Request { id, .. })
            | Body::RequestClosed { request: id, .. }
                if self.stale.remove(id) => {}
            Body::RunEnded { .. } => {}
            body if !self.stale.is_empty() => {
                return fail(format!(
                    "{:?} still open after the limits changed: {body:?}",
                    self.stale
                ));
            }
            _ => {}
        }
        match &event.body {
            Body::SessionReady {
                sandbox,
                provider_version,
                ..
            } => {
                if self.sandbox.replace(*sandbox).is_some() {
                    return fail("the session was ready twice".into());
                }
                self.version.clone_from(provider_version);
                Ok(())
            }
            Body::LimitsChanged { sandbox, .. } => {
                if self.sandbox.replace(*sandbox).is_none() {
                    return fail("limits changed before the session was ready".into());
                }
                let open = self.requests.iter().filter(|(_, open)| **open);
                let approvals = open.filter(|(id, _)| self.approvals.contains(*id));
                self.stale = approvals.map(|(id, _)| id.clone()).collect();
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
                if let Some(approval) = request.approval() {
                    let probed_here = |version| self.version.as_ref() == Some(version);
                    let fits = match (&approval.access, self.sandbox) {
                        // The provider's own word that it asks for more always counts.
                        (Access::Unknown | Access::Expands, _) => true,
                        (Access::Within(_), None) => false,
                        (Access::Within(basis), Some(sandbox)) => match basis {
                            Basis::NoSandbox => sandbox == Sandbox::Inactive,
                            Basis::NoMarker(probed) => {
                                sandbox != Sandbox::Inactive
                                    && probed_here(&probed.provider_version)
                            }
                            Basis::NeverSandboxed(probed) => probed_here(&probed.provider_version),
                            Basis::ProbedCase(probed) => {
                                sandbox == Sandbox::Active && probed_here(&probed.provider_version)
                            }
                        },
                    };
                    if !fits {
                        return fail(format!(
                            "access does not fit the sandbox: {} {:?} {:?}",
                            request.id, approval.access, self.sandbox
                        ));
                    }
                    self.approvals.insert(request.id.clone());
                } else {
                    // It may have replaced an approval.
                    self.approvals.remove(&request.id);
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
            Body::Resumable { session } => {
                if self.resumable.replace(session.clone()).as_ref() == Some(session) {
                    return fail(format!("said twice that it can be resumed: {session}"));
                }
                Ok(())
            }
            Body::RunEnded { resumable, .. } => {
                self.ended = true;
                if let (Some(last), Some(said)) = (resumable, &self.resumable)
                    && last != said
                {
                    return fail(format!("ends with {last} to resume, and said {said}"));
                }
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
    fn what_can_be_resumed_is_said_once_and_does_not_change_at_the_end() {
        let says = |session: &str| Body::Resumable {
            session: session.into(),
        };
        let ends = |session: Option<&str>| Body::RunEnded {
            exit: Exit { code: None },
            resumable: session.map(Into::into),
        };
        for events in [
            vec![ends(Some("s"))],
            vec![says("s"), ends(Some("s"))],
            vec![says("s"), ends(None)],
            vec![says("s"), says("t"), says("s"), ends(Some("s"))],
        ] {
            assert_eq!(check(events), Ok(()));
        }
        for (events, expected) in [
            (vec![says("s"), says("s")], "said twice"),
            (vec![says("s"), says("t"), ends(Some("s"))], "and said t"),
        ] {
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
                    access: Access::Unknown,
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

    fn ready(sandbox: Sandbox) -> Body {
        Body::SessionReady {
            session: None,
            resumed: false,
            provider_version: Some("2".into()),
            sandbox,
            approver: crate::Approver::User,
        }
    }

    fn asking(access: Access) -> Body {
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
                access,
                choices: Vec::new(),
            }),
        })
    }

    #[test]
    fn a_basis_must_fit_the_reported_sandbox() {
        let on = |version: &str| crate::Probed {
            provider_version: version.into(),
            host: "h".into(),
        };
        let (unknown, active, inactive) = (Sandbox::Unknown, Sandbox::Active, Sandbox::Inactive);
        let never = [false, false, false, false];
        // Which of: not ready, unknown, active and inactive. Version 2 is running.
        for (access, allowed) in [
            (Access::Unknown, [true, true, true, true]),
            (Access::Expands, [true, true, true, true]),
            (
                Access::Within(Basis::NoSandbox),
                [false, false, false, true],
            ),
            (
                Access::Within(Basis::NoMarker(on("2"))),
                [false, true, true, false],
            ),
            (Access::Within(Basis::NoMarker(on("1"))), never),
            (
                Access::Within(Basis::NeverSandboxed(on("2"))),
                [false, true, true, true],
            ),
            (Access::Within(Basis::NeverSandboxed(on("1"))), never),
            (
                Access::Within(Basis::ProbedCase(on("2"))),
                [false, false, true, false],
            ),
            (Access::Within(Basis::ProbedCase(on("1"))), never),
        ] {
            let states = [None, Some(unknown), Some(active), Some(inactive)];
            for (sandbox, expected) in states.into_iter().zip(allowed) {
                let events = sandbox
                    .map(ready)
                    .into_iter()
                    .chain([asking(access.clone())]);
                let fits = check(events.collect()).is_ok();
                assert_eq!(fits, expected, "{access:?} {sandbox:?}");
            }
        }
    }

    #[test]
    fn open_approvals_are_replaced_or_closed_when_the_limits_change() {
        let within = || asking(Access::Within(Basis::NoSandbox));
        let changed = || Body::LimitsChanged {
            sandbox: Sandbox::Unknown,
            approver: crate::Approver::Unknown,
        };
        let close = || Body::RequestClosed {
            request: "r".into(),
            close: crate::RequestClose::WithoutAnswer,
        };
        let turn = || Body::TurnStarted { turn: "t".into() };
        let start = || vec![ready(Sandbox::Inactive), within(), changed()];
        let run = |more: Vec<Body>| check(start().into_iter().chain(more).collect());

        assert!(run(vec![asking(Access::Unknown), turn()]).is_ok());
        assert!(run(vec![close(), turn()]).is_ok());
        for wrong in [
            // Left open.
            vec![turn()],
            // Replaced on a basis that no longer holds.
            vec![within()],
        ] {
            assert!(run(wrong.clone()).is_err(), "{wrong:?}");
        }
        assert!(
            check(vec![changed()]).is_err(),
            "before the session is ready"
        );
        // One that had closed before needs nothing.
        let closed = vec![
            ready(Sandbox::Inactive),
            within(),
            close(),
            changed(),
            turn(),
        ];
        assert!(check(closed).is_ok());
    }

    #[test]
    fn a_session_is_ready_only_once_in_a_run() {
        let within = asking(Access::Within(Basis::NoSandbox));
        let again = vec![ready(Sandbox::Inactive), within, ready(Sandbox::Active)];
        assert!(check(again).is_err());
        let same = vec![ready(Sandbox::Inactive), ready(Sandbox::Inactive)];
        assert!(check(same).is_err());
    }

    #[test]
    fn a_replaced_request_counts_as_what_it_is_now() {
        let approval = || asking(Access::Unknown);
        let question = |field: &str| {
            Body::RequestOpened(crate::Request {
                id: "r".into(),
                turn: None,
                item: None,
                reason: None,
                ask: Ask::Question {
                    fields: vec![crate::Field {
                        id: field.into(),
                        prompt: "Which colour?".into(),
                        options: Vec::new(),
                        allows_other: true,
                        multiple: false,
                        secret: false,
                    }],
                },
            })
        };
        let changed = || Body::LimitsChanged {
            sandbox: Sandbox::Active,
            approver: crate::Approver::User,
        };
        let turn = || Body::TurnStarted { turn: "t".into() };
        let run = |requests: Vec<Body>| {
            let events = std::iter::once(ready(Sandbox::Inactive)).chain(requests);
            check(events.chain([changed(), turn()]).collect()).is_ok()
        };
        assert!(run(vec![approval(), question("f")]));
        assert!(!run(vec![question("f"), approval()]));
        assert!(!run(vec![approval(), question("f"), approval()]));

        // The question that takes an approval's place may also come afterwards.
        let after = vec![
            ready(Sandbox::Inactive),
            approval(),
            changed(),
            question("f"),
            turn(),
        ];
        assert!(check(after).is_ok());
    }

    #[test]
    fn a_question_may_be_open_whatever_the_sandbox_state() {
        for sandbox in [Sandbox::Unknown, Sandbox::Active, Sandbox::Inactive] {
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
            let events = vec![ready(sandbox), Body::RequestOpened(question)];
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
            estimated_cost_usd_micros: None,
            partial: false,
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
