//! Who gets past the listeners (RIG-PRIV-001, RIG-AUTH-002).

use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use zrig_client::auth::{Bytes32, ClientAuth, Endpoint, FromClient, FromHost, Key, shown_name};
use zrig_client::connect::{Connection, Incoming, Target};
use zrig_client::frame::{Decoder, MAX_TO_CLIENT, encode};
use zrig_host::listen::{Local, Loopback};
use zrig_proto::{CloseReason, Closed, HostFrame, SessionId};

const KEY: Key = Key(Bytes32([5; 32]));
const NONCE: Bytes32 = Bytes32([6; 32]);

fn find(id: &str) -> Option<Key> {
    (id == "phone").then_some(KEY)
}

fn frame(message: &impl serde::Serialize) -> Vec<u8> {
    encode(&serde_json::to_vec(message).unwrap(), MAX_TO_CLIENT).unwrap()
}

/// The next message, or `None` once the host has closed the connection.
async fn receive(stream: &mut (impl AsyncReadExt + Unpin)) -> Option<FromHost> {
    let mut decoder = Decoder::new(MAX_TO_CLIENT);
    let mut byte = [0; 1];
    loop {
        if let Some(frame) = decoder.next().unwrap() {
            return Some(serde_json::from_slice(&frame).unwrap());
        }
        match stream.read(&mut byte).await {
            Ok(1) => decoder.push(&byte),
            _ => return None,
        }
    }
}

/// Where the host has asked its clients to make a file.
fn shown_in(directory: &Path) -> std::path::PathBuf {
    let text = std::fs::read_to_string(directory.join("endpoint.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json["shown"].as_str().unwrap().into()
}

/// RIG-AUTH-004.
#[tokio::test]
async fn loopback_admits_only_a_device_that_holds_its_key() {
    let listener = Loopback::bind().await.unwrap();
    let port = listener.port().unwrap();
    for (device, client_key, admitted) in [
        ("phone", KEY, true),
        ("phone", Key(NONCE), false),
        ("stranger", KEY, false),
    ] {
        let client = async {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let at = Endpoint::Loopback(port);
            let (auth, opening) = ClientAuth::open(device.into(), client_key, NONCE, at);
            stream.write_all(&frame(&opening)).await.unwrap();
            let challenge = receive(&mut stream).await.unwrap();
            let answer = auth.answer(&challenge);
            assert_eq!(answer.is_ok(), admitted, "{device}");
            // A client that ignores the bad proof is still refused.
            let proof = answer.unwrap_or(zrig_client::auth::FromClient::Proof { proof: NONCE });
            let mut last = frame(&proof);
            last.extend(encode(b"{\"early\":true}", 100).unwrap());
            stream.write_all(&last).await.unwrap();
            if !admitted {
                let refusal = receive(&mut stream).await;
                assert_eq!(
                    refusal,
                    Some(FromHost::Closed {
                        reason: "unauthorized".into()
                    })
                );
                assert_eq!(receive(&mut stream).await, None);
            }
            stream
        };
        let host = async { listener.accept().await.unwrap().authenticate(find).await };
        let (host, _stream) = tokio::join!(host, client);
        match host {
            Ok(mut peer) => {
                assert!(admitted);
                assert_eq!(peer.device_id, "phone");
                // What the client sent behind its proof is not lost.
                while peer.decoder.next().unwrap().as_deref() != Some(b"{\"early\":true}") {
                    let mut buffer = [0; 64];
                    let read = peer.stream.read(&mut buffer).await.unwrap();
                    assert!(read > 0);
                    peer.decoder.push(&buffer[..read]);
                }
            }
            Err(error) => {
                assert!(!admitted, "{error}");
                assert_eq!(error.kind(), ErrorKind::PermissionDenied);
            }
        }
    }
}

/// RIG-AUTH-004.
#[tokio::test]
async fn a_web_page_learns_nothing_from_the_loopback_port() {
    let listener = Loopback::bind().await.unwrap();
    let port = listener.port().unwrap();
    let client = async {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream
            .write_all(b"POST / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n{}")
            .await
            .unwrap();
        let mut answer = Vec::new();
        // The host may reset the connection, because it never read the rest.
        let _ = stream.read_to_end(&mut answer).await;
        assert_eq!(answer, b"");
    };
    let host = async {
        listener
            .accept()
            .await
            .unwrap()
            .authenticate(find)
            .await
            .err()
            .unwrap()
    };
    let (error, ()) = tokio::join!(host, client);
    assert_eq!(error.kind(), ErrorKind::InvalidData);
}

/// RIG-AUTH-004.
#[tokio::test(start_paused = true)]
async fn a_silent_connection_is_dropped() {
    let listener = Loopback::bind().await.unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", listener.port().unwrap()))
        .await
        .unwrap();
    let start = tokio::time::Instant::now();
    let error = listener
        .accept()
        .await
        .unwrap()
        .authenticate(find)
        .await
        .err()
        .unwrap();
    assert_eq!(error.kind(), ErrorKind::TimedOut);
    assert_eq!(start.elapsed().as_secs(), 5);
    let closed = tokio::time::timeout(Duration::from_secs(60), receive(&mut stream)).await;
    assert_eq!(closed.unwrap(), None);
}

/// Where the host wants to see a file, and the name that it asks for.
async fn asked(
    stream: &mut (impl AsyncReadExt + AsyncWriteExt + Unpin),
    directory: &Path,
    at: &Endpoint,
) -> std::path::PathBuf {
    stream.write_all(&frame(&FromClient::Ask {})).await.unwrap();
    let Some(FromHost::Show { nonce }) = receive(stream).await else {
        panic!("it asks for a file");
    };
    shown_in(directory).join(shown_name(&nonce, at))
}

/// The socket in this directory, as both sides see it.
#[cfg(unix)]
fn socket(directory: &Path) -> Endpoint {
    Endpoint::Socket(directory.canonicalize().unwrap())
}

/// RIG-AUTH-004, RIG-AUTH-003.
#[cfg(unix)]
#[tokio::test]
async fn a_local_client_is_admitted_by_its_user_and_a_file() {
    let root = tempfile::tempdir().unwrap();
    // Left behind by a host that was killed.
    drop(std::os::unix::net::UnixListener::bind(root.path().join("sock")).unwrap());
    let session = SessionId::new("s1").unwrap();
    let killed = Local::bind(root.path(), &session).unwrap();
    let left = shown_in(root.path());
    drop(killed);
    std::fs::create_dir(&left).unwrap();
    std::fs::write(left.join("left"), "").unwrap();
    let (mut listener, found) = Local::bind(root.path(), &SessionId::new("s1").unwrap()).unwrap();
    assert_eq!(std::fs::read_dir(&left).unwrap().count(), 0);
    let mut stream = tokio::net::UnixStream::connect(root.path().join("sock"))
        .await
        .unwrap();
    let client = async {
        // The system can clear the folder while the host runs.
        let file = asked(&mut stream, root.path(), &socket(root.path())).await;
        std::fs::write(file, "").unwrap();
        let mut both = frame(&FromClient::Shown {});
        both.extend(encode(b"{}", 100).unwrap());
        stream.write_all(&both).await.unwrap();
    };
    std::fs::remove_dir(&left).unwrap();
    let host = async { listener.accept().await.unwrap().authenticate(find).await };
    let (peer, ()) = tokio::join!(host, client);
    let mut peer = peer.unwrap();
    assert_eq!(peer.device_id, "local");
    assert_eq!(std::fs::read_dir(&left).unwrap().count(), 0, "it stays");
    // What the client sent behind it is the session protocol.
    let next = match peer.decoder.next().unwrap() {
        Some(next) => next,
        None => {
            let mut buffer = [0; 64];
            let read = peer.stream.read(&mut buffer).await.unwrap();
            peer.decoder.push(&buffer[..read]);
            peer.decoder.next().unwrap().unwrap()
        }
    };
    assert_eq!(next, b"{}");
    // Another host may be there by the time the listener goes.
    drop(listener);
    let names = [
        root.path().join("sock"),
        root.path().join("endpoint.json"),
        left,
    ];
    assert!(names.iter().all(|name| name.exists()));
    drop(found);
    assert!(!names.iter().any(|name| name.exists()));
}

/// RIG-AUTH-003: a command in a provider's sandbox has the same user and can read every
/// file, but it cannot write here.
#[cfg(unix)]
#[tokio::test]
async fn whoever_cannot_write_beside_the_host_is_refused() {
    type Way = fn(&Path, &Path);
    let ways: [(&str, Way); 5] = [
        ("says that it has, and has not", |_, _| {}),
        ("a name of its own", |file, _| {
            std::fs::write(file.with_file_name("x"), "").unwrap();
        }),
        ("a name that was asked of somebody else", |file, other| {
            std::fs::write(other, "").unwrap();
            assert_ne!(file, other);
        }),
        ("a link", |file, _| {
            std::os::unix::fs::symlink("/etc/hostname", file).unwrap();
        }),
        ("a folder", |file, _| std::fs::create_dir(file).unwrap()),
    ];
    for (name, way) in ways {
        let root = tempfile::tempdir().unwrap();
        let session = SessionId::new("s1").unwrap();
        let (mut listener, _found) = Local::bind(root.path(), &session).unwrap();
        let connect = || tokio::net::UnixStream::connect(root.path().join("sock"));
        let (mut other, mut stream) = (connect().await.unwrap(), connect().await.unwrap());
        let theirs = tokio::spawn(listener.accept().await.unwrap().authenticate(find));
        let theirs_file = asked(&mut other, root.path(), &socket(root.path())).await;
        let client = async {
            let file = asked(&mut stream, root.path(), &socket(root.path())).await;
            way(&file, &theirs_file);
            stream
                .write_all(&frame(&FromClient::Shown {}))
                .await
                .unwrap();
            receive(&mut stream).await
        };
        let host = async { listener.accept().await.unwrap().authenticate(find).await };
        let (peer, closed) = tokio::join!(host, client);
        assert!(peer.is_err(), "{name}");
        let reason = "unauthorized".into();
        assert_eq!(closed, Some(FromHost::Closed { reason }), "{name}");
        theirs.abort();
    }
}

/// RIG-AUTH-003: a client says which socket it talks to, so it lets nobody else in. Links on
/// the way to the host's own directory make no difference.
#[cfg(unix)]
#[tokio::test]
async fn a_client_answers_only_for_the_socket_that_it_talks_to() {
    let root = tempfile::tempdir().unwrap();
    let folder = |name: &str| {
        let folder = root.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        folder
    };
    let (its, another) = (folder("its"), folder("another"));
    let session = SessionId::new("s1").unwrap();
    let (mut listener, _found) = Local::bind(&its, &session).unwrap();
    std::fs::copy(its.join("endpoint.json"), another.join("endpoint.json")).unwrap();
    let between = tokio::net::UnixListener::bind(another.join("sock")).unwrap();
    let real = its.join("sock");
    tokio::spawn(async move {
        loop {
            let (mut client, _) = between.accept().await.unwrap();
            let mut host = tokio::net::UnixStream::connect(&real).await.unwrap();
            tokio::spawn(async move {
                let _ = tokio::io::copy_bidirectional(&mut client, &mut host).await;
            });
        }
    });
    let (link, around) = (root.path().join("link"), root.path().join("around"));
    std::os::unix::fs::symlink(&its, &link).unwrap();
    std::os::unix::fs::symlink(root.path(), &around).unwrap();
    for (directory, is_admitted) in [
        (its, true),
        (link, true),
        (around.join("its"), true),
        (another, false),
        (around.join("another"), false),
    ] {
        let view = Connection::start(Target::local(&directory).unwrap(), |_| true);
        let _view = view.unwrap();
        let peer = listener.accept().await.unwrap().authenticate(find).await;
        assert_eq!(peer.is_ok(), is_admitted, "{}", directory.display());
    }
}

/// RIG-AUTH-003: a view hears that it was refused, and not that the connection was lost,
/// although it says hello to a host that has closed already.
#[cfg(unix)]
#[tokio::test]
async fn a_refused_view_is_told_so_at_once() {
    for _ in 0..50 {
        let root = tempfile::tempdir().unwrap();
        let session = SessionId::new("s1").unwrap();
        let (mut listener, _found) = Local::bind(root.path(), &session).unwrap();
        // As if the client could not write there.
        let text = std::fs::read_to_string(root.path().join("endpoint.json")).unwrap();
        let mut json: serde_json::Value = serde_json::from_str(&text).unwrap();
        json["shown"] = root.path().join("nowhere").to_str().unwrap().into();
        std::fs::write(root.path().join("endpoint.json"), json.to_string()).unwrap();
        let (told, mut heard) = tokio::sync::mpsc::unbounded_channel();
        let target = Target::local(root.path()).unwrap();
        let view = Connection::start(target, move |incoming| told.send(incoming).is_ok());
        let _view = view.unwrap();
        let host = listener.accept().await.unwrap().authenticate(find).await;
        assert!(host.is_err());
        let first = heard.recv().await.unwrap();
        let Incoming::Frame(frame) = &first else {
            panic!("{first:?}");
        };
        let closed = HostFrame::Closed(Closed {
            reason: CloseReason::Unauthorized,
        });
        assert_eq!(**frame, closed);
        assert!(heard.recv().await.is_none(), "it would be the same again");
    }
}

/// RIG-PRO-002: a later zrig can refuse at the first step already, for good or for now.
#[cfg(unix)]
#[tokio::test]
async fn a_refusal_at_the_first_step_reaches_the_view() {
    let root = tempfile::tempdir().unwrap();
    let json = serde_json::json!({ "session": "s1", "shown": root.path() });
    std::fs::write(root.path().join("endpoint.json"), json.to_string()).unwrap();
    let host = tokio::net::UnixListener::bind(root.path().join("sock")).unwrap();
    let (told, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let target = Target::local(root.path()).unwrap();
    let view = Connection::start(target, move |incoming| told.send(incoming).is_ok());
    let _view = view.unwrap();
    // It comes again only after the first one, which is not about this client.
    for reason in [CloseReason::HostStopping, CloseReason::UnsupportedSchema] {
        let (mut stream, _) = host.accept().await.unwrap();
        let closed = Closed { reason };
        let words = frame(&HostFrame::Closed(closed.clone()));
        stream.write_all(&words).await.unwrap();
        // Before the client has asked, or after that.
        drop(stream);
        let first = heard.recv().await.unwrap();
        let Incoming::Frame(frame) = &first else {
            panic!("{first:?}");
        };
        assert_eq!(**frame, HostFrame::Closed(closed));
    }
    assert!(heard.recv().await.is_none(), "it would be the same again");
}

/// RIG-AUTH-003: whoever starts to talk without that is not heard. It may be an earlier
/// zrig, which stays away once it is told so (RIG-PRO-002).
#[cfg(unix)]
#[tokio::test]
async fn an_earlier_zrig_is_told_that_it_is_one() {
    use zrig_proto::{ClientFrame, Hello, SCHEMA};
    let root = tempfile::tempdir().unwrap();
    let session = SessionId::new("s1").unwrap();
    let (mut listener, _found) = Local::bind(root.path(), &session).unwrap();
    let hello = ClientFrame::Hello(Hello {
        schemas: vec![SCHEMA],
        client: "zrig 0.0.1".into(),
    });
    // The last one is known, but nothing that a client begins with.
    let firsts = [
        frame(&hello),
        encode(b"{}", 100).unwrap(),
        frame(&FromClient::Shown {}),
    ];
    for first in firsts {
        let mut stream = tokio::net::UnixStream::connect(root.path().join("sock"))
            .await
            .unwrap();
        stream.write_all(&first).await.unwrap();
        let host = listener.accept().await.unwrap().authenticate(find).await;
        assert!(host.is_err());
        let reason = CloseReason::UnsupportedSchema.to_string();
        let closed = receive(&mut stream).await;
        assert_eq!(closed, Some(FromHost::Closed { reason }));
        assert_eq!(receive(&mut stream).await, None);
    }
}

/// A host of an earlier zrig asks for nothing. The view says so and does not try for ever.
#[tokio::test]
async fn a_host_of_an_earlier_zrig_is_named() {
    let root = tempfile::tempdir().unwrap();
    let old = r#"{"session":"s1","pipe":"none","key":"KEY"}"#.replace("KEY", &"0".repeat(64));
    std::fs::write(root.path().join("endpoint.json"), old).unwrap();
    let (told, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let target = Target::local(root.path()).unwrap();
    let view = Connection::start(target, move |incoming| told.send(incoming).is_ok());
    let _view = view.unwrap();
    let first = heard.recv().await.unwrap();
    let Incoming::Frame(frame) = &first else {
        panic!("{first:?}");
    };
    let reason = CloseReason::UnsupportedSchema;
    assert_eq!(**frame, HostFrame::Closed(Closed { reason }));
    assert!(heard.recv().await.is_none(), "it would be the same again");
}

/// RIG-AUTH-004.
#[cfg(windows)]
#[tokio::test]
async fn a_local_client_is_admitted_by_the_key_in_the_session_directory_and_a_file() {
    use tokio::net::windows::named_pipe::ClientOptions;
    let root = tempfile::tempdir().unwrap();
    let (mut listener, _found) = Local::bind(root.path(), &SessionId::new("s1").unwrap()).unwrap();
    let text = std::fs::read_to_string(root.path().join("endpoint.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let name = json["pipe"].as_str().unwrap().to_owned();
    let key: Key = serde_json::from_value(json["key"].clone()).unwrap();
    let expected = listener.key();
    // Two clients, because each connection uses up a pipe instance.
    for writes in [true, false] {
        let client = async {
            let mut stream = ClientOptions::new().open(&name).unwrap();
            let at = Endpoint::Pipe(name.clone());
            let (auth, opening) = ClientAuth::open("local".into(), key, NONCE, at.clone());
            stream.write_all(&frame(&opening)).await.unwrap();
            let challenge = receive(&mut stream).await.unwrap();
            stream
                .write_all(&frame(&auth.answer(&challenge).unwrap()))
                .await
                .unwrap();
            // The second one holds the key and has made no file.
            let file = asked(&mut stream, root.path(), &at).await;
            if writes {
                std::fs::write(file, "").unwrap();
            }
            let shown = frame(&FromClient::Shown {});
            stream.write_all(&shown).await.unwrap();
            stream
        };
        let host = async {
            let pending = listener.accept().await.unwrap();
            pending
                .authenticate(|id| (id == "local").then_some(expected))
                .await
        };
        let (peer, _stream) = tokio::join!(host, client);
        assert_eq!(peer.is_ok_and(|peer| peer.device_id == "local"), writes);
    }
}
