# Session protocol v0 fixtures

**Provisional.** Rust and Swift run every file here and must agree with it. Report an ambiguous fixture as a fault in the contract.

Each file has the ordered log in `events` and a delivery script in `steps`. Start with one empty replica per session.

| Step | What to do |
| --- | --- |
| `frame` | Give the replica this host frame |
| `deliver` | Give the replica an `event` frame for each listed event ID, in this order |
| `disconnect` | Tell the replica of the named session that its connection dropped |
| `expect` | Compare the replica of `session`, as `viewer` sees it, with every other member |

Write the replica as JSON and compare it with the parsed fixture. Object member order means nothing and array order does. A member with no value is left out, so a missing member and `null` are different. All numbers are integers. Compare the JSON and not a decoded type, which could hide a member that was dropped.

Also read every event into your own type and write it back. The result must be the same JSON, unknown members included.

Expected values are written by hand from [the contract](../../../docs/design/session-protocol.md). When a result differs, work out which side is wrong before you change either.
