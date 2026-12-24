//! A driver and clients for host tests, with the real session logic.

// Each test binary uses a part of this.
#![allow(dead_code)]

pub mod running;
pub mod script;
pub mod stand_in;

use std::collections::BTreeMap;
use std::time::Duration;

use zrig_core::{Asked, Delivery, Name, Replica, Session, Signal, Start, Sync};
use zrig_host::host::{ConnId, Host, HostError, Ids, Input, Limits, Logic};
use zrig_host::logic::Run;
use zrig_proto::*;
use zrig_store::Disk;

/// Fails if `test` takes longer than this. Without it, a test that waits for ever is
/// noticed only when CI gives up.
pub fn within(limit: Duration, test: impl FnOnce() + Send + 'static) {
    let (tell, done) = std::sync::mpsc::channel();
    let running = std::thread::spawn(move || {
        test();
        let _ = tell.send(());
    });
    let waited = done.recv_timeout(limit);
    let too_long = waited == Err(std::sync::mpsc::RecvTimeoutError::Timeout);
    assert!(!too_long, "still running after {limit:?}");
    if let Err(panic) = running.join() {
        std::panic::resume_unwind(panic);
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
#[derive(Clone)]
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
pub struct World<D: Disk, L: Logic = Session> {
    pub host: Host<L, D>,
    pub clients: BTreeMap<&'static str, Client>,
    pub effects: Vec<L::Effect>,
    /// Every command that was sent, and by whom.
    pub commands: Vec<(&'static str, Command)>,
    /// The run that the provider's signals are about.
    pub run: u64,
    next_conn: u64,
}

impl<D: Disk> World<D> {
    pub fn open(disk: D, seed: u64, limits: Limits) -> Result<Self, HostError> {
        Self::open_with(disk, seed, limits)
    }

    /// Asks for this run. Every start of the host ends the one before.
    pub fn start_run(&mut self, run: u64) -> Result<(), HostError> {
        self.run = run;
        let label = "Fake provider".to_owned();
        self.input(Input::Provider(Run::Start(Start {
            label,
            ..Start::default()
        })))
    }

    /// Every signal is a commit of its own.
    pub fn provider(&mut self, signals: Vec<Signal>) -> Result<(), HostError> {
        for signal in signals {
            let run = self.run;
            self.input(Input::Provider(Run::Signal { run, signal }))?;
        }
        Ok(())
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
            commands: Vec::new(),
            run: 1,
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
        let (&name, client) = self.clients.get_key_value(name).unwrap();
        let conn = client.conn;
        if let ClientFrame::Command(command) = frame {
            self.commands.push((name, command.clone()));
        }
        self.input(Input::Frame {
            conn,
            body: serde_json::to_vec(frame).unwrap(),
        })
    }

    pub fn command(&self, name: &str, id: &str, body: CommandBody) -> Command {
        let client = &self.clients[name];
        made_from(&client.replica, &client.actor, id, body)
    }

    /// Commits, and delivers everything to every client that reads. It also asks
    /// for frames and effects before the commit and after one that failed. A host
    /// that gives out something too early is then noticed by what was received.
    pub fn pump(&mut self) -> Result<(), HostError> {
        self.deliver();
        let committed = self.host.commit();
        self.deliver();
        committed
    }

    fn deliver(&mut self) {
        while let Some(effect) = self.host.next_effect() {
            self.effects.push(effect);
        }
        for client in self.clients.values_mut().filter(|client| !client.stalled) {
            let had = client.frames.len();
            while let Some(body) = self.host.next_frame(client.conn) {
                assert!(
                    client.frames.len() < had + 20_000,
                    "it gets frames for ever"
                );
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

pub const TURN: Name = Name(1);
pub const TOOL: Name = Name(2);

/// The first version of the request.
pub const ASKED: Asked = Asked {
    name: Name(3),
    version: 1,
};

pub fn ready() -> Vec<Signal> {
    let supported = ["interrupt", "command_approval"];
    let supported = supported.map(|name| (name.to_owned(), Support::Supported));
    vec![Signal::Ready {
        capabilities: supported.into_iter().collect(),
        sandbox: Some(Sandbox::Active),
        approver: Some(Approver::User),
        provider: None,
        continues: false,
    }]
}

pub fn turn_started() -> Signal {
    Signal::TurnStarted { turn: TURN }
}

pub fn turn_with_tool() -> Vec<Signal> {
    let operation = Operation::Command {
        command: "make".into(),
        directory: None,
    };
    let tool = Signal::ItemStarted {
        item: TOOL,
        turn: Some(TURN),
        kind: ItemKind::Tool,
        text: String::new(),
        operation: Some(operation),
    };
    vec![turn_started(), tool]
}

pub fn output(text: &str) -> Vec<Signal> {
    let text = text.to_owned();
    vec![Signal::ItemOutput { item: TOOL, text }]
}

pub fn approval() -> Vec<Signal> {
    approval_with(Some(Access::NoMarker))
}

pub fn approval_with(access: Option<Access>) -> Vec<Signal> {
    vec![Signal::RequestOpened {
        request: ASKED,
        turn: Some(TURN),
        item: None,
        ask: ask(access),
    }]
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

/// The decision of a person who is shown this. It is about the latest request.
pub fn answer(shown: &Replica, option: &str) -> CommandBody {
    let request = shown.state().requests.last().unwrap();
    CommandBody::Decide(Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer: Answer::Option {
            option: OptionId::new(option).unwrap(),
        },
    })
}

pub fn submit(text: &str) -> CommandBody {
    CommandBody::Submit(Submit { text: text.into() })
}

pub fn is_ready(state: &State, run: u64) -> bool {
    let is = state.run.as_ref();
    is.is_some_and(|is| is.id == run && is.status == RunStatus::Ready)
}

/// Answers the first request with the option that has this effect.
pub fn decide(state: &State, wanted: Effect) -> CommandBody {
    let request = &state.requests[0];
    let Ask::Approval { options, .. } = &request.ask else {
        panic!("{request:?}");
    };
    let option = options.iter().find(|option| option.effect == wanted);
    CommandBody::Decide(Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer: Answer::Option {
            option: option.unwrap().id.clone(),
        },
    })
}
