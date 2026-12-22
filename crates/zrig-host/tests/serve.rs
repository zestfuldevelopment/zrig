//! A running host and real clients over real sockets.

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use support::running::*;
use support::*;
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::{sleep, timeout};
use zrig_client::auth::{Bytes32, FromClient, FromHost};
use zrig_client::connect::{Target, Update, run};
use zrig_core::Sync;
use zrig_host::host::Input;
use zrig_proto::*;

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
            let reason = CloseReason::HostStopping;
            *replica.sync() == Sync::Closed { reason }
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
    running.provider(output(" three"));
    terminal.until_text("one two three").await;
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

/// Long enough for a client to attach if anything lets it.
const A_WHILE: Duration = Duration::from_millis(300);

#[tokio::test]
async fn strangers_who_say_nothing_do_not_keep_a_local_client_out() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("s");
    let running = start(&directory).await;
    let port = running.server.port().unwrap();
    let mut strangers = Vec::new();
    for _ in 0..16 {
        strangers.push(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
    }
    sleep(A_WHILE).await;
    let mut phone = Remote::attach(running.phone());
    let mut terminal = Remote::attach(Target::Directory(directory));
    running.provider(turn_with_tool());
    running.provider(output("x"));
    terminal.until_text("x").await;
    // The phone waits its turn on the listener that they occupy.
    assert!(timeout(A_WHILE, phone.until_text("x")).await.is_err());
    drop(strangers);
    phone.until_text("x").await;
    running.server.stop().await.unwrap();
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
        let mut phone = Remote::attach(running.phone());
        phone.until_text("x").await;
        phones.push(phone);
    }
    let mut one_more = Remote::attach(running.phone());
    assert!(timeout(A_WHILE, one_more.until_text("x")).await.is_err());
    // Not for the other listener.
    let mut terminal = Remote::attach(Target::Directory(directory));
    terminal.until_text("x").await;
    phones.pop().unwrap().end.abort();
    one_more.until_text("x").await;
    running.server.stop().await.unwrap();
}

/// The host is held up in its effects callback, as it would be by a slow disk.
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
    inputs.send(Input::Provider(turn_with_tool()));
    let sent = Arc::new(AtomicUsize::new(1));
    let provider = {
        let (sent, inputs) = (sent.clone(), inputs.clone());
        std::thread::spawn(move || {
            for _ in 1..3_000 {
                assert!(inputs.send(Input::Provider(output("x"))));
                sent.fetch_add(1, Ordering::SeqCst);
            }
        })
    };
    sleep(A_WHILE).await;
    assert_eq!(sent.load(Ordering::SeqCst), 1_024);
    drop(hold);
    let mut terminal = Remote::attach(Target::Directory(directory));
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
    let mut tablet = Remote::attach(Target::Loopback {
        port: running.server.port().unwrap(),
        session: running.session.clone(),
        device: actor("tablet"),
        key: KEY,
    });
    tablet.until_text(&long).await;
    running.server.stop().await.unwrap();
}

/// More commands at once than the host queues answers for.
#[tokio::test]
async fn a_burst_of_commands_is_answered_without_closing() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let mut phone = Remote::attach(running.phone());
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

fn hello() -> ClientFrame {
    ClientFrame::Hello(Hello {
        schemas: vec![SCHEMA],
        client: "test".into(),
        credential: None,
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

#[tokio::test]
async fn a_client_that_has_left_does_not_delay_the_stop() {
    let root = tempfile::tempdir().unwrap();
    let running = start(&root.path().join("s")).await;
    let mut phone = Remote::attach(running.phone());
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
    inputs.send(Input::Provider(turn_with_tool()));
    let (tell, ended) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        while inputs.send(Input::Provider(output("x"))) {}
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
#[tokio::test]
async fn an_impostor_cannot_make_a_client_give_up() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let phone = Remote::attach(Target::Loopback {
        port: listener.local_addr().unwrap().port(),
        session: SessionId::new("s1").unwrap(),
        device: actor("phone"),
        key: KEY,
    });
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

/// A host that loses an event, then the connection.
#[tokio::test]
async fn a_client_recovers_from_a_gap_and_from_a_lost_connection() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let session = SessionId::new("s1").unwrap();
    let mut phone = Remote::attach(Target::Loopback {
        port: listener.local_addr().unwrap().port(),
        session: session.clone(),
        device: actor("phone"),
        key: KEY,
    });
    let incarnation = IncarnationId::new("i1").unwrap();
    let event = |sequence, body: EventBody| {
        let cursor = Cursor {
            incarnation: incarnation.clone(),
            sequence,
        };
        let id = EventId::new(format!("e{sequence}")).unwrap();
        HostFrame::Event(Event::new(session.clone(), cursor, id, 1, &body))
    };
    let attached = |head| {
        HostFrame::Attached(Attached {
            session: session.clone(),
            incarnation: incarnation.clone(),
            head,
            next: Next::Events,
        })
    };
    let events = [
        event(1, SessionCreated { title: None }.into()),
        event(2, turn_with_tool().remove(0)),
        event(3, turn_with_tool().remove(1)),
    ];
    let result = HostFrame::Result(CommandResult {
        session: session.clone(),
        command: CommandId::new("c1").unwrap(),
        outcome: Outcome::Accepted,
        sequence: Some(3),
    });
    let after = |frame: Option<ClientFrame>| match frame {
        Some(ClientFrame::Attach(attach)) => attach.after.map(|after| after.cursor.sequence),
        other => panic!("expected an attach, not {other:?}"),
    };

    let mut wire = Wire::accept(&listener).await;
    let hello = wire.receive().await;
    assert!(matches!(hello, Some(ClientFrame::Hello(_))));
    assert_eq!(after(wire.receive().await), None);
    let [first, second, third] = events;
    wire.send(&[attached(3), first, third.clone()]).await;
    assert_eq!(after(wire.receive().await), Some(1));
    wire.send(&[attached(3), second, third, result]).await;

    // The view has every event that explains a result before the result.
    let mut shown = 0;
    for seen in phone.watch(|seen| matches!(seen, Seen::Result(_))).await {
        match seen {
            Seen::Changed(replica) => shown = replica.cursor().map_or(0, |c| c.sequence),
            Seen::Result(result) => assert_eq!(result.sequence, Some(shown)),
        }
    }

    drop(wire);
    let disconnected = Sync::Closed {
        reason: CloseReason::Disconnected,
    };
    phone
        .watch(|seen| matches!(seen, Seen::Changed(replica) if *replica.sync() == disconnected))
        .await;
    let mut wire = Wire::accept(&listener).await;
    let _: Option<ClientFrame> = wire.receive().await;
    assert_eq!(after(wire.receive().await), Some(3));
}
