//! Framing and authentication (RIG-PRIV-001, RIG-AUTH-002).

use serde::Deserialize;
use zrig_client::auth::{
    Bytes32, ClientAuth, CloseCode, Endpoint, FromClient, FromHost, HostAuth, Key, NotTheHost,
};
use zrig_client::frame::{Decoder, FrameError, MAX_UNAUTHENTICATED, encode};

#[test]
fn frames_survive_any_split() {
    let bodies = [&b"{}"[..], b"{\"a\":1}", b"x"];
    let stream: Vec<u8> = bodies
        .iter()
        .flat_map(|body| encode(body, 100).unwrap())
        .collect();
    for size in 1..=stream.len() {
        let mut decoder = Decoder::new(100);
        let mut found = Vec::new();
        for chunk in stream.chunks(size) {
            decoder.push(chunk);
            while let Some(frame) = decoder.next().unwrap() {
                found.push(frame);
            }
        }
        assert_eq!(found, bodies, "reads of {size}");
    }
}

#[test]
fn a_bad_length_fails_before_the_body_arrives() {
    let mut decoder = Decoder::new(10);
    decoder.push(&[0, 0, 0, 11]);
    assert_eq!(
        decoder.next(),
        Err(FrameError::TooLarge { len: 11, limit: 10 })
    );
    let mut decoder = Decoder::new(10);
    decoder.push(&[0, 0, 0, 0]);
    assert_eq!(decoder.next(), Err(FrameError::Empty));
    assert_eq!(
        encode(&[0; 11], 10),
        Err(FrameError::TooLarge { len: 11, limit: 10 })
    );
    assert_eq!(encode(&[], 10), Err(FrameError::Empty));
}

/// A web page can send HTTP, WebSocket upgrades and TLS to a loopback port.
#[test]
fn a_browser_is_refused_at_the_first_four_bytes() {
    for start in [
        "GET / HTTP/1.1",
        "POST / HTTP/1.1",
        "OPTIONS * HTTP/1.1",
        "PUT / HTTP/1.1",
        "\u{16}\u{3}\u{1}\u{2}",
    ] {
        for limit in [MAX_UNAUTHENTICATED, zrig_client::frame::MAX_TO_HOST] {
            let mut decoder = Decoder::new(limit);
            decoder.push(&start.as_bytes()[..4]);
            assert!(
                matches!(decoder.next(), Err(FrameError::TooLarge { .. })),
                "{start}"
            );
        }
    }
}

const KEY: Key = Key(Bytes32([1; 32]));
const RANDOM: [Bytes32; 2] = [Bytes32([2; 32]), Bytes32([3; 32])];
const NONCE: Bytes32 = Bytes32([4; 32]);

fn find(id: &str) -> Option<Key> {
    (id == "phone").then_some(KEY)
}

fn exchange(
    device: &str,
    key: Key,
    dialled: u16,
    listening: u16,
) -> Result<Result<(String, u32), CloseCode>, NotTheHost> {
    let (client, hello) = ClientAuth::hello(device.into(), key, NONCE, Endpoint::Loopback(dialled));
    let (host, challenge) =
        HostAuth::challenge(&hello, Endpoint::Loopback(listening), RANDOM, find).unwrap();
    Ok(host.verify(&client.answer(&challenge)?))
}

#[test]
fn both_sides_must_hold_the_key() {
    assert_eq!(
        exchange("phone", KEY, 5000, 5000),
        Ok(Ok(("phone".into(), 0)))
    );
    assert_eq!(
        exchange("phone", Key(Bytes32([9; 32])), 5000, 5000),
        Err(NotTheHost)
    );
    assert_eq!(exchange("stranger", KEY, 5000, 5000), Err(NotTheHost));
}

/// A process that took over the host's old port and passes everything on to the
/// new one gets nowhere, because the client proves the port it dialled.
#[test]
fn an_exchange_cannot_be_relayed_from_another_port() {
    assert_eq!(exchange("phone", KEY, 5000, 5001), Err(NotTheHost));
    // Even if the client did not check the host.
    let hello = FromClient::Hello {
        versions: vec![0],
        device_id: "phone".into(),
        nonce: NONCE,
    };
    let start = |port| HostAuth::challenge(&hello, Endpoint::Loopback(port), RANDOM, find).unwrap();
    let (client, _) = ClientAuth::hello("phone".into(), KEY, NONCE, Endpoint::Loopback(5000));
    let proof = client.answer(&start(5000).1).unwrap();
    assert_eq!(start(5000).0.verify(&proof), Ok(("phone".into(), 0)));
    assert_eq!(start(5001).0.verify(&proof), Err(CloseCode::Unauthorized));
}

#[test]
fn the_hosts_proof_cannot_be_sent_back_as_the_clients() {
    let hello = FromClient::Hello {
        versions: vec![0],
        device_id: "phone".into(),
        nonce: NONCE,
    };
    let (host, challenge) =
        HostAuth::challenge(&hello, Endpoint::Loopback(1), RANDOM, find).unwrap();
    let FromHost::Challenge { proof, .. } = challenge else {
        panic!("{challenge:?}")
    };
    assert_eq!(
        host.verify(&FromClient::Proof(proof)),
        Err(CloseCode::Unauthorized)
    );
}

#[test]
fn an_unknown_device_is_challenged_like_a_known_one() {
    let hello = |id: &str| FromClient::Hello {
        versions: vec![0],
        device_id: id.into(),
        nonce: NONCE,
    };
    let (host, challenge) =
        HostAuth::challenge(&hello("stranger"), Endpoint::Loopback(1), RANDOM, find).unwrap();
    assert!(matches!(challenge, FromHost::Challenge { .. }));
    assert_eq!(
        host.verify(&FromClient::Proof(NONCE)),
        Err(CloseCode::Unauthorized)
    );
}

#[test]
fn malformed_openings_are_refused() {
    let refused = |hello: FromClient| {
        HostAuth::challenge(&hello, Endpoint::Loopback(1), RANDOM, find).unwrap_err()
    };
    let hello = |versions: &[u32], id: &str| FromClient::Hello {
        versions: versions.to_vec(),
        device_id: id.into(),
        nonce: NONCE,
    };
    assert_eq!(refused(FromClient::Proof(NONCE)), CloseCode::Protocol);
    assert_eq!(refused(hello(&[7], "phone")), CloseCode::Version);
    for id in ["", "Phone", "a b", "a\0b", &"a".repeat(65)] {
        assert_eq!(refused(hello(&[0], id)), CloseCode::Protocol, "{id:?}");
    }
}

#[test]
fn messages_have_the_documented_shape() {
    let json = |message: &FromHost| serde_json::to_string(message).unwrap();
    assert_eq!(
        json(&FromHost::Close(CloseCode::Revoked)),
        r#"{"close":"revoked"}"#
    );
    assert_eq!(
        json(&FromHost::Welcome {
            version: 0,
            session_id: "s1".into()
        }),
        r#"{"welcome":{"version":0,"session_id":"s1"}}"#
    );
    let newer: FromHost = serde_json::from_str(r#"{"close":"moved"}"#).unwrap();
    let FromHost::Close(code) = newer else {
        panic!("{newer:?}")
    };
    assert_eq!(code, CloseCode::Other("moved".into()));
    assert!(code.may_reconnect());
    assert!(!CloseCode::Revoked.may_reconnect());
    let hello: FromClient = serde_json::from_str(&format!(
        r#"{{"hello":{{"versions":[0],"device_id":"phone","nonce":"{}"}}}}"#,
        "04".repeat(32)
    ))
    .unwrap();
    assert_eq!(
        hello,
        FromClient::Hello {
            versions: vec![0],
            device_id: "phone".into(),
            nonce: NONCE
        }
    );
    assert_eq!(format!("{KEY:?}"), "Key(..)");
}

#[derive(Deserialize)]
struct Vectors {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    key: Key,
    device_id: String,
    client_nonce: Bytes32,
    host_nonce: Bytes32,
    endpoint: At,
    host_proof: Bytes32,
    client_proof: Bytes32,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum At {
    Port(u16),
    Pipe(String),
}

/// The Swift client runs the same file. The proofs in it were computed by a
/// separate implementation.
#[test]
fn shared_vectors_match() {
    let vectors: Vectors =
        serde_json::from_str(include_str!("../fixtures/handshake-v0.json")).unwrap();
    assert!(!vectors.cases.is_empty());
    for case in vectors.cases {
        let endpoint = match case.endpoint {
            At::Port(port) => Endpoint::Loopback(port),
            At::Pipe(name) => Endpoint::Pipe(name),
        };
        let (client, hello) = ClientAuth::hello(
            case.device_id.clone(),
            case.key,
            case.client_nonce,
            endpoint.clone(),
        );
        let (host, challenge) =
            HostAuth::challenge(&hello, endpoint, [case.host_nonce, RANDOM[1]], |_| {
                Some(case.key)
            })
            .unwrap();
        assert_eq!(
            challenge,
            FromHost::Challenge {
                nonce: case.host_nonce,
                proof: case.host_proof
            },
            "{}",
            case.name
        );
        let answer = client.answer(&challenge).unwrap();
        assert_eq!(
            answer,
            FromClient::Proof(case.client_proof),
            "{}",
            case.name
        );
        assert_eq!(
            host.verify(&answer),
            Ok((case.device_id, 0)),
            "{}",
            case.name
        );
    }
}
