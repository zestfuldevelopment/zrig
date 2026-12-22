//! On-disk encoding. All integers are little-endian.

use std::fmt;

/// The largest record the store accepts.
pub const MAX_RECORD: usize = 64 * 1024 * 1024;

const LOG_MAGIC: &[u8; 7] = b"ZRIGLOG";
const SNAP_MAGIC: &[u8; 7] = b"ZRIGSNP";
const MARK_MAGIC: &[u8; 7] = b"ZRIGMRK";
const VERSION: u8 = 1;
const RECORD_MAGIC: &[u8; 4] = b"zRec";

pub(crate) const LOG_HEADER: usize = 8 + 16 + 8 + 8 + 4;
const RECORD_HEADER: usize = 4 + 4 + 8 + 8 + 4;
const SNAP_HEADER: usize = 8 + 16 + 8 + 8 + 4;
pub(crate) const MARK_SLOT: usize = 8 + 16 + 8 + 8 + 4;

/// Identifies one unbroken history of a session's log.
///
/// It changes when synced data was lost, so that a cursor or a command from the
/// lost history cannot be mistaken for one from the current history.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Incarnation(pub [u8; 16]);

impl fmt::Display for Incarnation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

impl fmt::Debug for Incarnation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Incarnation({self})")
    }
}

/// Why a header could not be used.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Bad {
    Damaged,
    /// Intact magic with a version this build does not know, unless only that
    /// byte is wrong. Never treated as damage, because that would discard a
    /// newer build's data.
    Version(u8),
}

fn crc(parts: &[&[u8]]) -> [u8; 4] {
    let mut hasher = crc32fast::Hasher::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().to_le_bytes()
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut raw = [0; 8];
    raw.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(raw)
}

fn incarnation_at(bytes: &[u8], at: usize) -> Incarnation {
    let mut raw = [0; 16];
    raw.copy_from_slice(&bytes[at..at + 16]);
    Incarnation(raw)
}

/// The three headers share one shape: magic, version, incarnation, two integers
/// and a checksum. The snapshot checksum also covers its payload. In any later
/// format the checksum has to cover the version too.
fn encode_header(magic: &[u8; 7], inc: Incarnation, a: u64, b: u64, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(LOG_HEADER + payload.len());
    out.extend_from_slice(magic);
    out.push(VERSION);
    out.extend_from_slice(&inc.0);
    out.extend_from_slice(&a.to_le_bytes());
    out.extend_from_slice(&b.to_le_bytes());
    let sum = crc(&[&out, payload]);
    out.extend_from_slice(&sum);
    out.extend_from_slice(payload);
    out
}

fn decode_header(
    magic: &[u8; 7],
    bytes: &[u8],
    payload: &[u8],
) -> Result<(Incarnation, u64, u64), Bad> {
    if bytes.len() < 8 || &bytes[..7] != magic {
        return Err(Bad::Damaged);
    }
    // The checksum is taken as if the version were ours. If it matches, all the
    // rest is intact, and a wrong version byte can only be damage.
    let intact = bytes.len() >= LOG_HEADER
        && crc(&[magic, &[VERSION], &bytes[8..LOG_HEADER - 4], payload])
            == bytes[LOG_HEADER - 4..LOG_HEADER];
    if !intact {
        return Err(match bytes[7] {
            VERSION => Bad::Damaged,
            version => Bad::Version(version),
        });
    }
    Ok((
        incarnation_at(bytes, 8),
        u64_at(bytes, 24),
        u64_at(bytes, 32),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LogHeader {
    pub incarnation: Incarnation,
    pub first: u64,
    /// The first index lost when this incarnation began, or 0.
    pub lost_at: u64,
}

impl LogHeader {
    pub fn encode(&self) -> Vec<u8> {
        encode_header(LOG_MAGIC, self.incarnation, self.first, self.lost_at, &[])
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, Bad> {
        let (incarnation, first, lost_at) = decode_header(LOG_MAGIC, bytes, &[])?;
        Ok(Self {
            incarnation,
            first,
            lost_at,
        })
    }
}

/// Says that every record up to `synced` was synced in `incarnation`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mark {
    pub incarnation: Incarnation,
    pub count: u64,
    pub synced: u64,
}

impl Mark {
    pub fn encode(&self) -> Vec<u8> {
        encode_header(MARK_MAGIC, self.incarnation, self.count, self.synced, &[])
    }

    /// The newer of the two slots that is intact. Slots are overwritten in place,
    /// so one can be torn anywhere, also in its version. Only a slot whose own
    /// checksum is right is from a newer format.
    pub fn decode(bytes: &[u8]) -> Result<Self, Bad> {
        let mut newest: Option<Self> = None;
        for slot in bytes.as_chunks::<MARK_SLOT>().0.iter().take(2) {
            match decode_header(MARK_MAGIC, slot, &[]) {
                Ok((incarnation, count, synced)) => {
                    if newest.is_none_or(|mark| mark.count < count) {
                        newest = Some(Self {
                            incarnation,
                            count,
                            synced,
                        });
                    }
                }
                Err(Bad::Version(version))
                    if crc(&[&slot[..MARK_SLOT - 4]]) == slot[MARK_SLOT - 4..] =>
                {
                    return Err(Bad::Version(version));
                }
                Err(_) => {}
            }
        }
        newest.ok_or(Bad::Damaged)
    }
}

pub(crate) fn encode_snapshot(incarnation: Incarnation, index: u64, payload: &[u8]) -> Vec<u8> {
    encode_header(
        SNAP_MAGIC,
        incarnation,
        index,
        payload.len() as u64,
        payload,
    )
}

pub(crate) fn decode_snapshot(bytes: &[u8]) -> Result<(Incarnation, u64, Vec<u8>), Bad> {
    let payload = bytes.get(SNAP_HEADER..).unwrap_or_default();
    let (incarnation, index, len) = decode_header(SNAP_MAGIC, bytes, payload)?;
    if len != payload.len() as u64 {
        return Err(Bad::Damaged);
    }
    Ok((incarnation, index, payload.to_vec()))
}

/// Appends one encoded record. `batch` is the first index of its batch.
pub(crate) fn encode_record(
    out: &mut Vec<u8>,
    inc: Incarnation,
    index: u64,
    batch: u64,
    payload: &[u8],
) {
    let len = u32::try_from(payload.len()).expect("record size is checked by the caller");
    let start = out.len();
    out.extend_from_slice(RECORD_MAGIC);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&index.to_le_bytes());
    out.extend_from_slice(&batch.to_le_bytes());
    let sum = crc(&[&inc.0, &out[start..], payload]);
    out.extend_from_slice(&sum);
    out.extend_from_slice(payload);
}

struct Decoded<'a> {
    index: u64,
    batch: u64,
    payload: &'a [u8],
}

fn decode_record(bytes: &[u8], inc: Incarnation) -> Option<Decoded<'_>> {
    let header = bytes.get(..RECORD_HEADER)?;
    if &header[..4] != RECORD_MAGIC {
        return None;
    }
    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if len > MAX_RECORD {
        return None;
    }
    let payload = bytes.get(RECORD_HEADER..RECORD_HEADER + len)?;
    if crc(&[&inc.0, &header[..RECORD_HEADER - 4], payload]) != header[RECORD_HEADER - 4..] {
        return None;
    }
    Some(Decoded {
        index: u64_at(header, 8),
        batch: u64_at(header, 16),
        payload,
    })
}

/// The readable part of a segment.
#[derive(Debug)]
pub(crate) struct Scan {
    pub header: LogHeader,
    pub records: Vec<Vec<u8>>,
    /// Where the readable part ends.
    pub end: usize,
    /// Whether unreadable bytes follow the readable part.
    pub damaged: bool,
    /// Whether a later batch is intact beyond the damage. A batch is written
    /// only after the one before it was synced, so this proves synced data was
    /// lost.
    pub later_batch: bool,
}

pub(crate) fn scan(bytes: &[u8]) -> Result<Scan, Bad> {
    let header = LogHeader::decode(bytes)?;
    let mut records = Vec::new();
    let mut end = LOG_HEADER;
    let mut next = header.first;
    while let Some(record) = decode_record(&bytes[end..], header.incarnation) {
        if record.index != next {
            break;
        }
        end += RECORD_HEADER + record.payload.len();
        records.push(record.payload.to_vec());
        next += 1;
    }
    let rest = &bytes[end..];
    let later_batch = rest
        .windows(RECORD_MAGIC.len())
        .enumerate()
        .filter(|(_, window)| window == RECORD_MAGIC)
        .filter_map(|(at, _)| decode_record(&rest[at..], header.incarnation))
        .any(|record| record.batch > next);
    Ok(Scan {
        header,
        records,
        end,
        damaged: !rest.is_empty(),
        later_batch,
    })
}
