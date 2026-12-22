//! Mutual authentication over a transport that other local processes can reach.
//!
//! The key never crosses the connection. After a host exits, another process
//! can listen on its port, and would receive whatever a reconnecting client
//! sends. Both proofs cover the endpoint, so such a process also cannot relay
//! the exchange to the host's new port.

use std::fmt;

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

/// Protocol versions this build can speak.
pub const VERSIONS: &[u32] = &[0];

const HOST_LABEL: &[u8] = b"zrig-host-v0";
const CLIENT_LABEL: &[u8] = b"zrig-client-v0";
const MAX_DEVICE_ID: usize = 64;

/// 32 bytes, written as lowercase hexadecimal in JSON.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Bytes32(pub [u8; 32]);

impl From<Bytes32> for String {
    fn from(value: Bytes32) -> Self {
        value.0.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

impl TryFrom<String> for Bytes32 {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        const ERROR: &str = "expected 64 lowercase hexadecimal digits";
        let digits = text.as_bytes();
        if digits.len() != 64 {
            return Err(ERROR);
        }
        let nibble = |digit: u8| match digit {
            b'0'..=b'9' => Ok(digit - b'0'),
            b'a'..=b'f' => Ok(digit - b'a' + 10),
            _ => Err(ERROR),
        };
        let mut out = [0; 32];
        for (byte, pair) in out.iter_mut().zip(digits.as_chunks::<2>().0) {
            *byte = nibble(pair[0])? << 4 | nibble(pair[1])?;
        }
        Ok(Self(out))
    }
}

impl fmt::Debug for Bytes32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&String::from(*self))
    }
}

/// A device's secret. Its value is left out of debug output.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Key(pub Bytes32);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

/// Where the connection was made, as each side sees it for itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// The port the client dialled and the host listens on.
    Loopback(u16),
    /// The full name of a Windows named pipe.
    Pipe(String),
}

impl Endpoint {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Loopback(port) => port.to_be_bytes().to_vec(),
            Self::Pipe(name) => name.as_bytes().to_vec(),
        }
    }
}

/// Why the host closed the connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseCode {
    /// The device's access was withdrawn. Sent only after the host proved
    /// itself and the device proved it holds the key.
    Revoked,
    /// The device is unknown or its proof was wrong.
    Unauthorized,
    /// No protocol version in common.
    Version,
    /// The client sent something the protocol does not allow.
    Protocol,
    /// The connection stopped making progress.
    Idle,
    /// The host is stopping.
    Shutdown,
    /// A code from a newer host.
    #[serde(untagged)]
    Other(String),
}

impl CloseCode {
    /// Whether connecting again can help. A client must believe a code only if
    /// the host had proved itself first.
    pub fn may_reconnect(&self) -> bool {
        !matches!(self, Self::Revoked | Self::Unauthorized | Self::Version)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromClient {
    Hello {
        versions: Vec<u32>,
        device_id: String,
        nonce: Bytes32,
    },
    Proof(Bytes32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromHost {
    Challenge { nonce: Bytes32, proof: Bytes32 },
    Welcome { version: u32, session_id: String },
    Close(CloseCode),
}

fn mac(
    label: &[u8],
    key: &Key,
    device_id: &str,
    client: &Bytes32,
    host: &Bytes32,
    at: &Endpoint,
) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(&key.0.0).expect("HMAC accepts any key length");
    for part in [
        label,
        b"\0",
        device_id.as_bytes(),
        b"\0",
        &client.0,
        &host.0,
        &at.bytes(),
    ] {
        mac.update(part);
    }
    mac
}

fn valid_device_id(id: &str) -> bool {
    (1..=MAX_DEVICE_ID).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// The newest protocol version both sides speak.
pub fn negotiate(hello: &FromClient) -> Result<u32, CloseCode> {
    let FromClient::Hello { versions, .. } = hello else {
        return Err(CloseCode::Protocol);
    };
    let shared = VERSIONS
        .iter()
        .copied()
        .filter(|ours| versions.contains(ours));
    shared.max().ok_or(CloseCode::Version)
}

/// The host side of one exchange.
#[derive(Debug)]
pub struct HostAuth {
    device_id: String,
    /// `None` for an unknown device, which is told so only after it answered.
    key: Option<Key>,
    client_nonce: Bytes32,
    host_nonce: Bytes32,
    endpoint: Endpoint,
    version: u32,
}

impl HostAuth {
    /// Answers a hello. `find` returns the key of a device, including a revoked
    /// one. `random` must be fresh for every connection. An unknown device gets
    /// a challenge too, so the answer does not reveal which IDs exist.
    pub fn challenge(
        hello: &FromClient,
        endpoint: Endpoint,
        random: [Bytes32; 2],
        find: impl FnOnce(&str) -> Option<Key>,
    ) -> Result<(Self, FromHost), CloseCode> {
        let version = negotiate(hello)?;
        let FromClient::Hello {
            device_id, nonce, ..
        } = hello
        else {
            return Err(CloseCode::Protocol);
        };
        if !valid_device_id(device_id) {
            return Err(CloseCode::Protocol);
        }
        let [host_nonce, decoy] = random;
        let auth = Self {
            device_id: device_id.clone(),
            key: find(device_id),
            client_nonce: *nonce,
            host_nonce,
            endpoint,
            version,
        };
        let proof = auth.mac(HOST_LABEL, &auth.key.unwrap_or(Key(decoy)));
        let proof = Bytes32(proof.finalize().into_bytes().into());
        Ok((
            auth,
            FromHost::Challenge {
                nonce: host_nonce,
                proof,
            },
        ))
    }

    fn mac(&self, label: &[u8], key: &Key) -> Hmac<Sha256> {
        mac(
            label,
            key,
            &self.device_id,
            &self.client_nonce,
            &self.host_nonce,
            &self.endpoint,
        )
    }

    /// Checks the client's proof. Returns the device ID and protocol version.
    /// The caller must then check whether that device is revoked.
    pub fn verify(self, reply: &FromClient) -> Result<(String, u32), CloseCode> {
        let FromClient::Proof(proof) = reply else {
            return Err(CloseCode::Protocol);
        };
        let key = self.key.ok_or(CloseCode::Unauthorized)?;
        self.mac(CLIENT_LABEL, &key)
            .verify_slice(&proof.0)
            .map_err(|_| CloseCode::Unauthorized)?;
        Ok((self.device_id, self.version))
    }
}

/// The process at the endpoint could not prove that it is the host. Nothing it
/// says is to be believed, including a close code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotTheHost;

/// The client side of one exchange.
#[derive(Debug)]
pub struct ClientAuth {
    device_id: String,
    key: Key,
    nonce: Bytes32,
    endpoint: Endpoint,
}

impl ClientAuth {
    /// `nonce` must be random and fresh for every connection.
    pub fn hello(
        device_id: String,
        key: Key,
        nonce: Bytes32,
        endpoint: Endpoint,
    ) -> (Self, FromClient) {
        let hello = FromClient::Hello {
            versions: VERSIONS.to_vec(),
            device_id: device_id.clone(),
            nonce,
        };
        (
            Self {
                device_id,
                key,
                nonce,
                endpoint,
            },
            hello,
        )
    }

    /// Checks the host's proof and answers it.
    pub fn answer(self, challenge: &FromHost) -> Result<FromClient, NotTheHost> {
        let FromHost::Challenge { nonce, proof } = challenge else {
            return Err(NotTheHost);
        };
        let mac = |label| {
            mac(
                label,
                &self.key,
                &self.device_id,
                &self.nonce,
                nonce,
                &self.endpoint,
            )
        };
        mac(HOST_LABEL)
            .verify_slice(&proof.0)
            .map_err(|_| NotTheHost)?;
        Ok(FromClient::Proof(Bytes32(
            mac(CLIENT_LABEL).finalize().into_bytes().into(),
        )))
    }
}
