//! Framing and authentication (RIG-PRIV-001, RIG-AUTH-002).

use serde::Deserialize;
use zrig_client::auth::{
    Bytes32, ClientAuth, Endpoint, FromClient, FromHost, HostAuth, Key, NotTheHost, Refusal,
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
) -> Result<Result<String, Refusal>, NotTheHost> {
    let (client, opening) =
        ClientAuth::open(device.into(), key, NONCE, Endpoint::Loopback(dialled));
    let (host, challenge) =
        HostAuth::challenge(&opening, Endpoint::Loopback(listening), RANDOM, find).unwrap();
    Ok(host.verify(&client.answer(&challenge)?))
}

#[test]
fn both_sides_must_hold_the_key() {
    assert_eq!(exchange("phone", KEY, 5000, 5000), Ok(Ok("phone".into())));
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
    let opening = FromClient::Auth {
        device_id: "phone".into(),
        nonce: NONCE,
    };
    let start =
        |port| HostAuth::challenge(&opening, Endpoint::Loopback(port), RANDOM, find).unwrap();
    let (client, _) = ClientAuth::open("phone".into(), KEY, NONCE, Endpoint::Loopback(5000));
    let proof = client.answer(&start(5000).1).unwrap();
    assert_eq!(start(5000).0.verify(&proof), Ok("phone".into()));
    assert_eq!(start(5001).0.verify(&proof), Err(Refusal::Unauthorized));
}

#[test]
fn the_hosts_proof_cannot_be_sent_back_as_the_clients() {
    let opening = FromClient::Auth {
        device_id: "phone".into(),
        nonce: NONCE,
    };
    let (host, challenge) =
        HostAuth::challenge(&opening, Endpoint::Loopback(1), RANDOM, find).unwrap();
    let FromHost::Challenge { proof, .. } = challenge else {
        panic!("{challenge:?}")
    };
    assert_eq!(
        host.verify(&FromClient::Proof { proof }),
        Err(Refusal::Unauthorized)
    );
}

#[test]
fn an_unknown_device_is_challenged_like_a_known_one() {
    let opening = |id: &str| FromClient::Auth {
        device_id: id.into(),
        nonce: NONCE,
    };
    let (host, challenge) =
        HostAuth::challenge(&opening("stranger"), Endpoint::Loopback(1), RANDOM, find).unwrap();
    assert!(matches!(challenge, FromHost::Challenge { .. }));
    assert_eq!(
        host.verify(&FromClient::Proof { proof: NONCE }),
        Err(Refusal::Unauthorized)
    );
}

#[test]
fn malformed_openings_are_refused() {
    let refused = |opening: FromClient| {
        HostAuth::challenge(&opening, Endpoint::Loopback(1), RANDOM, find).unwrap_err()
    };
    assert_eq!(
        refused(FromClient::Proof { proof: NONCE }),
        Refusal::ProtocolError
    );
    for id in ["", "a b", "a\0b", "phone\n", &"a".repeat(65)] {
        let opening = FromClient::Auth {
            device_id: id.into(),
            nonce: NONCE,
        };
        assert_eq!(refused(opening), Refusal::ProtocolError, "{id:?}");
    }
}

#[test]
fn messages_have_the_documented_shape() {
    let hex = "04".repeat(32);
    let auth = format!(r#"{{"kind":"auth","body":{{"device_id":"phone","nonce":"{hex}"}}}}"#);
    let opening = FromClient::Auth {
        device_id: "phone".into(),
        nonce: NONCE,
    };
    assert_eq!(serde_json::to_string(&opening).unwrap(), auth);
    assert_eq!(serde_json::from_str::<FromClient>(&auth).unwrap(), opening);
    let proof = serde_json::to_string(&FromClient::Proof { proof: NONCE }).unwrap();
    assert_eq!(
        proof,
        format!(r#"{{"kind":"proof","body":{{"proof":"{hex}"}}}}"#)
    );
    let challenge = FromHost::Challenge {
        nonce: NONCE,
        proof: NONCE,
    };
    assert_eq!(
        serde_json::to_string(&challenge).unwrap(),
        format!(r#"{{"kind":"challenge","body":{{"nonce":"{hex}","proof":"{hex}"}}}}"#)
    );
    let closed = FromHost::Closed {
        reason: Refusal::Unauthorized.as_str().into(),
    };
    assert_eq!(
        serde_json::to_string(&closed).unwrap(),
        r#"{"kind":"closed","body":{"reason":"unauthorized"}}"#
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
        let (client, opening) = ClientAuth::open(
            case.device_id.clone(),
            case.key,
            case.client_nonce,
            endpoint.clone(),
        );
        let (host, challenge) =
            HostAuth::challenge(&opening, endpoint, [case.host_nonce, RANDOM[1]], |_| {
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
            FromClient::Proof {
                proof: case.client_proof
            },
            "{}",
            case.name
        );
        assert_eq!(host.verify(&answer), Ok(case.device_id), "{}", case.name);
    }
}
