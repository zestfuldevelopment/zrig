# Between an adapter and the session logic

**Proposed for ZH-M0** · [Architecture](../architecture.md) · [Session protocol](session-protocol.md) · [Requirements](../requirements.md)

An adapter in `crates/zrig-provider-…` reports what its provider does, in the types of `crates/zrig-provider`. The session logic in `crates/zrig-core` knows only the session protocol. `crates/zrig-bridge` translates between the two, for one run.

**It decides nothing.** What an adapter doesn't know stays unknown, and the session logic refuses it. The bridge has no I/O, clock, threads or random values, and no case for a particular provider (RIG-PRV-001).

**Whatever is new must be given a meaning here.** Every match names each case, and every struct of an adapter is taken apart by all its fields. A new kind of event in `zrig-provider` doesn't compile until someone has said what becomes of it.

## How a host uses it

1. The session logic asks for a run. The host starts the provider and makes a `Bridge` for that run.
2. If the provider can take a message at once, the host calls `started`, and the run [is ready](#when-a-run-is-ready). If the provider owes an answer first, the host leaves this out. The adapter says which it is with `opening`.
3. The host gives every event to `event` and every task to `task`, each as soon as it is there and in order.
4. The signals go to the session logic in the order in which they came back. They may arrive later than they were made.
5. An operation goes to the adapter. A task without an operation needs nothing from the adapter.
6. To end the run, the host takes the operation from `shutdown`.

`session` and `resumable` give the provider's own session IDs. They aren't in the log, because they mean nothing to a view.

**A host that wants to go on after a crash reads `resumable` after every event** and stores what it gets, because it hears of no end when it dies first. If a run that was asked to resume fails before it is ready, `resumable` is empty. That doesn't mean that there is nothing to continue. The host keeps the session that it asked for, until it starts a run [without one](session-protocol.md#what-the-provider-knows).

The host itself reports what no adapter can say: that the provider didn't start, that it takes long to, that a turn goes on after an interrupt, or that the host gave the provider up.

### When a run is ready

The session logic takes no message for a run before its first `Ready`. That one comes

- from `started`,
- with `SessionReady`, or
- right before the first signal that names a turn or a request. In a run that isn't ready, nobody could stop the one or answer the other.

What a provider says about its limits and capabilities doesn't make its run ready. The bridge keeps it, and the first `Ready` has all of it.

**Ready doesn't always mean that the session is open.** After an early turn or request, the adapter may still hold a message until `SessionReady`. The host's time for news about that message starts only then. An answer or an interrupt doesn't wait: the adapter hands it on or refuses it at once, and its time starts right away.

## What an adapter reports

| Event | What the session logic gets |
| --- | --- |
| `SessionReady` | `Ready` with everything that is known now. An unknown sandbox or approver is left out. `resumed` becomes `continues`, and every later `Ready` of the run repeats it. |
| `LimitsChanged`, `CapabilitiesChanged` | The same, if the run is ready already. Otherwise nothing [yet](#when-a-run-is-ready). |
| `SignIn` | A notice if the provider is signed out, otherwise nothing |
| `OpAcknowledged`, `OpSent`, `OpRejected`, `OpUnresolved` | `Dispatch` as `acknowledged`, `sent`, `refused` or `unresolved`. For an operation of the host itself, see [below](#what-the-host-does-by-itself). |
| `TurnStarted` | `TurnStarted` |
| `TurnEnded` | `TurnEnded` with the same outcome. Nothing for `Lost`, because the end of the run says it. |
| `ItemStarted`, `ItemOutput`, `ItemEnded` | The same, with the operation of a tool and [how it ended](session-protocol.md#how-an-item-ends). The bridge never works that out itself. A message of a person is [different](#messages-of-people). |
| `RequestOpened` | `RequestOpened` with the next [version](#versions-of-a-request). The reason of a question comes first, as a notice. |
| `RequestClosed` | `RequestClosed`, and whether an answer had been sent. Nothing for `RunEnded`, because the end of the run says it. |
| `Usage` | `Usage` with [the turn's total so far](#usage) |
| `LimitReached` | `Limit` with the time, if there is one |
| `Notice` | A notice. Its level is dropped. |
| `Unrecognized`, `Malformed` | A notice that says so, with the adapter's text |
| `Resumable` | Nothing. The bridge keeps it for the host. |
| `RunEnded` | `Ended` with the exit code. Every request is closed. |
| Any event of another run | Nothing |

**Why the end of a run speaks for its turns and requests.** The session logic marks an answer as `unresolved` if it was only `sent` and its turn was still going on. If the bridge ended that turn first, the answer would look as if nothing were in doubt (RIG-CMD-004).

### Access

This is the part that must not be wrong (RIG-AUTH-003). Only an approval whose `access` gives a basis can be allowed.

| The adapter says | `access` in the protocol |
| --- | --- |
| `Unknown` | Left out |
| `Expands` | `expands` |
| `Within(NoSandbox)` | `no_sandbox` |
| `Within(NoMarker)` | `no_marker` |
| `Within(NeverSandboxed)` | `never_sandboxed` |
| `Within(ProbedCase)` | `probed_case` |

The version and system of a test are not repeated for each request. `Ready` lists the ones that the adapter was tested on. One where only part was tested is left out, because a view takes everything else for untested. What the provider supports there still arrives in `capabilities`.

### Usage

An adapter reports what was used since its last report about the same turn. The session logic gets the turn's total each time, because in the log [the last report counts](session-protocol.md#what-a-session-has-used). The bridge adds up, for each number by itself (RIG-COST-001, RIG-COST-002).

- A number that no report has is left out of the total.
- If some reports have a number and others don't, the total has the sum of what there is, with `partial`.
- `partial` stays, once one report has it. A report can also have no number at all and say only that.

## What the session logic wants

| Task | What the adapter gets |
| --- | --- |
| `StartRun` | Nothing. The host has started the provider before it made the bridge. |
| `Dispatch` | `Submit`, `Answer` or `Interrupt`, under the ID of the dispatch |
| `Decline` | `Answer` with the option that refuses. A `Withdraw` always follows, in case the adapter doesn't take it. |
| `Withdraw` | `Withdraw` |
| Any task for another run | Nothing |

**A dispatch that can't be handed over is `refused`,** and the adapter never sees it. This happens when the provider no longer asks this version of the request, or when the bridge doesn't know the turn.

### Versions of a request

The provider can change a request while someone is reading it, or ask again after it has closed. The bridge numbers these versions from 1 without a gap. It goes on counting after a close.

A task names the version that it is about. The bridge compares it with the latest one before it hands anything over. An answer to an older version, or to a request that has closed, goes nowhere (RIG-CMD-006). The options and questions of each version have IDs of their own, so an old answer can't fit a new version by chance.

### What the host does by itself

The session logic ends some requests without a person, for example when nobody may allow them. The log then shows them as ended. So what becomes of a `Decline` or `Withdraw` isn't news about a command, and the bridge keeps it to itself. The ID of such an operation has a colon, which the ID of a dispatch never has.

There is one exception. If a `Withdraw` is refused while the provider still asks, the provider may wait for ever. The session then gets a notice, and also when the provider itself refuses a `Decline`. It gets none when the provider is about to exit, or when the adapter has already ended or answered the request.

### Messages of people

Some providers repeat each message that they get. The session logic has it already, with the name of the person who sent it. So the bridge waits until such a message is complete. If its text is that of a message that was sent and not yet repeated, it is dropped. Otherwise it is shown as a message without a sender.

## Tests

They are in `crates/zrig-bridge/tests/bridge`, with the real session logic behind the bridge.

| File | What it plays |
| --- | --- |
| `single.rs` | Every kind of event, task and access by itself |
| `recorded.rs` | The recorded runs of every adapter, read without knowing whose they are. Each is played twice in one session, so that the provider's IDs come again. |
| `fake.rs` | The scripted provider. At any moment, someone answers, interrupts or writes, or the provider exits or dies, while the session logic is up to two steps behind. |
| `check.rs` | What the log and a view must show after that, worked out without the bridge. The recordings and the scripted provider go through the same checks. |

`ZRIG_PAIRS=1 cargo test -p zrig-bridge` plays every pair of things that the scripted provider can do. That takes about three minutes of processor time.

## Not covered

- **The level of a notice** is lost here. The protocol has no place for it.
- **A message that the provider makes up** in exactly the words of one that was sent and never repeated counts as the repetition.
- **Long texts** are passed on as they are. The host limits its queues and frames.
