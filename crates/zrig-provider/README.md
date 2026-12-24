# zrig-provider

The interface between the session host and a provider. The rules every adapter follows are at the top of [`src/lib.rs`](src/lib.rs).

## Fit with four providers

Codex was probed live. The Claude Code column comes from rig-claude's review of the first draft. ACP was compared with its [v1 specification](https://agentclientprotocol.com/protocol/v1/overview.md) on 2026-12-22 and has no adapter, so that column is a reading, not a test. The fake provider column lists what its author asked for.

| Part of the interface | Codex | Claude Code | ACP v1 | Fake |
| --- | --- | --- | --- | --- |
| Resume | Request after start | Launch argument | `session/resume`. `session/load` replays history, which the adapter must hold back | Scripted |
| Turn ID | From the provider | Made by the adapter | Made by the adapter from the prompt request | Scripted |
| Request arrives | Standard output | Side channel | Standard output | Scripted |
| Choices | Listed per request | Allow or deny | Listed. "Always" has no stated duration, so it is not offered | Any |
| Knows if access expands | Only for the cases probed | Not checked yet | The protocol does not say, so unknown | Scripted |
| Sandbox reported | Active where probed, otherwise unknown | Reported by the adapter | The protocol does not say, so unknown | Scripted |
| Usage | Running total and last step. Repeats are dropped | Cached input is reported apart, so the adapter adds it | Not compared | Scripted |
| Answer confirmed | No, only closed | Not checked yet | No | Scripted |
| Withdrawing a request | Sent as a denial | Not checked yet | Sent as `cancelled` | Scripted |
| Interrupt acknowledged by | A reply | A reply on an undocumented message | No reply. The turn ends as cancelled | Reply, late or never |
| Open requests on interrupt | Closed by the provider | Closed by the provider | The adapter must reply `cancelled` | Either |
| Sign-in state | The connection | `sign_in_check` | An authentication error | Scripted |

ACP lets an agent ask the client to read files and run terminals. An adapter should not declare those capabilities, because this interface has no operation for them.

[`tests/neutral.rs`](tests/neutral.rs) runs two test providers through one host that uses only this interface. One has no process, session ID, approvals, resume or receipts.
