//! Length-prefixed frames: a 4-byte big-endian length, then that many bytes of
//! UTF-8 JSON.
//!
//! The length comes first so that a web page cannot speak to a loopback port.
//! Any HTTP request starts with four letters, which read as a length above 1 GB.

use std::fmt;

/// Limit in both directions until the peer is authenticated.
pub const MAX_UNAUTHENTICATED: usize = 4 * 1024;
/// Limit for a frame from an authenticated client.
pub const MAX_TO_HOST: usize = 1024 * 1024;
/// Limit for a frame from an authenticated host.
pub const MAX_TO_CLIENT: usize = 16 * 1024 * 1024;

/// The peer broke the framing. The connection must be closed, never resumed at
/// a later byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    Empty,
    TooLarge { len: usize, limit: usize },
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("empty frame"),
            Self::TooLarge { len, limit } => {
                write!(f, "frame of {len} bytes exceeds the {limit} byte limit")
            }
        }
    }
}

impl std::error::Error for FrameError {}

/// Adds the length prefix. `limit` is the receiver's limit.
pub fn encode(body: &[u8], limit: usize) -> Result<Vec<u8>, FrameError> {
    check(body.len(), limit)?;
    let len = u32::try_from(body.len()).map_err(|_| FrameError::TooLarge {
        len: body.len(),
        limit,
    })?;
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(body);
    Ok(out)
}

fn check(len: usize, limit: usize) -> Result<(), FrameError> {
    match len {
        0 => Err(FrameError::Empty),
        _ if len > limit => Err(FrameError::TooLarge { len, limit }),
        _ => Ok(()),
    }
}

/// Reassembles frames from reads of any size.
#[derive(Debug)]
pub struct Decoder {
    buffer: Vec<u8>,
    limit: usize,
}

impl Decoder {
    pub fn new(limit: usize) -> Self {
        Self {
            buffer: Vec::new(),
            limit,
        }
    }

    /// Changes the limit for frames not yet returned by [`next`](Self::next).
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
    }

    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next complete frame body, or `None` if more bytes are needed. A bad
    /// length fails as soon as the prefix has arrived.
    #[expect(
        clippy::should_implement_trait,
        reason = "None is not the end of the stream"
    )]
    pub fn next(&mut self) -> Result<Option<Vec<u8>>, FrameError> {
        let Some(prefix) = self.buffer.first_chunk::<4>() else {
            return Ok(None);
        };
        let len = u32::from_be_bytes(*prefix) as usize;
        check(len, self.limit)?;
        if self.buffer.len() < 4 + len {
            return Ok(None);
        }
        let rest = self.buffer.split_off(4 + len);
        let mut frame = std::mem::replace(&mut self.buffer, rest);
        frame.drain(..4);
        Ok(Some(frame))
    }
}
