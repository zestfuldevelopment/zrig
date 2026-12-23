# Initiative ZH — zrig

**Outcome.** Operate one provider session from terminal and mobile with reliable delegation and recovery.

**Scope**

- **Provider interoperability** — Codex, Claude Code, Gemini, ACP and additional adapters
- **Session management** — Identity, persistence, cancellation and recovery
- **Universal rendering** — Structured events, terminal UI and native mobile views
- **Agent intelligence** — Delegation, model routing and context budgets
- **Tool ecosystem** — MCP, configuration, extensions and custom tools
- **Reliability** — Failure detection, recovery, usage and observability
- **Human supervision** — Approvals, decisions and attention management
- **Execution security** — Optional sandbox integration and permission controls

| Milestone | Demonstration required |
| --- | --- |
| ZH-M0 · Session protocol | Prototype both provider transports in Rust. Use a fake provider to drive one session on a terminal and iPhone simulator. Replay events and test duplicate delivery, interruption, conflicting decisions and revocation. [RIG-PLAT-001](requirements.md#rig-plat-001) |
| ZH-M1 · First live provider | Complete a real Codex task through either renderer. Stream messages and tool events, handle approvals, interrupt and continue the session, and report available usage. [RIG-PLAT-002](requirements.md#rig-plat-002) |
| ZH-M2 · Provider independence | Add Claude Code. Exercise common configuration, model selection, supported sign-in, MCP, capability discovery and errors for both adapters. Test ACP where applicable. First standalone candidate. [RIG-PLAT-003](requirements.md#rig-plat-003) [RIG-PLAT-004](requirements.md#rig-plat-004) |
| ZH-M3 · Mobile continuity | Pair and discover sessions, disconnect during a tool call and resume from a phone. Exercise push, approvals, native diffs and artifacts, device revocation and concurrent clients against a live session. [RIG-PLAT-005](requirements.md#rig-plat-005) |
| ZH-M4 · Delegation | Integrate zexplore with bounded ephemeral investigators. Compare parallel and sequential delegation, context summaries, model preferences and total usage on the same task. [RIG-PLAT-006](requirements.md#rig-plat-006) |
| ZH-M5 · Reliability | Recover from a dropped connection or host restart using checkpoints. Surface stalls, provider outages, retries and known limits. Exercise session inspection, export, diagnostics and attention aggregation. |
| ZH-M6 · Secure execution | Run a sandboxed investigation and disposable build, verify the proposed patch independently and approve the exact result from mobile. Confirm unsupported profiles fail closed. [RIG-PLAT-006](requirements.md#rig-plat-006) |
| ZH-M7 · Native loop (conditional) | Proceed only if benchmarks justify owning inference. Compare direct context construction, compaction, model-specific tools and routing between local and hosted providers against vendor harnesses on paired tasks. |

These are planned acceptance criteria. Link implementation work to its milestone and [requirement IDs](requirements.md). Record the result in the [verification matrix](verification-matrix.md) before claiming support.
