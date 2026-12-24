//! One event or task at a time: the table in `docs/design/bridge.md`.

use std::collections::{BTreeMap, BTreeSet};

use zrig_bridge::Bridge;
use zrig_core::proto::{self, DispatchId, DispatchStatus, ItemOutcome, RunStatus, TurnOutcome};
use zrig_core::{Asked, Call, Input, Name, Signal, Task};
use zrig_provider::*;

use crate::link::Host;

const RUN: RunId = RunId(3);

fn record(support: &[(Capability, Support)]) -> CapabilityRecord {
    let entries = support.iter().map(|(capability, support)| {
        let entry = Entry {
            support: *support,
            stability: Stability::Documented,
            evidence: Evidence::Observed,
            note: String::new(),
        };
        (*capability, entry)
    });
    // Not all of it was tested there, so no view may call it tested.
    let mut partly = observed("1.0");
    partly.limits.clear();
    CapabilityRecord {
        adapter: "test".into(),
        adapter_version: "0".into(),
        transport: "none".into(),
        provider_version: "1.2".into(),
        host: "here".into(),
        observed: vec![observed("1.2"), observed("1.1"), partly],
        entries: entries.collect(),
    }
}

fn observed(version: &str) -> Observation {
    Observation {
        on: Probed {
            provider_version: version.into(),
            host: "there".into(),
        },
        entries: Default::default(),
        limits: [Limit::FileChange].into(),
    }
}

/// A bridge, and what the connection says about its capabilities.
struct Test {
    bridge: Bridge,
    record: CapabilityRecord,
}

impl Test {
    /// A run that takes messages at once.
    fn new() -> Self {
        let mut test = Self::opening();
        assert_eq!(test.bridge.started().len(), 1);
        test
    }

    /// The provider still owes an answer, so the host has not called `started`.
    fn opening() -> Self {
        let record = record(&[]);
        let bridge = Bridge::new(RUN, &record);
        Self { bridge, record }
    }

    fn event(&mut self, body: Body) -> Vec<Signal> {
        self.bridge.event(Event { run: RUN, body }, &self.record)
    }

    /// The one signal that follows from an event.
    fn signal(&mut self, body: Body) -> Signal {
        let mut signals = self.event(body);
        assert_eq!(signals.len(), 1, "{signals:?}");
        signals.remove(0)
    }

    fn opened(&mut self, request: Request) -> (Asked, proto::Ask) {
        match self.signal(Body::RequestOpened(request)) {
            Signal::RequestOpened { request, ask, .. } => (request, ask),
            other => panic!("{other:?}"),
        }
    }

    /// What the adapter gets for a task, and that the session hears nothing.
    fn operation(&mut self, task: Task) -> Option<Operation> {
        let (operation, signals) = self.bridge.task(task);
        assert_eq!(signals, []);
        operation.map(|(_, operation)| operation)
    }
}

fn text(signals: &[Signal]) -> Vec<&str> {
    let texts = signals.iter().map(|signal| match signal {
        Signal::Notice { text } => text.as_str(),
        other => panic!("{other:?}"),
    });
    texts.collect()
}

fn choice(id: &str, allows: bool, scope: Scope, ends_turn: bool) -> Choice {
    Choice {
        id: id.into(),
        label: format!("Label of {id}"),
        allows,
        scope,
        ends_turn,
    }
}

fn approval(access: Access) -> Request {
    Request {
        id: "r".into(),
        turn: Some("t".into()),
        item: Some("i".into()),
        reason: Some("because".into()),
        ask: Ask::Approval(Approval {
            subject: Subject::Command {
                command: "make".into(),
                cwd: Some("/work".into()),
            },
            access,
            choices: vec![
                choice("yes", true, Scope::Once, false),
                choice("no", false, Scope::Once, false),
            ],
        }),
    }
}

fn question() -> Request {
    let field = |id: &str, secret: bool| Field {
        id: id.into(),
        prompt: format!("What about {id}?"),
        options: vec!["Red".into(), "Blue".into()],
        allows_other: !secret,
        multiple: secret,
        secret,
    };
    Request {
        id: "r".into(),
        turn: None,
        item: None,
        reason: None,
        ask: Ask::Question {
            fields: vec![field("colour", false), field("pin", true)],
        },
    }
}

fn closes(close: RequestClose) -> Body {
    Body::RequestClosed {
        request: "r".into(),
        close,
    }
}

fn dispatch(id: &str) -> DispatchId {
    DispatchId::new(id).unwrap()
}

fn hands_over(call: Call) -> Task {
    Task::Dispatch {
        run: RUN.0,
        dispatch: dispatch("d1"),
        call,
    }
}

fn answers(request: Asked, option: &proto::OptionId) -> Task {
    let option = option.clone();
    let answer = proto::Answer::Option { option };
    hands_over(Call::Answer { request, answer })
}

fn declines(request: Asked, option: &proto::OptionId) -> Task {
    Task::Decline {
        run: RUN.0,
        request,
        option: option.clone(),
    }
}

fn withdraws(request: Asked) -> Task {
    Task::Withdraw {
        run: RUN.0,
        request,
    }
}

fn options(ask: &proto::Ask) -> &[proto::ApprovalOption] {
    match ask {
        proto::Ask::Approval { options, .. } => options,
        proto::Ask::Question { .. } => panic!("it is a question"),
    }
}

/// RIG-AUTH-003: what an adapter knows about access arrives as it is, and what it does
/// not know stays unknown, also when a request is replaced.
#[test]
fn every_kind_of_access_arrives_unchanged() {
    let known = [
        (Access::Unknown, None),
        (Access::Expands, Some(proto::Access::Expands)),
        (
            Access::Within(Basis::NoSandbox),
            Some(proto::Access::NoSandbox),
        ),
        (
            Access::Within(Basis::NoMarker(observed("1.2").on)),
            Some(proto::Access::NoMarker),
        ),
        (
            Access::Within(Basis::NeverSandboxed(observed("1.2").on)),
            Some(proto::Access::NeverSandboxed),
        ),
        (
            Access::Within(Basis::ProbedCase(observed("1.2").on)),
            Some(proto::Access::ProbedCase),
        ),
    ];
    let arrives = |test: &mut Test, access: &Access| {
        let (_, ask) = test.opened(approval(access.clone()));
        match ask {
            proto::Ask::Approval { access, .. } => access,
            proto::Ask::Question { .. } => panic!("it was an approval"),
        }
    };
    for (first, expected) in &known {
        for (second, replaced) in &known {
            let mut test = Test::new();
            assert_eq!(arrives(&mut test, first), *expected);
            assert_eq!(arrives(&mut test, second), *replaced);
        }
    }
}

/// RIG-AUTH-003: a person sees everything that the adapter reports about a request, and
/// the answer comes back as the choice that they saw.
#[test]
fn an_approval_is_shown_in_full_and_its_answer_is_the_choice_that_was_shown() {
    let mut test = Test::new();
    let offered = [
        choice("once", true, Scope::Once, false),
        choice("always", true, Scope::Persistent, false),
        choice("here", true, Scope::Session, false),
        choice("no", false, Scope::Once, false),
        choice("stop", false, Scope::Once, true),
    ];
    let mut request = approval(Access::Expands);
    let Ask::Approval(approval) = &mut request.ask else {
        unreachable!()
    };
    approval.choices = offered.to_vec();
    let (asked, ask) = test.opened(request);
    let proto::Ask::Approval {
        operation, reason, ..
    } = &ask
    else {
        panic!("it is an approval");
    };
    let expected = proto::Operation::Command {
        command: "make".into(),
        directory: Some("/work".into()),
    };
    assert_eq!(*operation, expected);
    assert_eq!(reason.as_deref(), Some("because"));

    let options = options(&ask);
    let shown: Vec<_> = options
        .iter()
        .map(|o| (o.label.as_str(), o.effect, o.scope, o.ends_turn))
        .collect();
    use proto::{Effect, Scope as Shown};
    assert_eq!(
        shown,
        [
            ("Label of once", Effect::Allow, Shown::Once, false),
            ("Label of always", Effect::Allow, Shown::Persistent, false),
            ("Label of here", Effect::Allow, Shown::Session, false),
            ("Label of no", Effect::Deny, Shown::Once, false),
            ("Label of stop", Effect::Deny, Shown::Once, true),
        ]
    );
    for (option, choice) in options.iter().zip(&offered) {
        let expected = Operation::Answer {
            request: "r".into(),
            answer: Answer::Choice(choice.id.clone()),
        };
        assert_eq!(
            test.operation(answers(asked, &option.id)),
            Some(expected.clone())
        );
        assert_eq!(
            test.operation(declines(asked, &option.id)),
            Some(expected),
            "a denial by the host is the same choice"
        );
    }
}

#[test]
fn a_question_is_shown_in_full_and_its_answers_go_to_their_fields() {
    let mut test = Test::new();
    let (asked, ask) = test.opened(question());
    let proto::Ask::Question { questions } = ask else {
        panic!("it is a question");
    };
    let shown: Vec<_> = questions
        .iter()
        .map(|q| (q.prompt.as_str(), q.free_text, q.multiple, q.secret))
        .collect();
    assert_eq!(
        shown,
        [
            ("What about colour?", true, false, false),
            ("What about pin?", false, true, true)
        ]
    );
    assert!(questions.iter().all(|q| q.options == ["Red", "Blue"]));

    let given = |index: usize, values: &[&str]| proto::QuestionAnswer {
        question: questions[index].id.clone(),
        values: values.iter().map(|value| (*value).to_owned()).collect(),
    };
    let answer = proto::Answer::Answers {
        answers: vec![given(1, &["Red", "Blue"]), given(0, &["Green"])],
    };
    let request = asked;
    let fields = [
        ("colour".to_owned(), vec!["Green".to_owned()]),
        ("pin".to_owned(), vec!["Red".to_owned(), "Blue".to_owned()]),
    ];
    assert_eq!(
        test.operation(hands_over(Call::Answer { request, answer })),
        Some(Operation::Answer {
            request: "r".into(),
            answer: Answer::Fields(BTreeMap::from(fields)),
        })
    );

    // When the provider asks again, each question has a new ID, so the answer to the old
    // ones does not fit.
    let (again, ask) = test.opened(question());
    let proto::Ask::Question { questions: new } = ask else {
        panic!("it is a question");
    };
    assert!(new.iter().all(|n| questions.iter().all(|q| q.id != n.id)));
    for (request, asked) in [(asked, &new), (again, &questions)] {
        let answers = asked.iter().map(|question| proto::QuestionAnswer {
            question: question.id.clone(),
            values: vec!["Red".into()],
        });
        let answers = answers.collect();
        let answer = proto::Answer::Answers { answers };
        let (operation, signals) = test
            .bridge
            .task(hands_over(Call::Answer { request, answer }));
        assert_eq!(operation, None);
        assert_eq!(signals.len(), 1);
    }

    // The protocol has no place for the reason of a question, so it is said before.
    let mut request = question();
    request.reason = Some("I have to know".into());
    let signals = test.event(Body::RequestOpened(request));
    assert_eq!(text(&signals[..1]), ["I have to know"]);
    assert!(matches!(signals[1], Signal::RequestOpened { .. }));
    assert_eq!(signals.len(), 2);
}

/// RIG-AUTH-003, RIG-CMD-006: the session needs each version numbered, without a gap and
/// also after a request has closed. A task counts only for the latest one while it is open.
#[test]
fn a_task_counts_only_for_the_version_that_the_provider_asks_now() {
    let within = || approval(Access::Within(Basis::NoSandbox));
    let mut test = Test::new();
    let mut ids = BTreeSet::new();
    let mut earlier = Vec::new();
    let name = Name(0);
    for version in 1..=6 {
        // The third and fifth come after the request has closed. They look like the first.
        if [3, 5].contains(&version) {
            let close = [RequestClose::AfterAnswer, RequestClose::WithoutAnswer];
            let after_answer = version == 3;
            assert_eq!(
                test.signal(closes(close[usize::from(!after_answer)])),
                Signal::RequestClosed {
                    request: name,
                    after_answer
                }
            );
            for (asked, option) in &earlier {
                refuses_all(&mut test, *asked, option);
            }
        }
        let (asked, ask) = test.opened(within());
        assert_eq!(asked, Asked { name, version });
        let option = options(&ask)[0].id.clone();
        assert!(
            ids.insert(option.clone()),
            "each version has answers of its own"
        );
        for (asked, option) in &earlier {
            refuses_all(&mut test, *asked, option);
        }
        // An answer that belongs to another version does not fit either.
        if let Some((_, other)) = earlier.last() {
            refuses_answer(&mut test, asked, other);
        }
        // One that the adapter has never reported.
        let next = Asked {
            name,
            version: version + 1,
        };
        refuses_all(&mut test, next, &option);

        let answer = test.operation(answers(asked, &option));
        assert!(matches!(answer, Some(Operation::Answer { .. })));
        let withdraw = test.operation(withdraws(asked));
        assert_eq!(
            withdraw,
            Some(Operation::Withdraw {
                request: "r".into()
            })
        );
        earlier.push((asked, option));
    }

    // Another request has a name of its own and counts for itself.
    let mut other = within();
    other.id = "s".into();
    let (asked, _) = test.opened(other);
    let (name, version) = (Name(1), 1);
    assert_eq!(asked, Asked { name, version });
    let withdraw = test.operation(withdraws(asked));
    let request = "s".into();
    assert_eq!(withdraw, Some(Operation::Withdraw { request }));
}

fn refuses_answer(test: &mut Test, asked: Asked, option: &proto::OptionId) {
    let (operation, signals) = test.bridge.task(answers(asked, option));
    assert_eq!(operation, None);
    let [
        Signal::Dispatch {
            dispatch: id,
            status: DispatchStatus::Refused,
            detail: Some(_),
            turn: None,
        },
    ] = &signals[..]
    else {
        panic!("{signals:?}");
    };
    assert_eq!(*id, dispatch("d1"));
}

fn refuses_all(test: &mut Test, asked: Asked, option: &proto::OptionId) {
    refuses_answer(test, asked, option);
    assert_eq!(test.operation(declines(asked, option)), None);
    assert_eq!(test.operation(withdraws(asked)), None);
}

/// RIG-CMD-006: neither what another run says nor what was meant for it counts here.
#[test]
fn another_run_has_no_effect() {
    let mut test = Test::new();
    let (asked, ask) = test.opened(approval(Access::Within(Basis::NoSandbox)));
    let option = &options(&ask)[0].id;
    let turn = "t".into();
    test.signal(Body::TurnStarted { turn });
    for run in [RUN.0 - 1, RUN.0 + 1] {
        for body in every_event() {
            let run = RunId(run);
            assert_eq!(test.bridge.event(Event { run, body }, &test.record), []);
        }
        for task in [
            answers(asked, option),
            hands_over(Call::Submit { text: "Go".into() }),
            hands_over(Call::Interrupt { turn: Name(0) }),
            declines(asked, option),
            withdraws(asked),
            Task::StartRun {
                run,
                continues: false,
            },
        ] {
            let task = match task {
                Task::Dispatch { dispatch, call, .. } => Task::Dispatch {
                    run,
                    dispatch,
                    call,
                },
                Task::Decline {
                    request, option, ..
                } => Task::Decline {
                    run,
                    request,
                    option,
                },
                Task::Withdraw { request, .. } => Task::Withdraw { run, request },
                Task::StartRun { .. } => task,
            };
            assert_eq!(test.bridge.task(task), (None, vec![]));
        }
    }
    // Nothing of that has touched this run.
    assert!(test.operation(answers(asked, option)).is_some());
    assert_eq!(test.bridge.session(), None);
    assert_eq!(test.bridge.resumable(), None);
}

/// One event of each kind. A new kind does not compile until it is here too.
fn every_event() -> Vec<Body> {
    let (turn, item): (TurnId, ItemId) = ("t".into(), "i".into());
    let events = vec![
        Body::SessionReady {
            session: Some("s".into()),
            resumed: false,
            provider_version: Some("1.2".into()),
            sandbox: Sandbox::Active,
            approver: Approver::User,
        },
        Body::LimitsChanged {
            sandbox: Sandbox::Inactive,
            approver: Approver::Provider,
        },
        Body::SignIn {
            state: SignIn::SignedOut,
        },
        Body::CapabilitiesChanged {
            support: BTreeMap::new(),
        },
        Body::OpAcknowledged {
            op: "d1".into(),
            turn: Some(turn.clone()),
        },
        Body::OpSent { op: "d1".into() },
        Body::OpRejected {
            op: "d1".into(),
            reason: Rejection::Provider,
            message: "no".into(),
        },
        Body::OpUnresolved { op: "d1".into() },
        Body::TurnStarted { turn: turn.clone() },
        Body::ItemStarted {
            turn: turn.clone(),
            item: item.clone(),
            kind: ItemKind::Message,
        },
        Body::ItemOutput {
            item: item.clone(),
            text: "Hello".into(),
        },
        Body::ItemEnded {
            item,
            end: ItemEnd::Completed,
            exit_code: None,
            text: None,
        },
        Body::RequestOpened(approval(Access::Unknown)),
        closes(RequestClose::WithoutAnswer),
        Body::Usage {
            turn: turn.clone(),
            input_tokens: Some(1),
            cached_input_tokens: None,
            output_tokens: Some(2),
            estimated_cost_usd_micros: None,
            partial: false,
        },
        Body::LimitReached {
            resets_at: Some(1_800_000_000),
        },
        Body::Notice {
            level: Level::Info,
            message: "Hello".into(),
        },
        Body::Unrecognized {
            label: "What".into(),
        },
        Body::Malformed {
            detail: "Bad".into(),
        },
        Body::TurnEnded {
            turn,
            end: TurnEnd::Completed,
        },
        Body::Resumable {
            session: "s".into(),
        },
        Body::RunEnded {
            exit: Exit { code: Some(0) },
            resumable: Some("s".into()),
        },
    ];
    let mut kinds = BTreeSet::new();
    for event in &events {
        kinds.insert(match event {
            Body::SessionReady { .. } => 0,
            Body::LimitsChanged { .. } => 1,
            Body::SignIn { .. } => 2,
            Body::CapabilitiesChanged { .. } => 3,
            Body::OpAcknowledged { .. } => 4,
            Body::OpSent { .. } => 5,
            Body::OpRejected { .. } => 6,
            Body::OpUnresolved { .. } => 7,
            Body::TurnStarted { .. } => 8,
            Body::TurnEnded { .. } => 9,
            Body::ItemStarted { .. } => 10,
            Body::ItemOutput { .. } => 11,
            Body::ItemEnded { .. } => 12,
            Body::RequestOpened(_) => 13,
            Body::RequestClosed { .. } => 14,
            Body::Usage { .. } => 15,
            Body::Notice { .. } => 16,
            Body::Unrecognized { .. } => 17,
            Body::Malformed { .. } => 18,
            Body::RunEnded { .. } => 19,
            Body::Resumable { .. } => 20,
            Body::LimitReached { .. } => 21,
        });
    }
    assert_eq!(kinds.len(), 22);
    events
}

/// What the provider supports and how it is limited, as the session gets it.
#[test]
fn what_the_provider_says_about_itself_arrives() {
    use Capability::*;
    let ready = |signal: Signal| match signal {
        Signal::Ready {
            capabilities,
            sandbox,
            approver,
            provider,
            continues: false,
        } => {
            let version = provider.as_ref().and_then(|p| p.version.clone());
            let provider = provider.unwrap();
            assert_eq!(provider.host, "here");
            let tested: Vec<_> = provider.tested.iter().map(|t| t.version.as_str()).collect();
            assert_eq!(tested, ["1.2", "1.1"]);
            assert!(provider.tested.iter().all(|t| t.host == "there"));
            (capabilities, sandbox, approver, version)
        }
        other => panic!("{other:?}"),
    };
    let supports = |support: &[(&str, proto::Support)]| {
        let support = support
            .iter()
            .map(|(name, s)| ((*name).to_owned(), s.clone()));
        support.collect::<BTreeMap<_, _>>()
    };

    // Before the provider has said its version, only what its adapter never does is known.
    let mut test = Test::new();
    test.record = record(&[
        (Interrupt, Support::Supported),
        (Question, Support::Unsupported),
        (Resume, Support::Unknown),
    ]);
    test.bridge = Bridge::new(RUN, &test.record);
    let started = test.bridge.started();
    assert_eq!(started.len(), 1);
    let (capabilities, sandbox, approver, version) = ready(started[0].clone());
    assert_eq!(
        capabilities,
        supports(&[("question", proto::Support::Unsupported)])
    );
    assert_eq!((sandbox, approver, version), (None, None, None));

    // The connection may support less than its adapter, on a version that nobody tested.
    test.record = record(&[
        (Interrupt, Support::Unknown),
        (Question, Support::Unsupported),
        (CommandApproval, Support::Supported),
    ]);
    let known = every_event().remove(0);
    let (capabilities, sandbox, approver, version) = ready(test.signal(known));
    assert_eq!(capabilities.len(), Capability::ALL.len());
    assert_eq!(capabilities["interrupt"], proto::Support::Unknown);
    assert_eq!(capabilities["question"], proto::Support::Unsupported);
    assert_eq!(capabilities["command_approval"], proto::Support::Supported);
    assert_eq!(capabilities["resume"], proto::Support::Unknown, "no entry");
    assert_eq!(sandbox, Some(proto::Sandbox::Active));
    assert_eq!(approver, Some(proto::Approver::User));
    assert_eq!(version.as_deref(), Some("1.2"));
    assert_eq!(test.bridge.session(), Some(&"s".into()));

    // Each change says everything again, with what has not changed.
    let limits = |sandbox, approver| Body::LimitsChanged { sandbox, approver };
    let (same, sandbox, approver, version) =
        ready(test.signal(limits(Sandbox::Inactive, Approver::Provider)));
    assert_eq!(same, capabilities);
    assert_eq!(sandbox, Some(proto::Sandbox::Inactive));
    assert_eq!(approver, Some(proto::Approver::Provider));
    assert_eq!(version.as_deref(), Some("1.2"));

    let support = BTreeMap::from([(CommandApproval, Support::Unsupported)]);
    let (capabilities, sandbox, approver, _) =
        ready(test.signal(Body::CapabilitiesChanged { support }));
    assert_eq!(
        capabilities,
        supports(&[("command_approval", proto::Support::Unsupported)])
    );
    assert_eq!(sandbox, Some(proto::Sandbox::Inactive));
    assert_eq!(approver, Some(proto::Approver::Provider));

    // Unknown stays unknown, also when it was known before.
    let (_, sandbox, approver, _) = ready(test.signal(limits(Sandbox::Unknown, Approver::Unknown)));
    assert_eq!((sandbox, approver), (None, None));

    // The record names a version. That does not say that it is the one that runs.
    let (_, _, _, version) = ready(test.signal(Body::SessionReady {
        session: None,
        resumed: false,
        provider_version: None,
        sandbox: Sandbox::Unknown,
        approver: Approver::Unknown,
    }));
    assert_eq!(version, None);
    assert_eq!(test.bridge.session(), None);
}

/// RIG-SES-003: whether the provider goes on with its own session is for the adapter to say.
/// Each later report says it again, because it replaces the one before.
#[test]
fn a_session_that_goes_on_is_confirmed_once_and_for_all() {
    let continues = |signals: Vec<Signal>| match &signals[..] {
        [Signal::Ready { continues, .. }] => *continues,
        other => panic!("{other:?}"),
    };
    for resumed in [false, true] {
        let mut test = Test::new();
        // Some say nothing before their first message.
        assert!(!continues(test.bridge.started()));
        assert_eq!(
            continues(test.event(Body::SessionReady {
                session: Some("s".into()),
                resumed,
                provider_version: None,
                sandbox: Sandbox::Unknown,
                approver: Approver::Unknown,
            })),
            resumed
        );
        for change in [
            Body::LimitsChanged {
                sandbox: Sandbox::Inactive,
                approver: Approver::User,
            },
            Body::CapabilitiesChanged {
                support: BTreeMap::new(),
            },
        ] {
            assert_eq!(continues(test.event(change)), resumed);
        }
    }
}

/// RIG-SES-003: the host learns what it can continue while the run goes on, because the end
/// never comes if the host dies first. It means nothing to the session.
#[test]
fn what_can_be_continued_is_known_before_the_end() {
    let mut test = Test::new();
    let ended = |session: Option<&str>| Body::RunEnded {
        exit: Exit { code: None },
        resumable: session.map(Into::into),
    };
    assert_eq!(test.bridge.resumable(), None);
    for session in ["s1", "s2"] {
        let said = Body::Resumable {
            session: session.into(),
        };
        assert_eq!(test.event(said), []);
        assert_eq!(test.bridge.resumable(), Some(&session.into()));
    }
    test.event(ended(None));
    assert_eq!(test.bridge.resumable(), Some(&"s2".into()), "it stays");

    // An adapter that says it only at the end.
    let mut test = Test::new();
    test.event(ended(Some("s3")));
    assert_eq!(test.bridge.resumable(), Some(&"s3".into()));
}

/// RIG-SES-003, RIG-REN-001: from the adapter to the view. Without the adapter's word, a view
/// never says that the provider knows what is above.
#[test]
fn a_view_hears_from_the_adapter_that_a_session_goes_on() {
    let mut host = Host::new();
    for (asked, resumed, shown) in [
        (false, false, None),
        (true, false, Some(false)),
        (true, true, Some(true)),
        (false, true, None),
    ] {
        let number = host.start(asked);
        let (run, record) = (RunId(number), record(&[]));
        let mut bridge = Bridge::new(run, &record);
        let mut signals = bridge.started();
        for body in [
            Body::SessionReady {
                session: Some("s".into()),
                resumed,
                provider_version: None,
                sandbox: Sandbox::Unknown,
                approver: Approver::Unknown,
            },
            Body::LimitsChanged {
                sandbox: Sandbox::Active,
                approver: Approver::Unknown,
            },
            Body::RunEnded {
                exit: Exit { code: None },
                resumable: None,
            },
        ] {
            signals.extend(bridge.event(Event { run, body }, &record));
        }
        for signal in signals {
            host.step(Input::Signal {
                run: number,
                signal,
            });
        }
        let run = host.view.run.as_ref().unwrap();
        assert_eq!(run.status, RunStatus::Ended);
        assert_eq!(run.continues.map(|c| c.confirmed), shown);
    }
}

/// RIG-PRV-004: a run that opens late is ready once its session is open, or else before the
/// first thing that someone can act on. What the provider has said about itself by then
/// arrives with that.
#[test]
fn a_run_that_opens_late_is_ready_before_anyone_has_to_act() {
    let limits = Body::LimitsChanged {
        sandbox: Sandbox::Inactive,
        approver: Approver::Provider,
    };
    let is_ready = |signal: &Signal| matches!(signal, Signal::Ready { .. });
    for body in every_event() {
        println!("{body:?}");
        // The two differ in nothing else.
        let mut expected = Test::new().event(body.clone());
        let names_work = match body {
            Body::OpAcknowledged { .. }
            | Body::TurnStarted { .. }
            | Body::TurnEnded { .. }
            | Body::ItemStarted { .. }
            | Body::RequestOpened(_) => true,
            Body::LimitsChanged { .. } | Body::CapabilitiesChanged { .. } => {
                assert!(is_ready(&expected.remove(0)));
                false
            }
            _ => false,
        };
        let opens = matches!(body, Body::SessionReady { .. });
        let mut test = Test::opening();
        let mut signals = test.event(body);
        if names_work {
            assert!(is_ready(&signals.remove(0)));
        }
        assert_eq!(signals, expected);
        assert_eq!(signals.iter().any(is_ready), opens);
        // Once it is ready, each change is news.
        let changed = test.event(limits.clone());
        assert_eq!(changed.len(), usize::from(names_work || opens));
    }

    // The reason of a question does not come first either.
    let mut test = Test::opening();
    let support = BTreeMap::from([(Capability::Question, Support::Supported)]);
    assert_eq!(test.event(limits), []);
    assert_eq!(test.event(Body::CapabilitiesChanged { support }), []);
    let reason = Some("because".into());
    let asked = Request {
        reason,
        ..question()
    };
    let signals = test.event(Body::RequestOpened(asked));
    let [
        Signal::Ready {
            capabilities,
            sandbox,
            approver,
            ..
        },
        Signal::Notice { .. },
        Signal::RequestOpened { .. },
    ] = &signals[..]
    else {
        panic!("{signals:?}");
    };
    assert_eq!(capabilities["question"], proto::Support::Supported);
    assert_eq!(*sandbox, Some(proto::Sandbox::Inactive));
    assert_eq!(*approver, Some(proto::Approver::Provider));

    // Someone else wrote to the provider. Only the whole message counts, and it has a turn.
    let mut test = Test::opening();
    let item: ItemId = "i".into();
    let started = Body::ItemStarted {
        turn: "t".into(),
        item: item.clone(),
        kind: ItemKind::UserMessage,
    };
    assert_eq!(test.event(started), []);
    let signals = test.event(Body::ItemEnded {
        item,
        end: ItemEnd::Completed,
        exit_code: None,
        text: Some("Hello".into()),
    });
    assert_eq!(signals.len(), 3);
    assert!(is_ready(&signals[0]));
}

/// The session logic looks for some of these names, and views show the others.
#[test]
fn capabilities_have_the_names_that_adapters_give_them() {
    let every = Capability::ALL.map(|capability| (capability, Support::Supported));
    let mut test = Test::new();
    let support = BTreeMap::from(every);
    let Signal::Ready { capabilities, .. } = test.signal(Body::CapabilitiesChanged { support })
    else {
        panic!("it says what is supported");
    };
    let names = Capability::ALL.map(|capability| {
        let name = serde_json::to_value(capability).unwrap();
        name.as_str().unwrap().to_owned()
    });
    assert_eq!(capabilities.into_keys().collect::<BTreeSet<_>>(), {
        BTreeSet::from(names)
    });
}

#[test]
fn turns_and_items_arrive_one_to_one() {
    let mut test = Test::new();
    let (turn, item): (TurnId, ItemId) = ("t".into(), "i".into());
    assert_eq!(
        test.signal(Body::TurnStarted { turn: turn.clone() }),
        Signal::TurnStarted { turn: Name(0) }
    );
    let change = |path: &str, moved_to: Option<&str>| FileChange {
        path: path.into(),
        moved_to: moved_to.map(str::to_owned),
        change: "update".into(),
        diff: "+1".into(),
    };
    let shown = |path: &str, moved_to: Option<&str>| proto::FileChange {
        path: path.into(),
        moved_to: moved_to.map(str::to_owned),
        change: "update".into(),
        diff: "+1".into(),
    };
    let tool = |operation| (proto::ItemKind::Tool, Some(operation));
    let kinds = [
        (ItemKind::Message, (proto::ItemKind::AgentMessage, None)),
        (ItemKind::Reasoning, (proto::ItemKind::Reasoning, None)),
        (
            ItemKind::Command {
                command: "ls".into(),
                cwd: None,
            },
            tool(proto::Operation::Command {
                command: "ls".into(),
                directory: None,
            }),
        ),
        (
            ItemKind::FileChange {
                changes: vec![change("a", None), change("b", Some("c"))],
            },
            tool(proto::Operation::FileChange {
                changes: vec![shown("a", None), shown("b", Some("c"))],
            }),
        ),
        (
            ItemKind::OtherTool {
                name: "search".into(),
                input: "{}".into(),
            },
            tool(proto::Operation::Tool {
                name: "search".into(),
                input: "{}".into(),
            }),
        ),
    ];
    let ends = [
        (ItemEnd::Completed, ItemOutcome::Completed, None),
        (ItemEnd::Failed, ItemOutcome::Failed, None),
        (
            ItemEnd::Cancelled(StoppedBy::Person),
            ItemOutcome::Cancelled,
            Some(proto::StoppedBy::Person),
        ),
        (
            ItemEnd::Cancelled(StoppedBy::TimeLimit),
            ItemOutcome::Cancelled,
            Some(proto::StoppedBy::TimeLimit),
        ),
        (
            ItemEnd::Cancelled(StoppedBy::Unknown),
            ItemOutcome::Cancelled,
            Some(proto::StoppedBy::Unknown),
        ),
        (ItemEnd::NotRun, ItemOutcome::NotRun, None),
        (
            ItemEnd::CancelledBeforeStart(StoppedBy::Person),
            ItemOutcome::NotRun,
            Some(proto::StoppedBy::Person),
        ),
        (ItemEnd::Ended, ItemOutcome::Ended, None),
        (ItemEnd::Unresolved, ItemOutcome::Unresolved, None),
    ];
    for (index, (from, (kind, operation))) in kinds.into_iter().enumerate() {
        let id = ItemId(format!("i{index}"));
        let item = Name(index as u64);
        assert_eq!(
            test.signal(Body::ItemStarted {
                turn: turn.clone(),
                item: id.clone(),
                kind: from,
            }),
            Signal::ItemStarted {
                item,
                turn: Some(Name(0)),
                kind,
                text: String::new(),
                operation,
            }
        );
        assert_eq!(
            test.signal(Body::ItemOutput {
                item: id.clone(),
                text: " two\n".into(),
            }),
            Signal::ItemOutput {
                item,
                text: " two\n".into()
            }
        );
        for (end, outcome, stopped_by) in ends.clone() {
            let (exit_code, text) = (Some(i64::from(i32::MAX) + 1), Some("all".to_owned()));
            let ended = Body::ItemEnded {
                item: id.clone(),
                end,
                exit_code,
                text: text.clone(),
            };
            assert_eq!(
                test.signal(ended),
                Signal::ItemEnded {
                    item,
                    outcome,
                    stopped_by,
                    text,
                    exit_code
                }
            );
        }
    }
    // Output that belongs to nothing is still something that the session gets.
    let text = "late".to_owned();
    assert_eq!(
        test.signal(Body::ItemOutput {
            item,
            text: text.clone()
        }),
        Signal::ItemOutput {
            item: Name(5),
            text
        }
    );

    let failed = TurnEnd::Failed {
        message: "Broken".into(),
    };
    for (end, outcome, detail) in [
        (TurnEnd::Completed, TurnOutcome::Completed, None),
        (TurnEnd::Interrupted, TurnOutcome::Interrupted, None),
        (failed, TurnOutcome::Failed, Some("Broken".to_owned())),
    ] {
        let turn = turn.clone();
        assert_eq!(
            test.signal(Body::TurnEnded { turn, end }),
            Signal::TurnEnded {
                turn: Name(0),
                outcome,
                detail
            }
        );
    }
    let end = TurnEnd::Lost;
    assert_eq!(
        test.event(Body::TurnEnded { turn, end }),
        [],
        "the end of the run says it"
    );
}

/// RIG-CMD-004: sent, taken, refused and unknown stay apart.
#[test]
fn what_became_of_an_operation_arrives_as_it_is() {
    let mut test = Test::new();
    let op: OpId = "d1".into();
    let news = |status, detail: Option<&str>, turn| Signal::Dispatch {
        dispatch: dispatch("d1"),
        status,
        detail: detail.map(str::to_owned),
        turn,
    };
    // The turn may start only after this.
    let taken = |turn: Option<TurnId>| Body::OpAcknowledged {
        op: "d1".into(),
        turn,
    };
    assert_eq!(
        test.signal(taken(Some("t".into()))),
        news(DispatchStatus::Acknowledged, None, Some(Name(0)))
    );
    let turn = "t".into();
    assert_eq!(
        test.signal(Body::TurnStarted { turn }),
        Signal::TurnStarted { turn: Name(0) }
    );
    assert_eq!(
        test.signal(taken(None)),
        news(DispatchStatus::Acknowledged, None, None)
    );
    assert_eq!(
        test.signal(Body::OpSent { op: op.clone() }),
        news(DispatchStatus::Sent, None, None)
    );
    assert_eq!(
        test.signal(Body::OpUnresolved { op: op.clone() }),
        news(DispatchStatus::Unresolved, None, None)
    );
    let mut reasons = BTreeSet::new();
    for reason in [
        Rejection::NotReady,
        Rejection::RequestNotPending,
        Rejection::InvalidAnswer,
        Rejection::TurnNotActive,
        Rejection::Unsupported,
        Rejection::Provider,
    ] {
        let rejected = |message: &str| Body::OpRejected {
            op: op.clone(),
            reason,
            message: message.into(),
        };
        assert_eq!(
            test.signal(rejected("Not now")),
            news(DispatchStatus::Refused, Some("Not now"), None)
        );
        // Without a message, the reason still says something.
        let Signal::Dispatch {
            detail: Some(detail),
            ..
        } = test.signal(rejected(""))
        else {
            panic!("it says why");
        };
        assert!(reasons.insert(detail));
    }
}

/// The host refuses and withdraws requests by itself. The log shows them as ended, so
/// their news is not about a command. Only a provider that may go on waiting is.
#[test]
fn what_the_host_does_by_itself_is_no_dispatch() {
    let news = |op: &OpId| {
        let op = op.clone();
        [
            Body::OpAcknowledged {
                op: op.clone(),
                turn: None,
            },
            Body::OpSent { op: op.clone() },
            Body::OpUnresolved { op },
        ]
    };
    let rejected = |op: &OpId, reason| Body::OpRejected {
        op: op.clone(),
        reason,
        message: "Not now.".into(),
    };
    let tasks = |test: &mut Test| {
        let (asked, ask) = test.opened(approval(Access::Unknown));
        let option = &options(&ask)[1].id;
        [declines(asked, option), withdraws(asked)]
    };
    let mut seen = BTreeSet::new();
    for which in 0..2 {
        for index in 0..3 {
            let mut test = Test::new();
            let task = tasks(&mut test)[which].clone();
            let (operation, signals) = test.bridge.task(task);
            let (op, _) = operation.unwrap();
            assert_eq!(signals, []);
            assert!(DispatchId::new(op.0.as_str()).is_err(), "never mixed up");
            assert_eq!(test.event(news(&op)[index].clone()), []);
            assert_eq!(test.event(news(&op)[index].clone()), [], "nor later");
        }
        for reason in [
            Rejection::NotReady,
            Rejection::RequestNotPending,
            Rejection::InvalidAnswer,
            Rejection::TurnNotActive,
            Rejection::Unsupported,
            Rejection::Provider,
        ] {
            for closed in [false, true] {
                let mut test = Test::new();
                let task = tasks(&mut test)[which].clone();
                let (op, _) = test.bridge.task(task).0.unwrap();
                if closed {
                    test.signal(closes(RequestClose::WithoutAnswer));
                }
                let signals = test.event(rejected(&op, reason));
                if !signals.is_empty() {
                    assert!(text(&signals)[0].ends_with("ended here. Not now."));
                    seen.insert((which, format!("{reason:?}"), closed));
                }
            }
        }
    }
    let told = |which: usize, reason: &str| (which, reason.to_owned(), false);
    let expected = BTreeSet::from([
        // The adapter has let this denial through, so the withdrawal after it does nothing.
        told(0, "Provider"),
        told(1, "InvalidAnswer"),
        told(1, "TurnNotActive"),
        told(1, "Unsupported"),
        told(1, "Provider"),
    ]);
    assert_eq!(seen, expected);

    // A denial that the request does not offer cannot be given, but the withdrawal after
    // it can.
    let mut test = Test::new();
    let (asked, _) = test.opened(approval(Access::Unknown));
    let other = proto::OptionId::new("other").unwrap();
    assert_eq!(
        test.bridge.task(declines(asked, &other)),
        (None, Vec::new())
    );
    let (operation, signals) = test.bridge.task(withdraws(asked));
    let request = RequestId("r".into());
    assert_eq!(operation.unwrap().1, Operation::Withdraw { request });
    assert_eq!(signals, []);

    let (op, operation) = test.bridge.shutdown();
    assert_eq!(operation, Operation::Shutdown);
    assert_eq!(test.event(rejected(&op, Rejection::Provider)), []);
}

/// RIG-PRV-001: what nobody understood stays visible.
#[test]
fn a_person_can_read_what_the_provider_said() {
    let mut test = Test::new();
    for level in [Level::Info, Level::Warning, Level::Retrying] {
        let message = "Careful".to_owned();
        let signal = test.signal(Body::Notice { level, message });
        assert_eq!(text(&[signal]), ["Careful"]);
    }
    let label = "new_thing".to_owned();
    let signal = test.signal(Body::Unrecognized { label });
    assert!(text(&[signal])[0].ends_with("does not know: new_thing"));
    let detail = "half a line".to_owned();
    let signal = test.signal(Body::Malformed { detail });
    assert!(text(&[signal])[0].ends_with("cannot read: half a line"));
    let state = SignIn::SignedOut;
    let signal = test.signal(Body::SignIn { state });
    assert!(text(&[signal])[0].contains("signed out"));

    // The protocol has no place for these, and nobody has to do anything.
    for state in [SignIn::SignedIn, SignIn::NotRequired, SignIn::Unknown] {
        assert_eq!(test.event(Body::SignIn { state }), []);
    }
}

/// RIG-COST-001: a limit keeps the time that the provider gave, or that it gave none.
#[test]
fn a_reached_limit_keeps_its_time() {
    let mut test = Test::new();
    for resets_at in [None, Some(1_800_000_000)] {
        let text = "The provider reports that a limit is reached.".to_owned();
        let signal = test.signal(Body::LimitReached { resets_at });
        assert_eq!(signal, Signal::Limit { text, resets_at });
    }
}

/// RIG-COST-001, RIG-COST-002: an adapter reports what was used since its last report, and
/// the session gets the turn's total each time. A number that only some of the reports have
/// is less than what the turn used. A number that none of them has stays unknown.
#[test]
fn what_an_adapter_reports_adds_up_for_each_turn() {
    type Numbers = [Option<u64>; 4];
    let mut test = Test::new();
    let mut total = |turn: &str, [input, cached, output, cost]: Numbers, partial| {
        let signal = test.signal(Body::Usage {
            turn: turn.into(),
            input_tokens: input,
            cached_input_tokens: cached,
            output_tokens: output,
            estimated_cost_usd_micros: cost,
            partial,
        });
        let Signal::Usage { turn, usage } = signal else {
            panic!("{signal:?}");
        };
        let numbers = [
            usage.input_tokens,
            usage.cached_input_tokens,
            usage.output_tokens,
            usage.estimated_cost_usd_micros,
        ];
        (turn, numbers, usage.partial)
    };
    let (first, second, third) = (Name(0), Name(1), Name(2));
    let nothing = [None; 4];

    // One turn after the other, and a late report for the first one.
    let numbers = [Some(100), Some(0), Some(7), None];
    assert_eq!(total("a", numbers, false), (first, numbers, false));
    let numbers = [Some(1), Some(2), Some(3), Some(4)];
    assert_eq!(total("b", numbers, false), (second, numbers, false));
    let sum = [Some(101), Some(2), Some(10), None];
    let more = [Some(1), Some(2), Some(3), None];
    assert_eq!(total("a", more, false), (first, sum, false));

    // Each number for itself: once with it and once without, in either order.
    for index in 0..4 {
        for with_it_first in [false, true] {
            let turn = format!("{index} {with_it_first}");
            let mut one = nothing;
            one[index] = Some(5);
            let reports = if with_it_first {
                [one, nothing]
            } else {
                [nothing, one]
            };
            let (_, numbers, partial) = total(&turn, reports[0], false);
            assert_eq!((numbers, partial), (reports[0], false));
            let (_, numbers, partial) = total(&turn, reports[1], false);
            assert_eq!((numbers, partial), (one, true));
            // What is missing stays missing.
            let (_, numbers, partial) = total(&turn, one, false);
            one[index] = Some(10);
            assert_eq!((numbers, partial), (one, true));
        }
    }

    // A report can say only that something is missing. The numbers stand.
    let numbers = [Some(1), None, Some(3), None];
    assert_eq!(total("c", numbers, false).1, numbers);
    let (_, still, partial) = total("c", nothing, true);
    assert_eq!((still, partial), (numbers, true));
    let (_, twice, partial) = total("c", numbers, false);
    assert_eq!((twice, partial), ([Some(2), None, Some(6), None], true));

    // Or it has every number and says that they are not all of it.
    let numbers = [Some(1), Some(2), Some(3), Some(4)];
    assert!(!total("f", numbers, false).2);
    assert!(total("f", numbers, true).2);

    // The largest number does not turn into a small one.
    let largest = [Some(u64::MAX); 4];
    assert_eq!(total("d", largest, false).1, largest);
    assert_eq!(total("d", [Some(1); 4], false).1, largest);
    assert_ne!(total("e", nothing, false).0, third);
}

/// Some providers repeat each message that they get. The session has it already, from
/// the person who sent it.
#[test]
fn a_message_that_the_provider_repeats_is_not_shown_twice() {
    let mut test = Test::new();
    let submit = |id: &str, text: &str| Task::Dispatch {
        run: RUN.0,
        dispatch: dispatch(id),
        call: Call::Submit { text: text.into() },
    };
    let mut item = 0;
    // The provider says this as a message of a person, in pieces or at the end.
    let mut says = |test: &mut Test, said: &str, end: ItemEnd| {
        let mut signals = Vec::new();
        for whole in [false, true] {
            item += 1;
            let id = ItemId(format!("u{item}"));
            signals.push(test.event(Body::ItemStarted {
                turn: "t".into(),
                item: id.clone(),
                kind: ItemKind::UserMessage,
            }));
            let (first, last) = said.split_at(said.len() / 2);
            for piece in [first, last].into_iter().filter(|_| !whole) {
                let (item, text) = (id.clone(), piece.to_owned());
                signals.push(test.event(Body::ItemOutput { item, text }));
            }
            signals.push(test.event(Body::ItemEnded {
                item: id,
                end,
                exit_code: None,
                text: whole.then(|| said.to_owned()),
            }));
        }
        let signals: Vec<_> = signals.into_iter().flatten().collect();
        let texts = signals.iter().filter_map(|signal| match signal {
            Signal::ItemStarted {
                kind: proto::ItemKind::UserMessage,
                text,
                ..
            } => Some(text.clone()),
            Signal::ItemEnded { text: None, .. } => None,
            other => panic!("{other:?}"),
        });
        texts.collect::<Vec<_>>()
    };

    for id in ["d1", "d2"] {
        let operation = test.operation(submit(id, " Build it\n"));
        let text = " Build it\n".to_owned();
        assert_eq!(operation, Some(Operation::Submit { text }));
    }
    let nothing: [&str; 0] = [];
    assert_eq!(says(&mut test, "Build it", ItemEnd::Completed), nothing);
    // Each repeats one. After that, or with other words, it is news.
    assert_eq!(
        says(&mut test, "Build it", ItemEnd::Completed),
        ["Build it", "Build it"]
    );
    assert_eq!(
        says(&mut test, "Go on", ItemEnd::Completed),
        ["Go on", "Go on"]
    );
    // The run ended before the provider had said any of it.
    assert_eq!(says(&mut test, "", ItemEnd::Unresolved), nothing);

    // A message that never got there cannot be repeated.
    for id in ["d3", "d4"] {
        test.operation(submit(id, "Test it"));
        test.signal(Body::OpRejected {
            op: id.into(),
            reason: Rejection::NotReady,
            message: String::new(),
        });
    }
    assert_eq!(
        says(&mut test, "Test it", ItemEnd::Completed),
        ["Test it", "Test it"]
    );
}

/// What a person sent from elsewhere ends as the provider says, like any other item.
#[test]
fn a_message_from_elsewhere_keeps_what_stopped_it() {
    let mut test = Test::new();
    let item: ItemId = "u".into();
    test.event(Body::ItemStarted {
        turn: "t".into(),
        item: item.clone(),
        kind: ItemKind::UserMessage,
    });
    let signals = test.event(Body::ItemEnded {
        item,
        end: ItemEnd::Cancelled(StoppedBy::Person),
        exit_code: None,
        text: Some("Go on".into()),
    });
    let ended = Signal::ItemEnded {
        item: Name(0),
        outcome: ItemOutcome::Cancelled,
        stopped_by: Some(proto::StoppedBy::Person),
        text: None,
        exit_code: None,
    };
    assert_eq!(signals.last(), Some(&ended));
}

#[test]
fn a_person_can_stop_only_a_turn_that_the_provider_has_named() {
    let mut test = Test::new();
    test.signal(Body::TurnStarted { turn: "a".into() });
    test.signal(Body::TurnStarted { turn: "b".into() });
    for (turn, id) in [(Name(0), "a"), (Name(1), "b")] {
        assert_eq!(
            test.operation(hands_over(Call::Interrupt { turn })),
            Some(Operation::Interrupt { turn: id.into() })
        );
    }
    let turn = Name(2);
    let (operation, signals) = test.bridge.task(hands_over(Call::Interrupt { turn }));
    assert_eq!(operation, None);
    assert!(matches!(
        signals[..],
        [Signal::Dispatch {
            status: DispatchStatus::Refused,
            ..
        }]
    ));
}

/// RIG-CMD-006: after the end of the run nothing can be answered.
#[test]
fn the_end_of_the_run_closes_every_request() {
    for closes_first in [false, true] {
        let mut test = Test::new();
        let (asked, ask) = test.opened(approval(Access::Within(Basis::NoSandbox)));
        if closes_first {
            assert_eq!(
                test.event(closes(RequestClose::RunEnded)),
                [],
                "the end of the run says it to everyone"
            );
            refuses_all(&mut test, asked, &options(&ask)[0].id);
        }
        let ended = |code| Body::RunEnded {
            exit: Exit { code },
            resumable: Some("s2".into()),
        };
        assert_eq!(
            test.signal(ended(Some(-7))),
            Signal::Ended {
                reason: proto::RunEnd::Exited,
                exit_code: Some(-7),
                detail: None,
            }
        );
        assert_eq!(test.bridge.resumable(), Some(&"s2".into()));
        refuses_all(&mut test, asked, &options(&ask)[0].id);
        let Signal::Ended { exit_code, .. } = test.signal(ended(None)) else {
            panic!("it has ended");
        };
        assert_eq!(exit_code, None, "unknown stays unknown");
    }
}
