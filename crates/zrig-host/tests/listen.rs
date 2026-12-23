//! Who gets past the listeners (RIG-PRIV-001, RIG-AUTH-002).

use std::io::ErrorKind;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use zrig_client::auth::{Bytes32, ClientAuth, Endpoint, FromHost, Key};
use zrig_client::frame::{Decoder, MAX_TO_CLIENT, encode};
use zrig_host::listen::{Local, Loopback};
use zrig_proto::SessionId;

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

/// RIG-AUTH-004.
#[cfg(unix)]
#[tokio::test]
async fn a_local_client_is_admitted_by_its_user() {
    let root = tempfile::tempdir().unwrap();
    // Left behind by a host that was killed.
    drop(std::os::unix::net::UnixListener::bind(root.path().join("sock")).unwrap());
    let (mut listener, found) = Local::bind(root.path(), &SessionId::new("s1").unwrap()).unwrap();
    let mut stream = tokio::net::UnixStream::connect(root.path().join("sock"))
        .await
        .unwrap();
    stream
        .write_all(&encode(b"{}", 100).unwrap())
        .await
        .unwrap();
    let mut peer = listener
        .accept()
        .await
        .unwrap()
        .authenticate(find)
        .await
        .unwrap();
    assert_eq!(peer.device_id, "local");
    // There is no exchange. What the client sends is the session protocol.
    let mut buffer = [0; 64];
    let read = peer.stream.read(&mut buffer).await.unwrap();
    peer.decoder.push(&buffer[..read]);
    assert_eq!(peer.decoder.next().unwrap().as_deref(), Some(&b"{}"[..]));
    // Another host may be there by the time the listener goes.
    drop(listener);
    for name in ["sock", "endpoint.json"] {
        assert!(root.path().join(name).exists(), "{name}");
    }
    drop(found);
    for name in ["sock", "endpoint.json"] {
        assert!(!root.path().join(name).exists(), "{name}");
    }
}

/// RIG-AUTH-004.
#[cfg(windows)]
#[tokio::test]
async fn a_local_client_is_admitted_by_the_key_in_the_session_directory() {
    use tokio::net::windows::named_pipe::ClientOptions;
    let root = tempfile::tempdir().unwrap();
    let (mut listener, _found) = Local::bind(root.path(), &SessionId::new("s1").unwrap()).unwrap();
    let text = std::fs::read_to_string(root.path().join("endpoint.json")).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let name = json["pipe"].as_str().unwrap().to_owned();
    let key: Key = serde_json::from_value(json["key"].clone()).unwrap();
    let expected = listener.key();
    // Two clients, because each connection uses up a pipe instance.
    for _ in 0..2 {
        let client = async {
            let mut stream = ClientOptions::new().open(&name).unwrap();
            let at = Endpoint::Pipe(name.clone());
            let (auth, opening) = ClientAuth::open("local".into(), key, NONCE, at);
            stream.write_all(&frame(&opening)).await.unwrap();
            let challenge = receive(&mut stream).await.unwrap();
            stream
                .write_all(&frame(&auth.answer(&challenge).unwrap()))
                .await
                .unwrap();
            stream
        };
        let host = async {
            let pending = listener.accept().await.unwrap();
            pending
                .authenticate(|id| (id == "local").then_some(expected))
                .await
        };
        let (peer, _stream) = tokio::join!(host, client);
        assert_eq!(peer.unwrap().device_id, "local");
    }
}
