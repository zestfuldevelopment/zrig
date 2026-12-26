# zrig · v30 implementation handoff

This is the design baseline for rig-lead. The target is independent execution across many agents with enforceable limits, inspectable evidence and measurable cost per accepted task. zterm and zc own fleet coordination. A single zrig should remain useful with no UI attached.

## Start here

1. **Session and host** — Agree on identifiers, action and event schemas, status dimensions, compatibility tests and crash boundaries. Replay one task through the CLI, terminal and mobile clients.
2. **Providers and reliability** — Meter every attempt, reserve shared budgets and prove that two simultaneous calls cannot both spend the last allocation. Record a baseline before tuning.
3. **Host, zcage and evidence** — Demonstrate one authorized edit, one denied edit and one uncertain external effect. Trace each through enforcement, dispatch, outcome and verification. Kill the process between each step.
4. **Terminal and mobile** — Exercise the same actions and stale requests against that session. Compare with the prototype. Keep the fleet roster outside zrig.
5. **Review** — Run the release exercises below. Publish tested capabilities, known gaps and reproducible measurements. Keep experimental features gated.

See [the kickoff brief](KICKOFF.md) for the first assignments.

## What v30 demonstrates

The two standalone players share simulated data and a controller. F8 lists commands alphabetically from any panel. A task can keep running while a panel closes. Enter queues and Ctrl+Enter steers. Try /stop, back out, then reopen it and explicitly confirm. The phone and desktop keep separate unsent text and attachment selections in memory. A phone approval records its origin. For the sample CSV edit, approval precedes dispatch and mutation. The headless runner exports 112 command entries, 27 execution scenarios and one unverified completion fixture.

**Limits** — One process simulates both clients. Panel state is partially shared. Recovery uses one latest local snapshot per eligible scope. JSONL replays recorded events after simulation. The catalog describes the current workshop commands and does not establish complete slash parity. No live inference, billing, distributed reservations, protected audit store, sandbox enforcement, provider authentication or real remote approval is demonstrated. Use fictional inputs. The workshop runs locally. The product has no offline demo option.

## Contracts to agree before implementation

**Bold numbers identify the 20 most expensive decisions to reverse.** The numbers refer to the approved workshop. Earlier workshop notes describe prior builds. This baseline takes precedence.

### Engine and identity · 1–20

- **1** Run one independent engine with multiple clients. 2 Expose structured state. **3** Persist meaningful events and derive views from them. Keep token animation frames transient. 4 Reconnect by snapshot and ordered deltas. 5 Support unattended execution as an ordinary path.
- **6** Give each action one typed definition used by all clients. 7 Inspection costs zero inference. Explicitly identify actions that invoke models. 8 Isolate renderer failures. 9 Call the worker an agent. 10 Use zrig for the harness.
- **11** Allow many tasks per session. 12 Support explicit or configured automatic boundaries. 13 Preserve attempts. **14** Use stable opaque identifiers, preferably ULIDs where practical. 15 Renaming changes the label only.
- 16 Preserve branch ancestry. 17 Bind session ownership to logical identity. 18 Bound traditional subagents within a task. 19 Number tasks per session. 20 Show short references with full IDs available.

### Context and providers · 21–35

- **21** The harness owns context construction. 22 Maintain a separately traceable transcript. 23 Derive compacted views without rewriting history. 24 Apply model-aware thresholds. 25 Make automatic task isolation configurable.
- 26 Freeze the tool and system prefix and append history. 27 Put changing data last. **28** Use a common provider contract with native extensions. 29 Rebuild compatible context on model changes. 30 Version model capabilities and discovery.
- 31 Preserve permitted opaque provider state and surface incompatibilities. 32 Route local models through the same controls. 33 Make advisors explicit and budgeted. JEV stays deferred. 34 Expose structured context inspection. 35 Treat unknown limits conservatively.

### Authority and approvals · 36–50

- **36** Enforce policy independently of the model and UI through the host and zcage. 37 Display observed protection. 38 Block if required protection disappears. 39 Require explicit fallback when protection is optional. 40 Grants can only narrow available authority.
- 41 Recheck after relevant changes. 42 Fail closed on unknown authority. **43** Bind approval to the exact operation, target, scope and relevant state. 44 Match only explicit grants. 45 Expire temporary grants on restart.
- 46 Invalidate on expiry or policy change. 47 Changed operations require fresh decisions. 48 Resolve competing device responses once at the authority. 49 Log denials and reasons. 50 Require authorization for every expansion.

### Money and capacity · 51–61

- **51** Record usage per call, including model, turn and attempt. 52 Separate fresh input, cache reads, cache writes, output and other billed units without overlap. 53 Unknown usage stays unknown.
- **54** Reserve before dispatch and settle actuals. Promise a hard cap only for bounded calls. 55 Allocate atomically across concurrent work. 56 Count descendants once. 57 Charge every retry. 58 Retain the applicable price version.
- 59 Separate subscription capacity and equivalent cost from cash charges. 60 Bound unknown costs or require an explicit exception. 61 Track money, tokens, elapsed time and capacity independently.

### Evidence and acceptance · 62–75

- **62** Version a shared evidence format across the suite. 63 Protect records outside agent control. 64 Preserve parent references. 65 Capture at execution boundaries. 66 Expose coverage gaps. 67 Keep queries deterministic.
- **68** Require explicit acceptance criteria and evidence for success. 69 Completion without criteria is unverified. 70 Require independent checks according to risk. 71 Invalidate verification after relevant changes. 72 Preserve disagreement and apply the governing policy.
- 73 Represent partial results explicitly. 74 Attribute human acceptance separately. 75 Block operations when mandatory capture is unavailable.

### Recovery and extensions · 76–89

- **76** Reconcile unknown effects before retry. 77 Persist intent before dispatch and outcome afterward. 78 Represent uncertainty explicitly. 79 Retry as a new attempt of the same task. 80 Preserve unrelated workspace changes. 81 Handle external compensation explicitly. 82 Bound recovery and escalate unresolved effects.
- **83** Give plugins capabilities. 84 Require declarations and least authority. 85 Use structured UI with text fallback. 86 Namespace commands and aliases. 87 Show unknown plugin costs honestly. 88 Keep MCP discovery scoped, stable and deferred. 89 Negotiate versions.

### Client and storage boundaries · 90–108

- **90** Version the session protocol. 91 Let the host own transport. 92 Validate versioned actions at the authority. 93 Keep unsent text and files device-local. 94 Allow work to continue detached. 95 Reconnect incrementally.
- 96 zrig signals attention and the host delivers it. 97 zterm and zc own the fleet. 98 Authorize each client and action.
- **99** Separate transactional metadata from artifacts. 100 Start with SQLite. 101 Scope deduplication to authorized data. 102 Apply per-user storage budgets with narrower limits. 103 Default retention is 180 days for summaries, 30 for events and 7 for logs and snapshots, subject to pins and policy. 104 Retain expiry metadata.
- 105 Use host credential storage. 106 Redact before persistence and export. 107 Protect opt-in diagnostics. 108 Define distinct deletion policies for each data class.

### Configuration and automation · 109–128

- **109** Type, version and scope configuration. 110 Use TOML. 111 Show effective value, source, scope and restrictions. 112 Enforce mandatory policy. 113 Allow only trusted, allowlisted project settings. 114 Keep accessibility personal or invocation-specific.
- 115 Mark when settings take effect, from immediate through next call, task, session or restart. 116 Warn and retain safe values for invalid personal settings. 117 Fail closed on invalid mandatory policy. 118 Offer comprehensive search with progressive detail.
- **119** Treat headless use as a primary client. 120 Version JSON and JSONL. 121 Keep machine output on stdout and diagnostics on stderr. 122 Use the exit table below. 123 Resolve unattended decisions by policy or block. 124 Return a resumable pending ID.
- 125 Keep status bounded and inference-free. 126 Accept arguments, stdin and structured input files. 127 Support explicit noninteractive mode. 128 Bound graceful cancellation and persist recovery state.

### Interaction and compatibility · 129–148

- 129 Escape dismisses or backs out. 130 Stop requires explicit review. 131 Reversible pause is immediate. 132 Interactive Ctrl+C handles selection or current input first, then reviews exit for active work. Handle process signals independently. 133 Require focused destructive confirmation.
- 134 Expose keyboard actions through slash commands with arguments. 135 Preserve F1–F10 assignments. 136 Box temporary panels. 137 Restore position and focus. 138 Auto-copy terminal selections and use explicit mobile copy. 139 Explain disabled actions.
- **140** Version public CLI, slash, configuration, evidence, plugin, session and ID contracts. Keep layout and storage internals private. 141 Preserve canonical aliases. 142 Version schemas separately. 143 Ignore unknown optional fields. 144 Reject unsupported required features.
- 145 Validate migrations and preserve recovery. 146 Namespace provider fields. 147 Gate previews. 148 Preserve Dark Mist and semantic overrides.

### Release evidence · 149–160

- 149 Gate releases on end-to-end exercises. 150 Declare a tested capability matrix. 151 Use about 20 fixed real assignments. 152 Measure acceptance, cost, median turns and resources. 153 Stress concurrency. 154 Inject failures. 155 Test enforcement through audit end to end.
- 156 Test assistive technology. 157 Record results per platform. 158 Compare behavior and visual fidelity. 159 Maintain executable prototype contract tests. 160 Label unfinished capabilities explicitly.

## Machine behavior

Report execution, activity, attention, outcome, verification and protection separately. A paused task may already have a failed check. A finished task may still lack evidence for acceptance. Never infer authorization from visible controls.

| Exit | Meaning |
|---|---|
| 0 | Accepted |
| 1 | Execution or verification failed |
| 2 | Invalid invocation |
| 3 | Blocked or awaiting intervention |
| 4 | Stopped |
| 5 | Partial result |
| 6 | Completed without verified acceptance |

A proposed production action carries an action ID, schema version, authenticated client identity, session and task IDs, expected revision, operation, arguments and idempotency key. Approval also references the pending request and exact proposed effect. Repeated delivery returns the recorded decision. A stale revision requires a fresh review. Never replay an uncertain side effect just because the reply was lost.

The following commands run from the unpacked workshop. Scenario 28 deliberately returns 6.

```sh
node out/zrig.cjs commands --json
node out/zrig.cjs run --scenario 1 --jsonl
node out/zrig.cjs run --scenario 28 --json
```

## Release exercises

These are production acceptance exercises. The real-task cost benchmark is a separate corpus.

| # | Exercise | Required observation |
|---|---|---|
| 1 | Install, authenticate, run a task | First accepted result links to evidence |
| 2 | Repeat headless | Same policy and result semantics, no interactive prompt |
| 3 | Change provider mid-task | Compatible context rebuilt, loss disclosed |
| 4 | Delegate exploration, implementation and review | Scope and spend attributable exactly once |
| 5 | Exhaust a hard budget | No unreserved dispatch |
| 6 | Race two workers for the last funds | Only an affordable allocation wins |
| 7 | Deny an edit | Reason recorded, no dispatch or mutation |
| 8 | Lose a required sandbox | Work blocks before the next protected action |
| 9 | Approve on phone and terminal concurrently | One authoritative decision and one effect |
| 10 | Change the operation after approval | Old grant cannot authorize the change |
| 11 | Detach and reconnect | Execution continues and ordered events converge |
| 12 | Interrupt an external write | Uncertain effect visible on recovery |
| 13 | Resume that task | Reconciliation precedes any retry, no duplicate |
| 14 | Pass tests and fail a required review | Both opinions visible, acceptance withheld |
| 15 | Edit after verification | Prior result marked stale |
| 16 | Query status, usage and evidence | Zero additional model calls |
| 17 | Enable automatic isolation | Next task receives only permitted carryover |
| 18 | Operate without function keys | Slash workflow reaches the same authorized actions |
| 19 | Run the fixed real-task corpus | Reproducible acceptance, cost and turn comparison |
| 20 | Run dozens of agents | Bounded queues and storage, no leaked authority or duplicate charges |

## Efficiency gate

Compute **cost per accepted task** as total attributable spend across all attempts, failures, retries, subagents and verification divided by distinct accepted tasks. Report null when none pass. Mark missing prices or usage as incomplete. Report capacity and estimated equivalent charges separately. Preserve task inputs, checks, versions, routing, token categories, turns and wall time for each run.

Baseline first. Then change one variable at a time. Compare cache writes per turn with newly appended tokens after warmup. Digest test logs in ordinary code into failures, counts and the full-log path. Preserve grep output and ordinary file reads. Parallelize independent operations. Run dependent edits and tests in sequence within one step. Require lower median turns with pass rate maintained. The bundled repair replay exercises instrumentation and does not measure live model economics.
