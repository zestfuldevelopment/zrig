//! A running host and real clients over real sockets.

mod support;

use std::path::Path;
use std::time::Duration;

use support::*;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::timeout;
use zrig_client::auth::{Bytes32, Key};
use zrig_client::connect::{Target, Update, run};
use zrig_core::{Replica, Sync};
use zrig_host::host::{Host, Ids, Input, Limits};
use zrig_host::serve::Server;
use zrig_proto::*;
use zrig_store::FsDisk;

const KEY: Key = Key(Bytes32([7; 32]));

/// What a client's callback saw.
enum Seen {
    Changed(Box<Replica>),
    Result(CommandResult),
}

struct Remote {
    commands: UnboundedSender<Command>,
    seen: UnboundedReceiver<Seen>,
    results: Vec<CommandResult>,
    replica: Option<Replica>,
    end: tokio::task::JoinHandle<Option<CloseReason>>,
}

impl Remote {
    fn attach(target: Target) -> Self {
        let (commands, to_send) = unbounded_channel();
        let (tell, seen) = unbounded_channel();
        let end = tokio::spawn(async move {
            let update = |update: Update<'_>| {
                let _ = tell.send(match update {
                    Update::Changed(replica) => Seen::Changed(Box::new(replica.clone())),
                    Update::Result(result) => Seen::Result(result.clone()),
                });
            };
            run(&target, to_send, update).await
        });
        Self {
            commands,
            seen,
            results: Vec::new(),
            replica: None,
            end,
        }
    }

    /// Waits until this client shows what is asked for.
    async fn until(&mut self, what: &str, ready: impl Fn(&Replica, &[CommandResult]) -> bool) {
        let wait = async {
            loop {
                if let Some(replica) = &self.replica
                    && ready(replica, &self.results)
                {
                    return;
                }
                match self.seen.recv().await.expect("the client has ended") {
                    Seen::Changed(replica) => self.replica = Some(*replica),
                    Seen::Result(result) => self.results.push(result),
                }
            }
        };
        timeout(Duration::from_secs(10), wait)
            .await
            .unwrap_or_else(|_| panic!("timed out waiting for: {what}"));
    }

    async fn until_text(&mut self, text: &str) {
        self.until(text, |replica, _| {
            *replica.sync() == Sync::Live
                && replica.state().items.iter().any(|item| item.text == text)
        })
        .await;
    }

    fn command(&self, id: &str, body: CommandBody) -> Command {
        let replica = self.replica.as_ref().unwrap();
        Command {
            schema: SCHEMA,
            session: replica.session().clone(),
            incarnation: replica.cursor().unwrap().incarnation.clone(),
            id: CommandId::new(id).unwrap(),
            body,
        }
    }
}

fn random_ids() -> Ids {
    Ids::new(|| {
        zrig_host::listen::random().unwrap().0[..16]
            .try_into()
            .unwrap()
    })
}

struct Running {
    server: Server<Vec<EventBody>>,
    session: SessionId,
    effects: std::sync::mpsc::Receiver<Task>,
}

async fn start(directory: &Path) -> Running {
    let disk = FsDisk::open(directory).unwrap();
    let mut host: Host<StandIn, _> =
        Host::open(disk, random_ids(), Limits::default(), 1000).unwrap();
    if !host.knows(&actor("phone")) {
        let admit = Input::Admit {
            actor: actor("phone"),
            label: "phone".into(),
            can: vec![CommandKind::Submit, CommandKind::Decide],
            key: Some(KEY),
        };
        host.input(1000, admit).unwrap();
        host.commit().unwrap();
    }
    let session = host.session().clone();
    let (tell, effects) = std::sync::mpsc::channel();
    let server = Server::start(host, directory, true, move |effect| {
        let _ = tell.send(effect);
    })
    .await
    .unwrap();
    Running {
        server,
        session,
        effects,
    }
}

impl Running {
    fn provider(&self, events: Vec<EventBody>) {
        assert!(self.server.inputs().send(Input::Provider(events)));
    }

    fn phone(&self) -> Target {
        Target::Loopback {
            port: self.server.port().unwrap(),
            session: self.session.clone(),
            device: actor("phone"),
            key: KEY,
        }
    }
}

#[tokio::test]
async fn two_clients_share_a_session_over_different_transports() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    let mut terminal = Remote::attach(Target::Directory(directory.clone()));
    let mut phone = Remote::attach(running.phone());
    running.provider(ready());
    running.provider(turn_with_tool());
    running.provider(output("working"));
    terminal.until_text("working").await;
    phone.until_text("working").await;

    // The terminal goes away during the tool call and the phone answers.
    drop(terminal.commands);
    assert_eq!(terminal.end.await.unwrap(), None);
    running.provider(approval());
    phone
        .until("the request", |replica, _| {
            !replica.state().requests.is_empty()
        })
        .await;
    phone
        .commands
        .send(phone.command("c1", answer("yes")))
        .unwrap();
    phone
        .until("the answer", |_, results| !results.is_empty())
        .await;
    assert_eq!(phone.results[0].outcome, Outcome::Accepted);
    running.provider(output(" done"));
    phone.until_text("working done").await;

    let mut terminal = Remote::attach(Target::Directory(directory));
    terminal.until_text("working done").await;
    let (terminal, phone) = (terminal.replica.unwrap(), phone.replica.unwrap());
    assert_eq!(terminal.state(), phone.state());
    let effects: Vec<_> = running.effects.try_iter().collect();
    assert!(matches!(
        effects[..],
        [Task::StartRun(1), Task::Dispatch(_)]
    ));
    running.server.stop().await.unwrap();
}

#[tokio::test]
async fn a_client_reconnects_to_a_restarted_host() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    let mut terminal = Remote::attach(Target::Directory(directory.clone()));
    running.provider(turn_with_tool());
    running.provider(output("one"));
    terminal.until_text("one").await;
    running.server.stop().await.unwrap();
    terminal
        .until("the stop", |replica, _| {
            matches!(replica.sync(), Sync::Closed { .. })
        })
        .await;
    // A command given while there is no host waits for one.
    let command = terminal.command("c1", submit("next"));
    terminal.commands.send(command).unwrap();

    let running = start(&directory).await;
    running.provider(output(" two"));
    terminal.until_text("one two").await;
    terminal
        .until("the answer", |_, results| !results.is_empty())
        .await;
    assert_eq!(terminal.results.len(), 1);
    running.server.stop().await.unwrap();
}

#[tokio::test]
async fn a_revoked_client_is_told_and_does_not_come_back() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let mut phone = Remote::attach(running.phone());
    running.provider(turn_with_tool());
    running.provider(output("before"));
    phone.until_text("before").await;
    let revoke = Input::Revoke {
        actor: actor("phone"),
    };
    assert!(running.server.inputs().send(revoke));
    running.provider(output("after"));
    for mut client in [phone, Remote::attach(running.phone())] {
        let end = timeout(Duration::from_secs(10), &mut client.end).await;
        assert_eq!(end.unwrap().unwrap(), Some(CloseReason::Revoked));
        while let Ok(seen) = client.seen.try_recv() {
            let Seen::Changed(replica) = seen else {
                panic!("a revoked client got a result");
            };
            let items = &replica.state().items;
            assert!(items.iter().all(|item| item.text != "beforeafter"));
        }
    }
    running.server.stop().await.unwrap();
}

/// The phone's connection stops reading for good while a lot happens.
#[tokio::test]
async fn a_client_that_does_not_read_holds_nobody_up() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    let chunk = "x".repeat(64 * 1024);
    let total = 400 * chunk.len();
    // Checks in place, because copying a session this large after every read
    // takes longer than sending it.
    let (tell, everything) = tokio::sync::oneshot::channel();
    let (_commands, to_send) = unbounded_channel();
    let terminal = tokio::spawn(async move {
        let mut tell = Some(tell);
        let target = Target::Directory(directory);
        run(&target, to_send, |update| {
            if let Update::Changed(replica) = update
                && let Some(item) = replica.state().items.first()
                && item.text.len() == total
                && let Some(tell) = tell.take()
            {
                let _ = tell.send(());
            }
        })
        .await
    });
    let phone = running.phone();
    let (stall, stalled) = std::sync::mpsc::channel::<()>();
    let (attached, wait) = tokio::sync::oneshot::channel();
    // Its own thread, because its callback blocks.
    let thread = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (_commands, to_send) = unbounded_channel();
        let mut attached = Some(attached);
        let client = run(&phone, to_send, move |_| {
            if let Some(attached) = attached.take() {
                attached.send(()).unwrap();
                let _ = stalled.recv();
            }
        });
        runtime.block_on(async { timeout(Duration::from_millis(100), client).await })
    });
    wait.await.unwrap();
    running.provider(turn_with_tool());
    let started = std::time::Instant::now();
    // Far more than the socket buffers hold.
    for _ in 0..400 {
        running.provider(output(&chunk));
    }
    timeout(Duration::from_secs(30), everything)
        .await
        .expect("the terminal is held up")
        .unwrap();
    println!("{total} bytes in {:?}", started.elapsed());
    terminal.abort();
    drop(stall);
    let _ = thread.join().unwrap();
    running.server.stop().await.unwrap();
}
