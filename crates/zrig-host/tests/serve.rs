//! A running host and real clients over real sockets.

mod support;

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use support::running::*;
use support::stand_in::StandIn;
use support::*;
use tokio::io::AsyncReadExt;
#[cfg(windows)]
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::{sleep, timeout};
use zrig_client::auth::{Bytes32, FromClient, FromHost};
use zrig_client::connect::{Connection, Incoming, Target};
#[cfg(windows)]
use zrig_client::frame::{Decoder, MAX_UNAUTHENTICATED, encode};
use zrig_core::{Replica, Session, Signal, Start, Sync, Task, check_submit};
use zrig_host::host::{Host, Input, Limits};
use zrig_host::logic::Run;
use zrig_host::serve::Server;
use zrig_proto::*;
use zrig_store::{Disk, FsDisk};

#[tokio::test]
async fn two_clients_share_a_session_over_different_transports() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    let mut terminal = running.terminal();
    let mut phone = running.phone();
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
        .send(phone.command("c1", answer(phone.replica.as_ref().unwrap(), "yes")))
        .unwrap();
    phone
        .until("the answer", |_, results| !results.is_empty())
        .await;
    assert_eq!(phone.results[0].outcome, Outcome::Accepted);
    running.provider(output(" done"));
    phone.until_text("working done").await;

    let mut terminal = running.terminal();
    terminal.until_text("working done").await;
    let (terminal, phone) = (terminal.replica.unwrap(), phone.replica.unwrap());
    assert_eq!(terminal.state(), phone.state());
    let effects: Vec<_> = running.effects.try_iter().collect();
    assert!(matches!(
        effects[..],
        [
            Task::StartRun {
                run: 1,
                continues: false
            },
            Task::Dispatch { .. }
        ]
    ));
    running.server.stop().await.unwrap();
}

/// What `examples/stand_in.rs` serves to somebody who tries a client. It has the
/// stand-in for the session logic.
#[tokio::test]
async fn the_scripted_provider_plays_whole_turns() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let disk = FsDisk::open(&directory).unwrap();
    let mut host: Host<StandIn, _> =
        Host::open(disk, random_ids(), Limits::default(), 1000).unwrap();
    let admit = Input::Admit {
        actor: actor("phone"),
        label: "phone".into(),
        can: vec![CommandKind::Submit, CommandKind::Decide],
        key: Some(KEY),
    };
    host.input(1000, admit).unwrap();
    host.commit().unwrap();
    let session = host.session().clone();
    let (tell, effects) = mpsc::channel();
    let server = Server::start(host, &directory, true, move |effect| {
        let _ = tell.send(effect);
    });
    let server = server.await.unwrap();
    let target = Target::Loopback {
        port: server.port().unwrap(),
        device: actor("phone"),
        key: KEY,
    };
    let mut phone = Remote::attach(target, session);
    script::play(effects, server.inputs(), Duration::ZERO);
    for (turn, option, said) in [(1, "yes", "Installed."), (2, "no", "Not installed.")] {
        phone
            .until("a turn can start", |replica, _| {
                *replica.sync() == Sync::Live
                    && check_submit(replica.state(), &actor("phone")).is_ok()
            })
            .await;
        let say = phone.command(&format!("say-{turn}"), submit("build it"));
        phone.commands.send(say).unwrap();
        phone
            .until("the request", |replica, _| {
                replica.state().requests.len() == turn
            })
            .await;
        let answer = CommandBody::Decide(Decide {
            request: RequestId::new(format!("request-{turn}")).unwrap(),
            revision: 1,
            digest: format!("digest-{turn}"),
            answer: Answer::Option {
                option: OptionId::new(option).unwrap(),
            },
        });
        let decide = phone.command(&format!("decide-{turn}"), answer);
        phone.commands.send(decide).unwrap();
        phone.until_text(said).await;
    }
    let accepted = |result: &CommandResult| result.outcome == Outcome::Accepted;
    assert_eq!(phone.results.len(), 4);
    assert!(phone.results.iter().all(accepted));
    server.stop().await.unwrap();
}

#[tokio::test]
async fn a_client_reconnects_to_a_restarted_host() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    let mut terminal = running.terminal();
    running.provider(turn_with_tool());
    running.provider(output("one"));
    terminal.until_text("one").await;
    running.server.stop().await.unwrap();
    terminal
        .until("the stop", |replica, _| {
            let reason = CloseReason::HostStopping;
            *replica.sync() == Sync::Closed { reason }
        })
        .await;
    // A command given while there is no host waits for one.
    let command = terminal.command("c1", submit("next"));
    terminal.commands.send(command).unwrap();

    let running = start(&directory).await;
    // The run of the first host ended with it, and so did its tool.
    running.provider(turn_with_tool());
    running.provider(output("two"));
    terminal.until_text("two").await;
    terminal.until_text("one").await;
    terminal
        .until("the answer", |_, results| !results.is_empty())
        .await;
    let answered = terminal.results[0].sequence.unwrap();
    running.server.stop().await.unwrap();

    // It has its answer, so it does not ask again.
    let running = start(&directory).await;
    terminal
        .until("the third host", |replica, _| {
            *replica.sync() == Sync::Live
                && replica
                    .cursor()
                    .is_some_and(|cursor| cursor.sequence > answered)
        })
        .await;
    running.provider(turn_with_tool());
    running.provider(output("three"));
    for text in ["three", "two", "one"] {
        terminal.until_text(text).await;
    }
    assert_eq!(terminal.results.len(), 1);
    running.server.stop().await.unwrap();
}

#[tokio::test]
async fn a_revoked_client_is_told_and_does_not_come_back() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let mut phone = running.phone();
    running.provider(turn_with_tool());
    running.provider(output("before"));
    phone.until_text("before").await;
    let revoke = Input::Revoke {
        actor: actor("phone"),
    };
    assert!(running.server.inputs().send(revoke));
    running.provider(output("after"));
    for mut client in [phone, running.phone()] {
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
/// RIG-EVT-006.
#[tokio::test]
async fn a_client_that_does_not_read_holds_nobody_up() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let chunk = "x".repeat(64 * 1024);
    let total = 400 * chunk.len();

    let phone_attach = ClientFrame::Attach(Replica::new(running.session.clone()).attach());
    let mut phone = Wire::phone(running.server.port().unwrap()).await;
    phone.send(&[hello(), phone_attach]).await;
    assert!(phone.receive::<HostFrame>().await.is_some());

    // Counts in place, because copying a session this large after every frame
    // takes longer than sending it.
    let (deliver, mut incoming) = unbounded_channel();
    let target = running.terminal_target();
    let terminal = Connection::start(target, move |frame| deliver.send(frame).is_ok()).unwrap();
    let everything = async {
        let mut replica = Replica::new(running.session.clone());
        while replica
            .state()
            .items
            .first()
            .is_none_or(|item| item.text.len() < total)
        {
            let Some(Incoming::Frame(frame)) = incoming.recv().await else {
                panic!("the terminal lost its connection");
            };
            if let HostFrame::Welcome(_) = *frame {
                terminal
                    .send(&ClientFrame::Attach(replica.attach()))
                    .unwrap();
            }
            replica.receive(*frame);
        }
    };
    running.provider(turn_with_tool());
    // Far more than the socket buffers hold.
    for _ in 0..400 {
        running.provider(output(&chunk));
    }
    timeout(Duration::from_secs(30), everything)
        .await
        .expect("the terminal is held up");
    drop(phone);
    drop(terminal);
    running.server.stop().await.unwrap();
}

/// Long enough for a client to attach if anything lets it.
const A_WHILE: Duration = Duration::from_millis(300);

/// RIG-AUTH-004.
#[tokio::test]
async fn strangers_who_say_nothing_do_not_keep_a_local_client_out() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    let port = running.server.port().unwrap();
    let mut strangers = Vec::new();
    for _ in 0..40 {
        strangers.push(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
    }
    // The newest ones are still waiting and the older ones had to go.
    let mut end = [0];
    for stranger in &mut strangers[..24] {
        let end = timeout(A_WHILE, stranger.read(&mut end)).await;
        assert!(matches!(end, Ok(Ok(0) | Err(_))), "{end:?}");
    }
    for stranger in &mut strangers[24..] {
        let end = timeout(Duration::from_millis(1), stranger.read(&mut end)).await;
        assert!(end.is_err(), "{end:?}");
    }
    let mut phone = running.phone();
    let mut terminal = running.terminal();
    running.provider(turn_with_tool());
    running.provider(output("x"));
    terminal.until_text("x").await;
    // On the listener that they occupy, the phone pushes one out. That is long
    // before their time is up.
    timeout(Duration::from_secs(3), phone.until_text("x"))
        .await
        .unwrap();
    drop(strangers);
    running.server.stop().await.unwrap();
}

/// Windows lets everyone open a pipe for reading. RIG-AUTH-004.
#[cfg(windows)]
#[tokio::test]
async fn silent_readers_of_the_pipe_do_not_keep_a_local_client_out() {
    use tokio::net::windows::named_pipe::ClientOptions;
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    let endpoint = std::fs::read(directory.join("endpoint.json")).unwrap();
    let endpoint: serde_json::Value = serde_json::from_slice(&endpoint).unwrap();
    let name = endpoint["pipe"].as_str().unwrap();
    let mut readers = Vec::new();
    let begin = std::time::Instant::now();
    while readers.len() < 40 {
        match ClientOptions::new().write(false).open(name) {
            Ok(reader) => readers.push(reader),
            // Between two instances of the pipe.
            Err(error) if error.raw_os_error() == Some(231) => {
                sleep(Duration::from_millis(1)).await;
            }
            Err(error) => panic!("{error}"),
        }
    }
    let mut terminal = running.terminal();
    running.provider(turn_with_tool());
    running.provider(output("x"));
    terminal.until_text("x").await;
    // Otherwise the first ones may have left by themselves.
    assert!(begin.elapsed() < Duration::from_secs(4));
    drop(readers);
    running.server.stop().await.unwrap();
}

/// The file of a host that has crashed names a pipe that anyone can make now.
/// RIG-AUTH-004.
#[cfg(windows)]
#[tokio::test]
async fn an_impostor_on_the_pipe_gets_no_proof() {
    use tokio::net::windows::named_pipe::ServerOptions;
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    std::fs::create_dir(&directory).unwrap();
    let name = format!(r"\\.\pipe\zrig-impostor-{}", std::process::id());
    let session = SessionId::new("s1").unwrap();
    let shown = directory.join("shown");
    let endpoint = serde_json::json!({
        "session": session, "pipe": name, "key": KEY, "shown": shown,
    });
    std::fs::write(directory.join("endpoint.json"), endpoint.to_string()).unwrap();
    let mut pipe = ServerOptions::new().create(&name).unwrap();
    let target = Target::Directory {
        directory,
        session: session.clone(),
    };
    let terminal = Remote::attach(target, session);
    for _ in 0..2 {
        let came = timeout(Duration::from_secs(20), pipe.connect()).await;
        came.expect("the client comes").unwrap();
        let next = ServerOptions::new().create(&name).unwrap();
        let mut decoder = Decoder::new(MAX_UNAUTHENTICATED);
        let mut buffer = [0; 1024];
        let opening = loop {
            if let Some(body) = decoder.next().unwrap() {
                break serde_json::from_slice(&body).unwrap();
            }
            let read = pipe.read(&mut buffer).await.unwrap();
            decoder.push(&buffer[..read]);
        };
        assert!(matches!(opening, FromClient::Auth { .. }));
        let guess = Bytes32([1; 32]);
        let challenge = FromHost::Challenge {
            nonce: guess,
            proof: guess,
        };
        let body = serde_json::to_vec(&challenge).unwrap();
        let frame = encode(&body, MAX_UNAUTHENTICATED).unwrap();
        pipe.write_all(&frame).await.unwrap();
        let mut more = Vec::new();
        let _ = pipe.read_to_end(&mut more).await;
        assert!(more.is_empty(), "{more:?}");
        pipe = next;
    }
    assert!(!terminal.end.is_finished());
}

#[tokio::test]
async fn a_device_cannot_open_connections_without_limit() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    running.provider(turn_with_tool());
    running.provider(output("x"));
    let mut phones = Vec::new();
    for _ in 0..64 {
        let mut phone = running.phone();
        phone.until_text("x").await;
        phones.push(phone);
    }
    let mut one_more = running.phone();
    assert!(timeout(A_WHILE, one_more.until_text("x")).await.is_err());
    // Not for the other listener.
    let mut terminal = running.terminal();
    terminal.until_text("x").await;
    phones.pop().unwrap().end.abort();
    one_more.until_text("x").await;
    running.server.stop().await.unwrap();
}

/// The phone stops reading, misses more than the host keeps for it, and reads on over
/// the same connection. RIG-EVT-006.
#[tokio::test]
async fn a_client_that_reads_again_gets_a_snapshot_and_converges() {
    let root = tempfile::tempdir().unwrap();
    let (_, effects) = mpsc::channel();
    let limits = Limits {
        history_bytes: 256 * 1024,
        ..Limits::default()
    };
    let directory = root.path().join("s");
    let running = start_limited(&directory, true, effects, |_| {}, limits).await;
    let mut phone = Wire::phone(running.server.port().unwrap()).await;
    let mut replica = Replica::new(running.session.clone());
    let attach = ClientFrame::Attach(replica.attach());
    phone.send(&[hello(), attach]).await;

    let mut terminal = running.terminal();
    running.provider(turn_with_tool());
    // More than the socket buffers and the history hold, in a session that still fits
    // into one snapshot.
    let chunk = "x".repeat(64 * 1024);
    for _ in 0..180 {
        running.provider(output(&chunk));
    }
    running.provider(output("the end"));
    let ends = |replica: &Replica| {
        let first = replica.state().items.first();
        first.is_some_and(|item| item.text.ends_with("the end"))
    };
    terminal.until("the end", |replica, _| ends(replica)).await;

    let mut snapshots = 0;
    while !ends(&replica) {
        let frame: HostFrame = phone.receive().await.expect("it is still connected");
        snapshots += usize::from(matches!(frame, HostFrame::Snapshot(_)));
        replica.receive(frame);
    }
    assert!(snapshots >= 1);
    let shown = terminal.replica.as_ref().unwrap();
    assert_eq!(replica.state(), shown.state());
    assert_eq!(replica.cursor(), shown.cursor());
    running.server.stop().await.unwrap();
}

/// The host is held up in its effects callback, as it would be by a slow disk.
/// RIG-EVT-006.
#[tokio::test]
async fn a_provider_that_is_faster_than_the_host_is_slowed_down() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let (hold, held) = mpsc::channel::<()>();
    let (_, effects) = mpsc::channel();
    let running = start_with(&directory, false, effects, move |_| {
        let _ = held.recv();
    })
    .await;
    let inputs = running.server.inputs();
    for signal in turn_with_tool() {
        inputs.send(says(signal));
    }
    let sent = Arc::new(AtomicUsize::new(turn_with_tool().len()));
    let provider = {
        let (sent, inputs) = (sent.clone(), inputs.clone());
        std::thread::spawn(move || {
            for _ in 1..3_000 {
                assert!(inputs.send(says(output("x").remove(0))));
                sent.fetch_add(1, Ordering::SeqCst);
            }
        })
    };
    sleep(A_WHILE).await;
    assert_eq!(sent.load(Ordering::SeqCst), 1_024);
    drop(hold);
    let mut terminal = running.terminal();
    terminal.until_text(&"x".repeat(2_999)).await;
    provider.join().unwrap();
    running.server.stop().await.unwrap();
    assert!(!inputs.send(Input::Tick), "the host has stopped");
}

/// A frame the size of the limit is refused by its header alone.
#[tokio::test]
async fn a_peer_that_announces_too_much_is_dropped() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let port = running.server.port().unwrap();
    let mut peer = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut peer, &(5_000_u32).to_be_bytes())
        .await
        .unwrap();
    let mut byte = [0];
    let read = timeout(Duration::from_secs(2), peer.read(&mut byte)).await;
    assert!(matches!(read, Ok(Ok(0) | Err(_))), "{read:?}");
    running.server.stop().await.unwrap();
}

#[tokio::test]
async fn a_device_admitted_while_running_can_connect() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let admit = Input::Admit {
        actor: actor("tablet"),
        label: "tablet".into(),
        can: vec![],
        key: Some(KEY),
    };
    assert!(running.server.inputs().send(admit));
    running.provider(turn_with_tool());
    // More than a peer may send before it has authenticated.
    let long = "x".repeat(10_000);
    running.provider(output(&long));
    let mut tablet = running.device("tablet");
    tablet.until_text(&long).await;
    running.server.stop().await.unwrap();
}

/// More commands at once than the host queues answers for.
/// RIG-EVT-006.
#[tokio::test]
async fn a_burst_of_commands_is_answered_without_closing() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let mut phone = running.phone();
    running.provider(turn_with_tool());
    running.provider(output("x"));
    phone.until_text("x").await;
    for n in 0..500 {
        let command = phone.command(&format!("c{n}"), submit("busy"));
        phone.commands.send(command).unwrap();
    }
    let mut answers = 0;
    while answers < 500 {
        for seen in phone.watch(|_| true).await {
            match seen {
                Seen::Result(_) => answers += 1,
                Seen::Changed(replica) => {
                    assert!(!matches!(replica.sync(), Sync::Closed { .. }));
                }
            }
        }
    }
    running.server.stop().await.unwrap();
}

/// What the first run of the provider says.
fn says(signal: Signal) -> Input<Run> {
    Input::Provider(Run::Signal { run: 1, signal })
}

fn hello() -> ClientFrame {
    ClientFrame::Hello(Hello {
        schemas: vec![SCHEMA],
        client: "test".into(),
    })
}

/// The client here never closes its side.
#[tokio::test]
async fn the_host_ends_a_connection_that_it_has_closed() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let port = running.server.port().unwrap();
    let mut wrong = Wire::phone(port).await;
    wrong.send(&[hello(), hello()]).await;
    let closed = |reason| Some(HostFrame::Closed(Closed { reason }));
    let mut last = wrong.receive().await;
    if matches!(last, Some(HostFrame::Welcome(_))) {
        last = wrong.receive().await;
    }
    assert_eq!(last, closed(CloseReason::ProtocolError));
    assert_eq!(wrong.receive::<HostFrame>().await, None);

    let mut idle = Wire::phone(port).await;
    idle.send(&[hello()]).await;
    let welcome = idle.receive().await;
    assert!(matches!(welcome, Some(HostFrame::Welcome(_))));
    drop(wrong);
    let stop = tokio::spawn(running.server.stop());
    assert_eq!(idle.receive().await, closed(CloseReason::HostStopping));
    assert_eq!(idle.receive::<HostFrame>().await, None);
    drop(idle);
    stop.await.unwrap().unwrap();
}

/// The runtime of the first host gets to clean up only after the next host has
/// started. By then the files in the directory belong to the next one.
/// RIG-SES-001, RIG-SES-002.
#[test]
fn a_host_that_has_stopped_leaves_the_endpoint_of_the_next_one_alone() {
    let runtime = || {
        let mut builder = tokio::runtime::Builder::new_current_thread();
        builder.enable_all().build().unwrap()
    };
    for dropped in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("s");
        let (first, second) = (runtime(), runtime());
        let old = first.block_on(start(&directory));
        let session = old.session.clone();
        let new = second.block_on(async {
            if dropped {
                drop(old.server);
            } else {
                old.server.stop().await.unwrap();
            }
            let free = async {
                while FsDisk::open(&directory).is_err() {
                    sleep(Duration::from_millis(5)).await;
                }
            };
            timeout(Duration::from_secs(10), free).await.unwrap();
            start(&directory).await
        });
        assert_eq!(new.session, session);
        first.block_on(async { sleep(A_WHILE).await });
        drop(first);
        second.block_on(async {
            let mut terminal = new.terminal();
            terminal
                .until("the session", |replica, _| *replica.sync() == Sync::Live)
                .await;
            new.server.stop().await.unwrap();
        });
    }
}

/// A session directory that reports, when it is let go, whether a client would
/// still find the host there. Its lock is released right after that.
struct Watched {
    disk: FsDisk,
    directory: PathBuf,
    fails: Arc<AtomicBool>,
    found: mpsc::Sender<Vec<&'static str>>,
}

impl Drop for Watched {
    fn drop(&mut self) {
        let mut names = vec!["sock", "endpoint.json"];
        names.retain(|name| {
            let found = self.directory.join(name).symlink_metadata();
            found.is_ok_and(|found| !found.is_dir())
        });
        let _ = self.found.send(names);
    }
}

impl Disk for Watched {
    fn list(&mut self) -> io::Result<Vec<String>> {
        self.disk.list()
    }
    fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        self.disk.read(name)
    }
    fn write(&mut self, name: &str, offset: u64, bytes: &[u8]) -> io::Result<()> {
        if self.fails.load(Ordering::SeqCst) {
            return Err(io::Error::other("no space"));
        }
        self.disk.write(name, offset, bytes)
    }
    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        self.disk.truncate(name, len)
    }
    fn sync(&mut self, name: &str) -> io::Result<()> {
        self.disk.sync(name)
    }
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.disk.rename(from, to)
    }
    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.disk.remove(name)
    }
    fn sync_dir(&mut self) -> io::Result<()> {
        self.disk.sync_dir()
    }
}

/// However the host ends. Otherwise it could remove the files of the next one.
/// RIG-SES-001, RIG-SES-002.
#[tokio::test]
async fn the_endpoint_is_gone_before_the_session_is_released() {
    for end in ["stop", "drop", "failure", "panic", "failed start"] {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("s");
        let fails = Arc::new(AtomicBool::new(false));
        let (found, at_release) = mpsc::channel();
        let disk = Watched {
            disk: FsDisk::open(&directory).unwrap(),
            directory: directory.clone(),
            fails: fails.clone(),
            found,
        };
        if end == "failed start" {
            // The socket is there by the time this gets in the way.
            std::fs::create_dir(directory.join("endpoint.json")).unwrap();
        }
        let host: Host<Session, _> =
            Host::open(disk, random_ids(), Limits::default(), 1000).unwrap();
        let started = Server::start(host, &directory, true, move |effect| {
            assert!(
                end != "panic" || matches!(effect, Task::StartRun { .. }),
                "on purpose"
            );
        });
        let started = started.await;
        let starts = || {
            let label = "Fake provider".to_owned();
            Input::Provider(Run::Start(Start {
                label,
                ..Start::default()
            }))
        };
        if end == "failed start" {
            assert!(started.is_err());
        } else {
            let mut server = started.unwrap();
            assert!(directory.join("endpoint.json").exists());
            assert!(at_release.try_recv().is_err());
            match end {
                "stop" => server.stop().await.unwrap(),
                "drop" => drop(server),
                "failure" => {
                    fails.store(true, Ordering::SeqCst);
                    server.inputs().send(starts());
                    server.failed().await;
                }
                _ => {
                    let inputs = server.inputs();
                    inputs.send(starts());
                    let signals = [ready(), turn_with_tool(), approval_with(None)];
                    for signal in signals.concat() {
                        inputs.send(says(signal));
                    }
                    server.failed().await;
                }
            }
        }
        let left = at_release.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(left, [""; 0], "{end}");
    }
}

/// Input that the host never reads must not cost the client the reason. Repeated,
/// because it depends on timing and on the platform.
#[tokio::test]
async fn a_slow_client_still_learns_why_it_was_closed() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let port = running.server.port().unwrap();
    for round in 0..20 {
        let mut phone = Wire::phone(port).await;
        phone.send(&vec![hello(); 50]).await;
        sleep(Duration::from_millis(20)).await;
        let mut last = None;
        while let Some(frame) = phone.receive::<HostFrame>().await {
            last = Some(frame);
        }
        let reason = CloseReason::ProtocolError;
        assert_eq!(last, Some(HostFrame::Closed(Closed { reason })), "{round}");
    }
    running.server.stop().await.unwrap();
}

#[tokio::test]
async fn a_client_that_has_left_does_not_delay_the_stop() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let mut phone = running.phone();
    running.provider(turn_with_tool());
    running.provider(output("x"));
    phone.until_text("x").await;
    drop(phone.commands);
    phone.end.await.unwrap();
    sleep(A_WHILE).await;
    let started = std::time::Instant::now();
    running.server.stop().await.unwrap();
    // The host waits up to a second for clients that are still there.
    assert!(started.elapsed() < Duration::from_millis(900));
}

#[tokio::test]
async fn a_provider_is_not_left_waiting_when_the_host_stops() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let inputs = running.server.inputs();
    for signal in turn_with_tool() {
        inputs.send(says(signal));
    }
    let (tell, ended) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        while inputs.send(says(output("x").remove(0))) {}
        let _ = tell.send(());
    });
    sleep(A_WHILE).await;
    running.server.stop().await.unwrap();
    timeout(Duration::from_secs(5), ended)
        .await
        .expect("the provider is still waiting")
        .unwrap();
}

/// Another process took over the port. It holds no key, so nothing it says
/// counts, not even that the phone was revoked.
/// RIG-AUTH-004.
#[tokio::test]
async fn an_impostor_cannot_make_a_client_give_up() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let target = Target::Loopback {
        port: listener.local_addr().unwrap().port(),
        device: actor("phone"),
        key: KEY,
    };
    let phone = Remote::attach(target, SessionId::new("s1").unwrap());
    for _ in 0..2 {
        let mut wire = Wire::accept_unproven(&listener).await;
        let opening = wire.receive().await;
        assert!(matches!(opening, Some(FromClient::Auth { .. })));
        let guess = Bytes32([1; 32]);
        let challenge = FromHost::Challenge {
            nonce: guess,
            proof: guess,
        };
        let reason = "revoked".into();
        wire.send(&[challenge, FromHost::Closed { reason }]).await;
        // It gets no proof, and the client comes back later.
        assert_eq!(wire.receive::<FromClient>().await, None);
    }
    assert!(!phone.end.is_finished());
}

/// Every connection starts with a hello and carries only what was sent on it.
#[tokio::test]
async fn a_lost_connection_is_reported_and_made_again() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let target = Target::Loopback {
        port: listener.local_addr().unwrap().port(),
        device: actor("phone"),
        key: KEY,
    };
    let (deliver, mut incoming) = unbounded_channel();
    let connection = Connection::start(target, move |frame| deliver.send(frame).is_ok()).unwrap();
    let detach = |session: &str| {
        ClientFrame::Detach(Detach {
            session: SessionId::new(session).unwrap(),
        })
    };
    let not_connected = std::io::ErrorKind::NotConnected;
    assert_eq!(
        connection.send(&detach("early")).unwrap_err().kind(),
        not_connected
    );

    let welcome = HostFrame::Welcome(Welcome {
        schema: SCHEMA,
        actor: actor("phone"),
    });
    for round in ["first", "second"] {
        let mut wire = Wire::accept(&listener).await;
        assert!(matches!(wire.receive().await, Some(ClientFrame::Hello(_))));
        wire.send(std::slice::from_ref(&welcome)).await;
        let Some(Incoming::Frame(frame)) = incoming.recv().await else {
            panic!("no welcome in the {round} connection");
        };
        assert_eq!(*frame, welcome);
        connection.send(&detach(round)).unwrap();
        assert_eq!(wire.receive().await, Some(detach(round)));
        drop(wire);
        assert!(matches!(
            incoming.recv().await,
            Some(Incoming::Disconnected)
        ));
        assert_eq!(
            connection.send(&detach("late")).unwrap_err().kind(),
            not_connected
        );
    }

    // A close is delivered once, as such, and is followed by another attempt.
    let mut wire = Wire::accept(&listener).await;
    // Hanging up on unread input can destroy the last frame, at least on
    // Windows. The host avoids that too.
    assert!(matches!(wire.receive().await, Some(ClientFrame::Hello(_))));
    let closed = HostFrame::Closed(Closed {
        reason: CloseReason::TooSlow,
    });
    wire.send(std::slice::from_ref(&closed)).await;
    drop(wire);
    let Some(Incoming::Frame(frame)) = incoming.recv().await else {
        panic!("no close");
    };
    assert_eq!(*frame, closed);
    let mut wire = Wire::accept(&listener).await;
    assert!(incoming.try_recv().is_err());

    // Leaving still delivers what was handed over.
    wire.send(std::slice::from_ref(&welcome)).await;
    incoming.recv().await.unwrap();
    connection.send(&detach("last")).unwrap();
    drop(connection);
    // Written by now, and not only soon, because the process may exit next.
    let ended = tokio::sync::mpsc::error::TryRecvError::Disconnected;
    assert_eq!(incoming.try_recv().unwrap_err(), ended);
    assert!(matches!(wire.receive().await, Some(ClientFrame::Hello(_))));
    assert_eq!(wire.receive().await, Some(detach("last")));
    assert_eq!(wire.receive::<ClientFrame>().await, None);
}

/// A process may exit right after it lets go of a connection. Repeated, because it
/// depends on timing.
#[tokio::test]
async fn leaving_waits_until_everything_is_written() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let welcome = HostFrame::Welcome(Welcome {
        schema: SCHEMA,
        actor: actor("phone"),
    });
    for round in 0..20 {
        let target = Target::Loopback {
            port: listener.local_addr().unwrap().port(),
            device: actor("phone"),
            key: KEY,
        };
        let (deliver, mut incoming) = unbounded_channel();
        let connection =
            Connection::start(target, move |frame| deliver.send(frame).is_ok()).unwrap();
        let mut wire = Wire::accept(&listener).await;
        wire.send(std::slice::from_ref(&welcome)).await;
        incoming.recv().await.unwrap();
        for n in 0..200 {
            connection.send(&ClientFrame::Ping(Ping { n })).unwrap();
        }
        drop(connection);
        let ended = tokio::sync::mpsc::error::TryRecvError::Disconnected;
        assert_eq!(incoming.try_recv().unwrap_err(), ended, "{round}");
        assert!(matches!(wire.receive().await, Some(ClientFrame::Hello(_))));
        for n in 0..200 {
            let next = wire.receive().await;
            assert_eq!(next, Some(ClientFrame::Ping(Ping { n })), "{round}");
        }
        assert_eq!(wire.receive::<ClientFrame>().await, None, "{round}");
    }
}

/// Frames that were still waiting when the connection was lost. The view decides
/// again what to send, so an old one must not turn up on the next connection.
#[tokio::test]
async fn a_frame_is_not_carried_over_to_the_next_connection() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let target = Target::Loopback {
        port: listener.local_addr().unwrap().port(),
        device: actor("phone"),
        key: KEY,
    };
    let (welcomed, mut welcomes) = unbounded_channel();
    let (go_on, wait) = mpsc::channel::<()>();
    let connection = Connection::start(target, move |incoming| {
        if let Incoming::Frame(_) = incoming {
            welcomed.send(()).unwrap();
            let _ = wait.recv();
        }
        true
    })
    .unwrap();
    let welcome = HostFrame::Welcome(Welcome {
        schema: SCHEMA,
        actor: actor("phone"),
    });
    let mut wire = Wire::accept(&listener).await;
    wire.send(std::slice::from_ref(&welcome)).await;
    welcomes.recv().await.unwrap();
    let old = ClientFrame::Detach(Detach {
        session: SessionId::new("old").unwrap(),
    });
    for _ in 0..200 {
        connection.send(&old).unwrap();
    }
    drop(wire);
    drop(go_on);

    let mut wire = Wire::accept(&listener).await;
    assert!(matches!(wire.receive().await, Some(ClientFrame::Hello(_))));
    wire.send(&[welcome]).await;
    welcomes.recv().await.unwrap();
    drop(connection);
    assert_eq!(wire.receive::<ClientFrame>().await, None);
}

/// Otherwise the view would attach at the same position and get it again.
#[tokio::test]
async fn a_view_is_told_about_a_frame_that_cannot_be_read() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let target = Target::Loopback {
        port: listener.local_addr().unwrap().port(),
        device: actor("phone"),
        key: KEY,
    };
    let session = SessionId::new("s").unwrap();
    let incarnation = IncarnationId::new("i").unwrap();
    let _phone = Remote::attach(target, session.clone());
    let welcome = HostFrame::Welcome(Welcome {
        schema: SCHEMA,
        actor: actor("phone"),
    });
    let body = SessionCreated { title: None }.into();
    let sequence = 1;
    let cursor = Cursor {
        incarnation: incarnation.clone(),
        sequence,
    };
    let id = EventId::new("e1").unwrap();
    let event = Event::new(session.clone(), cursor, id, 1, &body, true);
    let unreadable = serde_json::json!({"kind": "event", "body": {"cursor": null}});
    // Nothing yet, then the position after the one event, then none again.
    for named in [None, Some(1), None] {
        let mut wire = Wire::accept(&listener).await;
        assert!(matches!(wire.receive().await, Some(ClientFrame::Hello(_))));
        wire.send(std::slice::from_ref(&welcome)).await;
        let Some(ClientFrame::Attach(attach)) = wire.receive().await else {
            panic!("no attach");
        };
        let position = attach.after.map(|after| after.cursor.sequence);
        assert_eq!(position, named);
        let attached = HostFrame::Attached(Attached {
            session: session.clone(),
            attach: attach.attach,
            incarnation: incarnation.clone(),
            head: 1 + named.unwrap_or(0),
            next: Next::Events,
        });
        wire.send(std::slice::from_ref(&attached)).await;
        if named.is_none() {
            let event = HostFrame::Event(event.clone());
            wire.send(&[event, HostFrame::Ping(Ping { n: 1 })]).await;
            // It has read both of them.
            assert!(matches!(wire.receive().await, Some(ClientFrame::Pong(_))));
        } else {
            wire.send(std::slice::from_ref(&unreadable)).await;
            assert!(wire.receive::<ClientFrame>().await.is_none());
        }
    }
}

/// A reason that the client does not know may be about its access.
/// RIG-AUTH-002.
#[tokio::test]
async fn a_client_comes_back_only_after_a_reason_that_can_pass() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let target = Target::Loopback {
        port: listener.local_addr().unwrap().port(),
        device: actor("phone"),
        key: KEY,
    };
    let session = SessionId::new("s").unwrap();
    let phone = Remote::attach(target, session);
    let later = CloseReason::Other("a_later_reason".into());
    for reason in [CloseReason::TooSlow, CloseReason::HostStopping, later] {
        let accepted = timeout(Duration::from_secs(5), Wire::accept(&listener)).await;
        let mut wire = accepted.expect("the client stays away");
        assert!(matches!(wire.receive().await, Some(ClientFrame::Hello(_))));
        wire.send(&[HostFrame::Closed(Closed { reason })]).await;
    }
    let end = timeout(Duration::from_secs(5), phone.end).await;
    let end = end.expect("the client tries again").unwrap();
    assert_eq!(end, Some(CloseReason::Other("a_later_reason".into())));
}

#[tokio::test]
async fn leaving_does_not_wait_for_a_host_that_is_down() {
    let root = tempfile::tempdir().unwrap();
    assert!(Target::local(root.path()).is_err());
    let target = Target::Directory {
        directory: root.path().to_owned(),
        session: SessionId::new("s1").unwrap(),
    };
    let connection = Connection::start(target, |_| true).unwrap();
    // Long enough to be between two attempts.
    sleep(A_WHILE).await;
    let started = std::time::Instant::now();
    drop(connection);
    assert!(started.elapsed() < Duration::from_millis(500));
}

/// The view knows which session it shows, so another one must not turn up.
#[tokio::test]
async fn a_client_does_not_connect_to_another_session() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    let (deliver, mut incoming) = unbounded_channel();
    let target = Target::Directory {
        directory,
        session: SessionId::new("another").unwrap(),
    };
    let connection = Connection::start(target, move |frame| deliver.send(frame).is_ok()).unwrap();
    assert!(timeout(A_WHILE, incoming.recv()).await.is_err());
    drop(connection);
    running.server.stop().await.unwrap();
}
