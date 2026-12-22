# Fault model

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

`zrig-sim` runs one session with a host, a disk, a provider and two to four clients from a single seed. The seed decides scheduling, IDs, provider behaviour, client actions and faults. The same seed gives the same run log, byte for byte, on every platform.

## What a result means

**The host under test is a stand-in inside `zrig-sim`.** It exists to test the harness. A clean run says that the checker and the stand-in agree. It says nothing yet about `zrig-core`, `zrig-store` or `zrig-host`, and it is not evidence for a row in the verification matrix. The real host takes the stand-in's place when its interfaces are available.

## Running it

| Command | Purpose |
| --- | --- |
| `cargo test -p zrig-sim` | Tests of the simulator, the fixed seeds and every planted bug. CI runs this. |
| `cargo run --release -p zrig-sim` | The fixed seeds, 0 to 1,999, with a count of each fault |
| `cargo run --release -p zrig-sim -- --seeds 0..1000000` | A longer run |
| `cargo run -q -p zrig-sim -- --seed 7 --log` | One seed with its whole log |
| `cargo run --release -p zrig-sim -- --plant DecideTwice` | See a planted bug being caught |

A failing seed prints the command that replays it.

## Invariants

The checker reads the durable bytes on disk, what the host sends and dispatches, and what the provider and clients did. It keeps its own model and never asks the host for its state. A recorded change counts only if something outside the host explains it: a command that a client sent, output that the provider produced, or a restart.

| Invariant | Rule | Requirement |
| --- | --- | --- |
| `Converges` | A client always holds a prefix of the durable log. An unrevoked one ends with all of it. | RIG-EVT-002 |
| `OneDispatch` | Each command is dispatched at most once, as it was accepted, to the run it was accepted for. | RIG-CMD-001 |
| `Settled` | A command accepted by a host that survives is dispatched. Every dispatched command ends as delivered, or as unresolved if its run is over. | RIG-CMD-001, RIG-CMD-002 |
| `OneStart` | A provider starts once for each recorded run, after the run is durable. | None yet |
| `OneResult` | Each command has one durable result. Retries return it. A device that uses another device's command ID gets no answer about that command. | RIG-CMD-001 |
| `OneDecision` | One decision per request revision. | RIG-CMD-002 |
| `Private` | The shared log never holds what a rejected command said, or a secret answer. | None yet |
| `Effective` | Every accepted command has the change it asked for, recorded in the same commit. | RIG-CMD-001, RIG-CMD-002, RIG-AUTH-002 |
| `Justified` | Every other recorded change has a cause outside the host. | None yet |
| `ValidDecision` | A decision names an open request, its current revision and an offered option. | RIG-CMD-002 |
| `DurableFirst` | Nothing is sent or dispatched before it is durable. | None yet |
| `HistoryKept` | Durable events never change or disappear, and event IDs are unique. | RIG-EVT-001 |
| `SilentAfterRevocation` | Once a revocation is durable, the host writes nothing to that device. | RIG-AUTH-002 |
| `NoCommandAfterRevocation` | A revoked device commits nothing. | RIG-AUTH-002 |
| `RequestsEnd` | A request ends with its turn, or when an interrupt of that turn commits. | None yet |
| `TrueOutput` | Output is recorded once, with the content the checker compares, against the run and turn that produced it, even if that turn is over. | None yet |
| `OutputKept` | Output given to a host that survives is in the log. | None yet |
| `Progress` | Once faults stop, every command gets a result and the run goes quiet. | RIG-CMD-001 |

`TrueOutput` compares which items came, how a tool ended, and the turn and number of options of a request. It does not compare text.

The shared log shows every device each command's ID, sender, digest and outcome. That is intended. `Private` works because every prompt text and secret answer is a random number, so the checker can look for it in each event. It cannot tell what a digest gives away, and a rejected decision's option is too small a number to look for.

`Progress`, `Settled` and `OutputKept` matter because a host that does nothing breaks no safety rule.

Bugs are planted in the stand-in host and the simulated client only, never in a product crate. They stay there. A test requires every invariant to have a planted bug and every planted bug to be caught by the invariant it is meant to break.

## Faults covered

| Where | Faults |
| --- | --- |
| Client connection | Message dropped, duplicated, reordered or delayed. Disconnect noticed at different times by each side. Client stops reading. |
| Storage | Write fails part way. Sync fails. |
| Host process | Killed before, during or after a write, and before or after a sync, a send, a provider start and a dispatch |
| Power | Lost at a kill, or later while the host is down. Any part of the unsynced data may survive, with zeros in the gaps. |
| Provider | Repeated or malformed output, exit during a turn, interrupt ignored or acknowledged late, output after an interrupt, request replaced by a new revision, output from a dead run |
| Clients | Revocation sent, device durably revoked, revoked device returns, command retried, command ID reused by another device, decision on a request that has ended |

Each seed uses its own mix of faults. Faults stop before the end so that recovery can be judged. The fixed seeds must hit every fault in this table.

## Storage assumptions

- **A record that can be read is not necessarily durable.** After a process kill the last records may exist only in the page cache.
- **A sync after a failed sync proves nothing.** The failed one can leave pages marked clean, so the next one succeeds without writing them, also when it writes other pages. A restarted host therefore writes the bytes it read again before it syncs and relies on them. This is a simulation assumption. [Rebello et al. (USENIX ATC 2020)](https://www.usenix.org/conference/atc20/presentation/rebello) found that ext4, XFS and Btrfs all mark the pages clean, and that what a page then contains varies. Here it keeps the new bytes until power is lost. It has not been reproduced here on a real one.
- Syncing a file does not make its name durable. After a power loss any subset of unsynced creations, renames and removals may survive. A rename is atomic. The stand-in keeps one file, so only the disk model's own tests use this until `zrig-store` is driven here.
- A truncation is treated as durable at once.
- A dropped, duplicated or reordered message cannot happen inside one healthy stream socket. The simulator still injects them because RIG-EVT-002 requires clients to handle them.

## Real components

| Simulation | Real | Stand-in | What it is evidence about |
| --- | --- | --- | --- |
| `replica.rs` | `Replica` and the control rules in `zrig-core` | The host. Histories are generated and grouped into commits. | What a client shows and offers |
| `host.rs` | `Host`, `Store` and the clients' `Replica` | The session logic, the provider, the disk and the transport | Storage and delivery only |

**Client replica.** Frames arrive in order, or are also lost, repeated and reordered. Hostile frames include a different event at a known position, and snapshots and attach answers that are out of date or from another log. A separate model of the protocol's rules says which actions are possible after each event. Run `cargo run --release -p zrig-sim --example replica -- 0 5000`.

**Host and store.** The process is killed at any disk call, inside a write or between calls. Writes and syncs fail, and power is lost. History, snapshot and reply limits are small, so compaction and slow clients occur in most seeds. In some seeds one stored file is changed, cut or deleted. Then the host must keep everything it had acknowledged, or begin a new incarnation from a true beginning and end every device's access, or refuse to open. A refusal is right only if every snapshot and the first record had changed, or if a version byte had. If a version byte is the only damage, nothing may be lost. After a loss, devices try again with their old keys and old commands. The stand-in logic saves its whole event log, so the checker reads the full history from the disk without asking the host. Run `cargo run --release -p zrig-sim --example host -- 0 1000`.

The host simulation does not cover damage to the last batch while `mark` is missing, more than one damaged place, a directory restored from an older copy, the file-system `Disk`, sockets, authentication or two hosts on one store.

## Not covered

This list is about the stand-in simulation.

- Corruption of data that was already synced, and a log restored from an older copy. The log's incarnation never changes in the simulator.
- Snapshots, compaction and a cursor older than the retained history
- Unknown event types and version negotiation (RIG-EVT-003)
- Client state and available actions. Clients are compared by the events they hold, not by a rendered view.
- Two hosts opening one store, disk full as a lasting condition, and clock jumps
- Several sessions in one host
- Pairing, credentials and access scopes other than owner and revoked
- Lasting side effects of an orphaned provider process, beyond counting the commands it received
- Threads and real sockets. The simulator calls the host from one thread.
- Real process behaviour on Linux, macOS and Windows
