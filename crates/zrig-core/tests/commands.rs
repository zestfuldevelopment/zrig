//! What a client says about its commands is true, whatever happens on the way.

use std::collections::{BTreeMap, VecDeque};
use zrig_core::proto::*;
use zrig_core::{Asked, Input, Name, Replica, Reply, Session, Settled, Signal, Start, Sync};

/// A phone, its host, and what is on its way between them. The phone has a second window,
/// which is the same actor.
#[derive(Clone)]
struct World {
    host: Session,
    log: Vec<Event>,
    /// How often the host has started. No ID that it makes repeats.
    starts: u32,
    ids: u32,
    /// Where the copy ends that the host may be put back to.
    copy: usize,

    phone: Replica,
    /// The number of the connection. An answer goes only to the one that asked.
    connection: u32,
    to_host: VecDeque<(u32, Command)>,
    to_phone: VecDeque<HostFrame>,

    made: Vec<Command>,
    /// What the host has handed to the provider, in all its histories.
    ran: Vec<Command>,
    /// The host has told the phone that it accepted these.
    heard: Vec<CommandId>,
    /// These ran in a history that is lost, and the phone had seen and heard nothing of
    /// it. So nobody can tell. The contract names this limit under "Crashes".
    unknowable: Vec<Command>,
    /// These must not run any more.
    over: Vec<Command>,
    /// Whether anything happened that can leave an outcome unknown.
    in_doubt: bool,
    told: Vec<Settled>,
}

#[derive(Clone, Copy, Debug)]
enum Move {
    /// The person answers the request, sends a message or stops the turn.
    Acts,
    /// The next command reaches the host. That can also be one from an old connection.
    HostTakes,
    /// The same, but the host is too busy to look at it.
    HostIsBusy,
    /// The same, but the answer names an event that cannot be.
    HostGarbles,
    /// The next commit or the next other frame reaches the phone.
    PhoneGets,
    /// The next commit does not.
    Skips,
    /// The connection breaks, with everything on its way to the phone.
    Reconnects,
    /// The same, and the host starts again from an older copy of its log.
    GoesBack,
    /// The second window wants something else and uses the ID of the phone's latest
    /// command for it. The host gets that at once.
    OtherWindow,
}

use Move::*;

const MOVES: [Move; 9] = [
    Acts,
    HostTakes,
    HostIsBusy,
    HostGarbles,
    PhoneGets,
    Skips,
    Reconnects,
    GoesBack,
    OtherWindow,
];

fn phone() -> ActorId {
    ActorId::new("act_phone").unwrap()
}

/// What a person does: every other time send a message, or else answer the latest
/// request.
fn wish(number: usize, state: &State, text: &str, color: &str) -> CommandBody {
    if number.is_multiple_of(2) {
        return CommandBody::Submit(Submit {
            text: text.to_owned(),
        });
    }
    let request = state.requests.last().unwrap();
    CommandBody::Decide(Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer: Answer::Answers {
            answers: vec![QuestionAnswer {
                question: "color".to_owned(),
                values: vec![color.to_owned()],
            }],
        },
    })
}

/// Tells a command from any other.
fn digest(command: &Command) -> String {
    serde_json::to_string(command).unwrap()
}

impl World {
    /// The phone shows a turn with a request.
    fn new() -> Self {
        let mut world = Self {
            host: Session::new(),
            log: Vec::new(),
            starts: 1,
            ids: 0,
            copy: 0,
            phone: Replica::new(SessionId::new("ses_1").unwrap()),
            connection: 1,
            to_host: VecDeque::new(),
            to_phone: VecDeque::new(),
            made: Vec::new(),
            ran: Vec::new(),
            heard: Vec::new(),
            unknowable: Vec::new(),
            over: Vec::new(),
            in_doubt: false,
            told: Vec::new(),
        };
        world.step(Input::Created);
        let can = ["submit", "decide", "interrupt"].map(CommandKind::from);
        world.step(Input::Admit {
            actor: phone(),
            label: "Phone".to_owned(),
            can: can.to_vec(),
        });
        world.start_run();
        world.copy = world.log.len();
        world.attach();
        world.deliver_all();
        assert_eq!(*world.phone.sync(), Sync::Live);
        world
    }

    /// The provider asks something, but still takes messages.
    fn start_run(&mut self) {
        let label = "Fake provider".to_owned();
        self.step(Input::StartRun(Start {
            label,
            ..Start::default()
        }));
        let run = self.host.state().run.as_ref().unwrap().id;
        let supported = ["interrupt", "command_approval"].map(str::to_owned);
        for signal in [
            Signal::Ready {
                capabilities: BTreeMap::from(supported.map(|name| (name, Support::Supported))),
                sandbox: Some(Sandbox::Active),
                approver: Some(Approver::User),
                provider: None,
                continues: false,
            },
            Signal::RequestOpened {
                request: Asked {
                    name: Name(1),
                    version: 1,
                },
                turn: None,
                item: None,
                ask: Ask::Question {
                    questions: vec![Question {
                        id: "color".to_owned(),
                        prompt: "Which?".to_owned(),
                        options: vec!["red".to_owned(), "blue".to_owned()],
                        free_text: false,
                        multiple: false,
                        secret: false,
                    }],
                },
            },
        ] {
            self.step(Input::Signal { run, signal });
        }
    }

    fn step(&mut self, input: Input) -> zrig_core::Step {
        let (starts, ids) = (self.starts, &mut self.ids);
        let step = self.host.decide(input, &mut || {
            *ids += 1;
            format!("id-{starts}-{ids}")
        });
        self.commit(&step.events);
        step
    }

    fn commit(&mut self, bodies: &[EventBody]) {
        for (index, body) in bodies.iter().enumerate() {
            let sequence = self.log.len() as u64 + 1;
            let cursor = Cursor {
                incarnation: IncarnationId::new("inc_1").unwrap(),
                sequence,
            };
            let id = EventId::new(format!("evt-{}-{sequence}", self.starts)).unwrap();
            let last = index + 1 == bodies.len();
            let session = self.phone.session().clone();
            let event = Event::new(session, cursor, id, 0, body, last);
            self.host.apply(&event);
            self.to_phone.push_back(HostFrame::Event(event.clone()));
            self.log.push(event);
        }
    }

    /// The phone attaches and the host answers.
    fn attach(&mut self) {
        let Attach {
            session,
            attach,
            after,
        } = self.phone.attach();
        let known = after.as_ref().map(|after| {
            let mut log = self.log.iter();
            log.any(|event| event.cursor == after.cursor && event.id == after.event)
        });
        if known == Some(false) {
            let actor = phone();
            self.commit(&[ActorFenced { actor }.into()]);
            self.to_phone.pop_back();
        }
        let last = self.log.last().unwrap().clone();
        let next = match known {
            Some(true) => Next::Events,
            Some(false) => Next::Diverged,
            None => Next::Snapshot,
        };
        self.to_phone.push_back(HostFrame::Attached(Attached {
            session: session.clone(),
            attach,
            incarnation: last.cursor.incarnation.clone(),
            head: last.cursor.sequence,
            next,
        }));
        if let (Some(true), Some(after)) = (known, after) {
            let rest = self.log[after.cursor.sequence as usize..].iter().cloned();
            self.to_phone.extend(rest.map(HostFrame::Event));
        } else {
            self.to_phone.push_back(HostFrame::Snapshot(Snapshot {
                schema: SCHEMA,
                session,
                attach,
                cursor: last.cursor,
                event: last.id,
                state: self.host.state().clone(),
            }));
        }
    }

    fn play(&mut self, next: Move) {
        match next {
            Acts => self.act(),
            HostTakes => self.take(false),
            HostGarbles => self.take(true),
            HostIsBusy => {
                if let Some((connection, command)) = self.to_host.pop_front() {
                    self.in_doubt = true;
                    let reason = Reason::Overloaded;
                    self.reply(connection, command.id, Outcome::Refused { reason }, None);
                }
            }
            PhoneGets => {
                for frame in self.next_frames() {
                    if let HostFrame::Result(answer) = &frame
                        && answer.outcome == Outcome::Accepted
                    {
                        self.heard.push(answer.command.clone());
                    }
                    self.phone.receive(frame);
                    self.look();
                }
            }
            Skips => {
                if matches!(self.to_phone.front(), Some(HostFrame::Event(_))) {
                    self.next_frames();
                }
            }
            Reconnects => self.reconnect(),
            GoesBack => {
                self.in_doubt = true;
                self.starts += 1;
                self.to_host.clear();
                if self.phone.cursor().unwrap().sequence > self.copy as u64 {
                    self.over = self.made.clone();
                } else {
                    let ran = self.ran.iter();
                    let unheard = ran.filter(|command| !self.heard.contains(&command.id));
                    self.unknowable.extend(unheard.cloned());
                }
                self.log.truncate(self.copy);
                self.host = Session::new();
                self.log.iter().for_each(|event| self.host.apply(event));
                self.step(Input::Restarted);
                self.start_run();
                self.reconnect();
            }
            OtherWindow => {
                self.in_doubt = true;
                let mut command = self.made.last().unwrap().clone();
                let state = self.host.state();
                command.fence = state.actors[0].fence.clone();
                command.body = wish(self.made.len() - 1, state, "Stop", "blue");
                self.decide(command);
            }
        }
    }

    /// Each command could be accepted the first time that the host gets it.
    fn act(&mut self) {
        let number = self.made.len();
        // The host has to keep the text as it is, so this one has what is easily lost.
        let body = wish(number, self.phone.state(), " Go\ton…\r\n", "red");
        // Whatever became of a command, its ID is used.
        for made in &self.made {
            let again = self.phone.command(&phone(), made.id.clone(), body.clone());
            assert_eq!(again, None);
        }
        let id = CommandId::new(format!("cmd_{number}")).unwrap();
        if let Some(command) = self.phone.command(&phone(), id, body) {
            self.made.push(command.clone());
            self.to_host.push_back((self.connection, command));
        }
    }

    fn take(&mut self, garbled: bool) {
        let Some((connection, command)) = self.to_host.pop_front() else {
            return;
        };
        let id = command.id.clone();
        let answer = self.decide(command);
        let recorded = !matches!(answer.outcome, Outcome::Refused { .. });
        let here = self.log.len() as u64;
        let mut sequence = recorded.then(|| answer.recorded.unwrap_or(here));
        if garbled {
            self.in_doubt = true;
            sequence = Some(0);
        }
        self.reply(connection, id, answer.outcome, sequence);
    }

    fn decide(&mut self, command: Command) -> Reply {
        let step = self.step(Input::Command {
            actor: phone(),
            digest: digest(&command),
            command: command.clone(),
        });
        if !step.tasks.is_empty() {
            assert!(!self.over.contains(&command), "{command:?} ran again");
            self.ran.push(command);
        }
        step.reply.unwrap()
    }

    fn reply(&mut self, to: u32, command: CommandId, outcome: Outcome, sequence: Option<u64>) {
        if to == self.connection {
            self.to_phone.push_back(HostFrame::Result(CommandResult {
                session: self.phone.session().clone(),
                command,
                outcome,
                sequence,
            }));
        }
    }

    fn reconnect(&mut self) {
        self.connection += 1;
        self.to_phone.clear();
        self.phone.disconnected();
        self.attach();
        self.look();
    }

    /// The next commit, or the next other frame.
    fn next_frames(&mut self) -> Vec<HostFrame> {
        let ends = |frame: &HostFrame| !matches!(frame, HostFrame::Event(e) if !e.ends_commit);
        let count = self.to_phone.iter().position(ends).map_or(0, |at| at + 1);
        self.to_phone.drain(..count).collect()
    }

    /// Whether the log, as it is now, has the command as accepted.
    fn stands(&self, command: &Command) -> bool {
        let digest = digest(command);
        self.log.iter().any(|event| match event.decode() {
            Ok(EventBody::CommandRecorded(e)) => {
                e.digest == digest && e.outcome == Outcome::Accepted
            }
            _ => false,
        })
    }

    /// What a client does after anything has changed.
    fn look(&mut self) {
        let again = self.phone.resend().into_iter();
        self.to_host.extend(again.map(|c| (self.connection, c)));
        for settled in self.phone.settled() {
            let id = &settled.command.id;
            let before = self.told.iter().find(|told| told.command.id == *id);
            assert_eq!(before, None, "told twice");
            assert!(settled.outcome.is_some() || self.in_doubt, "{settled:?}");
            let accepted = settled.outcome == Some(Outcome::Accepted);
            assert!(!accepted || self.stands(&settled.command), "{settled:?}");
            self.told.push(settled);
        }
        if matches!(self.phone.sync(), Sync::Gap { .. } | Sync::Resync { .. }) {
            self.attach();
        }
        // What the client calls rejected or refused does not run later either.
        for told in &self.told {
            let command = &told.command;
            let ran = self.ran.contains(command) && !self.unknowable.contains(command);
            let may_run = matches!(told.outcome, None | Some(Outcome::Accepted));
            assert!(!ran || may_run, "{told:?}");
        }
    }

    fn deliver_all(&mut self) {
        while !self.to_phone.is_empty() || !self.to_host.is_empty() {
            self.play(PhoneGets);
            self.play(HostTakes);
        }
    }

    /// Sooner or later the person hears about every command.
    fn finish(mut self) {
        self.play(Reconnects);
        self.deliver_all();
        assert_eq!(*self.phone.sync(), Sync::Live);
        assert_eq!(self.phone.state(), self.host.state());
        assert_eq!(self.phone.unsettled().next(), None);
        assert_eq!(self.told.len(), self.made.len());
        for command in &self.made {
            let times = self.ran.iter().filter(|ran| *ran == command).count();
            let known = !self.unknowable.contains(command);
            assert!(times <= 1 || !known, "{command:?} ran {times} times");
        }
    }
}

/// RIG-CMD-001: a client can say which commands are still open, and can take back one
/// that never left it.
#[test]
fn a_command_is_open_until_its_outcome_is_known_or_it_is_taken_back() {
    let open = |world: &World| -> Vec<String> {
        let commands = world.phone.unsettled();
        commands.map(|command| command.id.to_string()).collect()
    };
    let mut world = World::new();
    for _ in 0..3 {
        world.play(Acts);
    }
    let other = CommandBody::Other("later".to_owned());
    let later = CommandId::new("cmd_3").unwrap();
    let later = world.phone.command(&phone(), later, other).unwrap();
    assert_eq!(open(&world), ["cmd_0", "cmd_1", "cmd_2", "cmd_3"]);

    let taken = world.phone.forget(&world.made[1].id);
    assert_eq!(taken.as_ref(), Some(&world.made[1]));
    assert_eq!(world.phone.forget(&world.made[1].id), None);
    assert_eq!(open(&world), ["cmd_0", "cmd_2", "cmd_3"]);

    // The answer to the first one is here, but its events are lost.
    world.play(HostTakes);
    world.play(Skips);
    world.play(PhoneGets);
    assert_eq!(open(&world), ["cmd_0", "cmd_2", "cmd_3"]);

    // Nothing in the state can show the outcome of a kind that this version does not know.
    world.to_host.clear();
    world.deliver_all();
    let first = Settled {
        command: world.made[0].clone(),
        outcome: Some(Outcome::Accepted),
    };
    assert_eq!(world.told, [first]);
    assert_eq!(open(&world), ["cmd_2", "cmd_3"]);

    // They stay open while the connection is lost, and while they are in doubt.
    world.phone.disconnected();
    assert_eq!(open(&world), ["cmd_2", "cmd_3"]);
    world.attach();
    world.phone.unreadable();
    world.to_phone.clear();
    world.attach();
    world.play(PhoneGets);
    assert_eq!(open(&world), ["cmd_2", "cmd_3"]);
    assert_eq!(world.phone.forget(&later.id), Some(later));
    assert_eq!(open(&world), ["cmd_2"]);
}

/// RIG-CMD-001: a client that has started again gets no command with an ID that the state
/// shows for its actor. The host would take it for a retry, call it accepted and not run it.
#[test]
fn an_id_that_the_state_shows_is_used() {
    let mut world = World::new();
    world.play(Acts);
    world.play(Acts);
    world.deliver_all();
    world.phone = Replica::new(world.phone.session().clone());
    world.reconnect();
    world.deliver_all();
    let mut make = |id: &CommandId, body: &CommandBody| {
        let made = world.phone.command(&phone(), id.clone(), body.clone());
        made.is_some()
    };
    let [message, answer] = &world.made[..] else {
        panic!("the phone acted twice");
    };
    assert!(!make(&message.id, &message.body));
    assert!(!make(&answer.id, &answer.body));
    assert!(!make(&answer.id, &message.body));
    assert!(make(&CommandId::new("cmd_2").unwrap(), &message.body));
}

/// Names the moves that led to a failure.
struct Path(Vec<Move>);

impl Drop for Path {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("after {:?}", self.0);
        }
    }
}

/// RIG-CMD-001, RIG-EVT-005: each command is reported once, and what is said about it
/// is what the host did.
#[test]
fn a_client_tells_the_truth_about_its_commands_in_every_order() {
    fn explore(world: &World, path: &mut Path, more: usize) -> usize {
        world.clone().finish();
        let mut orders = 1;
        for next in MOVES.into_iter().filter(|_| more > 0) {
            let mut world = world.clone();
            path.0.push(next);
            world.play(next);
            orders += explore(&world, path, more - 1);
            path.0.pop();
        }
        orders
    }
    let moves = std::env::var("ZRIG_MOVES").map_or(4, |moves| moves.parse().unwrap());
    let mut world = World::new();
    world.play(Acts);
    let orders = explore(&world, &mut Path(vec![Acts]), moves);
    println!("{orders} orders of up to {} moves", moves + 1);
}
