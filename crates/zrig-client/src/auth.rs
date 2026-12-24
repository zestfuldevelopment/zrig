//! Mutual authentication over a transport that other local processes can reach.
//!
//! The key never crosses the connection. After a host exits, another process
//! can listen on its port, and would receive whatever a reconnecting client
//! sends. Both proofs cover the endpoint, so such a process also cannot relay
//! the exchange to the host's new port.
//!
//! A client on this computer also shows that it can write to a private folder of
//! the host. Files alone would not tell it from a command that a provider runs in
//! its sandbox: such a command runs as the same user and can read every key.

use std::fmt;
use std::path::PathBuf;

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const HOST_LABEL: &[u8] = b"zrig-host-v0";
const CLIENT_LABEL: &[u8] = b"zrig-client-v0";
const SHOWN_LABEL: &[u8] = b"zrig-shown-v0";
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
    /// The Unix socket in this session directory. Each side has resolved the links in the path
    /// itself, and the client has connected to that very path.
    Socket(PathBuf),
}

impl Endpoint {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Loopback(port) => port.to_be_bytes().to_vec(),
            Self::Pipe(name) => name.as_bytes().to_vec(),
            Self::Socket(directory) => directory.as_os_str().as_encoded_bytes().to_vec(),
        }
    }
}

/// Why the host turned a peer away before the session protocol started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The device is unknown or its proof was wrong.
    Unauthorized,
    /// The peer sent something this exchange does not allow.
    ProtocolError,
    /// The peer is a zrig that does not know this exchange.
    UnsupportedSchema,
}

impl Refusal {
    /// The session protocol's name for this reason.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::ProtocolError => "protocol_error",
            Self::UnsupportedSchema => "unsupported_schema",
        }
    }
}

/// Sent before the session protocol's own first frame.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "body", rename_all = "snake_case")]
pub enum FromClient {
    Auth {
        device_id: String,
        nonce: Bytes32,
    },
    Proof {
        proof: Bytes32,
    },
    /// What a client on this computer says before anything else, and on Windows right after
    /// its proof. A zrig that does not know this step says something else here, and can
    /// be told so.
    Ask {},
    /// The answer to [`FromHost::Show`], also if the file could not be made.
    Shown {},
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "body", rename_all = "snake_case")]
pub enum FromHost {
    Challenge {
        nonce: Bytes32,
        proof: Bytes32,
    },
    /// Asks a client on this computer for an empty file with the name that
    /// [`shown_name`] makes of this.
    Show {
        nonce: Bytes32,
    },
    /// The session protocol's last frame, with the same shape.
    Closed {
        reason: String,
    },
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

/// The name of the file that a client makes in the host's folder. It depends on where each
/// side sees the connection, so whoever took over an old endpoint, or has one of their own,
/// cannot let a client answer for them.
pub fn shown_name(nonce: &Bytes32, at: &Endpoint) -> String {
    let mut hash = Sha256::new();
    for part in [SHOWN_LABEL, b"\0", &nonce.0, &at.bytes()] {
        hash.update(part);
    }
    Bytes32(hash.finalize().into()).into()
}

/// The session protocol's rule for IDs, because a device is an actor there.
fn valid_device_id(id: &str) -> bool {
    (1..=MAX_DEVICE_ID).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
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
}

impl HostAuth {
    /// Answers a client's opening. `find` returns the key of a device, including a revoked
    /// one. `random` must be fresh for every connection. An unknown device gets
    /// a challenge too, so the answer does not reveal which IDs exist.
    pub fn challenge(
        opening: &FromClient,
        endpoint: Endpoint,
        random: [Bytes32; 2],
        find: impl FnOnce(&str) -> Option<Key>,
    ) -> Result<(Self, FromHost), Refusal> {
        let FromClient::Auth { device_id, nonce } = opening else {
            return Err(Refusal::ProtocolError);
        };
        if !valid_device_id(device_id) {
            return Err(Refusal::ProtocolError);
        }
        let [host_nonce, decoy] = random;
        let auth = Self {
            device_id: device_id.clone(),
            key: find(device_id),
            client_nonce: *nonce,
            host_nonce,
            endpoint,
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

    /// Checks the client's proof. Returns the device ID. The
    /// caller must then check whether that device is revoked.
    pub fn verify(self, reply: &FromClient) -> Result<String, Refusal> {
        let FromClient::Proof { proof } = reply else {
            return Err(Refusal::ProtocolError);
        };
        let key = self.key.ok_or(Refusal::Unauthorized)?;
        self.mac(CLIENT_LABEL, &key)
            .verify_slice(&proof.0)
            .map_err(|_| Refusal::Unauthorized)?;
        Ok(self.device_id)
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
    pub fn open(
        device_id: String,
        key: Key,
        nonce: Bytes32,
        endpoint: Endpoint,
    ) -> (Self, FromClient) {
        let opening = FromClient::Auth {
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
            opening,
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
        let proof = Bytes32(mac(CLIENT_LABEL).finalize().into_bytes().into());
        Ok(FromClient::Proof { proof })
    }
}
