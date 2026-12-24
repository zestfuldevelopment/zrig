//! The fake provider and its adapter under random plans, operations, stream
//! boundaries and kills (RIG-PRV-001, RIG-CMD-002).

use std::collections::{BTreeMap, BTreeSet};

use zrig_provider::{Ask as Asked, *};
use zrig_provider_fake::OnInterrupt;
use zrig_provider_fake::adapter::Fake;
use zrig_provider_fake::process::{About, Act, Ask, AskItem, During, Plan, Process, Step};
use zrig_sim::rng::Rng;

/// Every command has its own name, so an effect can be traced to its answer.
fn act(rng: &mut Rng, names: &mut u64) -> Act {
    let mut name = |what: &str| {
        *names += 1;
        format!("{what}-{names}")
    };
    match rng.range(0, 20) {
        0..5 => Act::Text(name("text")),
        5..7 => Act::Run {
            command: name("run"),
            takes: rng.range(0, 3_000),
        },
        7..13 => Act::Ask(Ask {
            about: [About::Command, About::File, About::Question][rng.range(0, 3) as usize],
            command: name("ask"),
            expands: [None, Some(true), Some(false)][rng.range(0, 3) as usize],
            item: match rng.range(0, 10) {
                0..5 => AskItem::None,
                5..9 => AskItem::Open,
                _ => AskItem::Ended,
            },
            during: (0..rng.range(0, 3))
                .map(|_| {
                    let what = match rng.range(0, 8) {
                        0 | 1 => During::Replace(name("ask")),
                        2 | 3 => During::Alter(name("ask")),
                        4 => During::EndItem,
                        7 => During::EndTurn,
                        5 if rng.chance(30) => During::Lose(lost(rng)),
                        _ => During::Settings(sandbox(rng), approver(rng)),
                    };
                    (rng.range(0, 1_500), what)
                })
                .collect(),
            outlives: rng.chance(40).then(|| rng.range(0, 3_000)),
            again: rng.chance(30).then(|| name("ask")),
        }),
        13..15 => Act::Used(rng.range(0, 100)),
        15 => Act::Lose(lost(rng)),
        16 | 17 => Act::RepeatLast,
        18 => Act::Garbage(vec![0xff, b'{']),
        _ => Act::Exit(1),
    }
}

fn sandbox(rng: &mut Rng) -> Sandbox {
    [Sandbox::Active, Sandbox::Inactive, Sandbox::Unknown][rng.range(0, 3) as usize]
}

fn approver(rng: &mut Rng) -> Approver {
    [Approver::User, Approver::Provider, Approver::Unknown][rng.range(0, 3) as usize]
}

fn lost(rng: &mut Rng) -> Capability {
    [
        Capability::Interrupt,
        Capability::CommandApproval,
        Capability::FileChangeApproval,
        Capability::Question,
    ][rng.range(0, 4) as usize]
}

/// Play one run. Returns how often each kind of event was seen.
fn play(seed: u64) -> BTreeMap<String, u64> {
    let mut rng = Rng::new(seed);
    let mut names = 0;
    let confirms = rng.chance(60);
    let can_interrupt = match rng.range(0, 10) {
        0 | 1 => Support::Unsupported,
        2 | 3 => Support::Unknown,
        _ => Support::Supported,
    };
    let fake = Fake {
        confirms,
        can_interrupt,
        can_resume: rng.chance(80),
    };
    let ack = OnInterrupt::Ack {
        after: rng.range(0, 900),
        late: rng.range(0, 3) as u8,
    };
    let session: Option<ProviderSessionId> = rng.chance(80).then(|| "s".into());
    let plan = Plan {
        session: session.as_ref().map(|s| s.0.clone()),
        sandbox: sandbox(&mut rng),
        approver: approver(&mut rng),
        confirms,
        on_interrupt: if rng.chance(25) {
            OnInterrupt::Ignore
        } else {
            ack
        },
        start_after: rng.range(0, 1_000),
        exit_after: if rng.chance(50) {
            0
        } else {
            rng.range(0, 3_000)
        },
        resumes_instead: rng.chance(15).then(|| "other".into()),
        blank_receipt: rng.chance(30).then(|| rng.range(1, 4)),
        turns: (0..3)
            .map(|_| {
                let steps = 0..rng.range(0, 8);
                steps
                    .map(|_| Step {
                        delay: rng.range(0, 400),
                        act: act(&mut rng, &mut names),
                    })
                    .collect()
            })
            .collect(),
    };
    let open = OpenSession {
        cwd: "/work".into(),
        resume: session.filter(|_| rng.chance(30)),
        approvals: ApprovalPosture::AskFirst,
        trusted_workspace: false,
    };
    let spec = fake.launch(&open, None).expect("it has a process");
    let mut process = Process::launch(plan, &spec, 0);
    let mut adapter = fake.connect(RunId(seed), &open);
    let (mut checker, mut seen) = (Checker::default(), BTreeMap::new());
    let (mut allowed, mut refused_ops) = (BTreeSet::new(), BTreeSet::new());
    let (mut turn, mut request, mut stale) = (None, None::<Request>, None::<Request>);
    let (mut now, mut ended) = (0, false);
    let (mut input_closed, mut too_late) = (false, BTreeSet::new());
    let mut items = BTreeSet::new();
    // The turn that each answer and interrupt was for.
    let mut meant = BTreeMap::new();
    let mut interrupts = BTreeSet::new();
    // No request is open, or the process was told how it ends.
    let mut settled = true;
    let mut unread: Vec<u8> = vec![];
    let mut out = vec![];
    adapter.start(&mut out);

    for step in 0..400 {
        for output in out.drain(..) {
            match output {
                Output::Write(bytes) => {
                    assert!(
                        !input_closed,
                        "seed {seed}: wrote after it closed the input"
                    );
                    let line = String::from_utf8_lossy(&bytes);
                    settled |= line.contains("\"answer\"") || line.contains("\"cancel\"");
                    process.write(now, &bytes);
                }
                Output::CloseInput => {
                    input_closed = true;
                    process.close_input(now);
                }
                Output::CallbackReply { .. } => panic!("seed {seed}: no callback was made"),
                Output::Event(event) => {
                    let checked = checker.observe(&event);
                    assert_eq!(checked, Ok(()), "seed {seed}, step {step}");
                    let text = format!("{:?}", event.body);
                    let kind = text.split([' ', '(']).next().unwrap_or_default();
                    *seen.entry(kind.to_owned()).or_default() += 1;
                    match event.body {
                        Body::TurnStarted { turn: started } => turn = Some(started),
                        Body::TurnEnded { .. } => turn = None,
                        Body::ItemStarted { item, .. } => {
                            items.insert(item);
                        }
                        Body::ItemEnded { item, .. } => {
                            items.remove(&item);
                        }
                        Body::OpAcknowledged { op, turn } => {
                            if let Some(meant) = meant.get(&op.0) {
                                assert_eq!(&turn, meant, "seed {seed}: receipt for {op:?}");
                            }
                        }
                        Body::RequestOpened(opened) => {
                            settled = false;
                            stale = request.replace(opened).or(stale);
                        }
                        Body::RequestClosed { .. } => {
                            settled = true;
                            stale = request.take();
                        }
                        Body::OpRejected { op, .. } => {
                            meant.remove(&op.0);
                            refused_ops.insert(op.0);
                        }
                        Body::RunEnded { .. } => ended = true,
                        _ => {}
                    }
                }
            }
        }
        if ended && rng.chance(20) {
            break;
        }
        unread.extend(process.read(now));
        let stuck = unread.is_empty() && process.next_wake().is_none() && process.exit().is_none();
        assert!(
            !stuck || !settled || turn.is_none() || input_closed,
            "seed {seed}, step {step}: the turn is stuck"
        );
        now += rng.range(0, 300);
        unread.extend(process.read(now));
        if step == 399 || (step > 100 && rng.chance(1)) {
            process.kill(now);
        }
        let split = rng.range(0, unread.len() as u64 + 1) as usize;
        if rng.chance(50) {
            let part = unread.drain(..split).collect();
            adapter.receive(Input::Stdout(part), &mut out);
            continue;
        }
        if let (Some(exit), true) = (process.exit(), unread.is_empty()) {
            adapter.receive(Input::Exited(exit), &mut out);
            continue;
        }
        let about = if rng.chance(80) { &request } else { &stale };
        let operation = match (rng.range(0, 12), about, &turn) {
            (0..3, ..) => Operation::Submit { text: "go".into() },
            (3..7, Some(about), _) => {
                let over = about.turn != turn
                    || about
                        .item
                        .as_ref()
                        .is_some_and(|item| !items.contains(item));
                if over {
                    too_late.insert(format!("op{step}"));
                }
                let answer = match &about.ask {
                    Asked::Question { fields } => {
                        Answer::Fields([(fields[0].id.clone(), vec!["yes".into()])].into())
                    }
                    Asked::Approval(approval) => {
                        let choice = &approval.choices[rng.range(0, 2) as usize];
                        let shown = match &approval.subject {
                            Subject::Command { command, .. } => command,
                            Subject::FileChange { changes } => &changes[0].path,
                            Subject::OtherTool { name, .. } => name,
                        };
                        if choice.allows && !over {
                            allowed.insert(shown.clone());
                        }
                        Answer::Choice(choice.id.clone())
                    }
                };
                meant.insert(format!("op{step}"), about.turn.clone());
                let request = about.id.clone();
                Operation::Answer { request, answer }
            }
            (7, Some(about), _) => Operation::Withdraw {
                request: about.id.clone(),
            },
            (8, _, Some(turn)) => {
                meant.insert(format!("op{step}"), Some(turn.clone()));
                interrupts.insert(format!("op{step}"));
                Operation::Interrupt { turn: turn.clone() }
            }
            (9, ..) if rng.chance(10) => Operation::Shutdown,
            _ => continue,
        };
        let op = OpId(format!("op{step}"));
        assert_eq!(checker.operated(&op), Ok(()), "seed {seed}, step {step}");
        adapter.operate(op, operation, &mut out);
    }
    // Whatever happened, the run ends and everything is settled.
    if !ended {
        process.kill(now);
        unread.extend(process.read(now));
        adapter.receive(Input::Stdout(unread), &mut out);
        let exit = process.exit().expect("it was killed");
        adapter.receive(Input::Exited(exit), &mut out);
        for output in out {
            if let Output::Event(event) = output {
                assert_eq!(checker.observe(&event), Ok(()), "seed {seed}, at the end");
                ended |= matches!(event.body, Body::RunEnded { .. });
            }
        }
    }
    assert!(ended, "seed {seed}");
    for effect in process.effects() {
        let free = effect.starts_with("run-");
        assert!(free || allowed.contains(effect), "seed {seed}: {effect}");
        if !free {
            *seen.entry("an allowed command ran".into()).or_default() += 1;
        }
    }
    let received: BTreeSet<_> = process.received().iter().collect();
    assert_eq!(received.len(), process.received().len(), "seed {seed}");
    assert!(
        received.iter().all(|op| !too_late.contains(*op)),
        "seed {seed}: an answer arrived for something that had ended"
    );
    if !too_late.is_empty() {
        *seen.entry("an answer came too late".into()).or_default() += 1;
    }
    assert!(
        received.iter().all(|op| !refused_ops.contains(*op)),
        "seed {seed}: a rejected operation arrived"
    );
    if received.iter().any(|op| interrupts.contains(*op)) {
        // Only a clear no keeps it from the process (RIG-CMD-003).
        assert_ne!(can_interrupt, Support::Unsupported, "seed {seed}");
        if can_interrupt == Support::Unknown {
            *seen
                .entry("an unchecked interrupt arrived".into())
                .or_default() += 1;
        }
    }
    seen
}

#[test]
fn every_run_keeps_the_rules_and_every_event_occurs() {
    let mut all = BTreeMap::new();
    for seed in 0..3_000 {
        for (kind, count) in play(seed) {
            *all.entry(kind).or_insert(0) += count;
        }
    }
    eprintln!("{all:#?}");
    for kind in [
        "SessionReady",
        "LimitsChanged",
        "CapabilitiesChanged",
        "OpAcknowledged",
        "OpSent",
        "OpRejected",
        "OpUnresolved",
        "TurnEnded",
        "ItemEnded",
        "RequestClosed",
        "Usage",
        "Notice",
        "Unrecognized",
        "Malformed",
        "RunEnded",
        "an allowed command ran",
        "an answer came too late",
        "an unchecked interrupt arrived",
    ] {
        assert!(all.contains_key(kind), "no {kind}");
    }
}
