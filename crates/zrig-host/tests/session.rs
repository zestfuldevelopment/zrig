//! The host with the real session logic, several clients and faults. Only the
//! provider is played by the test.

#[path = "../../zrig-store/tests/common/mod.rs"]
#[allow(dead_code)]
mod common;
mod support;

use std::collections::BTreeMap;

use common::{MemDisk, Rng};
use support::stand_in::StandIn;
use support::{Client, World, actor, ask, made_from, submit};
use zrig_client::auth::{Bytes32, Key};
use zrig_core::{Asked, Call, Name, Session, Signal, Start, Task};
use zrig_host::host::{ConnId, HostError, Input, Limits, stored_events};
use zrig_host::logic::Run;
use zrig_proto::*;
use zrig_store::Status;

type Real = World<MemDisk, Session>;

const TURN: Name = Name(1);
const TOOL: Name = Name(2);
const ASKED: Name = Name(3);

/// Compacts often, and drops old events early.
fn small() -> Limits {
    Limits {
        history: 8,
        records_per_snapshot: 4,
        ..Limits::default()
    }
}

fn open(disk: &MemDisk, seed: u64, limits: Limits) -> Real {
    World::open_with(disk.clone(), seed, limits).unwrap()
}

fn start(world: &mut Real) -> Result<(), HostError> {
    let label = "Fake provider".to_owned();
    world.input(Input::Provider(Run::Start(Start {
        label,
        ..Start::default()
    })))
}

fn signal(world: &mut Real, run: u64, signal: Signal) -> Result<(), HostError> {
    world.input(Input::Provider(Run::Signal { run, signal }))
}

fn ready() -> Signal {
    let supported = ["interrupt", "command_approval"];
    let supported = supported.map(|name| (name.to_owned(), Support::Supported));
    Signal::Ready {
        capabilities: supported.into_iter().collect(),
        sandbox: Some(Sandbox::Active),
        approver: Some(Approver::User),
        provider: None,
        continues: false,
    }
}

fn tool() -> Signal {
    Signal::ItemStarted {
        item: TOOL,
        turn: Some(TURN),
        kind: ItemKind::Tool,
        text: String::new(),
        operation: None,
    }
}

/// The first version of the request.
const FIRST: Asked = Asked {
    name: ASKED,
    version: 1,
};

fn output(text: &str) -> Signal {
    let text = text.to_owned();
    Signal::ItemOutput { item: TOOL, text }
}

fn asks(access: Option<Access>) -> Signal {
    Signal::RequestOpened {
        request: FIRST,
        turn: Some(TURN),
        item: Some(TOOL),
        ask: ask(access),
    }
}

/// Two views of a session whose provider takes messages.
fn two_views(world: &mut Real) -> Result<(), HostError> {
    for name in ["terminal", "phone"] {
        world.admit(name)?;
        world.connect(name)?;
    }
    start(world)?;
    signal(world, 1, ready())?;
    world.pump()
}

/// The provider works on a message and asks for approval.
fn asking(world: &mut Real) -> Result<(), HostError> {
    two_views(world)?;
    send(world, "terminal", "m1", submit("build it"))?;
    world.pump()?;
    signal(world, 1, Signal::TurnStarted { turn: TURN })?;
    if let Some(dispatch) = world.effects.iter().find_map(dispatched).cloned() {
        let news = Signal::Dispatch {
            dispatch,
            status: DispatchStatus::Acknowledged,
            detail: None,
            turn: Some(TURN),
        };
        signal(world, 1, news)?;
    }
    signal(world, 1, tool())?;
    signal(world, 1, asks(Some(Access::NoMarker)))?;
    world.pump()
}

fn send(world: &mut Real, name: &str, id: &str, body: CommandBody) -> Result<(), HostError> {
    let command = world.command(name, id, body);
    world.send(name, &ClientFrame::Command(command))
}

/// The decision of a person who sees what this client shows.
fn answer(world: &Real, name: &str, option: &str) -> CommandBody {
    let state = world.clients[name].replica.state();
    let request = state.requests.last().unwrap();
    CommandBody::Decide(Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer: Answer::Option {
            option: OptionId::new(option).unwrap(),
        },
    })
}

fn dispatched(task: &Task) -> Option<&DispatchId> {
    match task {
        Task::Dispatch { dispatch, .. } => Some(dispatch),
        _ => None,
    }
}

fn dispatches(world: &Real) -> usize {
    world.effects.iter().filter_map(dispatched).count()
}

fn outcomes(world: &Real, name: &str) -> Vec<Outcome> {
    let results = world.clients[name].results();
    results
        .into_iter()
        .map(|result| result.outcome.clone())
        .collect()
}

fn rejected(reason: Reason) -> Outcome {
    Outcome::Rejected { reason }
}

#[test]
fn rig_ses_001_two_views_share_one_session_and_one_provider_start() {
    let disk = MemDisk::default();
    let mut world = open(&disk, 1, Limits::default());
    two_views(&mut world).unwrap();
    // Neither asking again nor another view starts a second one.
    start(&mut world).unwrap();
    world.admit("tablet").unwrap();
    world.connect("tablet").unwrap();
    world.pump().unwrap();
    world.assert_converged(&["terminal", "phone", "tablet"]);
    assert_eq!(
        world.effects,
        [Task::StartRun {
            run: 1,
            continues: false
        }]
    );
    let session = world.host.session().clone();
    for client in world.clients.values() {
        assert_eq!(*client.replica.session(), session);
        assert_eq!(client.replica.state().run.as_ref().unwrap().id, 1);
    }

    // The session outlives its host. The run does not.
    drop(world);
    let mut world = open(&disk, 2, Limits::default());
    assert_eq!(*world.host.session(), session);
    world.connect("phone").unwrap();
    world.pump().unwrap();
    let run = world.clients["phone"].replica.state().run.clone().unwrap();
    assert_eq!((run.id, run.status), (1, RunStatus::Ended));
    assert_eq!(run.reason, Some(RunEnd::Lost));
    assert_eq!(world.effects, []);
    start(&mut world).unwrap();
    world.pump().unwrap();
    assert_eq!(
        world.effects,
        [Task::StartRun {
            run: 2,
            continues: false
        }]
    );
}

#[test]
fn rig_ses_002_the_other_view_completes_what_a_detached_one_started() {
    let mut world = open(&MemDisk::default(), 1, Limits::default());
    asking(&mut world).unwrap();
    signal(&mut world, 1, output("working")).unwrap();
    world.pump().unwrap();
    world.disconnect("terminal").unwrap();
    let last = world.clients["terminal"]
        .events()
        .last()
        .unwrap()
        .cursor
        .sequence;
    let before = world.clients["terminal"].events().len();

    let allow = answer(&world, "phone", "yes");
    send(&mut world, "phone", "a1", allow).unwrap();
    world.pump().unwrap();
    assert_eq!(outcomes(&world, "phone"), [Outcome::Accepted]);
    let ended = Signal::ItemEnded {
        item: TOOL,
        outcome: ItemOutcome::Completed,
        stopped_by: None,
        text: None,
        exit_code: Some(0),
    };
    signal(&mut world, 1, output(" done")).unwrap();
    signal(&mut world, 1, ended).unwrap();
    let ended = Signal::TurnEnded {
        turn: TURN,
        outcome: TurnOutcome::Completed,
        detail: None,
    };
    signal(&mut world, 1, ended).unwrap();
    world.pump().unwrap();

    world.connect("terminal").unwrap();
    world.pump().unwrap();
    world.assert_converged(&["terminal", "phone"]);
    let state = world.clients["terminal"].replica.state();
    assert_eq!(state.turns[0].outcome, Some(TurnOutcome::Completed));
    let tool = state.items.iter().find(|item| item.kind == ItemKind::Tool);
    assert_eq!(tool.unwrap().text, "working done");
    assert_eq!(state.unsupported, []);
    // It got only what it had missed, each event once.
    let caught_up: Vec<u64> = world.clients["terminal"].events()[before..]
        .iter()
        .map(|event| event.cursor.sequence)
        .collect();
    let missed: Vec<u64> = (last + 1..=world.host.head()).collect();
    assert_eq!(caught_up, missed);
    // The provider heard nothing of the detaching.
    let calls: Vec<_> = world
        .effects
        .iter()
        .filter_map(|task| match task {
            Task::Dispatch { call, .. } => Some(call),
            _ => None,
        })
        .collect();
    assert!(
        matches!(
            calls[..],
            [Call::Submit { .. }, Call::Answer { request, .. }]
                if *request == FIRST
        ),
        "{calls:?}"
    );
    assert_eq!(world.effects.len(), 3, "and one start");
}

/// Whoever comes first, in one batch and in two.
#[test]
fn rig_cmd_002_two_clients_cannot_decide_the_same_request_twice() {
    for order in [["phone", "terminal"], ["terminal", "phone"]] {
        for together in [false, true] {
            let mut world = open(&MemDisk::default(), 1, Limits::default());
            asking(&mut world).unwrap();
            let before = dispatches(&world);
            let bodies = order.map(|name| {
                let option = if name == "phone" { "yes" } else { "no" };
                (name, option, answer(&world, name, option))
            });
            for (name, option, body) in bodies {
                send(&mut world, name, option, body).unwrap();
                if !together {
                    world.pump().unwrap();
                }
            }
            world.pump().unwrap();
            let [first, second] = order;
            let last = |name| outcomes(&world, name).pop().unwrap();
            assert_eq!(last(first), Outcome::Accepted);
            assert_eq!(last(second), rejected(Reason::AlreadyDecided));
            assert_eq!(dispatches(&world), before + 1);
            world.assert_converged(&order);
            let request = &world.clients[first].replica.state().requests[0];
            assert_eq!(request.decision.as_ref().unwrap().by, actor(first));
        }
    }
}

/// A provider can ask again under the same name in the same words, for example for a
/// second call of the same tool. The answer on its way was for the first.
/// RIG-AUTH-003.
#[test]
fn an_answer_does_not_reach_a_later_request_that_looks_the_same() {
    for withdrawn in [false, true] {
        let mut world = open(&MemDisk::default(), 1, Limits::default());
        asking(&mut world).unwrap();
        let before = dispatches(&world);
        let allow = answer(&world, "phone", "yes");
        if withdrawn {
            let closed = Signal::RequestClosed {
                request: ASKED,
                after_answer: false,
            };
            signal(&mut world, 1, closed).unwrap();
        }
        let again = Signal::RequestOpened {
            request: Asked {
                name: ASKED,
                version: 2,
            },
            turn: Some(TURN),
            item: Some(TOOL),
            ask: ask(Some(Access::NoMarker)),
        };
        signal(&mut world, 1, again).unwrap();
        send(&mut world, "phone", "a1", allow).unwrap();
        world.pump().unwrap();
        let reason = match withdrawn {
            false => Reason::StaleRevision,
            true => Reason::Withdrawn,
        };
        assert_eq!(outcomes(&world, "phone"), [rejected(reason)]);
        assert_eq!(dispatches(&world), before);
        // Whoever has seen the new one can answer it.
        let allow = answer(&world, "phone", "yes");
        send(&mut world, "phone", "a2", allow).unwrap();
        world.pump().unwrap();
        assert_eq!(outcomes(&world, "phone").pop(), Some(Outcome::Accepted));
        assert!(matches!(
            world.effects.last(),
            Some(Task::Dispatch {
                call: Call::Answer { request, .. },
                ..
            }) if request.version == 2
        ));
    }
}

/// RIG-CMD-001, RIG-CMD-005.
#[test]
fn a_retry_gets_the_recorded_answer_and_dispatches_nothing() {
    for limits in [Limits::default(), small()] {
        let disk = MemDisk::default();
        let mut world = open(&disk, 1, limits);
        asking(&mut world).unwrap();
        let commands = [("phone", "yes"), ("terminal", "no")].map(|(name, option)| {
            let body = answer(&world, name, option);
            (
                name,
                ClientFrame::Command(world.command(name, option, body)),
            )
        });
        for (name, command) in &commands {
            world.send(name, command).unwrap();
        }
        world.pump().unwrap();
        for text in ["a", "b", "c", "d", "e"] {
            signal(&mut world, 1, output(text)).unwrap();
            world.pump().unwrap();
        }
        let first = commands.each_ref().map(|(name, _)| {
            let results = world.clients[name].results();
            (*results.last().unwrap()).clone()
        });
        let done = dispatches(&world);
        for (name, command) in &commands {
            world.send(name, command).unwrap();
        }
        world.pump().unwrap();
        assert_eq!(dispatches(&world), done);
        drop(world);

        let mut world = open(&disk, 2, limits);
        for ((name, command), first) in commands.iter().zip(&first) {
            world.connect(name).unwrap();
            world.send(name, command).unwrap();
            world.pump().unwrap();
            assert_eq!(world.clients[name].results(), [first]);
        }
        assert_eq!(world.effects, []);
    }
}

/// What a host that crashed had given out.
#[derive(Default)]
struct Past {
    clients: BTreeMap<&'static str, Client>,
    commands: Vec<(&'static str, Command)>,
    tasks: Vec<Task>,
}

fn scenario(disk: &MemDisk, limits: Limits) -> (Past, Result<(), HostError>) {
    let mut world: Real = match World::open_with(disk.clone(), 1, limits) {
        Ok(world) => world,
        Err(error) => return (Past::default(), Err(error)),
    };
    let result = (|| {
        asking(&mut world)?;
        let bodies =
            [("phone", "yes"), ("terminal", "no")].map(|(n, o)| (n, o, answer(&world, n, o)));
        for (name, option, body) in bodies {
            send(&mut world, name, option, body)?;
        }
        world.pump()?;
        let turn = world.clients["terminal"].replica.state().turns[0]
            .id
            .clone();
        let interrupt = CommandBody::Interrupt(Interrupt { turn });
        send(&mut world, "terminal", "stop", interrupt)?;
        world.pump()?;
        world.input(Input::Revoke {
            actor: actor("phone"),
        })?;
        world.pump()
    })();
    let past = Past {
        clients: world.clients,
        commands: world.commands,
        tasks: world.effects,
    };
    (past, result)
}

fn answer_to<'a>(client: &'a Client, id: &CommandId) -> Option<&'a CommandResult> {
    let mut results = client.results().into_iter().rev();
    results.find(|result| result.command == *id)
}

/// What the recovered hosts were compared with, to show that nothing was skipped.
#[derive(Default)]
struct Compared {
    /// Events that a client had, with the same ones in the log.
    logged: usize,
    /// Clients that came back and got the events that they had missed.
    replayed: usize,
    dispatched: usize,
    /// The answers that a client had, with the same ones in the log.
    recorded: BTreeMap<String, usize>,
    /// The commands that were answered again.
    answers: BTreeMap<String, usize>,
}

/// Starts a host on what a crash left, and compares it with what was given out.
fn check_recovery(disk: MemDisk, past: &Past, compacts: bool, context: &str, seen: &mut Compared) {
    // Read before the new host writes anything.
    let log = stored_events(&mut disk.fork()).unwrap();
    for event in past.clients.values().flat_map(Client::events) {
        let sequence = event.cursor.sequence;
        if let Some(stored) = log.iter().find(|e| e.cursor.sequence == sequence) {
            assert_eq!(stored, event, "{context}: an event changed");
            seen.logged += 1;
        } else {
            let first = log.first().map(|event| event.cursor.sequence);
            let in_snapshot = compacts && first.is_none_or(|first| sequence < first);
            assert!(in_snapshot, "{context}: event {sequence} is gone");
        }
    }

    let mut world: Real = World::open_with(disk, 2, Limits::default())
        .unwrap_or_else(|error| panic!("{context}: {error}"));
    world.admit("checker").unwrap();
    world.connect("checker").unwrap();
    world.pump().unwrap();
    assert_eq!(world.effects, [], "{context}");
    let state = world.clients["checker"].replica.state().clone();
    assert_eq!(state.unsupported, [], "{context}");
    for id in past.tasks.iter().filter_map(dispatched) {
        let on_items = state.items.iter().filter_map(|item| item.dispatch.as_ref());
        let decisions = state.requests.iter().filter_map(|r| r.decision.as_ref());
        let interrupts = state.turns.iter().flat_map(|turn| &turn.interrupts);
        let mut known = on_items
            .chain(decisions.filter_map(|d| d.dispatch.as_ref()))
            .chain(interrupts.filter_map(|i| i.dispatch.as_ref()));
        let status = known.find(|known| known.id == *id).map(|d| d.status);
        let settled = [DispatchStatus::Unresolved, DispatchStatus::Acknowledged];
        assert!(
            status.is_some_and(|status| settled.contains(&status)),
            "{context}: {status:?}"
        );
        seen.dispatched += 1;
    }

    // Every answer is on record where it says, also that of a client that may not
    // come back.
    let head = world.clients["checker"].replica.cursor().unwrap().sequence;
    for result in past.clients.values().flat_map(Client::results) {
        let id = &result.command;
        let place = result.sequence.expect("no command here is refused");
        assert!(place < head, "{context}: the answer to {id} is gone");
        if let Some(event) = log.iter().find(|e| e.cursor.sequence == place) {
            let Ok(EventBody::CommandRecorded(recorded)) = event.decode() else {
                panic!("{context}: {event:?} does not record {id}");
            };
            assert_eq!(recorded.command, *id, "{context}");
            assert_eq!(recorded.outcome, result.outcome, "{context}");
            *seen.recorded.entry(id.to_string()).or_default() += 1;
        }
        let mut decisions = state.requests.iter().filter_map(|r| r.decision.as_ref());
        let decided = decisions.any(|decision| decision.command == *id);
        let has_effect = decided
            || state.items.iter().any(|i| i.command.as_ref() == Some(id))
            || (state.turns.iter()).any(|t| t.interrupts.iter().any(|i| i.command == *id));
        let accepted = result.outcome == Outcome::Accepted;
        assert_eq!(has_effect, accepted, "{context}: the effect of {id}");
    }

    // The same clients come back, each from where it was.
    let mut back = vec!["checker"];
    for (&name, client) in &past.clients {
        let known = state.actors.iter().find(|known| known.id == client.actor);
        let Some(known) = known else {
            assert_eq!(client.frames, [], "{context}: {name} is gone");
            continue;
        };
        if known.revoked {
            continue;
        }
        let mut client = client.clone();
        client.replica.disconnected();
        let (had, shown) = (client.frames.len(), client.replica.cursor().is_some());
        world.clients.insert(name, client);
        world.connect(name).unwrap();
        world.pump().unwrap();
        back.push(name);
        let new = &world.clients[name].frames[had..];
        let snapshot = new.iter().any(|f| matches!(f, HostFrame::Snapshot(_)));
        let events = new.iter().any(|f| matches!(f, HostFrame::Event(_)));
        if shown && !snapshot && events {
            seen.replayed += 1;
        }
    }
    // Continued from the old events, it is the same as read from the disk.
    world.assert_converged(&back);

    // Every command is sent again as it was. What was answered gets the same answer,
    // and the provider is told nothing twice.
    for (name, command) in &past.commands {
        if !back.contains(name) {
            continue;
        }
        let had = world.clients[name].results().len();
        let again = ClientFrame::Command(command.clone());
        world.send(name, &again).unwrap();
        world.pump().unwrap();
        let client = &world.clients[name];
        let id = &command.id;
        assert_eq!(client.results().len(), had + 1, "{context}: {id}");
        if let Some(first) = answer_to(&past.clients[name], id) {
            assert_eq!(answer_to(client, id), Some(first), "{context}");
            *seen.answers.entry(id.to_string()).or_default() += 1;
        }
    }
    assert_eq!(world.effects, [], "{context}");
    world.assert_converged(&back);
}

/// Kill the host at every storage operation, with and without power loss, once with
/// the whole log on disk and once with a snapshot after every few records. What a
/// client saw or the provider was told must still be on record, and nothing is told
/// to the provider again.
/// RIG-EVT-004, RIG-CMD-004, RIG-REC-003.
#[test]
fn everything_published_or_dispatched_survives_every_crash() {
    for compacts in [false, true] {
        let limits = Limits {
            history: 100,
            records_per_snapshot: if compacts { 4 } else { u64::MAX },
            ..Limits::default()
        };
        let whole = MemDisk::default();
        let (all, result) = scenario(&whole, limits);
        result.unwrap();
        // The message, one of two decisions, and the interrupt.
        assert_eq!(all.tasks.iter().filter_map(dispatched).count(), 3);
        assert_eq!(all.commands.len(), 4);
        let mut seen = Compared::default();
        for op in 0..whole.ops() {
            let disk = MemDisk::default();
            disk.crash_at(op, 100);
            let (past, result) = scenario(&disk, limits);
            result.unwrap_err();
            let lost = |seed: u64| disk.after_power_loss(&mut Rng(seed << 32 | op as u64));
            let survivors = std::iter::once(disk.after_kill()).chain((0..12).map(lost));
            for (case, disk) in survivors.enumerate() {
                let context = format!("compacts: {compacts}, crash at {op}, case {case}");
                check_recovery(disk, &past, compacts, &context, &mut seen);
            }
        }
        assert!(seen.logged > 0 && seen.replayed > 0 && seen.dispatched > 0);
        for answers in [&seen.recorded, &seen.answers] {
            let commands: Vec<_> = answers.keys().map(String::as_str).collect();
            assert_eq!(commands, ["m1", "no", "stop", "yes"]);
        }
    }
}

/// The end of the log is removed, after each of its records in turn. What is gone
/// had an approval that was dispatched, and access for another device.
/// RIG-EVT-005, RIG-AUTH-002.
#[test]
fn removed_records_are_noticed_and_nothing_from_before_takes_effect() {
    const LOG: &str = "log-00000000000000000001";
    let disk = MemDisk::default();
    let mut first = open(&disk, 1, Limits::default());
    asking(&mut first).unwrap();
    let unsent = first.command("phone", "m2", submit("and this"));
    let allow = answer(&first, "phone", "yes");
    send(&mut first, "phone", "a1", allow).unwrap();
    first.pump().unwrap();
    assert_eq!(outcomes(&first, "phone"), [Outcome::Accepted]);
    assert_eq!(dispatches(&first), 2);
    first.admit("tablet").unwrap();
    first.connect("tablet").unwrap();
    first.pump().unwrap();
    let mut old = first.commands.clone();
    old.push(("phone", unsent));
    let clients = first.clients.clone();
    let incarnation = clients["phone"]
        .replica
        .cursor()
        .unwrap()
        .incarnation
        .clone();
    drop(first);

    let records = zrig_store::read(&mut disk.fork()).unwrap().records.len();
    let whole = disk.files();
    let &(_, whole) = whole.iter().find(|(name, _)| name == LOG).unwrap();
    // The last one is only cut where a record ends, so that nothing is damaged.
    let ends: Vec<usize> = (1..whole)
        .filter(|&len| {
            let cut = disk.fork();
            cut.corrupt(LOG, |content| content.truncate(len));
            cut.delete("mark");
            let read = zrig_store::read(&mut cut.fork());
            read.is_ok_and(|read| read.status == Status::Clean && !read.records.is_empty())
        })
        .collect();
    assert_eq!(ends.len(), records - 1);

    for len in ends {
        let disk = disk.fork();
        disk.corrupt(LOG, |content| content.truncate(len));
        let kept = on_disk(&disk).len() as u64;
        let mut world = open(&disk, 2, Limits::default());
        let events = on_disk(&disk);
        let lost = &events[kept as usize];
        assert_eq!(lost.kind, "history.lost", "{len}");
        assert_ne!(lost.cursor.incarnation, incarnation, "{len}");

        // Nobody has access any more, whether it was given before or after the cut.
        for (&name, client) in &clients {
            let mut client = client.clone();
            client.replica.disconnected();
            world.clients.insert(name, client);
            world.connect(name).unwrap();
            world.pump().unwrap();
            let reason = CloseReason::Unauthorized;
            let last = world.clients[name].frames.last();
            assert_eq!(last, Some(&HostFrame::Closed(Closed { reason })), "{len}");
        }
        // Those who get it again are told to start over, and show what is left.
        for name in ["terminal", "phone"] {
            let mut client = clients[name].clone();
            client.replica.disconnected();
            let had = client.frames.len();
            world.clients.insert(name, client);
            world.admit(name).unwrap();
            world.connect(name).unwrap();
            world.pump().unwrap();
            let new = &world.clients[name].frames[had..];
            let next = new.iter().find_map(|frame| match frame {
                HostFrame::Attached(attached) => Some(attached.next),
                _ => None,
            });
            assert_eq!(next, Some(Next::Diverged), "{len}: {name}");
            assert!(
                new.iter()
                    .any(|frame| matches!(frame, HostFrame::Snapshot(_)))
            );
        }
        world.assert_converged(&["terminal", "phone"]);
        // Every command from before is refused, also with a provider to take it.
        start(&mut world).unwrap();
        let run = world.clients["phone"].replica.state().run.as_ref();
        let run = run.map_or(1, |run| run.id + 1);
        signal(&mut world, run, ready()).unwrap();
        world.pump().unwrap();
        for (name, command) in &old {
            let again = ClientFrame::Command(command.clone());
            world.send(name, &again).unwrap();
            world.pump().unwrap();
            let result = answer_to(&world.clients[name], &command.id).unwrap();
            let reason = Reason::WrongIncarnation;
            assert_eq!(result.outcome, Outcome::Refused { reason }, "{len}");
        }
        assert_eq!(dispatches(&world), 0, "{len}");
        // A new one works, so it was not the session that refused them.
        send(&mut world, "phone", "m3", submit("again")).unwrap();
        world.pump().unwrap();
        let last = outcomes(&world, "phone").pop();
        assert_eq!(last, Some(Outcome::Accepted), "{len}");
        assert_eq!(dispatches(&world), 1, "{len}");
        world.assert_converged(&["terminal", "phone"]);
    }
}

/// An older copy of the log is put back, and the same run number comes again. The
/// phone sends the command that it made for the lost turn without attaching, so
/// the host cannot know that its history is gone.
/// RIG-EVT-005, RIG-REC-003.
#[test]
fn an_interrupt_from_a_lost_run_does_not_stop_another_turn() {
    let disk = MemDisk::default();
    let mut first = open(&disk, 1, Limits::default());
    for name in ["terminal", "phone"] {
        first.admit(name).unwrap();
        first.connect(name).unwrap();
    }
    first.pump().unwrap();
    let copy = disk.fork();
    let work = |world: &mut Real| {
        start(world).unwrap();
        signal(world, 1, ready()).unwrap();
        signal(world, 1, Signal::TurnStarted { turn: TURN }).unwrap();
        world.pump().unwrap();
    };
    let interrupt = |world: &Real| {
        let turn = world.clients["phone"].replica.state().turns[0].id.clone();
        world.command("phone", "stop", CommandBody::Interrupt(Interrupt { turn }))
    };
    work(&mut first);
    let old = interrupt(&first);

    let mut world = open(&copy, 2, Limits::default());
    world.connect("phone").unwrap();
    work(&mut world);
    let conn = ConnId(1000);
    let hello = ClientFrame::Hello(Hello {
        schemas: vec![SCHEMA],
        client: "test".into(),
    });
    let phone = actor("phone");
    world
        .input(Input::Connected { conn, actor: phone })
        .unwrap();
    for frame in [hello, ClientFrame::Command(old.clone())] {
        let body = serde_json::to_vec(&frame).unwrap();
        world.input(Input::Frame { conn, body }).unwrap();
    }
    world.host.commit().unwrap();
    let frames = std::iter::from_fn(|| world.host.next_frame(conn));
    let frames: Vec<HostFrame> = frames
        .map(|body| serde_json::from_slice(&body).unwrap())
        .collect();
    let [HostFrame::Welcome(_), HostFrame::Result(result)] = &frames[..] else {
        panic!("{frames:?}");
    };
    assert_eq!(result.outcome, rejected(Reason::UnknownTurn));
    world.pump().unwrap();
    assert_eq!(dispatches(&world), 0);

    // The same for the turn that it does show.
    let mut new = interrupt(&world);
    assert_eq!(
        (&new.fence, &new.incarnation),
        (&old.fence, &old.incarnation)
    );
    assert_ne!(new.body, old.body);
    new.id = CommandId::new("stop-2").unwrap();
    world.send("phone", &ClientFrame::Command(new)).unwrap();
    world.pump().unwrap();
    assert_eq!(outcomes(&world, "phone"), [Outcome::Accepted]);
    assert_eq!(dispatches(&world), 1);
}

/// The host refuses these before it asks the session logic, which would give the
/// same reason.
/// RIG-CMD-001.
#[test]
fn the_host_and_the_session_logic_refuse_for_the_same_reason() {
    let disk = MemDisk::default();
    let mut world = open(&disk, 1, Limits::default());
    two_views(&mut world).unwrap();
    let mut session = Session::new();
    for event in stored_events(&mut disk.clone()).unwrap() {
        session.apply(&event);
    }
    type Change = fn(&mut Command);
    let schema: Change = |command| command.schema += 1;
    let kind: Change = |command| command.body = CommandBody::Other("later".into());
    let place: Change = |command| command.session = SessionId::new("another").unwrap();
    let history: Change = |command| command.incarnation = IncarnationId::new("gone").unwrap();
    let fence: Change = |command| command.fence = EventId::new("gone").unwrap();
    let changes = [
        (schema, Reason::Malformed),
        (kind, Reason::UnknownCommand),
        (place, Reason::WrongSession),
        (history, Reason::WrongIncarnation),
        (fence, Reason::Fenced),
    ];
    // Every combination. The first reason in the order counts.
    for chosen in 1_u32..1 << changes.len() {
        let mut command = world.command("phone", "c1", submit("go"));
        for (index, (change, _)) in changes.iter().enumerate() {
            if chosen & 1 << index != 0 {
                change(&mut command);
            }
        }
        let reason = changes[chosen.trailing_zeros() as usize].1.clone();
        let refused = Outcome::Refused { reason };
        let input = zrig_core::Input::Command {
            actor: actor("phone"),
            command: command.clone(),
            digest: "d".into(),
        };
        let step = session.decide(input, &mut || unreachable!());
        assert_eq!(step.reply.unwrap().outcome, refused, "{chosen:b}");
        world.send("phone", &ClientFrame::Command(command)).unwrap();
        world.pump().unwrap();
        assert_eq!(outcomes(&world, "phone").pop(), Some(refused), "{chosen:b}");
    }
}

/// An adapter leaves `access` out when it cannot tell whether an operation stays
/// in the sandbox. For some providers that is every command.
/// RIG-AUTH-003.
#[test]
fn an_approval_with_unknown_access_is_declined_and_nobody_can_allow_it() {
    let later = Access::Other("a_later_value".into());
    for access in [None, Some(Access::Expands), Some(later)] {
        let disk = MemDisk::default();
        let mut world = open(&disk, 1, Limits::default());
        two_views(&mut world).unwrap();
        signal(&mut world, 1, Signal::TurnStarted { turn: TURN }).unwrap();
        signal(&mut world, 1, asks(access.clone())).unwrap();
        world.pump().unwrap();
        let (run, request) = (1, FIRST);
        let option = OptionId::new("no").unwrap();
        // The withdrawal is for an adapter that does not take the denial.
        let told = [
            Task::Decline {
                run,
                request,
                option,
            },
            Task::Withdraw { run, request },
        ];
        assert!(world.effects.ends_with(&told), "{access:?}");
        let done = world.effects.len();
        for name in ["phone", "terminal"] {
            let allow = answer(&world, name, "yes");
            send(&mut world, name, name, allow).unwrap();
            world.pump().unwrap();
            assert_eq!(outcomes(&world, name), [rejected(Reason::Withdrawn)]);
        }
        assert_eq!(world.effects.len(), done, "nothing reaches the provider");

        // Nobody could allow it either, should the host not have closed it. With a value from
        // a newer host, a person could still say no.
        let mut state = State::default();
        for event in on_disk(&disk) {
            zrig_core::apply(&mut state, &event);
            if event.kind == "request.opened" {
                break;
            }
        }
        let request = &state.requests[0];
        assert_eq!(request.status, RequestStatus::Pending);
        let answered = zrig_core::check_decide(&state, &actor("phone"), &request.id, 1);
        let is_new = matches!(access, Some(Access::Other(_)));
        let expected = if is_new {
            Ok(())
        } else {
            Err(Reason::ExpandsAccess)
        };
        assert_eq!(answered, expected, "{access:?}");
        let offered = zrig_core::offered(&request.ask);
        assert!(offered.iter().all(|o| o.id.as_str() == "no"), "{access:?}");
    }
}

/// In one batch: the revocation comes first, then the decision that was on its
/// way.
/// RIG-AUTH-002.
#[test]
fn a_revoked_device_decides_nothing() {
    let mut world = open(&MemDisk::default(), 1, Limits::default());
    asking(&mut world).unwrap();
    let before = dispatches(&world);
    let allow = answer(&world, "phone", "yes");
    let phone = actor("phone");
    world.input(Input::Revoke { actor: phone }).unwrap();
    send(&mut world, "phone", "a1", allow).unwrap();
    world.pump().unwrap();
    let reason = CloseReason::Revoked;
    let last = world.clients["phone"].frames.last();
    assert_eq!(last, Some(&HostFrame::Closed(Closed { reason })));
    assert_eq!(outcomes(&world, "phone"), []);
    assert_eq!(dispatches(&world), before);
    // The other one still can.
    let allow = answer(&world, "terminal", "yes");
    send(&mut world, "terminal", "a2", allow).unwrap();
    world.pump().unwrap();
    assert_eq!(outcomes(&world, "terminal").pop(), Some(Outcome::Accepted));
}

/// RIG-EVT-005.
#[test]
fn after_a_loss_the_session_goes_on_without_its_devices() {
    let disk = MemDisk::default();
    let mut world = open(&disk, 1, Limits::default());
    world
        .input(Input::Admit {
            actor: actor("tablet"),
            label: "tablet".into(),
            can: vec![CommandKind::Decide],
            key: Some(Key(Bytes32([3; 32]))),
        })
        .unwrap();
    asking(&mut world).unwrap();
    let phone = &world.clients["phone"];
    let old = made_from(&phone.replica, &phone.actor, "c1", submit("old"));
    signal(&mut world, 1, output("lost")).unwrap();
    world.pump().unwrap();
    drop(world);
    disk.corrupt("log-00000000000000000001", |content| {
        *content.last_mut().unwrap() ^= 1
    });

    let mut world = open(&disk, 2, Limits::default());
    for name in ["tablet", "phone"] {
        world.connect(name).unwrap();
        world.pump().unwrap();
        let reason = CloseReason::Unauthorized;
        let last = world.clients[name].frames.last();
        assert_eq!(last, Some(&HostFrame::Closed(Closed { reason })), "{name}");
    }
    world.clients.clear();
    for name in ["terminal", "phone"] {
        world.admit(name).unwrap();
        world.connect(name).unwrap();
    }
    start(&mut world).unwrap();
    signal(&mut world, 2, ready()).unwrap();
    world.send("phone", &ClientFrame::Command(old)).unwrap();
    world.pump().unwrap();
    let reason = Reason::WrongIncarnation;
    assert_eq!(outcomes(&world, "phone"), [Outcome::Refused { reason }]);
    send(&mut world, "terminal", "m2", submit("go on")).unwrap();
    world.pump().unwrap();
    assert_eq!(outcomes(&world, "terminal"), [Outcome::Accepted]);
    world.assert_converged(&["terminal", "phone"]);
    let state = world.clients["phone"].replica.state();
    assert_eq!(state.unsupported, []);
    assert_eq!(state.requests[0].status, RequestStatus::Withdrawn);
}

/// A log with an event that this version cannot use takes no other events. That
/// some were lost, and with them maybe a revocation, still has to be recorded.
/// RIG-EVT-005.
#[test]
fn a_loss_is_recorded_even_if_the_log_cannot_be_used() {
    let disk = MemDisk::default();
    let mut writer = World::<_, StandIn>::open_with(disk.clone(), 1, Limits::default()).unwrap();
    writer.admit("phone").unwrap();
    // No run is live, so nothing can ask. The real session logic would not write it.
    let asks = support::stand_in::approval_with(None);
    writer.input(Input::Provider(asks)).unwrap();
    writer.host.commit().unwrap();
    writer.admit("tablet").unwrap();
    writer.host.commit().unwrap();
    drop(writer);

    // Without a loss, the devices keep their access and nothing is written.
    let mut whole = open(&disk.fork(), 2, Limits::default());
    whole.connect("phone").unwrap();
    whole.pump().unwrap();
    let phone = &whole.clients["phone"];
    let state = phone.replica.state();
    assert!(state.unsupported.iter().any(|event| !event.skippable));
    assert!(state.actors.iter().any(|known| known.id == actor("phone")));

    disk.corrupt("log-00000000000000000001", |content| {
        *content.last_mut().unwrap() ^= 1
    });
    let world = open(&disk, 2, Limits::default());
    let events = stored_events(&mut disk.clone()).unwrap();
    let new: Vec<_> = events
        .iter()
        .filter(|event| event.cursor.incarnation == events.last().unwrap().cursor.incarnation)
        .map(|event| event.kind.as_str())
        .collect();
    assert_eq!(new, ["history.lost"]);
    drop(world);
    // Also at the start after that one.
    let mut world = open(&disk, 3, Limits::default());
    for name in ["phone", "terminal"] {
        world.admit(name).unwrap();
        world.connect(name).unwrap();
        world.pump().unwrap();
        let reason = CloseReason::Unauthorized;
        let last = world.clients[name].frames.last();
        assert_eq!(last, Some(&HostFrame::Closed(Closed { reason })), "{name}");
    }
}

/// The reader refuses it, before anything looks at the session.
/// RIG-CMD-001.
#[test]
fn a_blank_message_is_malformed_whatever_else_is_wrong() {
    let mut world = open(&MemDisk::default(), 1, Limits::default());
    two_views(&mut world).unwrap();
    for text in ["", " \n\t"] {
        for elsewhere in [false, true] {
            let mut command = world.command("phone", "c1", submit(text));
            if elsewhere {
                command.session = SessionId::new("another").unwrap();
                command.incarnation = IncarnationId::new("gone").unwrap();
            }
            let head = world.host.head();
            world.send("phone", &ClientFrame::Command(command)).unwrap();
            world.pump().unwrap();
            let reason = Reason::Malformed;
            assert_eq!(
                outcomes(&world, "phone").pop(),
                Some(Outcome::Refused { reason })
            );
            assert_eq!(world.host.head(), head, "nothing is written");
        }
    }
    assert_eq!(dispatches(&world), 0);
}

/// Everything that a disk holds of a session, in order.
fn on_disk(disk: &MemDisk) -> Vec<Event> {
    stored_events(&mut disk.clone()).unwrap()
}

/// The two sessions run at the same time, and their events are written in turn. One of
/// them also restarts in between.
#[test]
fn rig_evt_001_two_sessions_written_in_turn_have_their_own_cursors() {
    let disks = [MemDisk::default(), MemDisk::default()];
    let mut worlds: Vec<Real> = (1..)
        .zip(&disks)
        .map(|(seed, disk)| open(disk, seed, Limits::default()))
        .collect();
    for world in &mut worlds {
        asking(world).unwrap();
    }
    // The second says three things whenever the first says one.
    for n in 0..20 {
        for (world, times) in worlds.iter_mut().zip([1, 3]) {
            for _ in 0..times {
                signal(world, 1, output(&format!("{n} "))).unwrap();
                world.pump().unwrap();
            }
        }
        if n == 10 {
            let before = worlds[1].host.head();
            worlds[0] = open(&disks[0], 3, Limits::default());
            start(&mut worlds[0]).unwrap();
            signal(&mut worlds[0], 2, ready()).unwrap();
            signal(&mut worlds[0], 2, Signal::TurnStarted { turn: TURN }).unwrap();
            signal(&mut worlds[0], 2, tool()).unwrap();
            worlds[0].connect("phone").unwrap();
            worlds[0].pump().unwrap();
            assert_eq!(worlds[1].host.head(), before);
        }
    }

    let logs: Vec<Vec<Event>> = disks.iter().map(on_disk).collect();
    assert!(logs[0].len() + 20 < logs[1].len(), "they differ in length");
    for (log, world) in logs.iter().zip(&worlds) {
        for (event, sequence) in log.iter().zip(1..) {
            assert_eq!(event.schema, SCHEMA);
            assert_eq!(event.session, *world.host.session());
            assert_eq!(event.cursor.sequence, sequence);
        }
        assert_eq!(log.len() as u64, world.host.head());
        // The phone got them in the same order, from the first to the last.
        let phone = &world.clients["phone"];
        let last = phone.events().last().unwrap().cursor.clone();
        assert_eq!(last, log.last().unwrap().cursor);
        for pair in phone.events().windows(2) {
            assert_eq!(pair[0].cursor.sequence + 1, pair[1].cursor.sequence);
        }
    }
    assert_ne!(logs[0][0].session, logs[1][0].session);
    let ids: std::collections::BTreeSet<&EventId> =
        logs.iter().flatten().map(|event| &event.id).collect();
    assert_eq!(
        ids.len(),
        logs[0].len() + logs[1].len(),
        "an ID is used once"
    );
}

/// What is staged is not waiting for anybody yet, and does not change what is.
/// RIG-EVT-006.
#[test]
fn what_waits_for_a_client_does_not_depend_on_what_is_staged() {
    let mut world = open(&MemDisk::default(), 1, Limits::default());
    asking(&mut world).unwrap();
    let conn = world.clients["phone"].conn;
    world.clients.get_mut("phone").unwrap().stalled = true;
    signal(&mut world, 1, output("one")).unwrap();
    signal(&mut world, 1, output("two")).unwrap();
    world.pump().unwrap();
    let before = world.host.waiting(conn);
    assert_eq!(before.events, 2);
    // More than all that came before.
    for _ in 0..50 {
        signal(&mut world, 1, output("staged")).unwrap();
        assert_eq!(world.host.waiting(conn), before);
    }
    world.pump().unwrap();
    assert_eq!(world.host.waiting(conn).events, 52);
}

/// The limit is a number of events or a number of bytes, whichever is reached first.
#[test]
fn rig_evt_006_a_client_that_stopped_reading_stays_in_its_limit_and_converges_later() {
    let by_number = Limits {
        history: 8,
        ..Limits::default()
    };
    let by_size = Limits {
        history_bytes: 4_000,
        ..Limits::default()
    };
    for limits in [by_number, by_size] {
        let mut world = open(&MemDisk::default(), 1, limits);
        asking(&mut world).unwrap();
        world.clients.get_mut("phone").unwrap().stalled = true;
        let conn = world.clients["phone"].conn;
        let (mut events, mut bytes, mut streamed) = (0, 0, 0);
        for n in 1..=100 {
            let before = world.host.head();
            signal(&mut world, 1, output("x")).unwrap();
            // The other view can still act.
            if n == 50 {
                let allow = answer(&world, "terminal", "yes");
                send(&mut world, "terminal", "a1", allow).unwrap();
            }
            world.pump().unwrap();
            streamed += world.host.head() - before;
            let waiting = world.host.waiting(conn);
            assert!(waiting.events <= limits.history, "{waiting:?}");
            assert!(waiting.bytes <= limits.history_bytes, "{waiting:?}");
            events = events.max(waiting.events);
            bytes = bytes.max(waiting.bytes);
            // It has all of it while the phone is still stopped.
            let state = world.clients["terminal"].replica.state();
            let tool = state.items.iter().find(|item| item.kind == ItemKind::Tool);
            assert_eq!(tool.unwrap().text.len(), n);
        }
        assert_eq!(
            outcomes(&world, "terminal").last(),
            Some(&Outcome::Accepted)
        );
        // The phone did get near the limit, and far more than that was streamed.
        assert!(events >= 8, "{events}");
        assert!(events == limits.history || bytes * 2 > limits.history_bytes);
        assert!(streamed > 5 * events as u64, "{streamed} of {events}");
        assert_eq!(world.host.waiting(conn).events, 0, "a snapshot is next");

        let phone = world.clients.get_mut("phone").unwrap();
        phone.stalled = false;
        let before = phone.frames.len();
        world.pump().unwrap();
        world.assert_converged(&["terminal", "phone"]);
        let received = &world.clients["phone"].frames[before..];
        assert!(matches!(received, [HostFrame::Snapshot(_)]), "{received:?}");
        // From here on, it gets the events again.
        signal(&mut world, 1, output("y")).unwrap();
        world.pump().unwrap();
        world.assert_converged(&["terminal", "phone"]);
        let last = world.clients["phone"].frames.last();
        assert!(matches!(last, Some(HostFrame::Event(_))), "{last:?}");
    }
}

/// With the limits that a normal host has. The phone stops reading until it has missed
/// more than one of them.
fn reach_a_default_limit(by_size: bool) {
    let limits = Limits::default();
    assert_eq!((limits.history, limits.history_bytes), (10_000, 32 << 20));
    let chunk = "x".repeat(64 * 1024);
    let mut world = open(&MemDisk::default(), 1, limits);
    asking(&mut world).unwrap();
    world.clients.get_mut("phone").unwrap().stalled = true;
    let conn = world.clients["phone"].conn;
    let (mut events, mut bytes, mut streamed) = (0, 0, 0);
    let mut behind = false;
    let mut n = 0;
    while !behind {
        n += 1;
        let before = world.host.head();
        if by_size {
            // The end replaces the text, so the events grow and the session doesn't.
            let item = Name(1_000 + n);
            let started = Signal::ItemStarted {
                item,
                turn: Some(TURN),
                kind: ItemKind::Tool,
                text: String::new(),
                operation: None,
            };
            let text = chunk.clone();
            let ended = Signal::ItemEnded {
                item,
                outcome: ItemOutcome::Completed,
                stopped_by: None,
                text: Some("done".into()),
                exit_code: None,
            };
            for next in [started, Signal::ItemOutput { item, text }, ended] {
                signal(&mut world, 1, next).unwrap();
            }
        } else {
            signal(&mut world, 1, output("x")).unwrap();
        }
        if n == 50 {
            let allow = answer(&world, "terminal", "yes");
            send(&mut world, "terminal", "a1", allow).unwrap();
        }
        world.pump().unwrap();
        streamed += world.host.head() - before;
        // Counting takes long, so far from the limits it is done now and then. A step
        // adds at most 3 events and little more than one chunk.
        let near = events + 400 > limits.history || bytes + (2 << 20) > limits.history_bytes;
        if near || n % 10 == 0 {
            let waiting = world.host.waiting(conn);
            assert!(waiting.events <= limits.history, "{waiting:?}");
            assert!(waiting.bytes <= limits.history_bytes, "{waiting:?}");
            events = events.max(waiting.events);
            bytes = bytes.max(waiting.bytes);
            behind = waiting.events == 0;
        }
        // The other view has all of it while the phone is still stopped.
        let shown = world.clients["terminal"].replica.cursor().unwrap();
        assert_eq!(shown.sequence, world.host.head());
    }
    assert_eq!(
        outcomes(&world, "terminal").last(),
        Some(&Outcome::Accepted)
    );
    println!("{n} steps, {streamed} events; at most {events} waited, {bytes} bytes");
    if by_size {
        assert!(bytes + 2 * chunk.len() > limits.history_bytes, "{bytes}");
        assert!(events < limits.history, "{events}");
    } else {
        assert_eq!(events, limits.history);
        assert!(bytes < limits.history_bytes, "{bytes}");
    }

    let phone = world.clients.get_mut("phone").unwrap();
    phone.stalled = false;
    let before = phone.frames.len();
    world.pump().unwrap();
    world.assert_converged(&["terminal", "phone"]);
    let received = &world.clients["phone"].frames[before..];
    let [HostFrame::Snapshot(snapshot)] = received else {
        panic!("{} frames", received.len());
    };
    // It would also fit into one frame of the real transport.
    let size = serde_json::to_vec(snapshot).unwrap().len();
    assert!(size < zrig_client::frame::MAX_TO_CLIENT, "{size}");
}

/// Two tests, because each of them handles a lot and they can run side by side.
#[test]
fn rig_evt_006_the_default_limit_of_10_000_events_is_reached_and_not_exceeded() {
    reach_a_default_limit(false);
}

#[test]
fn rig_evt_006_the_default_limit_of_32_mib_is_reached_and_not_exceeded() {
    reach_a_default_limit(true);
}
