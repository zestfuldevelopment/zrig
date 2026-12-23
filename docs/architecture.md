# zrig architecture

**Proposed design** · [Requirements](requirements.md) · [Verification](verification-matrix.md) · [Milestones](milestones.md)

## The host owns the session

A Rust process manages provider connections and keeps an ordered event log. The terminal and native mobile clients project the same events and submit typed commands. Neither client needs the other to stay connected. Start with simulated sessions, then validate live providers against the same contract.

### Implementation language

**Rust is the default for all host-side code.** The workspace contains the session host, terminal view, protocol types and provider adapters. The default installation requires no Node.js runtime for Zestful code. The native mobile client uses its platform language and shares versioned protocol fixtures with Rust.

In ZH-M0, prototype Claude Code as a subprocess with structured JSON and Codex through its App Server protocol. Record support for streaming, approvals, cancellation, authentication and resume in a capability matrix. If a required operation works only through a TypeScript SDK, document the failed Rust path and demonstrate the SDK path before adding an isolated adapter. Keep any additional runtime optional and outside the sandbox's trusted code.

## zrig session and rendering contract

Use a versioned event envelope, durable local log and deterministic projections. Normalize provider output once in zrig. The terminal renderer and mobile renderer consume that same stream. Neither client needs to parse the other's display or start another provider session.

| Event family | Terminal | Mobile |
| --- | --- | --- |
| Messages, tool calls and results | Streaming text and expandable details | Conversation and collapsible tool cards |
| Diffs, images and artifacts | Diff or file reference | Native preview after authorization |
| Questions and approvals | Keyboard choices | Native controls with the same choices and scope |
| Progress, attention and usage | Status line and pane state | Session status and optional push |
| Subagent lifecycle | Nested activity | Link to the authorized child session |

- **Replay.** Carry a stable session ID, event ID, schema version and per-session ordering cursor. Resume from the last applied cursor, deduplicate by event ID and recover gaps from the host. Use a snapshot plus subsequent events when history expires. Subscribe to updates without polling.
- **Commands.** Both views submit messages, answers, approval decisions and interrupts through one host interface. Include a command ID for safe retries. A decision must reference the pending request and its revision. The host accepts one valid response atomically, records the outcome and returns current state to any stale client. An approval never expands the active sandbox policy.
- **Capabilities.** Declare supported controls per adapter. Render unstructured output as plain text and show unsupported actions as unavailable. Never infer an actionable approval from terminal text.
- **Pairing.** The proposed `zrig pair` command displays a short-lived, single-use QR challenge. Require host confirmation, scope access by session and action, and support revocation. Default to local operation. Push carries a generic wake-up notice. Fetch authorized details separately and respect project restrictions on content leaving the host.

**First integration test.** Run one session with the terminal and a minimal native iOS view attached. Disconnect the phone during a tool call, reconnect, and answer a pending question from the phone. Confirm both views converge, a competing answer has no effect, and only one provider session exists. Repeat with the terminal detached and verify a revoked device cannot retrieve new events or submit commands.

## Optional execution services

An investigation receives a scoped question, snapshot and budget. Preserve evidence, uncertainty and usage when presenting the result. If a sandbox was requested, check its supported guarantees before starting. Refuse unsupported profiles. Treat interrupted side effects as unresolved until their disposition can be established. Until there is a supported way to approve an action that zcage refused, zrig shows that zcage refused it, why, and that the owner has to do it themselves. An unpaired local session needs neither a relay nor a phone.
