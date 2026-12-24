# Session protocol v0 fixtures

**Provisional.** Rust and Swift run every file here and must agree with it. Report an ambiguous fixture as a fault in the contract.

## Sessions

Each `.json` file has the committed events in `events` and a delivery script in `steps`. Start with one empty replica per session.

| Step | What to do |
| --- | --- |
| `attach` | Ask the replica of the named session for its `attach` frame and compare the frame's body. The first attach number is 1 and each later one is 1 higher. |
| `frame` | Give the replica this host frame |
| `deliver` | Give the replica an `event` frame for each listed event ID, in this order |
| `disconnect` | Tell the replica of the named session that its connection dropped |
| `unreadable` | Tell the replica of the named session that the host sent a frame that cannot be read |
| `status` | Compare the cursor, the sync status and the actions of the replica of `session`, as `viewer` sees it |
| `controls` | Compare the actions and the blocked actions, with their reasons and in their order |
| `offered` | Compare the IDs of the options that a person may choose for `request` |
| `command` | Make a command with the same `id`, `kind` and `body` as `viewer`, from what the replica of its session shows, and compare all of it |
| `resend` | Compare whether the client may now send its unanswered commands again. After `false`, the ones it has at that point are never sent again. |
| `sends_again` | Take the commands that the client sends again now, and compare their IDs, in this order |
| `settled` | Take what the client now says about commands that it made in a `command` step. Compare the ID, and the `status` and `reason` as in a result, in this order. The status `unknown` means that nobody knows. Nothing is said twice. |
| `reconnect` | Compare whether the client connects again by itself. The replica is closed. |
| `tools_may_run` | Compare the turns in which a tool may still be running, as a view warns after an interrupt, in the order of the state |
| `total_usage` | Compare what all turns of the session have used together: for each number the sum, and whether it is whole. A number that no turn has reported is left out. `total` itself is left out as long as no turn has ended |
| `expect` | Compare everything: cursor, sync status, state, actions and blocked actions |

A frame that names no session goes to every replica. `cursor` is left out until the host has answered the first attach.

Write the replica as JSON and compare it with the parsed fixture. Object member order means nothing and array order does. A member with no value is left out, so a missing member and `null` are different. All numbers are integers. Compare the JSON and not a decoded type, which could hide a member that was dropped.

Also check two things on every file:

- Read each event into your own type and write it back. The result must be the same JSON, unknown members included.
- Start a new replica from a snapshot after each commit and give it the rest of the events. It must end with the same state as a replica that had every event.

## Raw text

The files in `wire` hold text, because a JSON parser would hide what they are about. Lines that start with `#` are comments and every other line is one frame from the host.

| File | What must hold |
| --- | --- |
| `refused.txt` | A reader refuses every frame |
| `accepted.txt` | A reader takes every frame. An event that it writes again has the same values, with `skippable` and `ends_commit` always written |
| `same.txt` | The frames of one group are equal. Empty lines separate the groups |
| `different.txt` | No two frames of one group are equal |

`digests.txt` has no frames. Each line is a digest, a space and an `ask`. A reader works out the same digest from what it has read (RIG-AUTH-003).

## Changing them

Expected values are written by hand from [the contract](../../../docs/design/session-protocol.md). When a result differs, work out which side is wrong before you change either.

`scripted-run.json` is a real run of the scripted provider with stable IDs and times. Its expected state was worked out from the events separately. When the run changes, `ZRIG_UPDATE_FIXTURE=1 cargo test -p zrig-cli --test recorded` writes the file again, and the expected state is checked again the same way.
