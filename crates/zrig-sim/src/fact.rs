//! What a session log says, in the simulator's own vocabulary, and the framing
//! the stand-in host writes it with.
//!
//! The checker reads facts and nothing else. To test another host, translate
//! its log to facts.

macro_rules! facts {
    ($($(#[$doc:meta])* $name:ident { $($field:ident),* } = $tag:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Fact { $($(#[$doc])* $name { $($field: u64),* }),* }

        impl Fact {
            /// Everything a reader of the log learns from this event.
            pub fn values(&self) -> Vec<u64> {
                match *self { $(Fact::$name { $($field),* } => vec![$($field),*]),* }
            }

            pub const KINDS: &'static [&'static str] = &[$(stringify!($name)),*];

            /// Every field, as its kind and its name.
            pub const FIELDS: &'static [(&'static str, &'static str)] =
                &[$($((stringify!($name), stringify!($field)),)*)*];

            /// The same fact with one field changed.
            pub fn altered(mut self, field: &str) -> Self {
                match &mut self {
                    $(Fact::$name { $($field),* } => {
                        $(if stringify!($field) == field { *$field ^= 1; })*
                    })*
                }
                self
            }

            pub fn kind(&self) -> &'static str {
                match self { $(Fact::$name { .. } => stringify!($name)),* }
            }

            fn encode(&self, out: &mut Vec<u8>) {
                match *self {
                    $(Fact::$name { $($field),* } => {
                        out.push($tag);
                        $(out.extend_from_slice(&u64::to_le_bytes($field));)*
                    })*
                }
            }

            fn decode(bytes: &mut &[u8]) -> Option<Self> {
                let (tag, rest) = bytes.split_first()?;
                *bytes = rest;
                match tag {
                    $($tag => Some(Fact::$name { $($field: take_u64(bytes)?),* }),)*
                    _ => None,
                }
            }
        }
    };
}

fn take_u64(bytes: &mut &[u8]) -> Option<u64> {
    let (head, rest) = bytes.split_first_chunk::<8>()?;
    *bytes = rest;
    Some(u64::from_le_bytes(*head))
}

facts! {
    /// A client command and its result, without its content. `digest` is
    /// [`Op::digest`] and `outcome` is [`Outcome::code`].
    Command { cmd, device, digest, outcome } = 1,
    RunStarted { run } = 2,
    TurnStarted { run, turn } = 3,
    /// Recorded against the turn that produced it, even if that turn is over.
    Text { run, turn, item } = 4,
    ToolStarted { run, turn, item } = 6,
    ToolFinished { run, turn, item, ok } = 7,
    Malformed { run, turn } = 8,
    /// `secret` is 1 if the answer is secret.
    Opened { run, turn, request, revision, options, secret } = 9,
    Decided { cmd, request, revision, option } = 10,
    Withdrawn { request, revision } = 11,
    InterruptRequested { turn, cmd } = 12,
    InterruptAcked { turn } = 13,
    TurnEnded { turn } = 14,
    RunExited { run } = 15,
    /// The provider confirmed receipt of a command.
    Delivered { cmd } = 16,
    /// Nobody can say whether the provider received this command.
    Unresolved { cmd } = 17,
    Revoked { device, cmd } = 18,
    Restarted { } = 19,
    /// What an accepted prompt says.
    Said { cmd, text } = 20,
}

/// What a client can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Prompt {
        text: u64,
    },
    Decide {
        request: u64,
        revision: u64,
        option: u64,
        /// Only for a request that asks for a secret, otherwise 0.
        secret: u64,
    },
    Interrupt,
    Revoke {
        device: u64,
    },
}

impl Op {
    /// Tells commands apart without showing what they say.
    pub fn digest(self) -> u64 {
        let words = match self {
            Op::Prompt { text } => [1, text, 0, 0, 0],
            Op::Decide {
                request,
                revision,
                option,
                secret,
            } => [2, request, revision, option, secret],
            Op::Interrupt => [3, 0, 0, 0, 0],
            Op::Revoke { device } => [4, device, 0, 0, 0],
        };
        checksum(&words.map(u64::to_le_bytes).concat())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Accepted,
    Busy,
    Stale,
    NoTurn,
    Forbidden,
    /// The ID was already used for something else. Never written to the log.
    Conflict,
}

impl Outcome {
    pub fn code(self) -> u64 {
        self as u64
    }

    pub fn from_code(code: u64) -> Option<Self> {
        use Outcome::*;
        [Accepted, Busy, Stale, NoTurn, Forbidden, Conflict]
            .into_iter()
            .find(|o| o.code() == code)
    }
}

/// One event: its ID and what it says. Its cursor is its position in the log.
pub type Entry = (u64, Fact);

fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3)
    })
}

/// One atomic record: length, checksum, then its events.
pub fn encode(entries: &[Entry]) -> Vec<u8> {
    let mut body = Vec::new();
    for (id, fact) in entries {
        body.extend_from_slice(&id.to_le_bytes());
        fact.encode(&mut body);
    }
    let mut out = (body.len() as u64).to_le_bytes().to_vec();
    out.extend_from_slice(&checksum(&body).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// Read whole records up to the first damaged one. Returns the events and the
/// length of the valid part.
pub fn decode(bytes: &[u8]) -> (Vec<Entry>, usize) {
    let mut entries = Vec::new();
    let mut valid = 0;
    while let Some((record, len)) = decode_record(&bytes[valid..]) {
        entries.extend(record);
        valid += len;
    }
    (entries, valid)
}

fn decode_record(bytes: &[u8]) -> Option<(Vec<Entry>, usize)> {
    let mut rest = bytes;
    let len = usize::try_from(take_u64(&mut rest)?).ok()?;
    let sum = take_u64(&mut rest)?;
    let mut body = rest.get(..len).filter(|b| len > 0 && checksum(b) == sum)?;
    let mut entries = Vec::new();
    while !body.is_empty() {
        entries.push((take_u64(&mut body)?, Fact::decode(&mut body)?));
    }
    Some((entries, 16 + len))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_torn_record_is_dropped_whole() {
        let first = encode(&[(7, Fact::RunStarted { run: 1 }), (8, Fact::Restarted {})]);
        let mut log = first.clone();
        log.extend(encode(&[
            (9, Fact::Delivered { cmd: 3 }),
            (10, Fact::Restarted {}),
        ]));
        assert_eq!(decode(&log).0.len(), 4);
        for cut in first.len()..log.len() {
            let (entries, valid) = decode(&log[..cut]);
            assert_eq!((entries.len(), valid), (2, first.len()), "cut at {cut}");
        }
    }

    #[test]
    fn a_zeroed_record_is_not_accepted() {
        assert_eq!(decode(&[0; 64]), (vec![], 0));
    }
}
