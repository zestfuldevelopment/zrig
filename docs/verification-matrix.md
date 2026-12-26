# zrig verification matrix

[Requirements](requirements.md) · [Architecture](architecture.md) · [Milestones](milestones.md)

**61 checks planned for 56 requirements. 23 have passed, all in ZH-M0: 22 of them at revision `506c39c`, and RIG-PRV-001 at the revisions its row names. The other 38 are Pending.** Components describe proposed implementation responsibilities. Each heading identifies the acceptance milestone.

When recording a result, link the exact implementation revision, component or symbol, test name, environment, input fixture, expected and observed outcome, date and reviewer. Use Passed, Failed, Blocked or Unsupported. Preserve earlier evidence and rerun after relevant changes. Keep sensitive payloads out of reports.

## Native targets

Run ZH-M0 simulated sessions on every host. Record provider, version, terminal or pipe transport and client build separately. Exercise live adapters at ZH-M1 and ZH-M2 where available. An unavailable provider cannot supply a live pass. Use the iPhone simulator for protocol development and record physical device evidence for ZH-M3 pairing, push and recovery. Mobile clients render a desktop session.

| Host | CPU | Native execution evidence |
| --- | --- | --- |
| Linux | ARM64 | Passed for ZH-M0's simulated sessions at `506c39c`, rig-review, 2026-12-23: [record](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md) |
| Linux | x86-64 | Passed for ZH-M0's simulated sessions at `506c39c`, rig-review, 2026-12-23: [record](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md) |
| macOS | ARM64 | Passed for ZH-M0's simulated sessions at `506c39c`, rig-review, 2026-12-23: [record](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md) |
| Windows | x86-64 | Passed for ZH-M0's simulated sessions at `506c39c`, rig-review, 2026-12-23: [record](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md) |

Record results separately for each applicable requirement, release revision, OS version, CPU and configuration. Link the native run, fixture, expected and observed outcomes, date and reviewer. Cross-compilation and emulation are useful build checks. Only native runs count toward host support. A missing runner is Blocked, an untested cell is Pending and an unavailable capability is Unsupported. A successful refusal can pass its own test while the requested capability remains Unsupported. Add a row and repeat the same checks before claiming another target.

## ZH-M0

Each part of the [ZH-M0 demonstration](milestones.md) is checked by these rows.

| Demonstration item | Rows |
| --- | --- |
| Prototype both provider transports in Rust | RIG-PRV-001 |
| Fake provider drives one session on a terminal and an iPhone simulator | RIG-SES-001, RIG-REN-001, linked run |
| Replay events | RIG-EVT-002, linked run |
| Duplicate delivery | RIG-EVT-002, RIG-CMD-001 |
| Interruption | RIG-CMD-003 (simulated), linked run |
| Conflicting decisions | RIG-CMD-002, linked run |
| Revocation | RIG-AUTH-002 (simulated), linked run |

The simulated rows for RIG-CMD-003 and RIG-AUTH-002 exercise the fake session only. They do not accept either requirement: live acceptance stays at [ZH-M1](#zh-m1) and [ZH-M3](#zh-m3).

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-SES-001](requirements.md#rig-ses-001) | Session host | Attach two views to a fake session and confirm one provider start and one shared ID. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). |
| [RIG-SES-002](requirements.md#rig-ses-002) | Session host | Detach the active client during a tool call and complete it from the other view. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). |
| [RIG-EVT-001](requirements.md#rig-evt-001) | Event log | Interleave two fixture streams and verify independent cursor sequences. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [iOS simulator](evidence/2026-12-23T224334Z-506c39c-macos-arm64-ios.md). |
| [RIG-EVT-002](requirements.md#rig-evt-002) | Replay engine | Deliver events 1, 3, 3, 2. Require applied cursors of 1, 1, 1 and 3 after each delivery, and a final state equal to ordered replay. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [iOS simulator](evidence/2026-12-23T224334Z-506c39c-macos-arm64-ios.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). |
| [RIG-EVT-003](requirements.md#rig-evt-003) | Schema reader | Insert an unknown event between valid ones and require an explicit unsupported indication. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [iOS simulator](evidence/2026-12-23T224334Z-506c39c-macos-arm64-ios.md). |
| [RIG-CMD-001](requirements.md#rig-cmd-001) | Command dispatcher | Lose the response to a committed command, retry it and count one provider dispatch. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). Not covered: a provider that takes longer than 30 seconds to open its session (ZRIG-57, ZRIG-64). |
| [RIG-CMD-002](requirements.md#rig-cmd-002) | Decision store | Race opposite responses from two clients, including after one reconnects and with the two actors reversed. Require one committed result visible to both. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). |
| [RIG-REN-001](requirements.md#rig-ren-001) | Terminal and mobile views | Replay a shared fixture in a terminal and iOS simulator and compare state at every checkpoint. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [iOS simulator](evidence/2026-12-23T224334Z-506c39c-macos-arm64-ios.md). State only: neither run draws on a real screen. |
| [RIG-REN-002](requirements.md#rig-ren-002) | Output renderer | Display an approval-like text fixture and verify no approval command is available. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). No iPhone screen is checked against a host. Still `Pending`, because the job did not exercise the whole check: [iOS simulator](evidence/2026-12-23T224334Z-506c39c-macos-arm64-ios.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). |
| [RIG-PRV-001](requirements.md#rig-prv-001) | Adapter probes | Run a probe for each operation against Claude Code and Codex through its Rust transport prototype. Record unsupported or unknown states explicitly. | Passed, rig-review, 2026-12-23 to 2026-12-26, Linux ARM64. At `506c39c`: [Claude Code](evidence/2026-12-23T224435Z-506c39c-linux-arm64-claude-code.md); [Claude Code's streamed tool output](evidence/2026-12-24T001319Z-506c39c-linux-arm64-claude-code-tool-output.md), which is unsupported, with a probe from a later commit; [Codex without an account](evidence/2026-12-23T224428Z-506c39c-linux-arm64-codex-no-account.md), with a local server in the model's place. At `d2fc386b`: [Codex with a real model](evidence/2026-12-26T033807Z-d2fc386-linux-arm64-codex-model.md). A command's output streaming and a blocking question were not seen with a real Codex model: they were probed with the local server, and the blocking question stays unknown. Claude Code on other hosts or with an API key was not probed. The replay tests run no probe: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). |
| [RIG-PRIV-001](requirements.md#rig-priv-001) | Local host | Start locally with a fake provider and check no relay connection or push occurs. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). |
| [RIG-PLAT-001](requirements.md#rig-plat-001) | Session protocol | Build the host and replay one fake provider log per target through a native terminal and redirected streams. Compare semantic state and decision IDs with the mobile fixture after resize and reconnect. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). Still `Pending`, because the job did not exercise the whole check: [iOS simulator](evidence/2026-12-23T224334Z-506c39c-macos-arm64-ios.md). |
| [RIG-CMD-003](requirements.md#rig-cmd-003) (simulated) | Session host | Interrupt a fake turn with the acknowledgement delayed, absent and late, and with the turn completing first. Require both views to show the same requested, acknowledged or unresolved state at each point. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). |
| [RIG-AUTH-002](requirements.md#rig-auth-002) (simulated) | Session host | Revoke one attached view of a fake session while events are streaming. Require no further events to it, a refused reconnect and no committed command from it, while the other view remains usable. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). Still `Pending`, because the job did not exercise the whole check: [iOS simulator](evidence/2026-12-23T224334Z-506c39c-macos-arm64-ios.md). |
| Linked run: [RIG-SES-001](requirements.md#rig-ses-001), [RIG-REN-001](requirements.md#rig-ren-001) | Terminal and mobile views | Attach a terminal and an iPhone simulator to the same running fake session, not to separate fixture replays. Disconnect the phone during a tool call, reconnect it, answer a pending question from it while the terminal competes, interrupt, then revoke it. Repeat with the terminal detached. Require one provider start and matching state until revocation. | Passed at `506c39c`, rig-review, 2026-12-24: [linked run](evidence/2026-12-24T003102Z-506c39c-macos-arm64-linked.md). |
| [RIG-EVT-004](requirements.md#rig-evt-004) | Event log | Cut power, or a simulation that discards unsynced writes, between writing, syncing and publishing and immediately after delivery. Require every event a client received to be recovered with the same ID, cursor and content. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). |
| [RIG-EVT-005](requirements.md#rig-evt-005) | Event log | Remove committed records from a fake log and restart. Require a new identity, a client resync and no effect from an earlier command or grant. Then restore an older copy of the whole directory and connect a client that saw later events. Require that client to resync, and none of its earlier commands to take effect. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). |
| [RIG-EVT-006](requirements.md#rig-evt-006) | Local host | Declare the queue limit and its unit, stop one client reading and stream more than the limit. Require the queue to stay within it and the other view to progress while the client is still stopped, then resume it and require it to resync and converge. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). |
| [RIG-CMD-004](requirements.md#rig-cmd-004) | Command dispatcher | Crash a simulated host after the intent is durable but before sending, and again after sending but before confirmation. Require an unresolved state after recovery in both, with total sends of zero and one. Crash it a third time after an answer was sent without confirmation and its turn has ended. Require that the answer stays `sent`, with a total of one send. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). Decided on 2026-12-23 by the project owner (ZRIG-51): only what the crash cut off is shown as unresolved. |
| [RIG-CMD-005](requirements.md#rig-cmd-005) | Command dispatcher | Lose the response, restart the host and retry. Require the original result and one provider dispatch. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). |
| [RIG-CMD-006](requirements.md#rig-cmd-006) | Decision store | Force both orderings of a decision against a turn end, an interrupt and a provider exit. If withdrawal wins, require it recorded, the late answer rejected and no dispatch. If the decision wins, require one committed decision and no second outcome. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md), [`zrig-demo run`](evidence/2026-12-23T224447Z-506c39c-linux-arm64-demo.md). |
| [RIG-AUTH-004](requirements.md#rig-auth-004) | Local transport | Connect as an unauthenticated local process and, where reachable, as a web page. Require no session data, no accepted command and no dispatch, while an authenticated control client works. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). |
| [RIG-PRIV-004](requirements.md#rig-priv-004) | Event log | Create a session on each native host. Require that a separate unprivileged user cannot read or change the log or other stored session state, while the owner can. | Passed at `506c39c`, rig-review, 2026-12-23: [Linux ARM64](evidence/2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](evidence/2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](evidence/2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](evidence/2026-12-23T224333Z-506c39c-windows-x86_64.md). |

### Definitions for RIG-CMD-002

- **zcage requests.** For a zcage request, the one decision that zrig accepts is zcage's outcome. An answer to a provider's request never counts as an answer to a zcage request.

### Definitions for RIG-EVT-005

- **Evidence of loss.** The host's own check of its log at startup, against its synced marker. A client with a cursor the host does not recognise is evidence about that client only. It does not prove that the host was rolled back.
- **Reconciled.** Commands from the old identity are never run, and their senders see that the result is unknown. A grant made before the loss counts again only after the owner admits the device again.
- **Known limit.** If an older copy of the whole session directory is restored, nothing inside it shows that, and the host may not detect it. RIG-AUTH-002 is then not met for access revoked since the copy was taken. No ZH-M0 evidence may claim that it is.

## ZH-M1

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-SES-003](requirements.md#rig-ses-003) | Provider registry | Run two sessions with identical display names and confirm replies reach the correct instance. | Pending |
| [RIG-CMD-003](requirements.md#rig-cmd-003) | Interrupt handler | Delay provider acknowledgement and check both views report the same intermediate state. | Pending |
| [RIG-PRV-002](requirements.md#rig-prv-002) | Codex adapter | Compare a recorded App Server trace to normalized events for success and failure. | Pending |
| [RIG-COST-001](requirements.md#rig-cost-001) | Usage recorder | Replay missing, estimated and zero usage and compare the rendered labels. | Pending |
| [RIG-LIFE-001](requirements.md#rig-life-001) | Process supervisor | Detach the terminal, exit the provider and check the final reason and worker inventory. | Pending |
| [RIG-PLAT-002](requirements.md#rig-plat-002) | Process launcher | Use a recording provider with empty, quoted, Unicode and spaced arguments, a trailing backslash and a spaced working directory. Compare received values and confirm unrelated environment markers are absent. | Pending |
| [RIG-CFG-002](requirements.md#rig-cfg-002) | Session store | Open settings and session data with an unknown version. Require a refusal and unchanged bytes. | Pending |

## ZH-M2

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-PRV-003](requirements.md#rig-prv-003) | Claude adapter | Split JSON events across reads and verify each complete event appears once. | Pending |
| [RIG-PRV-004](requirements.md#rig-prv-004) | Capability registry | Disable resume and direct inference in a fixture and verify the UI and API both refuse them. | Pending |
| [RIG-PLAT-003](requirements.md#rig-plat-003) | Provider registry | For each host run discovery with a missing binary and an unsupported transport. Check actionable errors and a working second adapter. Repeat a live turn for each advertised provider combination. | Pending |
| [RIG-PLAT-004](requirements.md#rig-plat-004) | Process supervisor | Interrupt a fake provider with a child on Unix and Windows using each supported transport. Check both exit, handles close, a sibling survives and exactly one terminal event is replayed. | Pending |
| [RIG-CFG-001](requirements.md#rig-cfg-001) | Settings loader | Set one value in every source, remove them one at a time and compare the reported source. Set different limits in two sources and require the strictest. Ask for more than policy allows in a repository file and with a flag: the file widens nothing, and the flag is refused. | Pending |

## ZH-M3

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-REN-003](requirements.md#rig-ren-003) | Artifact viewer | Revoke access before opening a preview and confirm no payload is delivered. | Pending |
| [RIG-REC-001](requirements.md#rig-rec-001) | Reconnect service | Reconnect a sleeping phone after log rotation and compare with a continuously attached client. | Pending |
| [RIG-AUTH-001](requirements.md#rig-auth-001) | Pairing service | Check successful pairing, rejection, expiry and repeated presentation with a controlled clock. | Pending |
| [RIG-AUTH-002](requirements.md#rig-auth-002) | Device registry | Revoke a connected client and verify new events and inputs are refused while the other view remains usable. | Pending |
| [RIG-AUTH-003](requirements.md#rig-auth-003) | Command authorization | Change the operation or session after rendering and confirm stale approval is rejected. | Pending |
| [RIG-PRIV-002](requirements.md#rig-priv-002) | Notification service | Inspect push payloads for fixture markers and check details require authorization. | Pending |
| [RIG-PLAT-005](requirements.md#rig-plat-005) | Mobile and terminal views | Pair the iOS client with each host, disconnect during a tool call and race a terminal response on reconnect. Require the same diff, one accepted decision and identical final state. Repeat for any additional mobile platform before claiming it. | Pending |
| [RIG-CFG-002](requirements.md#rig-cfg-002) | Protocol handshake | Connect an older app to a newer host, and a newer app to an older host. Require a clean refusal of each. | Pending |
| [RIG-PRIV-005](requirements.md#rig-priv-005) | Content gate | With no permission, require no content, title, project name or path to reach a phone live, on replay or in a snapshot. Allow one project and phone, and require others to stay refused. Require a phone that tries to allow itself to be refused. Let the owner allow a phone that policy forbids, and require a refusal. Withdraw permission with events queued: no new content, no accepted decision, and the terminal keeps working. | Pending |

### Definitions for RIG-PRIV-005

- **Session content** includes titles, project names and paths.
- **Sandboxed sessions.** When a sandbox's policy keeps a session off a phone, zrig explains why, points to classifying the data, and never suggests turning the sandbox off.

## ZH-M4

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-DEL-001](requirements.md#rig-del-001) | Delegation planner | Capture a fake child request and compare all fields with the parent allowance. | Pending |
| [RIG-DEL-002](requirements.md#rig-del-002) | Explorer adapter | Inject a truncated exploration result and check citations and limitations in both clients. | Pending |
| [RIG-COST-002](requirements.md#rig-cost-002) | Usage ledger | Replay duplicate usage events and compare root totals with the unique entries. | Pending |
| [RIG-LIFE-002](requirements.md#rig-life-002) | Delegation supervisor | Cancel a parent during parallel reads and check child termination or explicit unresolved state. | Pending |
| [RIG-PRIV-006](requirements.md#rig-priv-006) | Provider switch | Switch to a forbidden fake provider, and start a child session with it. Require zero bytes of the session to reach it. After one permitted switch, require a later one to ask again. | Pending |
| [RIG-PLAT-006](requirements.md#rig-plat-006) | Program finder | Configure the path of a fake explorer, then remove the setting and put the program on `PATH`. Require it to be found each time. Work in a repository that holds programs of the same name, reachable through an empty `PATH` entry, a relative one and the repository's settings. Require that none of them runs and that the search goes on. Require that nothing runs before the user turns the integration on or uses it. Require the record of the work to hold the path, SHA-256 and version of the program that ran, or "unknown" if it gives no version. | Pending |

### Definitions for RIG-PLAT-006

- **Another product** means zexplore and zcage here. Model providers have [RIG-PLAT-002](requirements.md#rig-plat-002) and [RIG-PLAT-003](requirements.md#rig-plat-003).

## ZH-M5

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-REC-002](requirements.md#rig-rec-002) | Checkpoint store | Interrupt persistence and open the session after restart. Check the reported recovery point. | Pending |
| [RIG-REC-003](requirements.md#rig-rec-003) | Retry manager | Drop the provider link after dispatch and verify no automatic repeat of the side effect. | Pending |
| [RIG-OBS-001](requirements.md#rig-obs-001) | Health monitor | Replay each state with a fake clock and inspect diagnostic reasons and suggested actions. | Pending |
| [RIG-OBS-002](requirements.md#rig-obs-002) | Retry manager | Simulate persistent provider unavailability and compare attempts and final state with policy. | Pending |
| [RIG-PRIV-003](requirements.md#rig-priv-003) | Export service | Use a fixture with synthetic secrets. Require them to be absent from both the preview and the exported record, and compare the two. | Pending |
| [RIG-REL-001](requirements.md#rig-rel-001) | Release build | Rebuild one artifact from its record alone and list every difference without the signature and store packaging, the iPhone app included. Change one byte and require verification to fail. Due at zrig's first public release if that is earlier than this milestone. | Pending |

## ZH-M6

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-DEL-003](requirements.md#rig-del-003) | Execution adapter | Simulate an unavailable backend and verify zero unsandboxed launches. | Pending |
| [RIG-LIFE-003](requirements.md#rig-life-003) | Verification coordinator | Change the revision after review and require fresh checks before acceptance. | Pending |
| [RIG-AUTH-005](requirements.md#rig-auth-005) | Mobile approval signer | Give the app requests with an unknown field, an unknown version, text that can't be drawn and a changed byte. Require no approval control for the ones that can't be shown in full, and compare the signed bytes with the displayed request. On a real iPhone, sign twice in a row and require the person's presence each time. | Pending |
| [RIG-PLAT-006](requirements.md#rig-plat-006) | Program finder | Use a fake sandbox program. Require that no work relies on it until the user confirms its path on the host computer. Require a paired phone that tries to confirm it to be refused. Put a different program earlier on `PATH`, then replace the confirmed file in a place that the user's programs can write to. Require a new confirmation before either is used. Update the file in a place that only an administrator can change, and require no new question. | Pending |

## ZH-M7

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-COST-003](requirements.md#rig-cost-003) | Native router | If the native loop proceeds, compare paired tasks and verify an over-budget route is refused. | Pending |
