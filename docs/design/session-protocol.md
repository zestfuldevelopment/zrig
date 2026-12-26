# Session protocol v0

**Proposed for ZH-M0** · [Requirements](../requirements.md) · [Architecture](../architecture.md) · [Verification matrix](../verification-matrix.md)

One host process runs a provider session. A terminal and a phone show it and act on it. This page defines what they send each other, what each event means, and what is left after a crash.

| Where | What |
| --- | --- |
| `crates/zrig-proto` | The types, and a reader that enforces the wire format |
| `crates/zrig-core` | The projection, the available actions, the client's replica and the host's session logic |
| `crates/zrig-bridge` | [What an adapter reports](bridge.md), translated for the session logic, and back |
| `fixtures/protocol/v0` | Examples for Rust and Swift, with the expected result of each step |

The [verification matrix](../verification-matrix.md) says which checks have passed. Version 0 can still change in incompatible ways until zrig's first public release. A session that is already on disk stays readable or is refused with a reason. [RIG-CFG-002](../requirements.md#rig-cfg-002) also asks for a format version, and that an unknown one be refused without changing the data.

## Who does what

- **The host** is the only writer. One process holds an exclusive lock on the session's log. It runs the provider, evaluates commands and commits events.
- **The core** is deterministic and does no I/O. Time, new IDs and random values are inputs, so a simulator can test any order of events. A timeout is the host's business and reaches the core as an input.
- **A client** keeps a copy of the session, called its replica. It never makes up an event. It sends commands and shows what the host committed.
- **An adapter** translates for one provider. No provider's name, field or behaviour is part of the protocol, except as text for a person to read.

An **actor** is whoever sends commands: the local user or a paired device. A **run** is one start of the provider. A **turn** is one piece of work by the provider within a run.

## Events

```json
{
  "schema": 0,
  "session": "ses_1",
  "cursor": {"incarnation": "inc_1", "sequence": 8},
  "id": "evt_8",
  "at": 1797976800000,
  "kind": "turn.ended",
  "skippable": false,
  "ends_commit": true,
  "body": {"turn": "trn_1", "outcome": "completed"}
}
```

| Member | Meaning |
| --- | --- |
| `schema` | The version of this contract |
| `session`, `id` | The session, and an ID that is used for one event only |
| `cursor` | The place in the log. `sequence` starts at 1 and goes up by 1. `incarnation` names one unbroken history. |
| `at` | The host's clock, in milliseconds since 1970. For display only. It never decides order. |
| `kind`, `body` | What happened |
| `skippable` | Whether a reader that does not know the kind may go on offering actions |
| `ends_commit` | Whether this is the last event of its commit |

The host always writes both flags. A flag that is left out counts as false, which is the safe reading of each.

**A commit** is everything the host records for one input. It is stored as one record, so all its events survive a crash or none do. A client holds the events until it has the last one, then applies them together. Nobody sees half of a commit.

Every position that a frame names is the end of a commit: the cursor of a snapshot, `after` in `attach`, `head` in `attached`, and `sequence` in a result.

**An event ID is never used again,** not even after the log was replaced by an older copy. Each has random data that is new at every start of the host. A counter alone would repeat, and [fences](#fences) depend on this.

**Neither is the ID of a turn, an item or a request.** The host makes these from the event that started their run. So a command from a lost history never finds another target, even if the run number comes again.

**When committed events are lost,** for example to a damaged disk, the host starts a new incarnation with `history.lost` (RIG-EVT-005). The sequence goes on from the last event that survived. Without a new incarnation, a sequence that is used twice would silently mix two histories in a client.

### Kinds

| Kind | Skippable | What it says |
| --- | --- | --- |
| `session.created` | no | The first event of every log |
| `session.restarted` | yes | The host opened the log again |
| `history.lost` | no | Committed events after the previous one were lost |
| `actor.admitted` | no | The actor may see the session and send the commands in `can`. Sent again, it replaces both label and rights. |
| `actor.revoked` | no | The actor lost its access. This is final for the actor ID. |
| `actor.fenced` | no | The actor has seen events that the log does not have. Its earlier commands no longer count. |
| `run.starting` | no | The host is about to start the provider. Runs count up from 1. It can name the [folder and the mode](#where-a-run-works-and-what-it-may-do-without-asking), and it says whether the provider is to [go on with its own session](#what-the-provider-knows). |
| `run.delayed` | yes | The run is still starting, and the time that the host allows for that is over. The provider may still get there. |
| `run.ready` | no | The run takes input. It says what is supported, whether the sandbox is active, who decides approvals, which provider versions were tested on which systems, and whether the provider has confirmed that it goes on with its own session. The host writes it again when any of this changes. Each one replaces all that the one before said. |
| `run.ended` | no | The run is over: `not_started`, `exited` or `lost` |
| `turn.started`, `turn.ended` | no | A turn ends as `completed`, `interrupted`, `failed` or `lost` |
| `usage.reported` | yes | [What a turn has used](#what-a-session-has-used) so far. The last one counts. |
| `item.added`, `item.delta`, `item.ended` | yes | An entry in the timeline, text to append to it, and its end. An item can outlive its turn, because a tool can. |
| `request.opened` | no | The provider asks something. With the next revision, it replaces what it asked before. |
| `request.decided` | no | The one decision on a request |
| `request.withdrawn` | no | The request ended without a decision |
| `interrupt.requested` | no | An actor asked to stop a turn |
| `interrupt.delayed` | no | The turn has not ended in the time that the host allows for that after an interrupt. It still may. |
| `dispatch.intended` | no | The host will hand something to the provider once this event is durable |
| `dispatch.updated` | no | What became of it |
| `command.recorded` | no | The receipt of a command |

An event is skippable only when it cannot change what anyone can do.

**A run is ready as soon as the host can hand its provider a message.**

- Some providers say nothing until they get one, so waiting for them would wait forever. Their run is ready at once. The host writes another `run.ready` when the provider has reported its version. Until then it calls no capability `supported`.
- Others owe the host an answer first, for example because they have to open a session. Their run stays `starting` until that has come, and messages are rejected as `not_ready`. A message that was accepted earlier could only wait. After a while it would be `unresolved`, the person would send it again, and in the end the provider would get both.
- A turn or a request shows that the provider is at work. If one comes before that answer, the host writes `run.ready` first. Otherwise nobody could stop the turn or answer the request.

**When a start takes long, the host says so once,** with `run.delayed`. The run in the state then has `delayed`, until it is ready or has ended. This changes nothing that anyone can do. The same event again changes nothing either. For a run that is ready, has ended or is not the latest, it contradicts the log.

What a provider says after its run has ended is dropped, because the next run may use the same names. Output that belongs to no open item is kept as a `notice`.

### What the provider knows

The log keeps the conversation over every start. The provider keeps its own, in a session of its own. If a later run begins a new one, everything above is still on the screen, and the provider has never heard of it. A person who refers to it gets a wrong answer, and nothing explains why. So the log says which it is (RIG-SES-003, RIG-REN-001).

| In the log | In the state | What is known about everything above it |
| --- | --- | --- |
| `run.starting` | `fresh_start` is the sequence of this event | The provider doesn't know it |
| `run.starting` with `continues` | `continues` of the run: `since` is the sequence of this event, `confirmed` is false | Nobody can say yet whether the provider knows it, and a view doesn't claim either |
| `run.ready` with `continues` | `confirmed` is true | The provider goes on with the same session. It knows what is below `fresh_start`, or all of it if there is none. |

- **The same session doesn't mean every step.** After a crash, the provider can lack the last command, or the whole last turn. What happened is what the log says.
- **`fresh_start` stays when a later run goes on.** The state has only the latest run, but the provider still knows nothing from before the last new start.
- **It is set only if there is a conversation above:** a request, or an entry that is neither a notice nor a [limit](#what-a-session-has-used). After a first start that failed, nobody can miss anything.
- **Only the provider can confirm.** Some say nothing until they get a message, so the confirmation can come with a later `run.ready`. In a run that wasn't asked to go on, it contradicts the log.
- **A run that was asked to go on and can't has failed.** The adapter ends it and never begins a new session instead. The host may then start another run without `continues`.
- **A run without `continues` can only be a new start.** The host forgets the provider's old session before it writes one. Otherwise a later run could go on with a session from above `fresh_start`.

The provider's own session ID isn't in the log, because it means nothing to a view.

### Where a run works, and what it may do without asking

`run.starting` can name the folder that the provider works in and the mode that it is started in. Both are settled at the host's computer before the start. They belong to that run, and no command changes them (RIG-SES-003, RIG-AUTH-003).

**The folder is text.** Two sessions can have the same title, and the folder tells them apart. Whoever starts the run may shorten it, for example with `~`. A view shows it like all text from outside, and nobody opens it, compares it or runs anything in it.

**The mode is what the host told the provider.**

| `mode` | The provider is told |
| --- | --- |
| `edits` | To ask before it changes files |
| `reads_and_edits` | To ask before it changes files. Its commands run without asking, in a sandbox that can't write and has no network, so it reads by itself, also outside the project. |
| `sandbox` | To change files and run commands in its sandbox without asking |
| Another word, or none | Not known. A view says so, also shows the word, and never takes it for one of these. |

- **It doesn't prove what the provider does.** If the provider doesn't agree to its mode, the adapter ends the run. The user's own rules and hooks can still let something run unasked, and the host can't see whether they do. What is known beyond that is in `run.ready`. The adapter says in a `notice` what the mode leaves open, such as those rules and hooks.
- **It decides nothing.** Whether a person can allow something depends on `access` alone, in every mode.
- **A mode in which more happens unasked has a word of its own.** So a view that doesn't know `reads_and_edits` says that the mode isn't known. If it said `edits`, nobody would learn there that the provider reads by itself.

### Events a reader cannot use

These are kinds that it does not know, bodies that it cannot read, events of another schema, and events that contradict the log. A second decision on one request is a contradiction, and so is a dispatch for a command that did not cause it.

Such an event is kept as it is and changes nothing. The state counts it in `unsupported`, and views say so. If it may not be skipped, the reader offers **no action at all** until a snapshot replaces its state. It cannot know which actions the event affects.

A host that finds such an event in its own log refuses every command with `unsupported_event`. It writes nothing but `history.lost`, revocations and fences, which must always work. A snapshot in schema N promises that a reader of N can work out from it what is available.

## What an event closes

| Event | What it also does, without further events |
| --- | --- |
| `interrupt.requested` | Withdraws the turn's pending requests as `interrupted` |
| `turn.ended` | Withdraws the turn's pending requests as `turn_ended`. Its items stay open. |
| `run.ended` | Withdraws every pending request as `run_ended`. Active turns end as `lost` and open items as `unresolved`. A dispatch becomes `unresolved` if it was `pending`, or if it was `sent` and its turn had not ended. A message that no turn has taken yet counts as not ended. |
| `history.lost` | Clears the list of actors |

This is part of what the events mean (RIG-CMD-006). A host that had to write a withdrawal for each request could forget one, and a view would go on offering it.

- A request without a turn is not touched by interrupts or turns. It stays pending until it is decided or withdrawn, or the run ends.
- A request can only be opened while a run is live. A pending request therefore always belongs to the current run.
- A provider may still ask something for a turn that was interrupted or is over. The host withdraws it in the commit that opens it. Should it forget, the decision is blocked anyway.
- The host tells the provider about an interrupt first and then withdraws the turn's requests. Otherwise the provider could go on in between, with a refused tool.
- The end of an item withdraws nothing, because item events are skippable. When a provider drops a request together with its item, the host writes `request.withdrawn`.
- Closing something again in the same way changes nothing. Ending a turn or an item with two different outcomes is a contradiction, and the first one stays.

## State and actions

The state is what every view shows after the same events: the title, the actors, the latest run, the place of [the last new start](#what-the-provider-knows) and of the last loss of events, the turns, the items, the requests and the events it could not use. Lists are in the order in which their entries were committed. Items and requests have the sequence of the event that added them, so a view can merge them into one timeline.

Every action that could apply is either available or blocked with a reason: `submit`, then `interrupt` for each active turn, then `decide` for each pending request.

## Commands

```json
{
  "schema": 0,
  "session": "ses_1",
  "incarnation": "inc_1",
  "fence": "evt_2",
  "id": "cmd_2",
  "kind": "decide",
  "body": {
    "request": "req_1",
    "revision": 1,
    "digest": "sha256:…",
    "answer": {"kind": "option", "option": "allow_once"}
  }
}
```

| Kind | What it does | Its commit, when accepted |
| --- | --- | --- |
| `submit` | Sends a message. A blank one is `malformed`. | `item.added`, `dispatch.intended`, `command.recorded` |
| `decide` | Answers one revision of a request | `request.decided`, `dispatch.intended`, `command.recorded` |
| `interrupt` | Asks to stop the named turn, so a late one cannot stop the next turn | `interrupt.requested`, `dispatch.intended`, `command.recorded` |

**What a person sent stays exactly as it was sent.** The host never trims, shortens or changes the text of a message or the answer to a request, and nothing changes them later. A request that was decided keeps its revision and its digest. Clients depend on this to [recognize their own commands](#unanswered-commands).

The events of a commit are in this order. The receipt comes after the event that it confirms, because readers check it against what the log already has. One that comes first counts as [an event they cannot use](#events-a-reader-cannot-use).

A command does not say who sent it. The host knows that from the authenticated connection. It does name the incarnation that the client was showing when the person acted, and the actor's [fence](#fences) in that state.

### Answers

| Answer | Evaluated | Recorded | What a retry gets |
| --- | --- | --- | --- |
| `accepted` | Yes | The effect, the intent to dispatch and the receipt | The same answer |
| `rejected` | Yes | Only the receipt | The same answer |
| `refused` | No | Nothing | A new evaluation |

`accepted` means committed. Whether the provider took it is reported by later events.

The host sends the result after every event up to its `sequence`. The loser of a race therefore already shows who won when its own answer arrives.

### Retries

**An ID is for one command.** A client takes a new random one each time, for example a UUID. A counter would repeat: two windows of one device are one actor, and a client that starts again would count from the beginning.

To retry, a client sends the same command again with the same ID. The host compares the actor and a digest of the command with the receipt, then returns the recorded answer. The same ID with other content, or from another actor, is refused as `id_reused`. That answer reveals nothing about the first command.

A receipt has the actor, the command ID, the digest and the outcome. Receipts last as long as the session, also when the host restarts or the log is compacted, so none is ever too old to stop a second dispatch (RIG-CMD-005).

The digest is `hmac-sha256:` and 64 hex digits. The key is random, made for the session and never sent. Without a key, anyone who sees the log could guess a short text by trying.

Readers check a receipt against the log. An accepted command must have had an effect by the same actor, and a rejected one must not have had any.

### Fences

A log can go back without showing it, for example when someone replaces it with an older copy. The receipt that would stop a second dispatch is then gone. A client that has seen more reveals this: it attaches at an event that the log does not have (RIG-EVT-005). As long as none does, nobody can notice, and a command can run twice. The host [covers that only in part](host.md#store).

1. An actor's *fence* is the ID of the event that first admitted it, or of its latest `actor.fenced`. It is part of the state. New rights do not change it.
2. Every command names the fence that its actor had in the state that the person acted on. A retry keeps it.
3. Before the host answers `diverged`, it commits `actor.fenced` for that actor and syncs it.
4. The host refuses a command that names any other fence than the current one as `fenced`. It checks this before it looks for a receipt.

For example, a phone acts at event 10, and the receipt is event 11. The restored copy ends at 10. The command fits that state, so nothing else would stop it from running twice. But the phone attaches at event 11, gets a new fence, and its old command is refused.

- The fence is in the log, so it also holds after a reconnect and after a restart of the host.
- Other actors keep their fences and go on. A client could make up a position, and it must not be able to lock out the rest that way.
- The host writes a new fence every time, also when no command has used the last one. If the copy was made after that one, a command from the lost history could name it.
- Each fence costs a write. The host limits how many one actor can cause and closes the connection beyond that.
- Two windows of one device are one actor. When one of them is fenced, the unanswered commands of the other are refused too. That is intended, because the log did go back.

### Order of the checks

The first reason that applies is the one reported. Views compare these reasons, so the order is part of the contract.

| Step | Reasons, in order | Answer |
| --- | --- | --- |
| Any command | `not_admitted`, `malformed`, `unknown_command`, `wrong_session`, `wrong_incarnation`, `fenced`, then the recorded answer or `id_reused`, then `not_permitted`, `unsupported_event` | `refused` |
| `submit` | `not_ready`, `busy` | `rejected` |
| `interrupt` | `unknown_turn`, `turn_ended`, `not_ready`, `unsupported`, `already_requested` | `rejected` |
| `decide` | `unknown_request`, `already_decided` or `withdrawn`, `stale_revision`, `interrupted`, `turn_ended`, `not_ready`, `unsupported_request`, `unsupported`, `expands_access`, `not_answerable`, `operation_changed`, `invalid_answer` | `rejected` |

- The host refuses with `overloaded` when it has too much queued. This can come before any other check.
- A recorded answer goes only to an actor that still has access. A revoked actor gets no answer, only `closed`.
- `operation_changed` and `invalid_answer` depend on the command itself, so a view never lists them.
- `unsupported_request` comes from a view that is [older than the host](#requests). The host knows all that it asks.

In the same state, the host accepts exactly the actions that a view shows as available, unless the command itself is wrong. In Rust both use the same functions. Swift has its own, and the fixtures keep them equal.

## Requests

A request is *pending*, then *decided* or *withdrawn*. Both are final. While it is pending, the provider can replace what it asks with the next revision. What it asks after that is a new request.

`request.opened` has what is asked in `ask`, and a digest: `sha256:` and the hash of `ask` as canonical JSON ([RFC 8785](https://www.rfc-editor.org/rfc/rfc8785)). A decision repeats the request ID, the revision and the digest. With the actor and the session from the connection, this ties it to exactly what the person was shown (RIG-AUTH-003).

**Nobody can answer what their view does not know in full.** A newer host may ask something with members that an older reader drops. So a reader works out the digest itself, from what it has read. If it gets another one, it shows what it knows, says that there is more, and blocks the answer as `unsupported_request`. It does not judge the access, because that may hang on what is missing. It may still warn that something runs outside the sandbox. Once somebody has answered elsewhere, it still says that there is more. A person can answer in a view that is up to date, or interrupt the turn. A request never holds an interrupt back.

Whoever adds something to a request follows two rules:

- **What a person has to know before they agree goes into `ask`.** Then an old view offers no answer.
- **A member of `ask` with nothing to say is left out,** and a reader keeps apart what is left out, what is empty and what is `false`. Otherwise two versions would get different digests for a request that both know.

A reader may ignore what stands outside `ask`:

| Outside `ask` | An old view that does not know the value or the member | Why it may ignore it |
| --- | --- | --- |
| `sandbox` of the run | Takes it for unknown and says so, on the request as well. It never looks like a state that the view knows. Then only a [basis that counts](#approvals) with an unknown sandbox can be allowed. | `ask` says why nothing is added. The host knows the value, and judges the basis again before it takes the answer. |
| `approver` of the run | Says that nobody knows who decides | It is about what the provider does not ask. It changes nothing about this request. |
| `directory` and `mode` of the run | Shows no folder, and the word or no mode | They show how the run began and decide nothing. A command names its own folder if the provider tells it. |
| A new member next to `ask`, for example an expiry | Does not show it | It can only take something away, and the host sees to that itself |

An event of a new kind that changes what an open request means is not `skippable`. Then an old reader offers nothing at all.

`item` names the tool call that cannot go on without the answer. It is left out if the adapter does not know it. While the request is pending and that item has no outcome, a view shows the item as waiting, not as running.

**An answer reaches only the version that it was given to.** The provider can ask something else while the answer is on its way. The host therefore numbers the versions that the provider asks, and it hands an answer over only while its version is the latest one. It does not compare what they say, because two versions can look alike, for example when a tool is called twice. Each version is a revision, also if it looks like the last.

### Approvals

An approval shows an operation, what allowing it does to the provider's access, and the options the provider offers. `access` is `expands` when the operation gets more than the sandbox leaves the provider. Every other value says that nothing is added, and how the adapter knows:

| `access` | How the adapter knows | Counts while the sandbox is | What a view says |
| --- | --- | --- | --- |
| `probed_case` | Operations of exactly this kind stayed in the sandbox when tested | `active` | |
| `no_marker` | The provider marks what leaves the sandbox, and this has no mark | `active` or unknown | |
| `no_sandbox` | There is no sandbox, so there is no limit to expand | `inactive` | It runs without a sandbox |
| `never_sandboxed` | This tool never runs in the sandbox, so the sandbox does not limit it either way | Anything | It runs outside the sandbox. The view shows the full path or address and never presents this as safe. |

1. **Only an approval with a basis that counts can be allowed.** One that says `expands` cannot. Neither can one that leaves `access` out, which means unknown, or that has a value the host does not know. The host declines these by itself. While the turn goes on, it answers the provider with a denial that holds once, if the request offers one. Otherwise, or if the adapter does not take the denial, the adapter cancels the request in the way its provider expects. In each case the log has `request.withdrawn` with the reason, and names no person.
2. **A value of `access` that a view does not know leaves the denial.** A newer host knows it and may be waiting for a person. So the view says that it cannot judge the access, and offers what the provider has for a no. It never offers to allow.
3. **What cannot be shown in full cannot be allowed.** If something about an operation does not fit the types, its request leaves out `access`. A file change that also moves the file shows both paths.
4. **A grant that outlives the session is not offered.** One that covers other operations, or lasts for a time that the protocol cannot express, is left out by the adapter. It is never rounded to the nearest option. A `session` grant covers the same operation again and nothing else.
5. **When the sandbox or the approver changes,** every open approval was judged by the old state. The adapter replaces each one with its next revision or closes it. Until then a basis that no longer counts blocks it.

`approver` in `run.ready` says who decides what the provider would ask about: `user` when every request comes to the host, or `provider` when a mode or an agent of the provider may approve in the user's place. When it is left out, nobody knows. A view then says so and never names the user. This changes nothing about what can be decided.

**An active sandbox does not mean that everything runs in it.** The user's own settings for a provider can let some commands run outside without a question. The host then gets no request, and the provider may not report it either. A view never says that everything runs in the sandbox. An adapter that knows this about its provider says so in a `notice` at the start of the run.

`offered()` in `zrig-core` lists the options that remain, for the host and for views.

After a refusal, a provider may ask for the same thing again. That is a new request, which the earlier decision does not answer.

### Questions

A question lets the user choose or type something and grants the provider nothing, so it stays answerable whatever the sandbox state. If any answer could grant a permission, the adapter reports an approval instead.

- An answer covers every question once. Each value is one of the options, byte for byte, or any text that is not blank when `free_text` is set. Several values need `multiple`.
- A secret question cannot be answered in v0, because answers are stored in the log. Neither can one with no options and no free text. The host withdraws both as `not_answerable`. It does the same when two questions, or two options of an approval, have the same ID, because an answer could mean either.
- Someone who does not want to answer interrupts the turn. That withdraws the question. On a run that cannot be interrupted, the question stays until it is answered or the run ends.

### Capabilities

A run calls each capability `supported`, `unsupported` or `unknown`. One that it does not list is unknown.

| Action | Blocked as `unsupported` when |
| --- | --- |
| Decide on a command | `command_approval` is `unsupported` |
| Decide on a file change | `file_change_approval` is `unsupported` |
| Answer a question | `question` is `unsupported` |
| Decide on another tool call | Never |
| Interrupt | `interrupt` is `unsupported` |

**Only a clear no blocks an action.** What nobody has tested with this version on this system is `unknown`. So is everything until the provider has said its version.

- **A decision:** the open request shows that the provider can ask, and `access` keeps the answer safe. On an untested version, an adapter can rely neither on a test nor on a marker. Unless there is no sandbox at all, it leaves `access` out, and the approval is refused for that reason.
- **An interrupt:** nothing shows that an untested provider stops when it is told to, and a person who believes that it did may walk away. Without an interrupt, though, they could only watch the turn go on or end the whole session. So it is offered as an attempt. As long as `interrupt` is not `supported`, a view says next to the control that nobody has checked it. What a view says [afterwards](#dispatches-and-interrupts) is the same on every version.

**When support is no longer certain during a run,** the host writes `unsupported`, because `unknown` would not block a decision. An interrupt that was supported is the exception: it stays unknown, and a person can still try it. What is known not to work stays `unsupported` until the adapter says something certain.

## Dispatches and interrupts

A dispatch hands the effect of one command to the provider. The intent is committed first. Each command has at most one dispatch, and the host never sends it twice (RIG-CMD-004).

| Status | Meaning | Can become |
| --- | --- | --- |
| `pending` | Committed. Nothing more is known. | Any other |
| `sent` | Handed over. There is no receipt, and there may never be one. | `closed`, `acknowledged`, `refused`, `unresolved` |
| `closed` | The provider closed the request after the answer was sent. This does not show that it used the answer. | `acknowledged`, `refused` |
| `acknowledged` | The provider confirmed it. | Nothing. It is final. |
| `refused` | The provider said no. It had no effect. | Nothing. It is final. |
| `unresolved` | It may or may not have arrived. | `closed`, `acknowledged`, `refused` |

**Three facts stay separate:** what was decided, whether the provider took it, and what then happened to the operation. The last one is the [outcome of the item](#how-an-item-ends). A view shows `sent` as sent and not confirmed, also when the capability is `unknown`.

**What still waits in the host stays `pending`.** An adapter may have to hold a message until the provider has opened its session. The provider cannot have it then, so the host does not call it `unresolved`, however long that takes. While it is `pending`, nobody can send another message. Otherwise the person would send it again, and the provider would get both (RIG-CMD-001).

**An interrupt** is *requested* while its dispatch is `pending` or `sent`, then *acknowledged*, *refused* or *unresolved*. Acknowledged means that the provider has confirmed it, and no more. Its tools may still run, and a provider could confirm an interrupt and go on. The turn can still complete normally. Only `turn.ended` says that it is over. Until then, a view says that it has not ended.

**An interrupt has an effect even if the provider ignores it.** It withdraws the turn's pending requests, and the host withdraws each later one, until the turn ends or the provider has refused every attempt. A view says that too. Otherwise the questions would seem to vanish by themselves.

**When a turn goes on after an interrupt, the host says so once,** with `interrupt.delayed`. The time counts from that interrupt. Nobody can delay it by trying again, because another attempt is possible only after it. It depends neither on what the provider has answered nor on whether its version was tested. The attempt in the state then has `delayed`. A view says that the turn has not ended, what the provider has answered, and what the person can do now. The event names the dispatch of the attempt. The same event again changes nothing. For a turn that has ended or an interrupt that the provider refused, it contradicts the log.

Every attempt keeps its own state. News about a dispatch names it, so late news cannot touch a newer attempt. Another attempt is possible once every earlier one was refused, is unresolved or has `delayed`. So nobody has to wait for an end that may never come.

## How an item ends

**Only the provider says how an item ended.** The host concludes it from nothing else. An interrupt, the end of a turn or a denied approval gives no item an outcome (RIG-CMD-003). When the run ends, what is still open becomes `unresolved`.

| `outcome` | Meaning | May it still be running? |
| --- | --- | --- |
| `completed` | It ran to its end and worked. | No |
| `failed` | It failed. It may have run, in part or in full. | No |
| `cancelled` | Something from outside stopped it before it was done. What it did until then stays done. | No |
| `not_run` | It never ran. | No |
| `ended` | It has ended, and nobody knows how. | No |
| `unresolved` | Nobody knows whether it has ended. | Yes |
| A word that the reader does not know | Not known. The view shows the word. | Yes |

For something that was said, `completed` means that all of it is there. If a message ended in any other way, a view says so.

**`stopped_by` says what stopped it,** if the provider tells: `person`, `time_limit` or `unknown`.

- With `cancelled`, a view names the cause only if it knows the word. Without the member, or with another word, the cause is unknown. A view never says "you stopped it", because the event does not say which person it was.
- With `not_run`, it means that the item was cancelled before it started. Then its value makes no difference.
- With any other outcome it says nothing.

`not_run` alone does not say that a person said no, because an interrupt can do the same. The request says who ended it, and why.

**`not_run` says that nothing happened, so an adapter has to know that.** A provider can ask about a tool that has already done a part of its work, for example to try again with more access. If the answer is no, it may call the tool declined, although a file was written. Where tests have shown this for the settings of a session, the adapter reports `ended`.

**A provider may also send no end for a tool that it never started.** Its adapter can report `not_run` then, if all of this is true:

1. Tests on this version and host, with the settings of this session, show that the provider asks before it starts a tool of this kind.
2. It asked this time, and no answer that allows it was sent.
3. The provider has closed the request, and the turn is over.

If an end with another outcome comes after all, the first one stays, so the adapter reports a notice.

**When a turn was interrupted, a view warns as long as one of its tools may still be running.** That is a tool without an outcome, or with one that has a "Yes" in the table. In Rust `tools_may_run` in `zrig-core` is this rule. Swift has its own, and the fixtures keep them equal.

A second end with the same outcome changes nothing, whatever cause or exit code it gives.

## What a session has used

**Only the provider says what was used** (RIG-COST-001). zrig counts no tokens and estimates no cost. Each `usage.reported` has the total of its turn so far, so the last one counts and the same one again changes nothing (RIG-COST-002). One can come after the end of its turn.

| Member of `usage` | Meaning |
| --- | --- |
| `input_tokens` | All input, including what came from a cache |
| `cached_input_tokens` | The part of the input that came from a cache |
| `output_tokens` | All output, including the reasoning |
| `estimated_cost_usd_micros` | The provider's own estimate, in millionths of a US dollar. It is not a bill, and a view says that it is an estimate. |
| `partial` | Something is or may be missing from the numbers |

- **A number that is left out was not reported.** That is not zero, and a 0 was measured.
- **A report does not start a turn,** because nothing would end that one. The host drops a report about a turn that the log does not know.
- **No reader takes a number above 2^53 − 1.** The host writes that one instead, with `partial`.

**A view adds up the turns itself.** The sum is not in the state, so it cannot contradict the turns. In Rust `total_usage` in `zrig-core` is this rule. Swift has its own, and the fixtures keep them equal. Each of the four numbers has its own sum, and that is either *whole*, or the session has used at least that much. It is not whole if

- a turn has ended without reporting this number,
- a turn has `partial`, also while it still goes on, because what is missing may never come,
- a turn ended as `lost`, because its last report may not have had everything,
- events were lost, because whole turns can be among them, or
- it would be above 2^53 − 1, and stays there.

A turn that still goes on may lack a number. As long as no turn has ended, there is no sum, and a view says that the usage is not known yet. A number that no turn has reported has no sum either, and a view then says that it was not reported. It never shows 0 for it.

**A limit is an entry in the timeline,** an item of the kind `limit`. The provider said there that a limit of the account is reached. `resets_at` is when the provider lifts it, in seconds since the Unix epoch, if the provider has said that. Work may still go on, and nobody says when the limit is over. So it blocks nothing, and the state does not say that a limit holds now. Like a notice, it is no part of the conversation that a provider keeps. The `text` says the same in words, for a view that does not know the kind. Whose account it is, and which plan or limit, is not in the log.

## Races

Whatever commits first counts.

| First | Then | Result |
| --- | --- | --- |
| A decision | Another decision on the same request | `already_decided`, also when both chose the same |
| An invalid answer | A valid one | The first is rejected and the request stays open. The second is accepted. |
| A new revision | A decision on the old one | `stale_revision` |
| A decision | The provider changes what it asks | The decision stands. If the answer is still on its way, it never reaches the changed request, however alike the two look, and its dispatch is `refused`. The change is a new request. |
| A decision | The turn or the tool ends before the answer arrives | The decision stands, and its dispatch is `refused`, because an adapter takes no more answers then. The host also withdraws the request, so that the provider does not go on waiting. It does the same after any other refused answer. |
| An interrupt | A decision for that turn | `withdrawn` |
| A decision | An interrupt of its turn | Both stand. The provider may still act on the decision. |
| An interrupt | The turn completes | The turn is `completed`, and the interrupt keeps its own state |
| The end of a turn | An interrupt of it | `turn_ended` |
| The end of a turn | The host's time for an interrupt of it runs out | Nothing |
| The loss of a capability | A decision or an interrupt that needs it | `unsupported` |
| A revocation | A command from that device, even if the host had already received it | No effect and no answer |
| A command | A revocation of its device | The command keeps its result and its dispatch. The device is not told. |

## Connection

| From | Frames |
| --- | --- |
| Client | `hello`, `attach`, `detach`, `command`, `ping`, `pong` |
| Host | `welcome`, `attached`, `snapshot`, `event`, `result`, `ping`, `pong`, `closed` |

```text
client  hello     {"schemas":[0],"client":"terminal 0.1"}
host    welcome   {"schema":0,"actor":"act_1"}
client  attach    {"session":"ses_1","attach":1}
host    attached  {"session":"ses_1","attach":1,"incarnation":"inc_1","head":12,"next":"events"}
host    event     1 to 12
client  command   cmd_1
host    event     13 to 15
host    result    {"session":"ses_1","command":"cmd_1","status":"accepted","sequence":15}
```

The transport marks where a frame ends and authenticates the device before the first frame (RIG-AUTH-004). `hello` therefore has no credential. The host closes the connection on a frame kind that it does not know, and a client ignores one. Either side may send `ping` with a number, and the other answers with a `pong` that repeats it.

### Attaching

A client numbers its attaches on a connection. `attached` and every snapshot repeat the number, so an answer to an earlier attach cannot pass for the answer to this one. `after` names the last event the client applied by its cursor and its ID.

| `next` | When | What follows |
| --- | --- | --- |
| `events` | The host has that event and everything after it. Without `after`: it has every event from sequence 1 on, all in this incarnation. | The events |
| `snapshot` | The host knows the position but has dropped later events. Without `after`: in every other case. | A snapshot, then the events after it |
| `diverged` | The host does not have that event. It has just given the actor a new [fence](#fences). | The same |

The host never continues from the middle of a commit. It answers such a position with `diverged` or `snapshot`. It may send a newer snapshot at any time, for example to a client that fell behind.

### The replica

- It applies commits in order and holds what comes early. An event that it already has changes nothing. After the deliveries 1, 3, 3, 2 its cursor is at 1, 1, 1 and 3, and it offers nothing while 2 is missing.
- **Everything that the host says in one history has to agree.** The replica remembers each event, also one that it only held, ignored or took for a duplicate. It remembers each position that was named as the end of a commit: the `head` in `attached`, a snapshot with the ID of its last event, and the sequence of a result. It compares every frame with all of this before it does anything else with the frame. It does not matter which of the two came first. Only answers to an earlier attach, and snapshots for one, do not count.
- One sequence with two events, or one event ID at two sequences, is a conflict. The replica compares values, not bytes. If the event at a named end does not end its commit, the host contradicts itself in the same way.
- The first event has sequence 1. An event, a snapshot or a result at 0 is invalid.
- A result names a `sequence` unless the command was refused. One that does not fit this is invalid too.
- A snapshot does not end this comparison, and neither does an attach whose position the host confirms. What the replica held before such an attach only serves to compare until the host sends it again. Only `diverged`, or the answer to an attach that named no position, starts a new history in which nothing known before counts.
- Up to its position, the replica remembers at least the last 256 events and the last 256 named ends. It takes an older event for a duplicate.
- A result or an event for a later sequence than the replica has shows that events were lost on the way.
- It checks a snapshot before it uses it: the attach number, the schema, the incarnation and the event ID. The position must not be before any that the host has named since `attached`, also when that came while the replica was waiting for the snapshot. Otherwise the snapshot could still offer a decision that is already made. It does not compare the state in the snapshot with its own, because a newer host may show events that the client does not know.
- While the incarnation stays, `head` never goes back. If the host confirms the replica's position but names a `head` before one that the replica knows of, committed events are gone.
- Once a connection is closed, nothing more from it counts.
- After a conflict, a failed check or a frame that it cannot read, it stops. No result, event, snapshot or lost connection brings it back, only the answer to a new attach that names no position. The unreadable frame may have been `diverged`, so this also holds when it was the answer to an attach.

| Status | Meaning | What the client does |
| --- | --- | --- |
| `live` | It has all that it knows of | Offers the available actions |
| `catching_up` | More is on the way | Waits |
| `gap` | Events were lost on the way | Attaches again from its position |
| `resync` | The state cannot be continued | Attaches again without a position |
| `closed` | The connection is gone | Connects again, unless the reason is final |

`resync` says why. `conflict` means two events at one sequence, or one event ID at two. `incarnation` means something from another history than the one that the host named in `attached`. `invalid` means that another check above failed, or that a frame cannot be read. A client does the same for all three. If a frame has more than one fault, the reason can name any of them.

In every status but `live`, all actions are blocked with the status as the reason. `gap` and `resync` turn into `catching_up` once the client has asked, so it asks once. After a frame that it cannot read, the client also drops the connection, and it waits longer after each failure. Otherwise one bad frame could keep it in a loop.

**A client connects again by itself only after a reason that it knows to be temporary:** `protocol_error`, `too_slow`, `host_stopping` or a connection that dropped. It waits longer after each failure. Every other reason is final: `revoked`, `unauthorized`, `unsupported_schema`, and any that it does not know. The client then offers nothing and waits until a person asks it to try again. The reason stays until an attach is answered or the host gives another final one, whatever else happens to the connection. After `revoked` nothing helps.

### Unanswered commands

A client keeps each command until it knows what became of it. In `zrig-core` the replica does this, because only the replica knows whether a result can be right.

- **A result counts only if the replica accepts it.** One that stops the replica settles nothing. Any other counts once the replica has every event up to its `sequence`. After a refusal, that is every event that it knew of when the refusal came.
- **A command that the state shows was accepted,** whatever else the host says about it, and also before any result. The state shows it as a message, a decision or an interrupt by the same actor, with the ID and the content of the command. The ID alone is not enough, because another window of the device may have used it for something else.
- **One that the host calls accepted has to be in the state** once the events up to its `sequence` are here, because nothing removes a message, a decision or an interrupt from there. If it is missing, the log has gone back since the answer, or the replica could not use the event. The outcome is then unknown, not accepted.
- **A refusal speaks only for the copy that it answers.** If the client had sent the command more than once, another copy may have run.
- **No ID is used twice.** The replica makes no command with one that it has used before, or that the state shows for the same actor. An answer names only the ID, so it could otherwise settle the wrong command.

After a lost connection, a client sends its open commands again, but only if its latest attach named a position and the host confirmed that with `events` or `snapshot`. In every other case the receipt that would stop a second dispatch may be gone: after `diverged`, and after an attach without a position. The client then never sends the command again, not under a new fence and not after a later attach that the host confirms.

**The outcome of such a command is unknown,** and so is that of a repeated command that was refused. The client says so once it is live again, or as soon as the connection is closed for a final reason. It does not say that the command was refused or that nothing happened, because the first copy may have run before the log went back.

## Crashes

**Nothing leaves the host before the commit behind it is synced** (RIG-EVT-004): no event, no answer and no provider operation. Streamed text may share a sync. A failed sync ends the process.

| The host stops | In the log | Clients have seen | After the restart |
| --- | --- | --- | --- |
| Before it writes the commit | Nothing | Nothing | The client sends the command again, and it counts as new |
| While it writes or syncs | The whole commit or none of it | Nothing | A whole commit is synced again and then counts. A torn one is dropped. The incarnation stays, because nobody saw it. |
| After the sync, before publishing | The effect, the receipt and the intent | Nothing | Clients get the events. A retry gets the recorded answer. The dispatch is `unresolved`. |
| After publishing, before the provider has it | The same | The events, perhaps the answer | The same |
| After the provider has it, before its reply is committed | The same | The same | The same. The provider may have acted, so it is not sent again. |
| After the reply is committed | The outcome too | Perhaps not the outcome yet | Clients get the outcome |

The host cannot tell the third, fourth and fifth row apart, so it treats them alike. Its first commit after a restart has `session.restarted`. If a run was live, the same commit has `run.ended` with the reason `lost`, which closes what the run left open.

**What the crash did not cut off is not in doubt.** An answer or an interrupt stays `sent` if that is in the log and its turn had already ended (RIG-CMD-004). Some providers never confirm an answer. If all of those became `unresolved`, the one that the crash cut off would be easy to miss.

| What else can be lost | What happens |
| --- | --- |
| A client's connection | It attaches again from its position and sends unanswered commands again |
| The provider, or the link to it | `run.ended`. What was sent without a receipt is `unresolved`, unless its turn had already ended. |
| Synced events, by damage | A new incarnation. Commands from the old one are refused as `wrong_incarnation`, clients get `diverged`, and nobody keeps access, because a revocation may be among the lost events. |
| Everything since an older copy, when the log is replaced by it | Nothing in the log shows it. A client that names an event the log does not have gets a new fence and `diverged`, and its earlier commands are refused. |

**Two things a replaced log can still break.** Nobody can notice either while no client names a newer event.

- Access that was revoked after the copy was made comes back.
- A command can run twice. This takes a client whose last event is in the copy, and a command that was committed after the copy was made. The position fits, so the client sends the command again. Another client that shows the loss does not prevent this, because a fence concerns one actor.

## Access

The host admits actors. `can` lists the commands that an actor may send. One with an empty list sees everything and can do nothing. One that is not admitted gets nothing but `closed` with `unauthorized`.

After `history.lost` the host may admit the local user at once, because the operating system vouches for them. It admits a paired device only when a person confirms it or pairs it again.

### Revocation

1. The host first makes the change durable and stops sending, in one step. A host with several sessions keeps access in one place for all of them. It then commits `actor.revoked` to each session that had admitted the actor, and after a crash it finishes the ones it had not reached.
2. The limit is the host's write to the transport. What was handed over before that may still arrive. Everything queued is dropped. The device gets `closed` with the reason `revoked`, and not even the event that revoked it.
3. A turn that the device started goes on. Another client can interrupt it.
4. It is final for the actor ID and for the client's replica. A device that is paired again gets a new ID and starts a new replica.

### Who can see what

| What | Every actor with access | In the log |
| --- | --- | --- |
| Messages, answers, requests, output | Yes | Yes |
| Of every recorded command: its ID, actor, digest and outcome | Yes | Yes |
| What a rejected or refused command said | No | No |
| The direct answer to a command | Only the connection that sent it | No |
| An answer to a secret question | No. It cannot be given in v0. | No |
| The key for command digests, and device keys | No. They never leave the host. | Only in the host's private part |

A log holds private code. The files are readable by their owner only (RIG-PRIV-004), and a default start opens nothing beyond this computer (RIG-PRIV-001).

## Wire format

A frame is one JSON object in UTF-8. These rules hold for all of it, also for members that the reader does not know. A frame that breaks one is refused as a whole, so that every reader agrees on what it says and can write it again.

- There is no `null`. A member without a value is left out.
- An object is never written as an array of its values, and a reader must refuse one. Some JSON libraries take it unless told otherwise.
- Numbers are integers from -(2^53 - 1) to 2^53 - 1, written without a fraction, an exponent or `-0`.
- Member names are ASCII and are not repeated within an object. Names are compared after decoding escapes, so `"a"` and `"\u0061"` are the same name. Data whose names are not fixed goes in a list of name and value pairs, or in a string.
- Strings have no unpaired surrogates. They are compared by their exact UTF-8 bytes, without Unicode normalization.
- Arrays and objects are nested at most 64 deep, counted from the frame.
- An ID has 1 to 64 characters from `A-Z a-z 0-9 _ -`. It is compared byte for byte and never parsed.
- Two events are equal when their decoded values are. Whitespace, member order and escapes do not matter. A flag that is left out equals `false` written out.
- A reader keeps the members of an event that it does not know, at every depth and inside `cursor` too, and writes them back. In other frames it ignores them.

## Versions

`hello` lists every schema that the client can read. The host picks the highest one that both know, or closes with `unsupported_schema`.

| Change | What it needs |
| --- | --- |
| A new event kind | Nothing more. Its `skippable` flag tells old readers what to do. |
| A new member in `ask` | Nothing more. Old readers get another digest and [offer no answer](#requests). |
| A new member anywhere else, which a reader may ignore | Nothing more |
| A new kind of command, item or host frame, a new reason, a new capability | Nothing more. Old readers keep the text and show it, or ignore the frame. The host refuses a command that it does not know as `unknown_command`. |
| A new value for `access`, for `mode`, for the outcome of an item or for `stopped_by`, or a new reason in `closed` | Nothing more. Old readers take the first four for unknown and the last for final. |
| Leaving to a person what hosts decline today | A new value for `access`, so that [old views still offer the denial](#approvals) |
| Another meaning for something that exists | A new kind or a new schema |
| A new kind of client frame | A new schema, because an old host closes the connection on it |
| A new kind of `ask`, `answer` or operation, or a new value for the outcome of a turn or command, an effect, a scope or a status | A new schema, because an old reader could not read a snapshot that has it |

## Limits

| What | Limit | When it is reached |
| --- | --- | --- |
| Events in one commit | 256 | A client stops waiting and starts again from nothing. A host that has made a longer commit sends it only as part of a snapshot. |
| Events and named ends up to its position that a client compares with | At least the last 256 of each | An older event counts as a duplicate |
| Early events that a client holds | Its own choice. 1,024 in `zrig-core`. | The rest is dropped and asked for again. The client does not compare with it. |
| Fences that one actor causes in a given time | The host's choice | The host closes the connection with `protocol_error` before it writes another |

The host limits its queues, frame sizes and connections. A client that reads too slowly is closed with `too_slow` or gets a snapshot. It never delays the session or another client (RIG-EVT-006).

## Who keeps each promise

The types and the projection cannot ensure everything on this page. This table says where each promise is kept and where its tests belong. The fixtures and the tests of the session logic exist. The other tests come with the host and the adapters.

The session logic is `Session` in `crates/zrig-core`, and its tests are in `tests/session.rs`. One of them plays every order of up to four moves: decisions, retries, an interrupt, one that takes long, a revocation, a request that changes or asks for more access, a lost capability, the end of the tool, the turn or the run, a restart, and news from the provider that is late. It checks the promises after each move.

| Promise | Kept by | Tests |
| --- | --- | --- |
| Order, duplicates, gaps and conflicts (RIG-EVT-002) | Replica | Fixtures `reorder-and-duplicate`, `lost-events`, `whole-commits`, `unfinished-commits`, `conflict`, `contradictions`, `snapshot-overlap`, `older-snapshot`, `stale-answers`, `bad-answers`, `unreadable` |
| A client notices that the log went back, and does not send its command again (RIG-EVT-005) | Replica and client | `diverged`, `fenced`, `went-back` |
| A client hears what became of each of its commands, once, and never more than the host has said (RIG-CMD-001, RIG-EVT-005) | Replica | `settled`, `sends-again`, and every short order of frames, commands and lost connections in `tests/commands.rs` |
| What a person sent stays exactly as it was sent, so a client recognizes its own commands (RIG-CMD-001) | Session logic and projection | `impossible-events`, every short order in `tests/session.rs`, and those in `tests/commands.rs` with a text that a careless host would change |
| A client connects again by itself only when that can help (RIG-AUTH-002) | Replica and client | `closed`, `revoked` |
| Each session has its own cursor (RIG-EVT-001) | Replica | `two-sessions` |
| Events that a reader cannot use (RIG-EVT-003) | Projection | `unknown-events`, `impossible-events`, `command-records` |
| The same state and actions in every view (RIG-REN-001) | Projection, in Rust and in Swift | Every fixture. Each expectation names a viewer, because actions depend on the actor. |
| What an event closes, and what a dispatch can become (RIG-CMD-003, RIG-CMD-006, RIG-REC-003) | Projection | `interrupt`, `run-ended`, `dispatch-status` |
| A tool ends as its provider says and never because of an interrupt, and a view warns as long as one may still be running (RIG-CMD-003, RIG-REN-001) | Adapter, session logic and projection | `how-tools-end`, every short order in `tests/session.rs`, and two recorded interrupts up to the screen in `crates/zrig-cli/tests/interrupted.rs` |
| A person can try to stop a turn unless its provider is known not to support that. A turn that goes on after it shows, and they can try again (RIG-CMD-003, RIG-PRV-004) | Session logic and projection. The host keeps the time. | `capabilities`, `slow-stop`, every short order in `tests/session.rs`, and host tests with a provider that obeys, ignores, refuses or only confirms an interrupt, in `crates/zrig-host/tests/stopping.rs` |
| A run takes messages only once its provider can have them, and a start that takes long shows (RIG-PRV-004, RIG-OBS-001) | [The bridge](bridge.md#when-a-run-is-ready) says when a run is ready. The session logic and the projection do the rest. | `slow-start`, a slow start in `tests/session.rs`, and every recorded session with a provider that opens late |
| A view can tell what the provider knows of the conversation (RIG-SES-003, RIG-REN-001) | The adapter compares the provider's session with the one asked for. The host says which it asked for. The session logic and the projection do the rest. | `fresh-start`, several starts in `tests/session.rs`, and the random runs in `crates/zrig-sim` |
| The folder and the mode of a run show as it began, and decide nothing (RIG-SES-003, RIG-AUTH-003) | The host takes the mode from what it tells the adapter. The session logic passes both on. | `fresh-start`, `tests/session.rs`, the host's `tests/process.rs`, and the random runs in `crates/zrig-sim` |
| Usage shows as the provider reported it, each report counts once, and what is missing never shows as zero (RIG-COST-001, RIG-COST-002) | The adapter drops what its provider repeats. [The bridge](bridge.md#usage) adds up what it reports. The session logic, the projection and the sum do the rest. | `usage`, `usage-not-whole`, `usage-zero` and `limit-reached`, `tests/session.rs`, every recorded session in the tests of the bridge, and the random runs in `crates/zrig-sim` |
| No answer to a request that the view does not know in full, and an answer to each that it does (RIG-AUTH-003, RIG-EVT-003) | Projection. Every reader works out the digest itself. | `newer-host`, `wire/digests.txt`, and the random runs of the replica in `crates/zrig-sim` |
| No approval that may add access, and no control from text (RIG-AUTH-003, RIG-REN-002) | Projection | `refused-approvals`, `sandbox-changes`, `file-moves`, `capabilities` |
| One answer for each command ID, one decision for each request (RIG-CMD-001, RIG-CMD-002) | Session logic | Retries, reused IDs and two clients that decide differently |
| Interrupts, revocations and changed requests that race with commands (RIG-CMD-006, RIG-AUTH-002) | Session logic | The table [Races](#races), and every short order |
| A provider is told about each request that nobody can answer, also after a refused answer (RIG-CMD-006, RIG-AUTH-003) | Session logic | The same with a provider that refuses late answers, and approvals that may add access |
| No command from before a fence or a loss has an effect (RIG-EVT-005) | Session logic | Fences, a lost history and a restored copy |
| An answer never reaches a version that the person did not see (RIG-AUTH-003) | Session logic names the version. [The bridge](bridge.md#versions-of-a-request) compares it. The adapter gives each version new IDs. | Every short order with late news. Tests of the bridge with answers that cross with a new version. |
| A new fence is synced before `diverged`, and one actor cannot cause them without limit (RIG-EVT-005) | Host | Host tests |
| An event ID is never used again (RIG-EVT-005) | Host and store | Host tests that restore an older copy |
| Effect, receipt and intent are one durable record. Nothing leaves before the sync (RIG-EVT-004, RIG-CMD-004). | Host and store | Host tests with crashes |
| Receipts survive a restart and compaction (RIG-CMD-005) | Host and store | Host tests |
| Access is checked for every frame, before a recorded answer too. Queued frames are dropped. | Host | Host tests |
| A snapshot and the events after it join without a gap | Host | Host tests |
| Queues and frames are limited (RIG-EVT-006) | Host | Host tests |
| One provider operation for each dispatch, counted at the provider | Host and adapter | Integration tests with the fake provider |
| Nothing leaves this computer by default (RIG-PRIV-001) | Host | Host tests |
| No choice is reported that nobody made | Adapter | Adapter tests |

## Not in version 0

- **Secret answers.** A later version has to hand the answer over from memory and log only that there was one. After a crash the dispatch is `unresolved` and the provider has to ask again.
- **Declining a question without stopping the turn.**
- **Messages during a turn.** They are rejected as `busy`. This is a policy of v0 and not a limit of the protocol. Some providers would add the message to the turn.
- **Sending an operation again by itself** after a crash.
- **A list of sessions.** A client is given the session ID when it starts.
- **Sign-in, attachments, child sessions and the provider's own session ID.** They come with the milestones that need them.

A process, a provider session ID and a receipt from the provider are all optional. A provider with neither approvals nor resume fits.

Readers keep members that they do not know, and ignore them outside `ask`. That leaves room for an attestation on a decision, and for an expiry or an outside policy revision on a request. A destination belongs in `ask`. In v0 none of these grants anything.

## Starting positions

The design began with 18 positions to challenge. This is what became of each.

| # | Position | In v0 |
| --- | --- | --- |
| P1 | One host process writes, under an exclusive lock. Clients never originate events. | **Adopted.** |
| P2 | The core is a deterministic state machine without I/O. | **Adopted.** Crash and race tests depend on it. |
| P3 | Persist before publishing. Streamed text may share a sync. | **Adopted and extended** to answers and provider operations. Otherwise an answer could report something that a crash takes back, and an operation could run without a trace in the log. |
| P4 | A cursor is an incarnation and a sequence. Losing history changes the incarnation. | **Adopted with additions.** `attach` also names the event ID, because a log restored from a copy keeps its incarnation. What a client did before such a restore is refused by its fence. Commands name the incarnation, and access ends with it, because a snapshot does not bring back a lost receipt or revocation. A torn end that was never synced keeps the incarnation. |
| P5 | One event ID with two contents, or one sequence with two IDs, is an integrity error. | **Adopted,** within the last 256 events. Keeping all of them would grow without limit. |
| P6 | An unknown event that may not be skipped disables the controls that it could have affected. | **Changed.** It disables all of them. A reader that does not know the event cannot know which ones it affects. |
| P7 | Commit the intent, dispatch, record the outcome. No automatic retry unless the adapter calls the operation idempotent. | **Adopted without the exception.** Being called idempotent is not enough. It takes a key that the provider still honours after a reconnect, shown by a test. No adapter has shown one. |
| P8 | A reused command ID with another payload is rejected. Every command has one durable result, repeated on every retry. | **Changed.** Only evaluated commands are recorded. A reused ID is refused, because recording it would replace the first result. A recorded answer goes only to an actor that still has access. |
| P9 | Every command carries an actor, checked at commit. Local clients are actors too. | **Changed.** The actor comes from the connection. A command that named its own actor could name another. |
| P10 | A decision names the request, the revision and an offered option. The first valid one commits, and losers get the current state. | **Adopted with additions:** the digest of what was shown, and answers to several typed questions. Losers learn the state from the events that come before their result. |
| P11 | A pending request always ends. Define the race between interrupt and approval. | **Adopted.** The first commit counts. Three events close requests by definition. An adapter never reports a choice that nobody made. |
| P12 | A decision and its receipt by the provider are separate facts. | **Adopted.** What the operation then did is a third. A closed request is a weaker fact than a receipt and has its own status. |
| P13 | An interrupt is requested, acknowledged or unresolved. The turn may still complete. | **Adopted, plus `refused`.** Each attempt has its own state. If the turn goes on, the host says so. |
| P14 | A revocation is ordered with the commands. After it commits, the device gets no event and none of its commands commit. | **Adopted and made exact.** Access is kept for the whole host and then recorded in each session. The limit is the write to the transport, because bytes handed over cannot be recalled. |
| P15 | No listener beyond this computer and no push at M0. Loopback still needs a credential. | **Adopted.** Host work. The credential belongs to the transport, so no frame has one. |
| P16 | Only the owner can read the logs. | **Adopted.** Host work. |
| P17 | Every queue is limited. A slow client is disconnected and starts again. | **Adopted.** This page limits a commit, and the host limits its queues. |
| P18 | Rust and Swift each have a projection. Shared fixtures define when they are equal. | **Adopted.** Each expectation names a viewer, and raw text files cover the wire format. |
