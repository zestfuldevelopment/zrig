//! What the log and a view have to show, worked out from what passed between the bridge
//! and an adapter.
//!
//! It does not use the bridge, so a mistake there is not made twice. The scripted provider
//! and the recordings of real ones go through the same checks.

use std::collections::BTreeMap;

use zrig_core::proto::{self, DispatchStatus, EventBody, RequestStatus, WithdrawReason};
use zrig_provider::*;

use crate::link::Host;

/// One thing that passed between the bridge and an adapter.
#[derive(Clone, Debug, PartialEq)]
pub enum Passed {
    Event(Body),
    Operation(OpId, Operation),
}

struct Item<'a> {
    id: &'a ItemId,
    turn: &'a TurnId,
    kind: &'a ItemKind,
    text: String,
    end: Option<(ItemEnd, Option<i64>)>,
}

/// One version of a request.
struct Version<'a> {
    request: &'a Request,
    /// The provider asks this now.
    open: bool,
    /// The provider itself has closed it, while the run went on.
    closed: bool,
    after_answer: bool,
    /// What the adapter was asked to do about it.
    answers: Vec<&'a OpId>,
}

/// What the adapter was asked to do, and what became of it.
struct Asked<'a> {
    operation: &'a Operation,
    news: Option<&'a Body>,
    /// The index of the version that it is about.
    version: Option<usize>,
}

/// Everything that passed in one run.
#[derive(Default)]
struct Told<'a> {
    turns: Vec<(&'a TurnId, Option<&'a TurnEnd>)>,
    items: Vec<Item<'a>>,
    /// What the provider says a person wrote, unless the host has sent it.
    messages: Vec<String>,
    notices: Vec<String>,
    /// Each limit that the provider has reached, with the time at which it lifts it.
    reached: Vec<Option<u64>>,
    /// Every report about a turn. Whether it is partial, then its numbers.
    used: Vec<(&'a TurnId, bool, [Option<u64>; 4])>,
    versions: Vec<Version<'a>>,
    asked: BTreeMap<&'a OpId, Asked<'a>>,
    limits: Option<(Sandbox, Approver)>,
    exit: Option<Exit>,
}

impl<'a> Told<'a> {
    fn new(passed: &'a [Passed]) -> Self {
        let mut told = Self::default();
        let mut unsaid: Vec<(&OpId, &str)> = Vec::new();
        for passed in passed {
            match passed {
                Passed::Operation(op, operation) => {
                    if let Operation::Submit { text } = operation {
                        unsaid.push((op, text));
                    }
                    told.operation(op, operation);
                }
                Passed::Event(body) => {
                    if let Body::OpRejected { op, .. } = body {
                        unsaid.retain(|(sent, _)| *sent != op);
                    }
                    told.event(body, &mut unsaid);
                }
            }
        }
        told
    }

    fn turn(&mut self, id: &'a TurnId) -> usize {
        let known = self.turns.iter().position(|(turn, _)| *turn == id);
        known.unwrap_or_else(|| {
            self.turns.push((id, None));
            self.turns.len() - 1
        })
    }

    /// The version of a request that the provider asks now.
    fn open(&self, request: &RequestId) -> Option<usize> {
        let mut versions = self.versions.iter();
        versions.position(|v| v.open && v.request.id == *request)
    }

    /// RIG-CMD-006, RIG-AUTH-003: only something that the provider has going on.
    fn operation(&mut self, op: &'a OpId, operation: &'a Operation) {
        let version = match operation {
            Operation::Submit { .. } | Operation::Shutdown => None,
            Operation::Interrupt { turn } => {
                assert!(self.turns.iter().any(|(known, _)| *known == turn));
                None
            }
            Operation::Answer { request, answer } => {
                let version = self.open(request).expect("it still asks this");
                match (&self.versions[version].request.ask, answer) {
                    (Ask::Approval(approval), Answer::Choice(id)) => {
                        let mut choices = approval.choices.iter();
                        let choice = choices.find(|choice| choice.id == *id);
                        let choice = choice.expect("this version offers it");
                        if choice.allows {
                            assert!(!approval.may_expand_access(), "{approval:?}");
                            assert_ne!(choice.scope, Scope::Persistent);
                        }
                    }
                    (Ask::Question { fields }, Answer::Fields(values)) => {
                        assert!(fields.iter().map(|field| &field.id).eq(values.keys()));
                    }
                    other => panic!("{other:?}"),
                }
                Some(version)
            }
            Operation::Withdraw { request } => {
                Some(self.open(request).expect("it still asks this"))
            }
        };
        if let Some(version) = version {
            self.versions[version].answers.push(op);
        }
        let asked = Asked {
            operation,
            news: None,
            version,
        };
        assert!(
            self.asked.insert(op, asked).is_none(),
            "{op} was used twice"
        );
    }

    fn event(&mut self, body: &'a Body, unsaid: &mut Vec<(&'a OpId, &'a str)>) {
        match body {
            Body::OpAcknowledged { op, turn } => {
                self.news(op, body);
                if let Some(turn) = turn {
                    self.turn(turn);
                }
            }
            Body::OpSent { op } | Body::OpRejected { op, .. } | Body::OpUnresolved { op } => {
                self.news(op, body);
            }
            Body::SessionReady {
                sandbox, approver, ..
            }
            | Body::LimitsChanged { sandbox, approver } => {
                self.limits = Some((*sandbox, *approver));
            }
            // `single` has the details.
            Body::CapabilitiesChanged { .. } | Body::Resumable { .. } => {}
            Body::Usage {
                turn,
                input_tokens,
                cached_input_tokens,
                output_tokens,
                estimated_cost_usd_micros,
                partial,
            } => {
                let numbers = [
                    *input_tokens,
                    *cached_input_tokens,
                    *output_tokens,
                    *estimated_cost_usd_micros,
                ];
                self.used.push((turn, *partial, numbers));
            }
            Body::SignIn { state } => {
                if *state == SignIn::SignedOut {
                    self.notices.push("signed out".to_owned());
                }
            }
            Body::LimitReached { resets_at } => self.reached.push(*resets_at),
            Body::Notice { message, .. } => self.notices.push(message.clone()),
            Body::Unrecognized { label } => self.notices.push(label.clone()),
            Body::Malformed { detail } => self.notices.push(detail.clone()),

            Body::TurnStarted { turn } => {
                self.turn(turn);
            }
            Body::TurnEnded { turn, end } => {
                let turn = self.turn(turn);
                self.turns[turn].1 = Some(end);
            }
            Body::ItemStarted { turn, item, kind } => {
                self.turn(turn);
                self.items.push(Item {
                    id: item,
                    turn,
                    kind,
                    text: String::new(),
                    end: None,
                });
            }
            Body::ItemOutput { item, text } => self.item(item).text.push_str(text),
            Body::ItemEnded {
                item,
                end,
                exit_code,
                text,
            } => {
                let item = self.item(item);
                item.end = Some((*end, *exit_code));
                if let Some(text) = text {
                    item.text.clone_from(text);
                }
                if *item.kind == ItemKind::UserMessage {
                    let text = item.text.clone();
                    let sent = unsaid.iter().position(|(_, u)| u.trim() == text.trim());
                    match sent {
                        Some(sent) => {
                            unsaid.remove(sent);
                        }
                        None if text.is_empty() => {}
                        None => self.messages.push(text),
                    }
                }
            }
            Body::RequestOpened(request) => {
                if let Some(turn) = &request.turn {
                    self.turn(turn);
                }
                if let (Ask::Question { .. }, Some(reason)) = (&request.ask, &request.reason) {
                    self.notices.push(reason.clone());
                }
                if let Some(replaced) = self.open(&request.id) {
                    self.versions[replaced].open = false;
                }
                self.versions.push(Version {
                    request,
                    open: true,
                    closed: false,
                    after_answer: false,
                    answers: Vec::new(),
                });
            }
            Body::RequestClosed { request, close } => {
                let version = self.open(request).expect("it was open");
                let version = &mut self.versions[version];
                version.open = false;
                version.closed = *close != RequestClose::RunEnded;
                version.after_answer = *close == RequestClose::AfterAnswer;
            }
            Body::RunEnded { exit, .. } => {
                self.exit = Some(*exit);
                for version in &mut self.versions {
                    version.open = false;
                }
            }
        }
    }

    /// The turn that this was for has ended before the run did.
    fn is_over(&self, asked: &Asked<'_>) -> bool {
        let turn = match asked.operation {
            Operation::Interrupt { turn } => Some(turn),
            _ => asked
                .version
                .and_then(|version| self.versions[version].request.turn.as_ref()),
        };
        turn.is_some_and(|turn| self.has_ended(turn))
    }

    fn has_ended(&self, turn: &TurnId) -> bool {
        let mut turns = self.turns.iter();
        let ended = turns.find_map(|(known, end)| end.filter(|_| *known == turn));
        ended.is_some_and(|end| *end != TurnEnd::Lost)
    }

    /// RIG-COST-001: what a turn has used, from all of its reports at once. A number that
    /// some of them lack is not the whole number.
    fn used(&self, turn: &TurnId) -> Option<proto::Usage> {
        let reports = self.used.iter().filter(|(of, ..)| *of == turn);
        let reports: Vec<_> = reports.collect();
        let mut partial = reports.iter().any(|(_, partial, _)| *partial);
        let [input, cached, output, cost] = [0, 1, 2, 3].map(|index| {
            let known = reports.iter().filter_map(|(.., numbers)| numbers[index]);
            let known: Vec<_> = known.collect();
            partial |= !known.is_empty() && known.len() < reports.len();
            (!known.is_empty()).then(|| known.iter().sum())
        });
        (!reports.is_empty()).then_some(proto::Usage {
            input_tokens: input,
            cached_input_tokens: cached,
            output_tokens: output,
            estimated_cost_usd_micros: cost,
            partial,
        })
    }

    fn news(&mut self, op: &OpId, body: &'a Body) {
        let asked = self.asked.get_mut(op).expect("it was asked to do that");
        // What comes after the end of a run is not news to anyone.
        if self.exit.is_none() {
            asked.news = Some(body);
        }
    }

    fn item(&mut self, id: &ItemId) -> &mut Item<'a> {
        let mut items = self.items.iter_mut();
        items.find(|item| item.id == id).expect("it has started")
    }
}

/// Everything that the log says about one run.
#[derive(Default)]
struct Logged {
    /// The sequences of its events.
    sequences: (u64, u64),
    opened: Vec<proto::RequestOpened>,
    decided: Vec<proto::RequestDecided>,
    withdrawn: Vec<proto::RequestWithdrawn>,
    dispatched: Vec<proto::DispatchIntended>,
}

impl Logged {
    fn new(host: &Host, run: u64) -> Self {
        let mut logged = Self::default();
        let mut now = None;
        for event in &host.log {
            let body = event.decode().unwrap();
            if let EventBody::RunStarting(starting) = &body {
                now = Some(starting.run);
                if now == Some(run) {
                    logged.sequences.0 = event.cursor.sequence;
                }
            }
            if now != Some(run) {
                continue;
            }
            logged.sequences.1 = event.cursor.sequence;
            match body {
                EventBody::RequestOpened(e) => logged.opened.push(e),
                EventBody::RequestDecided(e) => logged.decided.push(e),
                EventBody::RequestWithdrawn(e) => logged.withdrawn.push(e),
                EventBody::DispatchIntended(e) => logged.dispatched.push(e),
                _ => {}
            }
        }
        logged
    }

    /// The index of a version, by its ID and revision.
    fn version(&self, request: &proto::RequestId, revision: u64) -> usize {
        let mut opened = self.opened.iter();
        let version = opened.position(|o| o.request == *request && o.revision == revision);
        version.expect("it was opened")
    }
}

/// The log and the view show what passed in this run. Everything that the bridge said has
/// arrived.
pub fn check(host: &Host, run: u64, passed: &[Passed]) {
    assert_eq!(host.view.unsupported, []);
    assert_eq!(&host.view, host.session.state());
    let told = Told::new(passed);
    let logged = Logged::new(host, run);
    let turns: Vec<_> = host.view.turns.iter().filter(|t| t.run == run).collect();
    let outcomes = turns.iter().map(|turn| (turn.outcome, turn.detail.clone()));
    let expected = told.turns.iter().map(|(_, end)| match end {
        Some(TurnEnd::Completed) => (Some(proto::TurnOutcome::Completed), None),
        Some(TurnEnd::Interrupted) => (Some(proto::TurnOutcome::Interrupted), None),
        Some(TurnEnd::Failed { message }) => {
            (Some(proto::TurnOutcome::Failed), Some(message.clone()))
        }
        Some(TurnEnd::Lost) => (Some(proto::TurnOutcome::Lost), None),
        None => (None, None),
    });
    assert_eq!(outcomes.collect::<Vec<_>>(), expected.collect::<Vec<_>>());
    let used: Vec<_> = turns.iter().map(|turn| turn.usage).collect();
    let expected = told.turns.iter().map(|(turn, _)| told.used(turn));
    assert_eq!(used, expected.collect::<Vec<_>>());
    let turn = |id: &TurnId| {
        let index = told.turns.iter().position(|(turn, _)| *turn == id);
        turns[index.expect("it was mentioned")].id.clone()
    };

    let (first, last) = logged.sequences;
    let of_run = |item: &&proto::Item| (first..=last).contains(&item.sequence);
    let items = || host.view.items.iter().filter(of_run);
    let kind = |kind: proto::ItemKind| items().filter(move |item| item.kind == kind);

    let messages = kind(proto::ItemKind::UserMessage).filter(|item| item.command.is_none());
    let messages: Vec<_> = messages.map(|item| &item.text).collect();
    assert_eq!(messages, told.messages.iter().collect::<Vec<_>>());

    let notices: Vec<_> = kind(proto::ItemKind::Notice)
        .map(|item| item.text.as_str())
        .collect();
    assert_eq!(notices.len(), told.notices.len(), "{notices:?}");
    for (notice, told) in notices.iter().zip(&told.notices) {
        assert!(notice.ends_with(told.as_str()) || notice.contains("signed out"));
    }
    let reached: Vec<_> = kind(proto::ItemKind::Limit)
        .map(|item| item.resets_at)
        .collect();
    assert_eq!(reached, told.reached);

    let shown: Vec<_> = items().filter(|item| is_of_provider(item)).collect();
    let mut reported = told.items.iter();
    let of_provider: Vec<_> = reported
        .by_ref()
        .filter(|item| *item.kind != ItemKind::UserMessage)
        .collect();
    assert_eq!(shown.len(), of_provider.len());
    for (shown, item) in shown.iter().zip(&of_provider) {
        let (kind, operation) = tool(item.kind);
        assert_eq!((&shown.kind, &shown.operation), (&kind, &operation));
        assert_eq!(shown.turn, Some(turn(item.turn)));
        assert_eq!(shown.text, item.text);
        // Neither the scripted provider nor a recording says anything else.
        let end = item.end.map(|(end, _)| match end {
            ItemEnd::Completed => (proto::ItemOutcome::Completed, None),
            ItemEnd::Failed => (proto::ItemOutcome::Failed, None),
            // Only where a recording shows that a person did it.
            ItemEnd::Cancelled(StoppedBy::Person) => (
                proto::ItemOutcome::Cancelled,
                Some(proto::StoppedBy::Person),
            ),
            ItemEnd::CancelledBeforeStart(StoppedBy::Person) => {
                (proto::ItemOutcome::NotRun, Some(proto::StoppedBy::Person))
            }
            ItemEnd::NotRun => (proto::ItemOutcome::NotRun, None),
            ItemEnd::Ended => (proto::ItemOutcome::Ended, None),
            ItemEnd::Unresolved => (proto::ItemOutcome::Unresolved, None),
            other => unreachable!("{other:?}"),
        });
        let (outcome, by) = end.map_or((None, None), |(outcome, by)| (Some(outcome), by));
        assert_eq!(shown.outcome, outcome);
        assert_eq!(shown.stopped_by, by);
        assert_eq!(shown.exit_code, item.end.and_then(|(_, code)| code));
    }

    assert_eq!(logged.opened.len(), told.versions.len());
    for (shown, version) in logged.opened.iter().zip(&told.versions) {
        let request = version.request;
        assert_eq!(shown.turn, request.turn.as_ref().map(&turn));
        let item = request.item.as_ref().and_then(|id| {
            let index = of_provider.iter().position(|item| item.id == id)?;
            Some(shown_id(&items().collect::<Vec<_>>(), index))
        });
        assert_eq!(shown.item, item);
        same(request, &shown.ask);

        let mut now = host.view.requests.iter();
        let now = now.find(|now| now.id == shown.request).unwrap();
        let pending = now.status == RequestStatus::Pending && now.revision == shown.revision;
        if version.open {
            // What the adapter has refused does not end anything for the provider.
            let refused = |op: &&OpId| matches!(told.asked[op].news, Some(Body::OpRejected { .. }));
            let ended = !version.answers.iter().all(refused);
            assert!(pending || ended, "nobody can end {request:?}");
        } else {
            assert!(!pending, "nobody asks this any more: {request:?}");
        }
        // Why it has ended is true.
        let ended = now.revision == shown.revision && now.status == RequestStatus::Withdrawn;
        if let Some(reason) = now.reason.as_ref().filter(|_| ended) {
            let turn = request.turn.as_ref();
            let interrupted = || {
                turns
                    .iter()
                    .any(|t| now.turn.as_ref() == Some(&t.id) && !t.interrupts.is_empty())
            };
            let holds = match reason {
                WithdrawReason::Provider => version.closed,
                WithdrawReason::TurnEnded => turn.is_some_and(|turn| told.has_ended(turn)),
                WithdrawReason::RunEnded => told.exit.is_some(),
                WithdrawReason::Interrupted => interrupted(),
                WithdrawReason::ExpandsAccess => {
                    request.approval().is_some_and(Approval::may_expand_access)
                }
                WithdrawReason::NotAnswerable => true,
                other => panic!("{other:?}"),
            };
            assert!(holds, "{reason:?} for {request:?}");
        }
    }

    dispatches(host, &told, &logged);
    run_state(host, run, &told);
}

/// Whether the provider has said or done this in a turn, not a person and not zrig.
fn is_of_provider(item: &proto::Item) -> bool {
    use proto::ItemKind::{Limit, Notice, UserMessage};
    !matches!(item.kind, UserMessage | Notice | Limit)
}

fn shown_id(items: &[&proto::Item], index: usize) -> proto::ItemId {
    let mut items = items.iter().filter(|item| is_of_provider(item));
    items.nth(index).unwrap().id.clone()
}

/// RIG-CMD-004: a view says of a command exactly what the adapter has said.
fn dispatches(host: &Host, told: &Told<'_>, logged: &Logged) {
    let view = &host.view;
    let messages = view.items.iter().map(|item| &item.dispatch);
    let answers = view.requests.iter().filter_map(|r| r.decision.as_ref());
    let interrupts = view.turns.iter().flat_map(|turn| &turn.interrupts);
    let all: Vec<_> = messages
        .chain(answers.map(|decision| &decision.dispatch))
        .chain(interrupts.map(|interrupt| &interrupt.dispatch))
        .flatten()
        .collect();
    let mut own: Vec<_> = told.asked.keys().copied().collect();
    for intended in &logged.dispatched {
        let id = &intended.dispatch;
        let now = all.iter().find(|dispatch| dispatch.id == *id).unwrap();
        let op = OpId(id.as_str().to_owned());
        own.retain(|own| **own != op);
        let asked = told.asked.get(&op);

        // RIG-AUTH-003: it is what the person has chosen, for the version that they saw.
        let decided = logged
            .decided
            .iter()
            .find(|d| d.command == intended.command);
        if let (Some(decided), Some(asked)) = (decided, asked) {
            let index = logged.version(&decided.request, decided.revision);
            assert_eq!(asked.version, Some(index));
            let Operation::Answer { answer, .. } = asked.operation else {
                panic!("it is an answer");
            };
            let shown = &logged.opened[index].ask;
            chosen(told.versions[index].request, shown, &decided.answer, answer);
        }

        let closed = asked
            .and_then(|asked| asked.version)
            .is_some_and(|version| told.versions[version].after_answer);
        let ended = told.exit.is_some();
        use DispatchStatus::*;
        let expected: &[DispatchStatus] = match asked {
            // The bridge itself has refused it.
            None if ended => &[Refused, Unresolved],
            None => &[Refused],
            Some(asked) => match asked.news {
                Some(Body::OpAcknowledged { .. }) => &[Acknowledged],
                Some(Body::OpRejected { .. }) => &[Refused],
                _ if closed => &[Closed],
                Some(Body::OpUnresolved { .. }) => &[Unresolved],
                // The end of the run leaves it in doubt, unless its turn had ended before.
                Some(Body::OpSent { .. }) if ended && !told.is_over(asked) => &[Unresolved],
                Some(Body::OpSent { .. }) => &[Sent],
                Some(other) => panic!("{other:?}"),
                None if ended => &[Unresolved],
                None => &[Pending],
            },
        };
        assert!(
            expected.contains(&now.status),
            "{now:?} instead of {expected:?}"
        );
    }

    // What nobody has asked for is about a request that nobody can answer any more.
    for op in own {
        let Some(version) = told.asked[op].version else {
            assert_eq!(*told.asked[op].operation, Operation::Shutdown);
            continue;
        };
        let shown = &logged.opened[version];
        let mut withdrawn = logged.withdrawn.iter();
        assert!(
            withdrawn.any(|w| w.request == shown.request && w.revision == shown.revision)
                || view_ended(host, shown),
            "{op} is about {shown:?}"
        );
        if let Operation::Answer { answer, .. } = told.asked[op].operation {
            let Ask::Approval(approval) = &told.versions[version].request.ask else {
                panic!("the host answers no question");
            };
            let refusal = approval
                .refusal()
                .map(|choice| Answer::Choice(choice.id.clone()));
            assert_eq!(Some(answer), refusal.as_ref(), "it only refuses");
        }
    }
}

/// An interrupt or the end of a turn withdraws its requests without an event for each. A
/// request is over as well when its one answer was refused.
fn view_ended(host: &Host, shown: &proto::RequestOpened) -> bool {
    let mut requests = host.view.requests.iter();
    let request = requests
        .find(|request| request.id == shown.request)
        .unwrap();
    let decision = request.decision.as_ref();
    let dispatch = decision.and_then(|decision| decision.dispatch.as_ref());
    request.status == RequestStatus::Withdrawn
        || dispatch.is_some_and(|dispatch| dispatch.status == DispatchStatus::Refused)
}

fn run_state(host: &Host, run: u64, told: &Told<'_>) {
    let now = host.view.run.as_ref().unwrap();
    if now.id != run {
        return;
    }
    let (sandbox, approver) = match told.limits {
        None => (None, None),
        Some((sandbox, approver)) => (
            match sandbox {
                Sandbox::Active => Some(proto::Sandbox::Active),
                Sandbox::Inactive => Some(proto::Sandbox::Inactive),
                Sandbox::Unknown => None,
            },
            match approver {
                Approver::User => Some(proto::Approver::User),
                Approver::Provider => Some(proto::Approver::Provider),
                Approver::Unknown => None,
            },
        ),
    };
    assert_eq!((&now.sandbox, &now.approver), (&sandbox, &approver));
    let status = match told.exit {
        Some(_) => proto::RunStatus::Ended,
        None => proto::RunStatus::Ready,
    };
    assert_eq!(now.status, status);
    let code = told.exit.and_then(|exit| exit.code);
    assert_eq!(now.exit_code, code.map(i64::from));
}

fn tool(kind: &ItemKind) -> (proto::ItemKind, Option<proto::Operation>) {
    let subject = match kind {
        ItemKind::UserMessage => return (proto::ItemKind::UserMessage, None),
        ItemKind::Message => return (proto::ItemKind::AgentMessage, None),
        ItemKind::Reasoning => return (proto::ItemKind::Reasoning, None),
        ItemKind::Command { command, cwd } => Subject::Command {
            command: command.clone(),
            cwd: cwd.clone(),
        },
        ItemKind::FileChange { changes } => Subject::FileChange {
            changes: changes.clone(),
        },
        ItemKind::OtherTool { name, input } => Subject::OtherTool {
            name: name.clone(),
            input: input.clone(),
        },
    };
    (proto::ItemKind::Tool, Some(operation(&subject)))
}

fn operation(subject: &Subject) -> proto::Operation {
    match subject.clone() {
        Subject::Command { command, cwd } => proto::Operation::Command {
            command,
            directory: cwd,
        },
        Subject::FileChange { changes } => {
            let changes = changes.into_iter().map(|change| proto::FileChange {
                path: change.path,
                moved_to: change.moved_to,
                change: change.change,
                diff: change.diff,
            });
            proto::Operation::FileChange {
                changes: changes.collect(),
            }
        }
        Subject::OtherTool { name, input } => proto::Operation::Tool { name, input },
    }
}

/// RIG-AUTH-003: a person sees what the adapter has reported.
fn same(request: &Request, shown: &proto::Ask) {
    match (&request.ask, shown) {
        (
            Ask::Approval(approval),
            proto::Ask::Approval {
                operation: what,
                access,
                reason,
                options,
            },
        ) => {
            assert_eq!(*what, operation(&approval.subject));
            assert_eq!(*reason, request.reason);
            let expected = match &approval.access {
                Access::Unknown => None,
                Access::Expands => Some(proto::Access::Expands),
                Access::Within(Basis::NoSandbox) => Some(proto::Access::NoSandbox),
                Access::Within(Basis::NoMarker(_)) => Some(proto::Access::NoMarker),
                Access::Within(Basis::NeverSandboxed(_)) => Some(proto::Access::NeverSandboxed),
                Access::Within(Basis::ProbedCase(_)) => Some(proto::Access::ProbedCase),
            };
            assert_eq!(*access, expected);
            assert_eq!(options.len(), approval.choices.len());
            for (option, choice) in options.iter().zip(&approval.choices) {
                assert_eq!(option.label, choice.label);
                assert_eq!(option.effect == proto::Effect::Allow, choice.allows);
                assert_eq!(option.ends_turn, choice.ends_turn);
                let scope = match choice.scope {
                    Scope::Once => proto::Scope::Once,
                    Scope::Session => proto::Scope::Session,
                    Scope::Persistent => proto::Scope::Persistent,
                };
                assert_eq!(option.scope, scope);
            }
        }
        (Ask::Question { fields }, proto::Ask::Question { questions }) => {
            assert_eq!(questions.len(), fields.len());
            for (question, field) in questions.iter().zip(fields) {
                assert_eq!(question.prompt, field.prompt);
                assert_eq!(question.options, field.options);
                assert_eq!(question.free_text, field.allows_other);
                assert_eq!(question.multiple, field.multiple);
                assert_eq!(question.secret, field.secret);
            }
        }
        other => panic!("{other:?}"),
    }
}

/// The adapter gets what the person has chosen among what was shown.
fn chosen(request: &Request, shown: &proto::Ask, answer: &proto::Answer, passed: &Answer) {
    match (&request.ask, shown, answer) {
        (
            Ask::Approval(approval),
            proto::Ask::Approval { options, .. },
            proto::Answer::Option { option },
        ) => {
            let index = options.iter().position(|o| o.id == *option).unwrap();
            assert_eq!(*passed, Answer::Choice(approval.choices[index].id.clone()));
        }
        (
            Ask::Question { fields },
            proto::Ask::Question { questions },
            proto::Answer::Answers { answers },
        ) => {
            let values = questions.iter().zip(fields).map(|(question, field)| {
                let given = answers.iter().find(|a| a.question == question.id).unwrap();
                (field.id.clone(), given.values.clone())
            });
            assert_eq!(*passed, Answer::Fields(values.collect()));
        }
        other => panic!("{other:?}"),
    }
}
