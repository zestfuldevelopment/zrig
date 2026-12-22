# Session protocol v0

**Draft, incomplete and not reviewed.** [Requirements](../requirements.md) · [Architecture](../architecture.md) · [Verification matrix](../verification-matrix.md)

The types are in `crates/zrig-proto`, the rules in `crates/zrig-core` and the shared fixtures in `fixtures/protocol/v0`.

For now this page records what has been settled, so that everything built on the protocol uses the same names. The full contract will replace it, with the reasons, the crash table and which guarantees come from the core and which from the host.

## Built

- Events, commands, frames, canonical state, available actions and the client replica.
- An approval is offered only when `expands_access` is false. Otherwise the host refuses it, and views list the decision as blocked with the reason `expands_access`.
- A grant that outlives the session is never offered. `offered()` in `zrig-core` lists the options that are.
- A refusal by the host reaches the provider as a denial that holds once, if the request has one. Otherwise, and whenever the turn was interrupted or is over, the host withdraws the request and the adapter cancels it in the provider's own way. The log gives the host's reason and never names a person.
- A request's digest is `sha256:` and the SHA-256, in hex, of its `ask` as canonical JSON (RFC 8785). A decision repeats it.

The host state machine in `zrig-core` is a draft. Only its approval rules have tests. Do not build on it yet.

## Settled, not built

### Commits

- One input to the host makes at most one commit. Its events are stored as one record, so all of them survive a crash or none do.
- The envelope member `ends_commit` is true on the last event of a commit and false on the others. Left out means false, so an event without the mark never becomes visible by itself. The mark is stored with the event, and a reader sees it on a kind that it does not know.
- A client holds events until the mark arrives, then applies the whole commit at once. Until then it is `catching_up` and offers no actions. It drops an unfinished commit when the connection ends.
- A commit has at most 256 events. A client that is still waiting for the mark after 256 goes to `resync`.
- No position points into the middle of a commit. That covers the cursor of a snapshot, `after` in `attach`, `head` in `attached` and `sequence` in a result. A host that is given such a position answers `diverged`.

### Attaching

- `attach` carries a number, also called `attach`, that the client picks and that is unique within its connection. `attached` and every `snapshot` repeat it. A client ignores either one unless it has the number of its latest attach.
- A snapshot is checked before it replaces anything: the attach number, the schema, the incarnation that `attached` named, and an event ID unless its sequence is 0. It may not go back behind the client's position unless the host said `diverged`. A snapshot that fails puts the replica into `resync`.
- `resync` lasts until a recovery succeeds. Results, later events and a disconnect do not clear it, and the next `attach` has no `after`.
- After `diverged` the old position and head no longer count, so a shorter history can become live.
- When events were dropped, or a result proves that some are missing, the status is `gap` and not `catching_up`.
- After `diverged` or a new incarnation, a client never sends an unanswered command again. It shows the outcome as unknown.

### Wire format

- Two events are equal when their decoded values are equal. Whitespace, member order and escapes do not matter.
- A member that is left out equals its default written out. The defaults are `skippable` false and `ends_commit` false.
- `null` is an error for every member this version knows.
- Integers are from -(2^53 - 1) to 2^53 - 1. There are no floats.
- Member names are ASCII at every depth, and a repeated name is an error. Names are compared after decoding escapes, so `"a"` and `"\u0061"` are the same name. Data whose names are not fixed goes in a list of name and value pairs.
- Every string is compared by its exact UTF-8 bytes, without Unicode normalization.
- Unknown members are kept at every depth, inside `cursor` too.
- A frame that breaks a rule is refused as a whole.

### Dispatches and interrupts

| Status | Meaning | Can become |
| --- | --- | --- |
| `pending` | Committed. Nothing more is known. | Any other |
| `sent` | Handed over. No receipt yet, and there may never be one. | `closed`, `acknowledged`, `refused`, `unresolved` |
| `closed` | The provider closed the request after the answer was sent. This does not show that it used the answer. | `acknowledged`, `refused` |
| `acknowledged` | The provider confirmed it. | |
| `refused` | The provider said no. It had no effect. | |
| `unresolved` | It may or may not have arrived. The host never sends it again. | `closed`, `acknowledged`, `refused` |

- Losing the provider after sending makes a dispatch `unresolved`. It never blocks the view.
- Every interrupt attempt is kept, with its own dispatch. An update names its dispatch, so a late one cannot touch a newer attempt.

### Available actions

- An action needs both a capability that the run declares and, for a decision, an option that the request offers. Losing a capability removes the action.
- A decision is blocked as `interrupted` when an interrupt of its turn was committed and not refused, as `turn_ended` when the turn is over and as `not_ready` when the run is over. An interrupt is blocked as `not_ready` when the run is over. This holds even if no withdrawal has arrived.
- A grant that the protocol cannot describe exactly, such as a duration the provider chose, is not offered.
- A process, a provider session ID and a positive receipt are all optional.
- Refusing input while a turn is active is a policy of v0, not a limit of the protocol.

### What the log may hold

- `command.recorded` holds the actor, the command ID, a digest of the command and the outcome. The content of an accepted command appears only in the event it causes. The content of a rejected command is never logged.
- An answer to a secret question is never logged or sent to another client. The log says only that an answer was given. The host hands it over from memory, so after a crash the dispatch is `unresolved` and the provider has to ask again.
- A record that contradicts the decision it belongs to blocks every action.

### Connection

- `hello` has no credential. The transport authenticates the device before the first frame.
- `ping` and `pong` go both ways, with the body `{"n": integer}`.
- A revoked actor ID cannot be admitted again. `history.lost` starts a new incarnation and clears the list of actors, so the host can admit an ID again after it. Lost history therefore needs no revocations.

## Open

- **Closing what a run leaves open.** The host now writes one event for each open request, item and turn. A run with many open items could exceed 256 events. The alternative is that `run.ended`, `turn.ended` and `interrupt.requested` close them by definition, which keeps every commit small.
- **The digest of a command.** A plain hash of a short text can be guessed. It needs a salt, or a place that is not sent to clients.
- **Starting from nothing.** Whether a host may answer an `attach` without `after` with events from sequence 1, or always sends a snapshot.
- **Unreadable frames.** What a client does after it refuses one.
- **What a run reports.** `run.ready` needs the state of the provider's sandbox, as `active`, `inactive` or `unknown`, so that views can say when an action runs without one. For a provider version that nobody has tested, views also need the installed version and the tested one. `run.ready` is already sent again when capabilities change.
- **Repeated requests.** After a refusal a provider may ask for the same thing again. That is a new request with a new ID, and the earlier decision does not answer it. Views need a way to show this without looking stuck.

## Checks still to write

The two fixtures so far show how a client draws events that the host has already decided. They are not evidence for RIG-CMD-001 or RIG-CMD-002, which need the host state machine.

Shared fixtures, run by Rust and Swift:

- Refused approvals: `expands_access` true, left out, and a request whose only grant outlives the session.
- A late `attached` for an earlier attach.
- A conflict followed by a result, and a conflict followed by a disconnect.
- `diverged` onto a shorter history, and a new incarnation.
- A delta delivered twice while it is held and once more after it was applied.
- Two interleaved sessions.
- Unknown events, skippable and not, and unknown members at every depth.
- An interrupt, a question, a snapshot, a viewer who may do less, and `closed` with the reason `revoked`.
- A command record that contradicts its decision.
- Raw text: one event written in two ways, strings that differ only in Unicode form, a repeated name hidden by an escape, a name outside ASCII, `null`, and an integer out of range.

The ordered replay that these are compared with has to be kept per incarnation, and has to fail when two events claim one sequence.

Host state machine, in Rust:

- A lost reply and a retry: one dispatch and the same result. A reused ID with another payload, and with another actor.
- Opposite decisions in both orders, an invalid answer followed by a valid one, a new revision, and exactly one dispatch.
- An interrupt racing an approval and a revocation racing a command, in every order.
- A capability lost while a request is pending, and a provider without approvals or resume.
- A replayed log gives the same state as the live session.
