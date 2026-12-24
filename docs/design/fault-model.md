# Fault model

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

`zrig-sim` runs one session with a host, a disk, a provider and two to four clients from a single seed. The seed decides scheduling, IDs, provider behaviour, client actions and faults. The same seed gives the same run log, byte for byte, on every platform.

## What a result means

There are three simulations, and the host simulation runs in two ways. They share the random numbers and the disk model, and each has its own checker.

| Simulation | Code under test | What a clean run says |
| --- | --- | --- |
| Session (`world.rs`) | A stand-in for the host inside `zrig-sim` | The checker and the stand-in agree. It exists to test the harness. |
| Host (`host.rs`) | The real `zrig-host` and `zrig-store`, with real `zrig-core` replicas as clients | Storage and delivery held. The session logic is a stand-in, so it says nothing about that. |
| Host with the real session logic (`host/real.rs`) | The same, with `zrig_core::Session` | Commands, requests and dispatches also followed the session protocol |
| Replica (`replica.rs`) | The real client replica of `zrig-core` | A view never offers what is not possible, and recovers |

None of them is by itself evidence for a row in the verification matrix.

The sections up to "Faults covered" describe the session simulation, unless they say otherwise.

## Running it

| Command | Purpose |
| --- | --- |
| `cargo test -p zrig-sim` | Tests of the simulator, the fixed seeds and every planted bug. CI runs this. |
| `cargo run --release -p zrig-sim` | The fixed seeds, 0 to 1,999, with a count of each fault |
| `cargo run --release -p zrig-sim -- --seeds 0..1000000` | A longer run |
| `cargo run -q -p zrig-sim -- --seed 7 --log` | One seed with its whole log |
| `cargo run --release -p zrig-sim -- --plant DecideTwice` | See a planted bug being caught |
| `cargo run --release -p zrig-sim --example host -- 0 3000` | The real host and store on these seeds |
| `cargo run --release -p zrig-sim --example host -- 0 1500 real` | The same with the real session logic |
| `cargo test -p zrig-sim --test unresolved` | Crashes around one dispatch, with the real session logic |
| `cargo run --release -p zrig-sim --example replica -- 0 3000` | The real replica on these seeds, on both kinds of link |

A failing seed prints the command that replays it.

## Invariants

The checker reads the durable bytes on disk, what the host sends and dispatches, and what the provider and clients did. It keeps its own model and never asks the host for its state. A recorded change counts only if something outside the host explains it: a command that a client sent, output that the provider produced, or a restart.

| Invariant | Rule | Requirement |
| --- | --- | --- |
| `Converges` | A client always holds a prefix of the durable log. An unrevoked one ends with all of it. | RIG-EVT-002 |
| `OneDispatch` | Each command is dispatched at most once, as it was accepted, to the run it was accepted for. It is recorded as delivered only if a running host was told so. | RIG-CMD-001, RIG-CMD-004 |
| `Settled` | A command accepted by a host that survives is dispatched. Every dispatched command ends as delivered, or as unresolved if its run is over. | RIG-CMD-001, RIG-CMD-002, RIG-CMD-004 |
| `OneStart` | A provider starts once for each recorded run, after the run is durable. | None yet |
| `OneResult` | Each command has one durable result. Retries return it. A device that uses another device's command ID gets no answer about that command. | RIG-CMD-001, RIG-CMD-005 |
| `OneDecision` | One decision per request revision. | RIG-CMD-002 |
| `Private` | The shared log never holds what a rejected command said, or a secret answer. | None yet |
| `Effective` | Every accepted command has the change it asked for, recorded in the same commit. | RIG-CMD-001, RIG-CMD-002, RIG-AUTH-002 |
| `Justified` | Every other recorded change has a cause outside the host. | None yet |
| `ValidDecision` | A decision names an open request, its current revision and an offered option. | RIG-CMD-002, RIG-CMD-006 |
| `DurableFirst` | Nothing is sent or dispatched before it is durable. | RIG-EVT-004, RIG-CMD-004 |
| `HistoryKept` | Durable events never change or disappear, and event IDs are unique. | RIG-EVT-001, RIG-EVT-004 |
| `SilentAfterRevocation` | Once a revocation is durable, the host writes nothing to that device. | RIG-AUTH-002 |
| `NoCommandAfterRevocation` | A revoked device commits nothing. | RIG-AUTH-002 |
| `RequestsEnd` | A request ends with its turn, or when an interrupt of that turn commits. | RIG-CMD-006 |
| `TrueOutput` | Output is recorded once, with the content the checker compares, against the run and turn that produced it, even if that turn is over. | None yet |
| `OutputKept` | Output given to a host that survives is in the log. | None yet |
| `Progress` | Once faults stop, every command gets a result and the run goes quiet. | RIG-CMD-001 |

`TrueOutput` compares which items came, how a tool ended, the turn and number of options of a request, and whether an interrupt was acknowledged. It does not compare text.

The shared log shows every device each command's ID, sender, digest and outcome. That is intended. `Private` works because every prompt text and secret answer is a random number, so the checker can look for it in each event. It cannot tell what a digest gives away, and a rejected decision's option is too small a number to look for.

`Progress`, `Settled` and `OutputKept` matter because a host that does nothing breaks no safety rule.

Bugs are planted in the stand-in host and the simulated client only, never in a product crate. They stay there. A test requires every invariant to have a planted bug and every planted bug to be caught by the invariant it is meant to break. Another test takes each kind of fact in turn and loses it, records it twice, or changes one of its fields. All must be caught.

## Requirements covered by the stand-in

The verification matrix asks for these situations by name. The simulator counts each one, and the fixed seeds must reach them all. A bug planted for each requirement must be caught.

| Requirement | Situations | Planted bugs |
| --- | --- | --- |
| RIG-EVT-004 | The power is cut with a write not synced, with a synced event sent to nobody, and with the newest event at a client. An event counts for one cut of each kind at most. | `PublishBeforeSync`, `SkipRecoverySync`, `SyncWithoutRewrite`, `IgnoreSyncFailure`, `LoseLastRecord` |
| RIG-CMD-004 | The host stops with an intent recorded and not sent, and with one sent and not confirmed. This is counted when the host stops, whatever it records later. | `DispatchBeforeSync`, `ForgetIntents`, `AssumeDelivered`, `Redispatch` |
| RIG-CMD-005 | The sender of a dispatched command got no answer before a restart, sends it again and reads the original result | `ForgetCommands`, `SilentRetry` |
| RIG-CMD-006 | A decision before and after the end of the turn, an interrupt, and an exit that the provider makes while the host is running | `LeaveRequestsOpen`, `InterruptKeepsRequests`, `ExitKeepsRequests`, `AcceptStaleDecision` |

This shows that the checks work, not that the product meets the requirements. For the product, see [the real session logic](#the-real-session-logic).

One guess is not caught. A host hears that a command was delivered, its write fails, and it stops. If the next host records the command as delivered, the checker accepts it, because a host was told so, although this one cannot know. The statement is true, and this comes after the two windows that RIG-CMD-004 names. Seed 1162 shows it: compare `--seed 1162 --log` with and without `--plant AssumeDelivered`. The crash tests of the real session logic cover this order.

The stand-in cannot cover RIG-EVT-005 and RIG-EVT-006. It never loses committed history, and its queues have no limit. The host simulation covers both, as described below.

## Faults covered

| Where | Faults |
| --- | --- |
| Client connection | Message dropped, duplicated, reordered or delayed. Disconnect noticed at different times by each side. Client stops reading. |
| Storage | Write fails part way. Sync fails. |
| Host process | Killed before, during or after a write, and before or after a sync, a send, a provider start and a dispatch |
| Power | Lost at a kill, or later while the host is down. Any part of the unsynced data may survive, with zeros in the gaps. |
| Provider | Repeated or malformed output, exit during a turn, interrupt ignored or acknowledged late, output after an interrupt, request replaced by a new revision, turn or process that ends while a request is open, output from a dead run |
| Clients | Revocation sent, device durably revoked, revoked device returns, command retried, command ID reused by another device, decision on a request that has ended |

Each seed uses its own mix of faults. Faults stop before the end so that recovery can be judged. The fixed seeds must hit every fault in this table.

## The real host and store

`host.rs` is a second driver of `zrig-host`, next to the real process. It calls the host from one thread, supplies its disk, IDs and clock, and reads the files itself after every commit. What the files say, and what the session logic was asked and decided, is compared with what the host does. The host's own report is never used for that.

Three real replicas are the clients. Some are *careful*: they leave their commands to the replica, as the terminal does. It sends them again only when the host has confirmed the position, and says what became of each. The others send them again at once, and also send very old ones, to show that the host does not rely on good clients.

| Rule | What is checked | Requirement |
| --- | --- | --- |
| `KeepsHistory`, `KeepsIdentity`, `KeepsKeys` | What was committed is there after any crash, unchanged, with the keys of the devices | RIG-SES-001, RIG-EVT-004 |
| `FencesAfterLoss`, `RefusesOnlyLoss`, `Reopens` | After damage, the host starts a new incarnation with `history.lost` as its first event and nobody has access. It refuses to open only if nothing can be read. | RIG-SES-002 |
| `Fences` | A client is told `diverged` only when its new fence is in the log. No command that it made before then gets to the session logic again. Others keep their fences. | RIG-EVT-005 |
| `MarksCommits` | Exactly the last event of each record ends a commit | RIG-EVT-004 |
| `Faithful`, `CommittedOnly`, `SilentAfterFailure` | Exactly what the logic decides is stored, and only then handed over | RIG-EVT-001, RIG-EVT-004 |
| `InOrder`, `Converges`, `Delivers` | Snapshot, replay and live events join without loss. A client is never continued from inside a commit, and never sent a commit of more than 256 events one by one. | RIG-EVT-002 |
| `TrueResults`, `Once`, `OneDigest` | A command has one result, one digest and one dispatch. The provider's own count is kept across restores. | RIG-CMD-001, RIG-CMD-002 |
| `OnlyAdmitted`, `TrueCloses`, `BoundedAnswers` | Nothing but a true reason is sent to a device without access. A client that leaves its answers unread is not read from. | RIG-AUTH-002, RIG-EVT-006 |
| `Bounded` | Events wait for a client one by one only up to the limit in number and size, or up to the latest commit. Past that it gets a snapshot. What the host reports as waiting is what the files hold and the client was not sent. | RIG-EVT-006 |
| `Independent` | Once all is committed, a client that takes frames is given all that it is owed, also while others do not read | RIG-EVT-006 |
| `Settles` | A careful client hears once what became of each of its commands. `accepted` and `rejected` are what the files record. After `refused` or `rejected`, the command has no effect, also later. It hears "unknown" only after something that makes it so: the host did not confirm its position, a repeated copy was refused, or its access ended. A command in such doubt is not sent again. This checks `zrig-core`, not the host. | RIG-CMD-001, RIG-EVT-005 |

**Faults:** kills before, during and after every disk call, failed writes and syncs, power loss, and stored files that are changed, cut or deleted. An older copy of the whole directory is put back while the host is stopped. Clients forge positions, name positions inside a commit, cause more fences than allowed, reuse another device's command ID, send commands for another session and break the framing.

**Queue limits.** Each seed has its own small limits: 1 to 39 events, up to 20,000 bytes and 1 to 4 answers. Clients stop reading at random, for example in the middle of a snapshot or before a crash. The fixed seeds must include a client that is up to date while another is past its limit, and a snapshot for one that is. A host that gives a snapshot sooner than it has to is not noticed. That is allowed, and the tests of the host cover it. How much the operating system holds for a socket is not part of this.

**The known limit is tested too.** A client that saw an event which the older copy does not have cannot run its command twice. A client that saw nothing newer can, and nothing shows it. Two scripted tests in `host.rs` show both, for clients that wait for the confirmation and for clients that do not. A client that saw nothing newer can also hear that its command was rejected, although it had run before the older copy was put back: the older log decides the second copy anew. The simulator accepts that only if the effect came before the copy was put back, and counts it. [Session host](host.md) describes the limit.

Not covered here: an answer that arrives before the events it depends on, because this host sends them in order, sockets, real files, and damage to the last batch together with a power loss, which [the store](store.md) can't always notice. A lying disk is planted, and it is caught.

## The real session logic

The host simulation can run `zrig_core::Session` instead of the stand-in, through the same code in `zrig-host` as the real host. Everything in the section above is still checked. One more rule, `Follows`, compares the session with two things that don't use its code:

- **A model of the outcomes**, written from [the session protocol](session-protocol.md). It reads the stored events and what the clients sent, and says what each command may lead to.
- **A provider with its own table.** It knows what it asked, in which version, and what it was told. An answer must reach exactly the version that the person saw. What the provider waits for must be what people see as open.

What people see is compared with the text, turn and item that the provider asked in that version. When the host ends a request by itself, the denial or cancellation has to fit the reason in the log and the options that the provider offered. It may come once, with one cancellation after a denial. An interrupt has to go to the run and turn that the person saw. For every message, item and request, the places in the state have to say correctly whether the provider knows it. Each turn has to show what the provider said last about its usage, and the sum over the turns whether anything can be missing. A dispatch may be `closed` only if the provider closed the request that it answered.

An item ends once, exactly as the provider said it first: the outcome, what stopped it and the exit code. Nothing else gives it an end, not an interrupt and not the end of its turn. Only when its run ends does an open item become `unresolved`. The simulated provider uses every outcome of the protocol, and it also ends items that have ended already or never began.

The provider may refuse an answer, and its adapter may not take a denial. The simulated provider then goes on waiting until the host cancels the request, so a missing cancellation is noticed too.

The protocol does not say how the host ends a request that is `not_answerable`. The check accepts a cancellation or a denial that holds once, unless another option has the ID of that denial. The provider could then take it for the other option, even for a grant.

| Situation | Requirement |
| --- | --- |
| Commands sent again, before and after a crash, by the same device and by another | RIG-CMD-001, RIG-CMD-005 |
| Several devices that answer one request | RIG-CMD-002 |
| A dispatch that a crash leaves in doubt | RIG-CMD-004 |
| An item that ends in each way that a provider can report, or is still open when its run ends | RIG-CMD-003 |
| A request that ends with its turn, its run or an interrupt, before and after an answer | RIG-CMD-006 |
| A request that changes, also when only its turn or item differs or when it looks the same, and while an answer is on its way | RIG-AUTH-003, RIG-CMD-006 |
| A request that would expand access or might | RIG-AUTH-003 |
| A request with two options of the same ID, also when both are grants, which nobody can answer | RIG-AUTH-003 |
| An answer or a denial that the provider does not take | RIG-CMD-006, RIG-AUTH-003 |
| A turn that goes on after an interrupt, confirmed or not, and another attempt. A refusal before the time for it is over. | RIG-CMD-003 |
| A run that begins anew below a conversation or below nothing but a notice or a limit, or goes on with its session, in a folder and a mode that are known or not. The provider confirms that it goes on at once, later or never, also when nobody asked. | RIG-SES-003, RIG-REN-001 |
| What a turn has used, reported before its end, after it or never, for a turn that nobody knows, or by a run that has ended. Numbers are missing, zero or larger than any reader takes. A limit of the account, with and without a time. | RIG-COST-001, RIG-COST-002 |

The test fails if its seeds miss one of the situations that it lists.

**Crashes around one dispatch** have their own tests in `tests/unresolved.rs`, for a message, an answer and an interrupt (RIG-CMD-004, RIG-CMD-005). The process stops after the intent is durable, after the driver has it, after the provider has it, and after the provider confirmed it but before that is durable. The provider counts 0, 0, 1 and 1 sends. After the restart each dispatch is unresolved, and neither the restart nor a retry sends it again. Another test stops the process at every call to the disk. A third one is about answers and interrupts whose turn had ended on disk before the crash (RIG-CMD-004). What was recorded as sent stays `sent` then, and is not sent again either.

**How the checks are tested:** unit tests in `host/real.rs` take a run that keeps the contract, change one thing in it and require that this is noticed. No bug is planted in a product crate. Bugs are put into a copy of the code by hand, and CI does not run that. One of them gets through: a check of who sent a command that is sent again. The host gives another device's command another digest, so the session never needs that check here.

Not covered here: questions, file changes, and the translation in a real adapter.

## The real client replica

`replica.rs` makes a history of random commits and sends it to a real replica, on an ordered link and on one that loses, repeats and reorders frames. The host can be restored to an older copy. After every frame, what the replica shows and offers is compared with a model that was written from [the session protocol](session-protocol.md) and not from the replica's code.

- **What it offers:** exactly the actions that are possible. None after a contradiction, none from inside a commit, none on an ended or interrupted turn, and none that expand access or might. A reason about the access that is new to the client leaves the denial and nothing else. In some histories the host is newer than the client. A request can have a member that the client does not know, and then no answer to it is offered. The sandbox can be in a state that the client does not know, which counts as unknown.
- **What it notices:** the model notes every event and every end of a commit that the host has said, whether the client applied it or not. It then contradicts one of them. The client has to stop, and only an attach that the host answers without confirming the position starts a new history.
- **What it sends:** commands again only after a confirmed attach, and new ones with the fence and incarnation on the screen.
- **How it recovers:** a client that does what its status asks for gets back to live.

The test fails if its seeds miss one of the situations that it lists, such as a request that the client does not know in full.

Histories here are shorter than the 256 events that a replica has to remember, so that limit is not tested here.

## The fake behind the provider interface

`zrig-provider-fake` holds two fakes. The session simulator still uses the first, which has its own small API. `process` and `adapter` put a second one behind the `zrig-provider` interface. The process has a clock and speaks JSON lines. The adapter has none and knows only the bytes it is given.

`cargo test -p zrig-sim --test provider` plays 3,000 random runs with random operations, stream boundaries and kills. It checks that:

- the events follow the rules of `zrig_provider::Checker`, and every operation settles
- a command that was asked about runs only if that exact command was allowed
- the process gets each operation at most once, and never one that was rejected
- the process gets no answer to a request once the adapter has reported the end of its turn or item
- every receipt for an answer or an interrupt names the turn it was sent for
- a turn goes on once the process was told how its request ends
- the adapter writes nothing after it closes the input

These faults can be scripted, and each has its own test:

- **Requests:** one replaced while it is open, one asked again in other words after a refusal, one that stays open after its turn or item has ended, one for an item that had already ended, and an operation altered after it was shown.
- **Settings** that change while a request is open, to a given sandbox state and approver. This adapter then closes an approval at once and keeps a question. Later requests are judged by the new state. An adapter may also end the run, which is not covered.
- **Receipts:** none at all, or one with nothing but the ID.
- **Sessions:** no ID, a resume that is refused, one that returns another session, and a shutdown before the session is ready.
- **Output:** commands that finish after an interrupt, repeated lines and token totals, malformed lines, and request numbers that start at 0 again in the next run.
- **A capability** lost during the run, also while a request that needs it is open. The adapter then withdraws the request, and shows no more of that kind.

An answer can cross the end of its turn or item on the way. The adapter then sends it, because it has not read of the end yet, and this process still acts on it. A test shows this for both. Only the provider itself can prevent it.

Not covered: callbacks, secret fields, and questions with several fields or options.

This is evidence for the fake and its adapter only. No host drives it, and it says nothing about a real provider.

## Storage assumptions

- **A record that can be read is not necessarily durable.** After a process kill the last records may exist only in the page cache.
- **A sync after a failed sync proves nothing.** The failed one can leave pages marked clean, so the next one succeeds without writing them, also when it writes other pages. A restarted host therefore writes the bytes it read again before it syncs and relies on them. This is a simulation assumption. [Rebello et al. (USENIX ATC 2020)](https://www.usenix.org/conference/atc20/presentation/rebello) found that ext4, XFS and Btrfs all mark the pages clean, and that what a page then contains varies. Here it keeps the new bytes until power is lost. It has not been reproduced here on a real one.
- Syncing a file does not make its name durable. After a power loss any subset of unsynced creations, renames and removals may survive. A rename is atomic. The stand-in keeps one file. The host simulation uses this with `zrig-store`.
- A truncation is treated as durable at once.
- A dropped, duplicated or reordered message cannot happen inside one healthy stream socket. The simulator still injects them because RIG-EVT-002 requires clients to handle them.

## Not covered

The session simulation does not cover these. The other two do, as described above:

- Corruption of data that was already synced, a log restored from an older copy, and a new incarnation
- Snapshots, compaction and a cursor older than the retained history
- Client state and available actions

No simulation covers these:

- Version negotiation (RIG-EVT-003). Unknown event types are in the replica simulation.
- Two hosts opening one store, disk full as a lasting condition, and clock jumps
- Several sessions in one host
- Pairing, credentials and access scopes other than owner and revoked
- Lasting side effects of an orphaned provider process, beyond counting the commands it received
- Threads and real sockets. The simulator calls the host from one thread.
- Real process behaviour on Linux, macOS and Windows
