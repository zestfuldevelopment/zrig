# zrig verification matrix

[Requirements](requirements.md) · [Architecture](architecture.md) · [Milestones](milestones.md)

**36 checks planned. No results recorded.** Components describe proposed implementation responsibilities. Each heading identifies the acceptance milestone.

When recording a result, link the exact implementation revision, component or symbol, test name, environment, input fixture, expected and observed outcome, date and reviewer. Use Passed, Failed, Blocked or Unsupported. Preserve earlier evidence and rerun after relevant changes. Keep sensitive payloads out of reports.

## ZH-M0

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-SES-001](requirements.md#rig-ses-001) | Session host | Attach two views to a fake session and confirm one provider start and one shared ID. | Pending |
| [RIG-SES-002](requirements.md#rig-ses-002) | Session host | Detach the active client during a tool call and complete it from the other view. | Pending |
| [RIG-EVT-001](requirements.md#rig-evt-001) | Event log | Interleave two fixture streams and verify independent cursor sequences. | Pending |
| [RIG-EVT-002](requirements.md#rig-evt-002) | Replay engine | Deliver events 1, 3, 3, 2 and compare the final state with ordered replay. | Pending |
| [RIG-EVT-003](requirements.md#rig-evt-003) | Schema reader | Insert an unknown event between valid ones and require an explicit unsupported indication. | Pending |
| [RIG-CMD-001](requirements.md#rig-cmd-001) | Command dispatcher | Lose the response to a committed command, retry it and count one provider dispatch. | Pending |
| [RIG-CMD-002](requirements.md#rig-cmd-002) | Decision store | Race opposite responses from two clients and require one committed result visible to both. | Pending |
| [RIG-REN-001](requirements.md#rig-ren-001) | Terminal and mobile views | Replay a shared fixture in a terminal and iOS simulator and compare state at every checkpoint. | Pending |
| [RIG-REN-002](requirements.md#rig-ren-002) | Output renderer | Display an approval-like text fixture and verify no approval command is available. | Pending |
| [RIG-PRV-001](requirements.md#rig-prv-001) | Adapter probes | Run a probe for each operation against Claude Code and Codex. Record unsupported or unknown states explicitly. | Pending |
| [RIG-PRIV-001](requirements.md#rig-priv-001) | Local host | Start locally with a fake provider and check no relay connection or push occurs. | Pending |

## ZH-M1

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-SES-003](requirements.md#rig-ses-003) | Provider registry | Run two sessions with identical display names and confirm replies reach the correct instance. | Pending |
| [RIG-CMD-003](requirements.md#rig-cmd-003) | Interrupt handler | Delay provider acknowledgement and check both views report the same intermediate state. | Pending |
| [RIG-PRV-002](requirements.md#rig-prv-002) | Codex adapter | Compare a recorded App Server trace to normalized events for success and failure. | Pending |
| [RIG-COST-001](requirements.md#rig-cost-001) | Usage recorder | Replay missing, estimated and zero usage and compare the rendered labels. | Pending |
| [RIG-LIFE-001](requirements.md#rig-life-001) | Process supervisor | Detach the terminal, exit the provider and check the final reason and worker inventory. | Pending |

## ZH-M2

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-PRV-003](requirements.md#rig-prv-003) | Claude adapter | Split JSON events across reads and verify each complete event appears once. | Pending |
| [RIG-PRV-004](requirements.md#rig-prv-004) | Capability registry | Disable resume and direct inference in a fixture and verify the UI and API both refuse them. | Pending |

## ZH-M3

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-REN-003](requirements.md#rig-ren-003) | Artifact viewer | Revoke access before opening a preview and confirm no payload is delivered. | Pending |
| [RIG-REC-001](requirements.md#rig-rec-001) | Reconnect service | Reconnect a sleeping phone after log rotation and compare with a continuously attached client. | Pending |
| [RIG-AUTH-001](requirements.md#rig-auth-001) | Pairing service | Check successful pairing, rejection, expiry and repeated presentation with a controlled clock. | Pending |
| [RIG-AUTH-002](requirements.md#rig-auth-002) | Device registry | Revoke a connected client and verify new events and inputs are refused while the other view remains usable. | Pending |
| [RIG-AUTH-003](requirements.md#rig-auth-003) | Command authorization | Change the operation or session after rendering and confirm stale approval is rejected. | Pending |
| [RIG-PRIV-002](requirements.md#rig-priv-002) | Notification service | Inspect push payloads for fixture markers and check details require authorization. | Pending |

## ZH-M4

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-DEL-001](requirements.md#rig-del-001) | Delegation planner | Capture a fake child request and compare all fields with the parent allowance. | Pending |
| [RIG-DEL-002](requirements.md#rig-del-002) | Explorer adapter | Inject a truncated exploration result and check citations and limitations in both clients. | Pending |
| [RIG-COST-002](requirements.md#rig-cost-002) | Usage ledger | Replay duplicate usage events and compare root totals with the unique entries. | Pending |
| [RIG-LIFE-002](requirements.md#rig-life-002) | Delegation supervisor | Cancel a parent during parallel reads and check child termination or explicit unresolved state. | Pending |

## ZH-M5

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-REC-002](requirements.md#rig-rec-002) | Checkpoint store | Interrupt persistence and open the session after restart. Check the reported recovery point. | Pending |
| [RIG-REC-003](requirements.md#rig-rec-003) | Retry manager | Drop the provider link after dispatch and verify no automatic repeat of the side effect. | Pending |
| [RIG-OBS-001](requirements.md#rig-obs-001) | Health monitor | Replay each state with a fake clock and inspect diagnostic reasons and suggested actions. | Pending |
| [RIG-OBS-002](requirements.md#rig-obs-002) | Retry manager | Simulate persistent provider unavailability and compare attempts and final state with policy. | Pending |
| [RIG-PRIV-003](requirements.md#rig-priv-003) | Export service | Use a fixture with synthetic secrets and compare the preview with the exported record. | Pending |

## ZH-M6

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-DEL-003](requirements.md#rig-del-003) | Execution adapter | Simulate an unavailable backend and verify zero unsandboxed launches. | Pending |
| [RIG-LIFE-003](requirements.md#rig-life-003) | Verification coordinator | Change the revision after review and require fresh checks before acceptance. | Pending |

## ZH-M7

| Requirement | Component | Verification method and expected result | Evidence |
| --- | --- | --- | --- |
| [RIG-COST-003](requirements.md#rig-cost-003) | Native router | If the native loop proceeds, compare paired tasks and verify an over-budget route is refused. | Pending |
