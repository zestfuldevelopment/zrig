# Session store

**Proposed for ZH-M0** · [Architecture](../architecture.md) · [Requirements](../requirements.md)

`crates/zrig-store` keeps the event log and the snapshots of one session. It serves [RIG-EVT-004](../requirements.md#rig-evt-004), [RIG-EVT-005](../requirements.md#rig-evt-005) and [RIG-PRIV-004](../requirements.md#rig-priv-004). It knows nothing about events or commands. The host decides what a record holds and what follows from a loss.

One directory per session, and one host at a time (RIG-SES-001). A second one is refused after 250 milliseconds. It waits that long because on Unix a process that is just being started has a copy of its parent's lock until it runs its own program, so a session that was just closed can look open for a moment.

Without a host, a session can be read as it is (`Copied` and `read`). That makes and changes nothing, and every write is an error. Readers share the lock, and hold it only to list the files with their lengths and times, before and after they copy them into memory. If the lists differ, a host was there meanwhile, and they copy again. Copying under the lock would keep a host from starting: 300 MB that were not in the cache took 0.3 seconds on a fast disk. A reader is refused while a host runs.

Records are opaque bytes and one record is one atomic step.

| File | Content |
| --- | --- |
| `lock` | Held with an operating system lock while the host runs |
| `log-<first index>` | Header, then records from that index |
| `snap-<index>` | State covering every record up to the index |
| `mark` | Two slots saying which index is known to be synced |
| `damaged-…` | Files that recovery replaced, kept for diagnosis |
| `….tmp` | An unfinished write. Removed when the store is opened. |
| Anything else | Not touched. The host keeps its local endpoint here. |

Every header and record carries a CRC-32 and the log's incarnation. A record also carries its index and the first index of its batch. Snapshots and new segments are written under a temporary name, synced and renamed. The previous snapshot and the segment after it are kept, so one unreadable snapshot loses nothing.

## Rules

1. `append` returns after the batch is synced. There is no way to write without syncing.
2. Any storage error poisons the store. Nothing is retried, because after a failed sync a second one can succeed without writing the data.
3. Everything `open` returns is durable. Records not known to be synced are written to a new file first, because syncing the old file again may not write them.
4. A tail that was never synced is dropped and the incarnation is kept.
5. If synced data is missing or damaged, the incarnation changes and the loss is reported on every open until the host appends a record. That record must fence old commands and grants. Until then `snapshot` fails, because a snapshot would stand in for the segment that carries the loss.
6. If nothing committed is readable, `open` refuses. It never starts over silently.
7. A storage format from a newer version is refused and left unchanged. If the checksum shows that only the version byte is damaged, the file is read as usual. A later format must keep the version under its checksum. `mark` is overwritten in place and can be torn anywhere, so only a slot with a valid checksum counts as newer. A later format that changes the layout of `mark` must therefore also change the version of the log.

**Telling a torn tail from a loss.** After each sync, the store notes the synced index in `mark` and syncs that too, before `append` returns. Damage at or below it is a loss, also after a power cut. The first open makes `mark` durable before anything can be appended, so a damaged tail without a readable `mark` is a loss as well. An intact batch after the damage also proves a loss, because a batch is written only after the one before it was synced.

**What the second sync costs.** Noting the index means two syncs for each commit instead of one. This is the time in ms from the arrival of a record until `append` has returned:

| Load | One sync: median / p95 / p99 | Two syncs: median / p95 / p99 |
| --- | --- | --- |
| Single commits, one after the other | 3.18 / 3.58 / 3.79 | 4.20 / 4.70 / 5.01 |
| 30 records per second | 3.43 / 4.03 / 4.52 | 4.47 / 5.19 / 5.67 |
| 100 records per second | 3.24 / 3.78 / 4.03 | 4.26 / 4.90 / 5.21 |
| 300 records per second | 3.24 / 3.84 / 5.78 | 6.24 / 8.33 / 8.95 |

The second sync adds about 1 ms, and 3 ms at 300 records per second, where records start to wait for the commit before them. The store still keeps up there. Single commits took up to 31 ms with two syncs and 21 ms with one.

This was measured on 23 December 2026 at 059129c80234f8a2b6dc92ae2caadef2f5dc4871, on one Linux ARM64 machine with 20 cores, ext4 and an NVMe drive, with records of 600 bytes. Each number is the median of five rounds. The machine was not idle: its load average was 2.4 to 2.9, and other jobs built, tested and once wrote 128 MB to the disk during these rounds. The medians of the five rounds are at most 0.4 ms apart, so the difference between one and two syncs is clear. The p99 and the longest times are less certain. Other drives and file systems, macOS and Windows have not been measured.

## Crash table

| Crash | On disk | Clients saw | Recovery |
| --- | --- | --- | --- |
| Before the write | Nothing | Nothing | Previous state |
| During the write or sync | None, part or all of the batch | Nothing | Whole records are kept, the rest is dropped. Same incarnation. |
| After the sync, before publishing | The batch | Nothing | The batch is committed and replayed |
| After publishing, before dispatch | The batch with its dispatch intent | The events | The dispatch is unresolved and not repeated |
| After dispatch, before its outcome is committed | The same | The same | The same |

The last two rows state what the store guarantees. How the session reports them belongs to the session protocol.

## Not covered

- Damage to both files at once: the newest slot of `mark` is damaged or `mark` is gone, and the end of the log is missing or damaged too. If the older slot is intact, a damaged last batch looks like a torn tail. If `mark` is gone, a log that ends exactly after a batch looks complete. Then nothing is fenced.
- A whole directory restored from an older copy. Nothing inside it shows this, so access that was revoked after the copy was made comes back. The host has to notice it from a client that names an event this log does not have.
- Network file systems, which may not honour the lock.
- Windows has no directory sync, so the time at which a rename becomes durable is not known there.
- Windows access is restricted when the directory is created. An existing directory's access list is not checked.
- Contents are not encrypted. The files are readable by their owner and by an administrator.
