# Session protocol v0 fixtures

**Provisional.** Rust and Swift run every file here and must agree with it. Report an ambiguous fixture as a fault in the contract.

Each file has the committed events in `events` and a delivery script in `steps`. Start with one empty replica per session.

| Step | What to do |
| --- | --- |
| `attach` | Ask the replica of the named session for its `attach` frame and compare the frame's body. The first attach number is 1 and each later one is 1 higher. |
| `frame` | Give the replica this host frame |
| `deliver` | Give the replica an `event` frame for each listed event ID, in this order |
| `disconnect` | Tell the replica of the named session that its connection dropped |
| `status` | Compare the cursor, the sync status and the actions of the replica of `session`, as `viewer` sees it |
| `expect` | Compare everything: the same, with the state and the blocked actions |

A frame that names no session goes to every replica. `cursor` is left out until the host has answered the first attach.

Write the replica as JSON and compare it with the parsed fixture. Object member order means nothing and array order does. A member with no value is left out, so a missing member and `null` are different. All numbers are integers. Compare the JSON and not a decoded type, which could hide a member that was dropped.

Also read every event into your own type and write it back. The result must be the same JSON, unknown members included.

Expected values are written by hand from [the contract](../../../docs/design/session-protocol.md). When a result differs, work out which side is wrong before you change either.
