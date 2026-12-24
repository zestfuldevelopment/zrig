use std::{error, fmt, io, path::PathBuf};

use crate::disk::Disk;
use crate::format::{self, Bad, Incarnation, LogHeader, MARK_SLOT, MAX_RECORD, Mark};

const MARK: &str = "mark";
const TMP: &str = ".tmp";

/// Why the store could not be opened or written.
#[derive(Debug)]
pub enum StoreError {
    /// Another process has this session open.
    InUse(PathBuf),
    /// Other users could read the session, or it belongs to someone else.
    Insecure { path: PathBuf, reason: String },
    /// The files were written by a version this build does not support.
    UnsupportedVersion { file: String, version: u8 },
    /// Committed data existed and none of it can be read back.
    Unrecoverable(String),
    /// A record is larger than [`MAX_RECORD`].
    TooLarge(usize),
    /// A snapshot was asked for after a loss and before the first append. The
    /// store is still usable.
    LossPending,
    /// The storage failed. The process must stop using this session.
    Io {
        op: &'static str,
        file: String,
        source: io::Error,
    },
    /// An earlier failure made this store unusable.
    Poisoned,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse(path) => write!(f, "session {} is open in another process", path.display()),
            Self::Insecure { path, reason } => write!(f, "refusing {}: {reason}", path.display()),
            Self::UnsupportedVersion { file, version } => {
                write!(
                    f,
                    "{file} uses storage format {version}, which this build cannot read"
                )
            }
            Self::Unrecoverable(reason) => write!(f, "session cannot be recovered: {reason}"),
            Self::TooLarge(len) => write!(
                f,
                "record of {len} bytes exceeds the {MAX_RECORD} byte limit"
            ),
            Self::LossPending => {
                f.write_str("a loss has to be recorded before a snapshot can be stored")
            }
            Self::Io { op, file, source } => write!(f, "cannot {op} {file}: {source}"),
            Self::Poisoned => f.write_str("the store failed earlier and must be reopened"),
        }
    }
}

impl error::Error for StoreError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

fn io(op: &'static str, file: &str) -> impl FnOnce(io::Error) -> StoreError {
    move |source| StoreError::Io {
        op,
        file: file.to_owned(),
        source,
    }
}

/// What opening the store found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Everything was intact.
    Clean,
    /// A tail that was never synced was dropped. Nobody can have seen it.
    Torn { bytes: u64 },
    /// Synced records from `first_lost` on are gone and the incarnation is new.
    /// Reported on every open until the caller appends a record, so a crash
    /// before the caller has fenced the old history cannot hide it.
    Lost { first_lost: u64 },
}

/// A state that replaces all records up to and including `index`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub index: u64,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub index: u64,
    pub payload: Vec<u8>,
}

/// The durable content found on open. It is synced and safe to publish.
#[derive(Debug)]
pub struct Recovery {
    pub status: Status,
    /// Of what is stored now. `None` if nothing says it, as in a new session.
    pub incarnation: Option<Incarnation>,
    pub snapshot: Option<Snapshot>,
    /// Records after the snapshot, with consecutive indexes.
    pub records: Vec<Record>,
    /// Damaged files that were kept under a new name for diagnosis.
    pub set_aside: Vec<String>,
}

/// The writer for one session. See the [crate documentation](crate).
#[derive(Debug)]
pub struct Store<D> {
    disk: D,
    incarnation: Incarnation,
    /// First index of the segment being written, which names its file.
    segment: u64,
    end: u64,
    last: u64,
    lost_at: u64,
    snapshot: Option<u64>,
    marks: u64,
    poisoned: bool,
}

fn log_name(first: u64) -> String {
    format!("log-{first:020}")
}

fn snap_name(index: u64) -> String {
    format!("snap-{index:020}")
}

/// Whether a file with this name belongs to the store, and not to somebody else who keeps
/// files in the same directory.
pub(crate) fn is_stored(name: &str) -> bool {
    let name = [name.to_owned()];
    name[0] == MARK
        || ["log-", "snap-"]
            .iter()
            .any(|it| !indexes(&name, it).is_empty())
}

fn indexes(names: &[String], prefix: &str) -> Vec<u64> {
    let mut found: Vec<u64> = names
        .iter()
        .filter_map(|name| name.strip_prefix(prefix))
        .filter(|digits| digits.len() == 20)
        .filter_map(|digits| digits.parse().ok())
        .collect();
    found.sort_unstable();
    found
}

/// What the files say, before anything is changed.
struct Found {
    incarnation: Option<Incarnation>,
    snapshot: Option<Snapshot>,
    records: Vec<Record>,
    /// The index after the last readable record.
    next: u64,
    /// Synced records are missing or damaged from `next` on.
    lost: bool,
    /// Where the current incarnation began after an earlier loss, or 0.
    lost_at: u64,
    torn: Option<u64>,
    /// First index of the segment to continue, and its readable bytes. Empty
    /// bytes mean that not even its header could be read.
    active: Option<(u64, Vec<u8>)>,
    /// Whether the mark covers every record found.
    proven_synced: bool,
    /// Files that recovery replaces, beside the active segment.
    stale: Vec<String>,
    marks: u64,
}

impl Found {
    fn status(&self) -> Status {
        if self.lost {
            Status::Lost {
                first_lost: self.next,
            }
        } else if self.lost_at >= self.next {
            Status::Lost {
                first_lost: self.lost_at,
            }
        } else if let Some(bytes) = self.torn {
            Status::Torn { bytes }
        } else {
            Status::Clean
        }
    }

    fn read<D: Disk>(disk: &mut D) -> Result<Self, StoreError> {
        let names = disk.list().map_err(io("list", "session"))?;
        let mark = if names.iter().any(|name| name == MARK) {
            match Mark::decode(&disk.read(MARK).map_err(io("read", MARK))?) {
                Ok(mark) => Some(mark),
                Err(Bad::Damaged) => None,
                Err(Bad::Version(version)) => {
                    return Err(StoreError::UnsupportedVersion {
                        file: MARK.into(),
                        version,
                    });
                }
            }
        } else {
            None
        };

        // The newest readable snapshot. An unreadable one costs nothing while
        // the previous snapshot and the segment after it are still there.
        let snapshots = indexes(&names, "snap-");
        let mut incarnation = None;
        let mut snapshot = None;
        let mut stale = Vec::new();
        for &index in snapshots.iter().rev() {
            let name = snap_name(index);
            match format::decode_snapshot(&disk.read(&name).map_err(io("read", &name))?) {
                Ok((from, at, payload)) if at == index => {
                    incarnation = Some(from);
                    snapshot = Some(Snapshot { index, payload });
                    break;
                }
                Err(Bad::Version(version)) => {
                    return Err(StoreError::UnsupportedVersion {
                        file: name,
                        version,
                    });
                }
                _ => stale.push(name),
            }
        }

        let start = snapshot.as_ref().map_or(1, |snapshot| snapshot.index + 1);
        let all_logs = indexes(&names, "log-");
        let logs: Vec<u64> = all_logs
            .iter()
            .copied()
            .filter(|&first| first >= start)
            .collect();
        let empty = all_logs.is_empty() && snapshots.is_empty();
        if snapshot.is_none() && !empty && logs.first() != Some(&1) {
            return Err(StoreError::Unrecoverable(
                "no snapshot is readable and older records are gone".into(),
            ));
        }

        let mut found = Self {
            incarnation,
            snapshot,
            records: Vec::new(),
            next: start,
            lost: false,
            lost_at: 0,
            torn: None,
            active: None,
            proven_synced: false,
            stale,
            marks: mark.map_or(0, |mark| mark.count),
        };
        let mut used = 0;
        for &first in &logs {
            if first != found.next {
                found.lost = true;
                break;
            }
            used += 1;
            found.read_segment(disk, first, used == logs.len())?;
            if found.lost || found.torn.is_some() {
                break;
            }
        }
        found
            .stale
            .extend(logs[used..].iter().map(|&first| log_name(first)));

        // The mark is written only after a sync returned, so records it covers
        // were durable. If recovery from a loss was itself interrupted, the old
        // mark makes this report the loss again, which is safe.
        if let Some(mark) = mark {
            found.lost |= mark.synced >= found.next;
            found.proven_synced = mark.synced + 1 >= found.next;
        } else {
            // The first open makes the mark durable before anything can be
            // appended. Without it nothing shows that this tail was never synced.
            found.lost |= found.torn.is_some();
        }
        if found.lost && found.snapshot.is_none() && found.records.is_empty() {
            return Err(StoreError::Unrecoverable(
                "no committed record is readable".into(),
            ));
        }
        Ok(found)
    }

    fn read_segment<D: Disk>(
        &mut self,
        disk: &mut D,
        first: u64,
        is_last: bool,
    ) -> Result<(), StoreError> {
        let name = log_name(first);
        let mut bytes = disk.read(&name).map_err(io("read", &name))?;
        match format::scan(&bytes) {
            Ok(scan) if scan.header.first == first => {
                self.incarnation = Some(scan.header.incarnation);
                self.lost_at = scan.header.lost_at;
                for payload in scan.records {
                    self.records.push(Record {
                        index: self.next,
                        payload,
                    });
                    self.next += 1;
                }
                if scan.damaged {
                    self.torn = Some((bytes.len() - scan.end) as u64);
                    self.lost = scan.later_batch || !is_last;
                }
                bytes.truncate(scan.end);
            }
            Err(Bad::Version(version)) => {
                return Err(StoreError::UnsupportedVersion {
                    file: name,
                    version,
                });
            }
            _ => {
                // A segment gets its name only once its header is synced, so
                // this is damage, and it hides every record in the segment.
                self.torn = Some(bytes.len() as u64);
                self.lost = !is_last || bytes.len() > format::LOG_HEADER;
                bytes.clear();
            }
        }
        self.active = Some((first, bytes));
        Ok(())
    }
}

/// Reads the content of a session without changing it, for inspection. What it
/// returns may not be durable. Only [`Store::open`] makes it so.
pub fn read<D: Disk>(disk: &mut D) -> Result<Recovery, StoreError> {
    let found = Found::read(disk)?;
    let status = found.status();
    let Found {
        incarnation,
        snapshot,
        records,
        ..
    } = found;
    Ok(Recovery {
        status,
        incarnation,
        snapshot,
        records,
        set_aside: Vec::new(),
    })
}

impl<D: Disk> Store<D> {
    /// Opens or creates a session. `fresh` is used as the incarnation of a new
    /// session, and as the new incarnation if synced data was lost. It must
    /// never have been used for this session before.
    pub fn open(mut disk: D, fresh: Incarnation) -> Result<(Self, Recovery), StoreError> {
        let found = Found::read(&mut disk)?;
        let status = found.status();
        if found.lost && found.incarnation == Some(fresh) {
            return Err(StoreError::Unrecoverable(
                "the new incarnation is already in use".into(),
            ));
        }
        for name in disk.list().map_err(io("list", "session"))? {
            if name.ends_with(TMP) {
                disk.remove(&name).map_err(io("remove", &name))?;
            }
        }

        let mut set_aside = Vec::new();
        let (segment, readable) = match &found.active {
            Some((first, bytes)) => (*first, &bytes[..]),
            None => (found.next, &[][..]),
        };
        let mut store = Self {
            disk,
            incarnation: if found.lost {
                fresh
            } else {
                found.incarnation.unwrap_or(fresh)
            },
            segment,
            end: readable.len() as u64,
            last: found.next - 1,
            lost_at: if found.lost {
                found.next
            } else {
                found.lost_at
            },
            snapshot: found.snapshot.as_ref().map(|snapshot| snapshot.index),
            marks: found.marks,
            poisoned: false,
        };

        let name = log_name(segment);
        if found.lost {
            if found.active.is_some() {
                let kept = format!("damaged-{fresh}-{name}");
                let bytes = store.disk.read(&name).map_err(io("read", &name))?;
                store.replace(&kept, &bytes)?;
                set_aside.push(kept);
            }
            let mut bytes = store.header().encode();
            for record in found
                .records
                .iter()
                .filter(|record| record.index >= segment)
            {
                format::encode_record(&mut bytes, fresh, record.index, segment, &record.payload);
            }
            store.replace(&name, &bytes)?;
            store.end = bytes.len() as u64;
        } else if readable.is_empty() {
            store.create_segment()?;
        } else if found.torn.is_some() || !found.proven_synced || found.records.is_empty() {
            // These records may exist only in the page cache, and syncing the
            // file may not write them: after a failed sync the kernel can treat
            // the pages as clean. A new file has no such history.
            store.replace(&name, readable)?;
        }
        store.sync(&name)?;
        store.sync_dir()?;
        store.write_mark()?;
        // Only now that the new segment is durable. Until then these files are
        // the evidence of the loss.
        for name in found.stale {
            let kept = format!("damaged-{fresh}-{name}");
            store
                .disk
                .rename(&name, &kept)
                .map_err(io("rename", &name))?;
            set_aside.push(kept);
        }
        store.sync_dir()?;

        let Found {
            snapshot, records, ..
        } = found;
        let incarnation = Some(store.incarnation);
        Ok((
            store,
            Recovery {
                status,
                incarnation,
                snapshot,
                records,
                set_aside,
            },
        ))
    }

    pub fn incarnation(&self) -> Incarnation {
        self.incarnation
    }

    /// Index of the last durable record, or 0.
    pub fn last_index(&self) -> u64 {
        self.last
    }

    /// Appends a batch, syncs it and then syncs the mark that says so. Returns the index of the last record.
    ///
    /// After an error, nothing in the batch may be published or acted on, and
    /// every later call fails. Reopening decides whether the batch survived.
    pub fn append<R: AsRef<[u8]>>(&mut self, batch: &[R]) -> Result<u64, StoreError> {
        self.guard()?;
        if let Some(large) = batch
            .iter()
            .map(|record| record.as_ref().len())
            .find(|&len| len > MAX_RECORD)
        {
            return Err(StoreError::TooLarge(large));
        }
        if batch.is_empty() {
            return Ok(self.last);
        }
        let first = self.last + 1;
        let mut bytes = Vec::new();
        for (index, record) in (first..).zip(batch) {
            format::encode_record(&mut bytes, self.incarnation, index, first, record.as_ref());
        }
        let name = log_name(self.segment);
        self.poisoned = true;
        self.disk
            .write(&name, self.end, &bytes)
            .map_err(io("write", &name))?;
        self.disk.sync(&name).map_err(io("sync", &name))?;
        self.end += bytes.len() as u64;
        self.last += batch.len() as u64;
        self.write_mark()?;
        self.poisoned = false;
        Ok(self.last)
    }

    /// Stores a state that covers every record appended so far and starts a new
    /// segment. The previous snapshot and the segment after it are kept, so one
    /// unreadable snapshot loses nothing.
    ///
    /// Fails after a loss until something was appended. The snapshot would stand
    /// in for the segment that says that the loss has not been recorded yet.
    pub fn snapshot(&mut self, payload: &[u8]) -> Result<(), StoreError> {
        self.guard()?;
        if self.loss_pending() {
            return Err(StoreError::LossPending);
        }
        let index = self.last;
        if self.snapshot == Some(index) || index == 0 {
            return Ok(());
        }
        self.poisoned = true;
        self.replace(
            &snap_name(index),
            &format::encode_snapshot(self.incarnation, index, payload),
        )?;
        self.segment = index + 1;
        self.create_segment()?;
        self.sync_dir()?;
        self.snapshot = Some(index);
        self.prune()?;
        self.poisoned = false;
        Ok(())
    }

    /// Whether nothing was appended since the loss that `lost_at` names.
    fn loss_pending(&self) -> bool {
        self.lost_at > self.last
    }

    fn guard(&self) -> Result<(), StoreError> {
        if self.poisoned {
            Err(StoreError::Poisoned)
        } else {
            Ok(())
        }
    }

    fn sync(&mut self, name: &str) -> Result<(), StoreError> {
        self.disk.sync(name).map_err(io("sync", name))
    }

    fn sync_dir(&mut self) -> Result<(), StoreError> {
        self.disk.sync_dir().map_err(io("sync", "session"))
    }

    /// Writes a file so that its name only ever refers to complete content.
    fn replace(&mut self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let tmp = format!("{name}{TMP}");
        self.disk.write(&tmp, 0, bytes).map_err(io("write", &tmp))?;
        self.sync(&tmp)?;
        self.disk.rename(&tmp, name).map_err(io("rename", &tmp))
    }

    fn header(&self) -> LogHeader {
        LogHeader {
            incarnation: self.incarnation,
            first: self.segment,
            lost_at: if self.loss_pending() { self.lost_at } else { 0 },
        }
    }

    fn create_segment(&mut self) -> Result<(), StoreError> {
        let header = self.header().encode();
        self.replace(&log_name(self.segment), &header)?;
        self.end = header.len() as u64;
        Ok(())
    }

    /// Records that everything up to `last` was synced. It is synced too, before
    /// anyone hears of the batch. So if the batch is damaged later, that is known
    /// to be a loss, also after a power cut.
    fn write_mark(&mut self) -> Result<(), StoreError> {
        self.marks += 1;
        let mark = Mark {
            incarnation: self.incarnation,
            count: self.marks,
            synced: self.last,
        };
        let slot = (self.marks % 2) * MARK_SLOT as u64;
        self.disk
            .write(MARK, slot, &mark.encode())
            .map_err(io("write", MARK))?;
        self.sync(MARK)
    }

    fn prune(&mut self) -> Result<(), StoreError> {
        let names = self.disk.list().map_err(io("list", "session"))?;
        let snapshots = indexes(&names, "snap-");
        let Some(&keep) = snapshots.iter().rev().nth(1) else {
            return Ok(());
        };
        let old_snapshots = snapshots
            .into_iter()
            .filter(|&index| index < keep)
            .map(snap_name);
        let old_logs = indexes(&names, "log-")
            .into_iter()
            .filter(|&first| first <= keep)
            .map(log_name);
        for name in old_snapshots.chain(old_logs) {
            self.disk.remove(&name).map_err(io("remove", &name))?;
        }
        Ok(())
    }
}
