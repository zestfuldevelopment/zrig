# Session host, store and local transport

**Proposed for ZH-M0** · [Architecture](../architecture.md) · [Requirements](../requirements.md)

Covers RIG-SES-001, RIG-SES-002, RIG-PRIV-001 and RIG-PLAT-001, and the durability that RIG-CMD-001 and RIG-CMD-002 rely on. Event and command meanings belong to the session protocol, not to this page.

Status: the store, framing, authentication, listeners and the host struct exist with tests. The host's tests use stand-in session logic until the command state machine exists. The driver and the client connection exist with tests over real sockets. A provider process is not connected yet. A frame that was already handed to a connection when its device is revoked may still arrive.

## Shape

The host is a synchronous, single-threaded struct whose only I/O is through `Disk`. A thin driver around it owns sockets, threads and the provider process. The simulator is another driver, so it tests this host and not a copy.

| Call | Meaning |
| --- | --- |
| `input(now, Input)` | Stage a connection, frame, disconnect, provider event or tick. Nothing becomes visible. |
| `commit()` | Write everything staged as one batch, sync once, then release events and effects. An error ends the process. |
| `next_frame(conn)` | The next frame for one connection. This is the send boundary. |
| `next_effect()` | The next provider operation. Never one from an uncommitted step. |

Time is an argument. IDs and incarnations come from an entropy source passed to `open`.

**Subscriptions are cursors.** The host keeps no event queue per client. `next_frame` reads the next event at that connection's cursor from the shared committed history, and checks authorization at that moment. The consequences:

- A revoked connection gets a bare close from the next call on, even if a reply was queued earlier in the same commit. It does not receive the event that revoked it.
- A client that falls behind the retained history gets a snapshot, then the events after it.
- Snapshot, replay and live delivery join without a gap, because all three are one cursor.
- A stalled client holds one frame and its cursor. It cannot delay another client.

Only direct replies are queued per connection. That queue is bounded, and reading from the client stops while it is full. While a client is attached, a command's result waits until the client has every event up to the result's sequence.

`next_frame` and `next_effect` return nothing after a failed commit. `next_frame` also returns nothing while input is staged, because the state is then ahead of what is durable.

### Session logic

The host calls the session logic through one trait. `decide` turns an input into events, effects and an optional reply without changing anything. `apply` folds an event into the state. One decision is one log record and one commit, so its events are kept or lost together. The host marks the last one with `ends_commit`. The snapshot is the logic's own serialized state plus the host's position and device keys. Command results are part of that state and are kept for the life of the session in v0.

Device keys are in the same log, in a field outside the events, so no client receives them. They are protected by the permissions of the session directory and are not encrypted.

### Attaching

A client names the last event it has by cursor and event ID. An event ID contains a random value chosen at each start of the host, and the host keeps the first sequence of every start. It can therefore check any position, including one older than its retained events. The history always starts with a whole commit.

| The client's position | Answer |
| --- | --- |
| None, or an event this log has, with everything after it retained | `events` |
| None, or an event this log has, with later events no longer retained | `snapshot` |
| Another incarnation, or an event this log does not have | `diverged`, then a snapshot |
| Inside a commit | `diverged` while that commit is retained, otherwise `snapshot`. Never `events`. |

`attached` and every snapshot repeat the number of the attach they answer. A client gives up on a commit of more than 256 events, so the host drops such a commit from the history, with everything before it. Clients then get past it with a snapshot.

A diverged position affects only the client that named it. Events from before a loss of history are never replayed one by one, because they carry the old incarnation. They are part of the snapshot.

### After a loss of history

The lost part may have held a decision or a revocation. So the host:

- starts a new incarnation with `history.lost` and refuses commands from the old one with `wrong_incarnation`, without recording them
- lets nobody in until access is given again. `history.lost` clears the list of actors. The host writes it itself, as the first event of the restart record. If the session logic admits a device in the same record, the session does not open and nothing is written. A device that comes back is told `unauthorized`, and it can be admitted again under the same name. The user of this computer gets access again when the host starts, because the operating system vouches for them.

### Limits

| What | Limit | When it is reached |
| --- | --- | --- |
| Events kept for replay | 10,000 or 32 MiB | A client further behind gets a snapshot |
| Log before compaction | 5,000 records or 64 MiB | The host writes a snapshot |
| Answers waiting for one client | 64 | The host stops reading from that client |
| Frames from one client waiting for the host | 1 | The same |
| Clients per listener that have proved themselves | 64 | Further ones wait with those below |
| Clients per listener that have not, or that wait | 16 | A newer one pushes out the oldest |
| Provider events waiting for the host | 1,024 | The provider's reader blocks |
| Time to take one frame | 45 seconds | The connection is dropped |

A state larger than 64 MiB is not compacted and the log grows. Not handled yet: a single event or a snapshot over the 16 MiB frame limit, which makes a client disconnect each time it gets there.

## Guarantees

What the protocol types cannot ensure by themselves. Tests are in `crates/zrig-host/tests/host.rs` unless another place is given. All of them use stand-in session logic for now.

| Guarantee | How | Test |
| --- | --- | --- |
| Receipt and dispatch intent are one durable record, and dispatch follows it | One decision is one record. Effects are released after the sync. | `everything_published_or_dispatched_survives_every_crash`, `nothing_is_visible_before_the_commit` |
| A loss fences old commands and grants | See above | `after_a_loss_no_device_keeps_its_access`, `a_command_from_a_lost_history_is_refused_and_leaves_no_trace`, `a_session_that_keeps_access_after_a_loss_does_not_open` |
| A retry is never run again | Results are part of the snapshot and kept for the life of the session, so none is ever too old | `rig_cmd_001_a_retry_dispatches_once_even_after_compaction_and_restart` |
| The actor is authorized before a stored result is returned | Checked when the frame arrives and again when the result is sent | `a_revoked_device_gets_nothing_more_and_changes_nothing_more` |
| A revoked device's queue is dropped | Checked in `next_frame`, for every frame | The same, and `a_revoked_client_is_told_and_does_not_come_back` in `tests/serve.rs` |
| Snapshot, replay and live delivery join without loss | They are one cursor | `snapshot_replay_and_live_delivery_join_without_loss` |
| Limits in bytes and in number | See above | `history_and_log_are_limited_by_size_too`, `a_client_that_ignores_its_answers_is_not_read_from`. In `tests/serve.rs`: `strangers_who_say_nothing_do_not_keep_a_local_client_out`, `a_device_cannot_open_connections_without_limit`, `a_provider_that_is_faster_than_the_host_is_slowed_down` |
| Events of one commit are delivered as a unit | One input makes one record, whose last event has the mark. No position inside a commit is continued. The client holds events until the mark. | `a_commit_is_marked_on_its_last_event_only`, `no_position_inside_a_commit_is_continued`, `a_commit_that_is_too_long_for_clients_does_not_stop_them` |
| Secrets and rejected content stay out of the log, debug output and other clients | **Partly met.** Keys are never in an event or in debug output, and the host's debug output has no session content. `command.recorded` has a digest in place of the content. The digest is keyed, because a short command could be guessed from a plain hash, and no client gets the key. The host makes the key, keeps it in the first record and in its snapshots, and computes the digest itself. Requests with secret questions cannot be answered. | `a_device_key_survives_restart_and_revocation_and_is_never_sent`, `debug_output_has_no_session_content`, `a_rejected_command_leaves_no_content`, `the_digest_of_a_command_has_a_key_that_no_client_sees` |
| Tests can count dispatches | Every dispatch passes through `next_effect` | `rig_cmd_001_…`. The count at a provider process needs the fake provider. |

## Store

One directory per session. Records are opaque bytes and one record is one atomic step.

| File | Content |
| --- | --- |
| `lock` | Held with an operating system lock while the host runs |
| `log-<first index>` | Header, then records from that index |
| `snap-<index>` | State covering every record up to the index |
| `sock`, `endpoint.json` | The local endpoint while the host runs: a socket on Unix, the pipe name and key on Windows |
| `mark` | Two slots saying which index is known to be synced |
| `damaged-…` | Files that recovery replaced, kept for diagnosis |

Every header and record carries a CRC-32 and the log's incarnation. A record also carries its index and the first index of its batch. Snapshots and new segments are written under a temporary name, synced and renamed. The previous snapshot and the segment after it are kept, so one unreadable snapshot loses nothing.

### Rules

1. `append` returns after the batch is synced. There is no way to write without syncing.
2. Any storage error poisons the store. Nothing is retried, because after a failed sync a second one can succeed without writing the data.
3. Everything `open` returns is durable. Records not known to be synced are written to a new file first, because syncing the old file again may not write them.
4. A tail that was never synced is dropped and the incarnation is kept.
5. If synced data is missing or damaged, the incarnation changes and the loss is reported on every open until the host appends a record. That record must fence old commands and grants.
6. If nothing committed is readable, `open` refuses. It never starts over silently.
7. A storage format from a newer version is refused and left unchanged. If the checksum shows that only the version byte is damaged, the file is read as usual. A later format must keep the version under its checksum.

**Telling a torn tail from a loss.** After each sync, and before anything is published, the store notes the synced index in `mark`. That note is not synced itself. Damage at or below it is a loss. An intact batch after the damage also proves a loss, because a batch is written only after the one before it was synced.

### Crash table

| Crash | On disk | Clients saw | Recovery |
| --- | --- | --- | --- |
| Before the write | Nothing | Nothing | Previous state |
| During the write or sync | None, part or all of the batch | Nothing | Whole records are kept, the rest is dropped. Same incarnation. |
| After the sync, before publishing | The batch | Nothing | The batch is committed and replayed |
| After publishing, before dispatch | The batch with its dispatch intent | The events | The dispatch is unresolved and not repeated |
| After dispatch, before its outcome is committed | The same | The same | The same |

The last two rows state what the store guarantees. How the session reports them belongs to the protocol contract.

### Not covered

- Two faults together: power loss that drops `mark`, and corruption of a last batch that had been synced. This looks like a torn tail, so nothing is fenced, even if that batch held a revocation. Closing it would cost a second sync per commit.
- A whole directory restored from an older copy. Nothing inside it shows this, so access that was revoked after the copy was made comes back. A client that names an event this log does not have is evidence, but it is only told to resync. Its earlier commands are not refused, so this part of RIG-EVT-005 is **not met**. It needs an addition to the protocol.
- Network file systems, which may not honour the lock.
- Windows has no directory sync, so the time at which a rename becomes durable is not known there.
- Windows access is restricted when the directory is created. An existing directory's access list is not checked.
- Contents are not encrypted. The files are readable by their owner and by an administrator.

## Local transport

A default start opens no TCP socket. Local clients use a Unix socket or a Windows named pipe. A loopback listener on 127.0.0.1, for the iPhone simulator, needs an explicit flag. There is no option for any other address.

### Frames

A 4-byte big-endian length, then that many bytes of UTF-8 JSON holding one object. The same on every transport.

| Limit | Bytes |
| --- | --- |
| Either direction before authentication | 4 KiB |
| Client to host | 1 MiB |
| Host to client | 16 MiB |

A zero length, an excessive length or invalid JSON closes the connection. The host never skips ahead to look for a valid frame. A web page can reach a loopback port, and the first four bytes of any HTTP request or TLS handshake read as a length far above the limit.

### Authentication

On a Unix socket the socket's directory is accessible to its owner only and the host checks the peer's user ID. The actor is then the device `local`, and the session protocol starts at once. On a named pipe and on loopback both sides prove that they hold the device's 32-byte key. The key never crosses the connection.

```text
client  {"kind":"auth","body":{"device_id":"phone-1","nonce":"<hex>"}}
host    {"kind":"challenge","body":{"nonce":"<hex>","proof":"<hex>"}}
client  {"kind":"proof","body":{"proof":"<hex>"}}
```

The session protocol follows, starting with the client's `hello`, which the client may send together with its proof. A refused peer gets `{"kind":"closed","body":{"reason":"unauthorized"}}` instead. Hexadecimal digits are lowercase.

A proof is `HMAC-SHA256(key, label 00 device_id 00 client_nonce host_nonce endpoint)`. The label is `zrig-host-v0` or `zrig-client-v0`. Nonces are 32 bytes. The endpoint is the port as two big-endian bytes, or the pipe name in UTF-8. The client uses the endpoint it dialled and the host the one it listens on. This stops a process that took over an old port from relaying the exchange to the host's new port. A device ID follows the session protocol's rule for IDs, because the device is the actor.

[Test vectors](../../crates/zrig-client/fixtures/handshake-v0.json) come from a separate implementation.

An unknown device gets a challenge like any other and is refused after it answers. A device that was revoked, or that lost its access with lost history, completes the exchange and is told so in answer to `hello`. That is why its key is kept.

The exchange must finish within 5 seconds. At most 16 connections may be in it at once. When one more arrives, the oldest has to go, so clients that say nothing do not keep others out.

A named pipe's name is random. The name and its key are in `endpoint.json` in the session directory, which only the owner can read. On every platform that file also names the session. The pipe refuses remote clients. Other local users can open it for reading under the default pipe access, but the host sends nothing before the first message, which they cannot write. They cannot add an instance of the pipe either, so they get none of its clients. If the name were taken before the host starts, the host would refuse to start. A client that is sent to someone else's pipe by the file of a crashed host sends only its own challenge, because it demands the host's proof first.

**Known limit on Windows, accepted for M0:** a user who opens the pipe for reading very often can push out new local clients before they have proved themselves, or keep the pipe busy, and so delay them. Clients that are already connected are not affected. This was worked out from the code. A sustained attack has not been tried. It has to be closed before the first Windows release. That needs an access list on the pipe, which the standard library and tokio only offer through unsafe calls. The crate [interprocess](https://github.com/kotauskas/interprocess) 2.4.11 looks like a candidate: a safe function reads an access list from text, a listener option applies it, and it supports tokio. It has not been reviewed or tried.

### Closing

The reasons belong to the session protocol. A client believes a reason only after the host has proved itself. Before that, any close is an ordinary connection failure, so another process on the port cannot make a phone give up.

### The client's side

`zrig-client` keeps a connection: it authenticates, says `hello`, delivers every frame in order and connects again after a loss, with pauses from 0.1 to 2 seconds. It stops for good after `revoked`, `unauthorized` or `unsupported_schema`. It never attaches or sends a command again by itself, because that depends on the replica, which the view holds. When a frame can't be read, it tells the view before it reports the loss. The view then attaches without a position, or it would get the same frame again. A frame is never carried over to the next connection.

A local client reads the session ID from `endpoint.json` before it connects, and does not connect if a host of another session runs in that directory later.

### Liveness

Either side may send a `ping` and the other answers with a `pong`. After `welcome` the host sends one every 15 seconds, also to a client that is busy reading. Either side drops the connection after 45 seconds without receiving anything. `zrig-client` answers pings itself, does not deliver them to the view, and sends none.

## Trying a client

`cargo run -p zrig-host --example stand_in -- <new directory> [milliseconds]` runs a host with the real log, sockets and authentication, and with stand-in session logic. It listens in that directory and on 127.0.0.1, and prints one line of JSON with `port`, `device_id`, `key` and `session`. The key is new for every run.

A script stands in for the provider and nothing is executed. Every message starts a turn with a tool, some output and an approval. The turn ends once the approval is answered. The script waits before each step, 300 milliseconds unless another number is given, so a client can be away while something happens. The logic refuses `interrupt`.

## Open questions

- Where a diverged client is reported. The client is told, but nothing tells the user on the host's side yet.
