# Session host, store and local transport

**Proposed for ZH-M0** · [Architecture](../architecture.md) · [Requirements](../requirements.md)

Covers RIG-SES-001, RIG-SES-002, RIG-PRIV-001 and RIG-PLAT-001, and the durability that RIG-CMD-001 and RIG-CMD-002 rely on. Event and command meanings belong to the session protocol, not to this page.

Status: the store, framing, authentication and listeners exist with tests. The host shell, the client connection, the connection limit and the liveness checks are designed here and not built yet. Windows code has been compiled but not run.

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

Only direct replies are queued per connection. That queue is bounded, and reading from the client stops while it is full.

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
7. A storage format from a newer version is refused and left unchanged.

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

- Two faults together: power loss that drops `mark`, and corruption of a last batch that had been synced. This looks like a torn tail. Closing it would cost a second sync per commit.
- A whole directory restored from an older copy. Nothing inside it shows this. A client whose cursor is past the end of the log is evidence.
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

On a Unix socket the socket's directory is accessible to its owner only and the host checks the peer's user ID. The client still sends the first message, the host skips the challenge, and the actor is the device `local` whatever the message says. On a named pipe and on loopback both sides prove that they hold the device's 32-byte key. The key never crosses the connection.

```text
client  {"hello":{"versions":[0],"device_id":"phone-1","nonce":"<hex>"}}
host    {"challenge":{"nonce":"<hex>","proof":"<hex>"}}
client  {"proof":"<hex>"}
host    {"welcome":{"version":0,"session_id":"…"}}   or   {"close":"<code>"}
```

A proof is `HMAC-SHA256(key, label 00 device_id 00 client_nonce host_nonce endpoint)`. The label is `zrig-host-v0` or `zrig-client-v0`. Nonces are 32 bytes. The endpoint is the port as two big-endian bytes, or the pipe name in UTF-8. The client uses the endpoint it dialled and the host the one it listens on. This stops a process that took over an old port from relaying the exchange to the host's new port. A device ID is 1 to 64 characters from `a-z`, `0-9` and `-`.

[Test vectors](../../crates/zrig-client/fixtures/handshake-v0.json) come from a separate implementation.

An unknown device gets a challenge like any other and is refused after it answers. A revoked device completes the exchange and then gets `revoked`, so its key is kept.

The exchange must finish within 5 seconds. At most 16 connections may be in it at once.

A named pipe's name is random. The name and its key are in `endpoint.json` in the session directory, which only the owner can read. The pipe refuses remote clients. Other local users can open it for reading under the default pipe access, but the host sends nothing before the first message, which they cannot write.

### Close codes

| Code | Reconnect |
| --- | --- |
| `revoked`, `unauthorized`, `version` | No |
| `protocol`, `idle`, `shutdown`, any unknown code | Yes, from the last applied cursor |

A client believes a code only after the host has proved itself. Before that, any close is an ordinary connection failure.

### Liveness

Either side may send `{"ping":n}` and the other answers `{"pong":n}`. The host pings after 15 seconds without sending anything. Either side closes after 45 seconds without receiving anything.

## Open questions

- What the host does when a client's cursor is past the end of the log in the current incarnation. Proposal: that client resyncs and the host reports it. One client's claim should not fence every other client.
- How long command results are kept. They must be part of the snapshot state, and need a retention rule.
