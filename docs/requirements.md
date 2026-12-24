# zrig requirements

[Architecture](architecture.md) · [Milestones](milestones.md) · [Verification matrix](verification-matrix.md)

**Proposed obligations · 56 requirements**

Each ID names a testable outcome. The milestone identifies the first planned acceptance point. All results start pending. Keep an ID when refining its wording. If its meaning changes, allocate a new ID and retain the retired one with a successor link.

## Session identity

### RIG-SES-001

Associate every view with one stable host session identity.

[ZH-M0 · Session host](verification-matrix.md#zh-m0)

### RIG-SES-002

Keep the host session alive when either view disconnects.

[ZH-M0 · Session host](verification-matrix.md#zh-m0)

### RIG-SES-003

Bind each live session to its actual provider and provider session ID when available.

[ZH-M1 · Provider registry](verification-matrix.md#zh-m1)

## Event integrity

### RIG-EVT-001

Assign versioned events unique IDs and a per-session ordering cursor.

[ZH-M0 · Event log](verification-matrix.md#zh-m0)

### RIG-EVT-002

Apply duplicate events once and recover gaps before advancing the projection.

[ZH-M0 · Replay engine](verification-matrix.md#zh-m0)

### RIG-EVT-003

Handle unsupported events without inventing controls or corrupting history.

[ZH-M0 · Schema reader](verification-matrix.md#zh-m0)

### RIG-EVT-004

Show a client no event that a host crash could take back.

[ZH-M0 · Event log](verification-matrix.md#zh-m0)

### RIG-EVT-005

When the host finds that its log lost committed history, give the log a new identity, make clients resync, and refuse earlier commands and grants until they are reconciled. When a client presents history the host does not have, make that client resync and refuse its earlier commands.

[ZH-M0 · Event log](verification-matrix.md#zh-m0)

### RIG-EVT-006

Bound what the host queues for each client. A slow client must not stall the session or another client.

[ZH-M0 · Local host](verification-matrix.md#zh-m0)

## Command integrity

### RIG-CMD-001

Deduplicate retries using the command ID within a session.

[ZH-M0 · Command dispatcher](verification-matrix.md#zh-m0)

### RIG-CMD-002

Accept only one matching decision for a pending request revision.

[ZH-M0 · Decision store](verification-matrix.md#zh-m0)

### RIG-CMD-003

Report whether interruption was requested, acknowledged or unresolved.

[ZH-M1 · Interrupt handler](verification-matrix.md#zh-m1)

### RIG-CMD-004

Record the intent to dispatch a command before sending it. After a crash, show an unconfirmed dispatch as unresolved, unless its turn had already ended before the crash, and do not send it again by default.

[ZH-M0 · Command dispatcher](verification-matrix.md#zh-m0)

### RIG-CMD-005

Keep each command's identity and result across a host restart.

[ZH-M0 · Command dispatcher](verification-matrix.md#zh-m0)

### RIG-CMD-006

Withdraw a pending request when its turn ends, an interrupt commits or its provider exits, and accept no decision for it afterwards.

[ZH-M0 · Decision store](verification-matrix.md#zh-m0)

## Rendering

### RIG-REN-001

Render equivalent task state and available actions from the first turn.

[ZH-M0 · Terminal and mobile views](verification-matrix.md#zh-m0)

### RIG-REN-002

Render provider text as data. Only typed events may generate actionable controls.

[ZH-M0 · Output renderer](verification-matrix.md#zh-m0)

### RIG-REN-003

Check current access before fetching a diff, image or attachment.

[ZH-M3 · Artifact viewer](verification-matrix.md#zh-m3)

## Provider support

### RIG-PRV-001

Record actual support for streaming, cancellation, sign-in, approvals and resume per adapter version.

[ZH-M0 · Adapter probes](verification-matrix.md#zh-m0)

### RIG-PRV-002

Preserve tool input, progress, completion and errors through the structured transport.

[ZH-M1 · Codex adapter](verification-matrix.md#zh-m1)

### RIG-PRV-003

Preserve message boundaries, tool outcomes and errors across subprocess reads.

[ZH-M2 · Claude adapter](verification-matrix.md#zh-m2)

### RIG-PRV-004

Expose only supported provider actions and configured billing modes. Offer Stop unless the provider is known not to support it, and say when zrig hasn't checked it.

[ZH-M2 · Capability registry](verification-matrix.md#zh-m2)

## Recovery

### RIG-REC-001

Resume from a cursor or a consistent snapshot when history expires.

[ZH-M3 · Reconnect service](verification-matrix.md#zh-m3)

### RIG-REC-002

Recover committed session state or explicitly report the last safe checkpoint.

[ZH-M5 · Checkpoint store](verification-matrix.md#zh-m5)

### RIG-REC-003

Treat uncertain tool outcomes as unresolved until reconciled.

[ZH-M5 · Retry manager](verification-matrix.md#zh-m5)

## Authorization

### RIG-AUTH-001

Require host confirmation for a scoped, expiring, single-use pairing challenge.

[ZH-M3 · Pairing service](verification-matrix.md#zh-m3)

### RIG-AUTH-002

Enforce revocation on active subscriptions, reconnects and commands.

[ZH-M3 · Device registry](verification-matrix.md#zh-m3)

### RIG-AUTH-003

Bind approval to authorized session, actor, scope and exact operation.

[ZH-M3 · Command authorization](verification-matrix.md#zh-m3)

### RIG-AUTH-004

Authenticate every local client before sending it session data or accepting a command from it.

[ZH-M0 · Local transport](verification-matrix.md#zh-m0)

### RIG-AUTH-005

Show a sandbox's approval request from the exact bytes that the device signs, and sign with a key that requires the person's presence for every signature. Offer no approval when any part of the request cannot be shown.

[ZH-M6 · Mobile approval signer](verification-matrix.md#zh-m6)

## Delegation

### RIG-DEL-001

Give a child only the permitted task context, resources and budget.

[ZH-M4 · Delegation planner](verification-matrix.md#zh-m4)

### RIG-DEL-002

Preserve evidence and partial-result warnings through delegation.

[ZH-M4 · Explorer adapter](verification-matrix.md#zh-m4)

### RIG-DEL-003

Require requested sandbox guarantees before launching work.

[ZH-M6 · Execution adapter](verification-matrix.md#zh-m6)

## Accounting

### RIG-COST-001

Represent missing or estimated usage distinctly from measured zero.

[ZH-M1 · Usage recorder](verification-matrix.md#zh-m1)

### RIG-COST-002

Attribute each child charge once to its task and parent rollup.

[ZH-M4 · Usage ledger](verification-matrix.md#zh-m4)

### RIG-COST-003

Select only authorized model routes within the configured budget.

[ZH-M7 · Native router](verification-matrix.md#zh-m7)

## Lifecycle

### RIG-LIFE-001

Observe actual process exit and distinguish it from a detached view.

[ZH-M1 · Process supervisor](verification-matrix.md#zh-m1)

### RIG-LIFE-002

Cancel managed descendants and report any unresolved remote work.

[ZH-M4 · Delegation supervisor](verification-matrix.md#zh-m4)

### RIG-LIFE-003

Bind acceptance to the independently verified revision.

[ZH-M6 · Verification coordinator](verification-matrix.md#zh-m6)

## Observability

### RIG-OBS-001

Distinguish stalled, waiting for input, throttled and disconnected sessions.

[ZH-M5 · Health monitor](verification-matrix.md#zh-m5)

### RIG-OBS-002

Bound retries and make exhaustion visible.

[ZH-M5 · Retry manager](verification-matrix.md#zh-m5)

## Privacy

### RIG-PRIV-001

Keep remote transmission to mobile clients disabled until explicitly enabled.

[ZH-M0 · Local host](verification-matrix.md#zh-m0)

### RIG-PRIV-002

Send generic wake-up notices without task content or credentials.

[ZH-M3 · Notification service](verification-matrix.md#zh-m3)

### RIG-PRIV-003

Exclude credentials and disclose included content before session export.

[ZH-M5 · Export service](verification-matrix.md#zh-m5)

### RIG-PRIV-004

Restrict session logs and other stored session state to the owning user.

[ZH-M0 · Event log](verification-matrix.md#zh-m0)

### RIG-PRIV-005

Send a session's content to a paired device only when policy permits that device for everything the session could read. If that is unknown, require the owner's permission, given on the host computer for that project and device. Policy can still forbid it, and the owner can withdraw it.

[ZH-M3 · Content gate](verification-matrix.md#zh-m3)

### RIG-PRIV-006

Before zrig itself sends a session's content to a different model provider, apply the same rule to that provider. The owner's explicit choice, made on the host computer, to take the history along counts as permission for that session, provider and switch only.

[ZH-M4 · Provider switch](verification-matrix.md#zh-m4)

## Configuration

### RIG-CFG-001

Document the order in which zrig's own settings apply and report which source set each value. Combine limits to the strictest. A repository's settings never widen access, spending or isolation, and a flag that asks for more than policy allows is refused.

[ZH-M2 · Settings loader](verification-matrix.md#zh-m2)

### RIG-CFG-002

Give stored settings and session data a format version. Refuse an unknown version without changing the data.

[ZH-M1 · Session store](verification-matrix.md#zh-m1) [ZH-M3 · Protocol handshake](verification-matrix.md#zh-m3)

## Release

### RIG-REL-001

Every released artifact names its public source commit, toolchain, locked dependencies and target, and can be rebuilt from them.

[ZH-M5 · Release build](verification-matrix.md#zh-m5)

## Cross-platform requirements

See the [native targets and evidence rules](verification-matrix.md#native-targets).

### RIG-PLAT-001

Keep session state, event order and outstanding decisions portable across native hosts and independent of terminal capabilities.

[ZH-M0 · Session protocol](verification-matrix.md#zh-m0)

### RIG-PLAT-002

Preserve executable identity, argument boundaries, working directory and explicit environment when launching a provider on each host.

[ZH-M1 · Process launcher](verification-matrix.md#zh-m1)

### RIG-PLAT-003

Report availability per host, adapter version and transport. Preserve other providers when one installation or transport is unavailable.

[ZH-M2 · Provider registry](verification-matrix.md#zh-m2)

### RIG-PLAT-004

Cancel the managed provider process tree and close native terminal or pipe resources without affecting unrelated sessions.

[ZH-M2 · Process supervisor](verification-matrix.md#zh-m2)

### RIG-PLAT-005

Preserve session and decision identity between every supported desktop host and each claimed mobile client. Keep the mobile client independent of desktop path and shell conventions.

[ZH-M3 · Mobile and terminal views](verification-matrix.md#zh-m3)

### RIG-PLAT-006

Find another product's program only at a path the user configured or through `PATH`. Never take a path from a repository's settings or use an empty or relative `PATH` entry. Run it only once the user has turned on or used that integration, and record with the work its path, its digest, and its version or that the version is unknown. Before relying on a program to isolate work, require the user to confirm its path on the host computer. Ask again if the path changes, or if the file changes in a place that programs running as the user can write to.

[ZH-M4 · Program finder](verification-matrix.md#zh-m4) [ZH-M6 · Program finder](verification-matrix.md#zh-m6)
