# v30 design to implementation matrix

Rig-lead maintains this alongside the [verification matrix](../../verification-matrix.md). Owners are proposed workstreams. Bold IDs are the 20 highest-cost changes. Replace Pending with the mapped RIG requirement, implementation status and reviewable evidence. Give deferred items an issue and a reason. A prototype check alone cannot close a production requirement.

| ID | Approved decision | Owner | Requirement | Status | PR / test evidence |
|---|---|---|---|---|---|
| **1** | Run one independent engine with multiple clients. | Host | Pending | Open | — |
| 2 | Expose structured state. | Host | Pending | Open | — |
| **3** | Persist meaningful events and derive views from them. Keep token animation frames transient. | Host | Pending | Open | — |
| 4 | Reconnect by snapshot and ordered deltas. | Host | Pending | Open | — |
| 5 | Support unattended execution as an ordinary path. | Host | Pending | Open | — |
| **6** | Give each action one typed definition used by all clients. | Session | Pending | Open | — |
| 7 | Inspection costs zero inference. Explicitly identify actions that invoke models. | Session | Pending | Open | — |
| 8 | Isolate renderer failures. | Session | Pending | Open | — |
| 9 | Call the worker an agent. | Session | Pending | Open | — |
| 10 | Use zrig for the harness. | Session | Pending | Open | — |
| **11** | Allow many tasks per session. | Session | Pending | Open | — |
| 12 | Support explicit or configured automatic boundaries. | Session | Pending | Open | — |
| 13 | Preserve attempts. | Session | Pending | Open | — |
| **14** | Use stable opaque identifiers, preferably ULIDs where practical. | Session | Pending | Open | — |
| 15 | Renaming changes the label only. | Session | Pending | Open | — |
| 16 | Preserve branch ancestry. | Session | Pending | Open | — |
| 17 | Bind session ownership to logical identity. | Session | Pending | Open | — |
| 18 | Bound traditional subagents within a task. | Session | Pending | Open | — |
| 19 | Number tasks per session. | Session | Pending | Open | — |
| 20 | Show short references with full IDs available. | Session | Pending | Open | — |
| **21** | The harness owns context construction. | Session | Pending | Open | — |
| 22 | Maintain a separately traceable transcript. | Session | Pending | Open | — |
| 23 | Derive compacted views without rewriting history. | Session | Pending | Open | — |
| 24 | Apply model-aware thresholds. | Session | Pending | Open | — |
| 25 | Make automatic task isolation configurable. | Session | Pending | Open | — |
| 26 | Freeze the tool and system prefix and append history. | Session | Pending | Open | — |
| 27 | Put changing data last. | Session | Pending | Open | — |
| **28** | Use a common provider contract with native extensions. | Providers | Pending | Open | — |
| 29 | Rebuild compatible context on model changes. | Providers | Pending | Open | — |
| 30 | Version model capabilities and discovery. | Providers | Pending | Open | — |
| 31 | Preserve permitted opaque provider state and surface incompatibilities. | Providers | Pending | Open | — |
| 32 | Route local models through the same controls. | Providers | Pending | Open | — |
| 33 | Make advisors explicit and budgeted. JEV stays deferred. | Providers | Pending | Open | — |
| 34 | Expose structured context inspection. | Providers | Pending | Open | — |
| 35 | Treat unknown limits conservatively. | Providers | Pending | Open | — |
| **36** | Enforce policy independently of the model and UI through the host and zcage. | Host | Pending | Open | — |
| 37 | Display observed protection. | Host | Pending | Open | — |
| 38 | Block if required protection disappears. | Host | Pending | Open | — |
| 39 | Require explicit fallback when protection is optional. | Host | Pending | Open | — |
| 40 | Grants can only narrow available authority. | Host | Pending | Open | — |
| 41 | Recheck after relevant changes. | Host | Pending | Open | — |
| 42 | Fail closed on unknown authority. | Host | Pending | Open | — |
| **43** | Bind approval to the exact operation, target, scope and relevant state. | Host | Pending | Open | — |
| 44 | Match only explicit grants. | Host | Pending | Open | — |
| 45 | Expire temporary grants on restart. | Host | Pending | Open | — |
| 46 | Invalidate on expiry or policy change. | Host | Pending | Open | — |
| 47 | Changed operations require fresh decisions. | Host | Pending | Open | — |
| 48 | Resolve competing device responses once at the authority. | Host | Pending | Open | — |
| 49 | Log denials and reasons. | Host | Pending | Open | — |
| 50 | Require authorization for every expansion. | Host | Pending | Open | — |
| **51** | Record usage per call, including model, turn and attempt. | Providers | Pending | Open | — |
| 52 | Separate fresh input, cache reads, cache writes, output and other billed units without overlap. | Providers | Pending | Open | — |
| 53 | Unknown usage stays unknown. | Providers | Pending | Open | — |
| **54** | Reserve before dispatch and settle actuals. Promise a hard cap only for bounded calls. | Host | Pending | Open | — |
| 55 | Allocate atomically across concurrent work. | Host | Pending | Open | — |
| 56 | Count descendants once. | Host | Pending | Open | — |
| 57 | Charge every retry. | Host | Pending | Open | — |
| 58 | Retain the applicable price version. | Providers | Pending | Open | — |
| 59 | Separate subscription capacity and equivalent cost from cash charges. | Providers | Pending | Open | — |
| 60 | Bound unknown costs or require an explicit exception. | Providers | Pending | Open | — |
| 61 | Track money, tokens, elapsed time and capacity independently. | Providers | Pending | Open | — |
| **62** | Version a shared evidence format across the suite. | Host | Pending | Open | — |
| 63 | Protect records outside agent control. | Host | Pending | Open | — |
| 64 | Preserve parent references. | Host | Pending | Open | — |
| 65 | Capture at execution boundaries. | Host | Pending | Open | — |
| 66 | Expose coverage gaps. | Host | Pending | Open | — |
| 67 | Keep queries deterministic. | Host | Pending | Open | — |
| **68** | Require explicit acceptance criteria and evidence for success. | Review | Pending | Open | — |
| 69 | Completion without criteria is unverified. | Review | Pending | Open | — |
| 70 | Require independent checks according to risk. | Review | Pending | Open | — |
| 71 | Invalidate verification after relevant changes. | Review | Pending | Open | — |
| 72 | Preserve disagreement and apply the governing policy. | Review | Pending | Open | — |
| 73 | Represent partial results explicitly. | Review | Pending | Open | — |
| 74 | Attribute human acceptance separately. | Review | Pending | Open | — |
| 75 | Block operations when mandatory capture is unavailable. | Review | Pending | Open | — |
| **76** | Reconcile unknown effects before retry. | Reliability | Pending | Open | — |
| 77 | Persist intent before dispatch and outcome afterward. | Reliability | Pending | Open | — |
| 78 | Represent uncertainty explicitly. | Reliability | Pending | Open | — |
| 79 | Retry as a new attempt of the same task. | Reliability | Pending | Open | — |
| 80 | Preserve unrelated workspace changes. | Reliability | Pending | Open | — |
| 81 | Handle external compensation explicitly. | Reliability | Pending | Open | — |
| 82 | Bound recovery and escalate unresolved effects. | Reliability | Pending | Open | — |
| **83** | Give plugins capabilities. | Host | Pending | Open | — |
| 84 | Require declarations and least authority. | Host | Pending | Open | — |
| 85 | Use structured UI with text fallback. | Host | Pending | Open | — |
| 86 | Namespace commands and aliases. | Host | Pending | Open | — |
| 87 | Show unknown plugin costs honestly. | Host | Pending | Open | — |
| 88 | Keep MCP discovery scoped, stable and deferred. | Host | Pending | Open | — |
| 89 | Negotiate versions. | Host | Pending | Open | — |
| **90** | Version the session protocol. | Session + mobile | Pending | Open | — |
| 91 | Let the host own transport. | Session + mobile | Pending | Open | — |
| 92 | Validate versioned actions at the authority. | Session + mobile | Pending | Open | — |
| 93 | Keep unsent text and files device-local. | Session + mobile | Pending | Open | — |
| 94 | Allow work to continue detached. | Session + mobile | Pending | Open | — |
| 95 | Reconnect incrementally. | Session + mobile | Pending | Open | — |
| 96 | zrig signals attention and the host delivers it. | Session + mobile | Pending | Open | — |
| 97 | zterm and zc own the fleet. | Session + mobile | Pending | Open | — |
| 98 | Authorize each client and action. | Session + mobile | Pending | Open | — |
| **99** | Separate transactional metadata from artifacts. | Host | Pending | Open | — |
| 100 | Start with SQLite. | Host | Pending | Open | — |
| 101 | Scope deduplication to authorized data. | Host | Pending | Open | — |
| 102 | Apply per-user storage budgets with narrower limits. | Host | Pending | Open | — |
| 103 | Default retention is 180 days for summaries, 30 for events and 7 for logs and snapshots, subject to pins and policy. | Host | Pending | Open | — |
| 104 | Retain expiry metadata. | Host | Pending | Open | — |
| 105 | Use host credential storage. | Host | Pending | Open | — |
| 106 | Redact before persistence and export. | Host | Pending | Open | — |
| 107 | Protect opt-in diagnostics. | Host | Pending | Open | — |
| 108 | Define distinct deletion policies for each data class. | Host | Pending | Open | — |
| **109** | Type, version and scope configuration. | Session | Pending | Open | — |
| 110 | Use TOML. | Session | Pending | Open | — |
| 111 | Show effective value, source, scope and restrictions. | Session | Pending | Open | — |
| 112 | Enforce mandatory policy. | Session | Pending | Open | — |
| 113 | Allow only trusted, allowlisted project settings. | Session | Pending | Open | — |
| 114 | Keep accessibility personal or invocation-specific. | Session | Pending | Open | — |
| 115 | Mark when settings take effect, from immediate through next call, task, session or restart. | Session | Pending | Open | — |
| 116 | Warn and retain safe values for invalid personal settings. | Session | Pending | Open | — |
| 117 | Fail closed on invalid mandatory policy. | Session | Pending | Open | — |
| 118 | Offer comprehensive search with progressive detail. | Session | Pending | Open | — |
| **119** | Treat headless use as a primary client. | CLI | Pending | Open | — |
| 120 | Version JSON and JSONL. | CLI | Pending | Open | — |
| 121 | Keep machine output on stdout and diagnostics on stderr. | CLI | Pending | Open | — |
| 122 | Use the exit table below. | CLI | Pending | Open | — |
| 123 | Resolve unattended decisions by policy or block. | CLI | Pending | Open | — |
| 124 | Return a resumable pending ID. | CLI | Pending | Open | — |
| 125 | Keep status bounded and inference-free. | CLI | Pending | Open | — |
| 126 | Accept arguments, stdin and structured input files. | CLI | Pending | Open | — |
| 127 | Support explicit noninteractive mode. | CLI | Pending | Open | — |
| 128 | Bound graceful cancellation and persist recovery state. | CLI | Pending | Open | — |
| 129 | Escape dismisses or backs out. | Terminal + mobile | Pending | Open | — |
| 130 | Stop requires explicit review. | Terminal + mobile | Pending | Open | — |
| 131 | Reversible pause is immediate. | Terminal + mobile | Pending | Open | — |
| 132 | Interactive Ctrl+C handles selection or current input first, then reviews exit for active work. Handle process signals independently. | Terminal + mobile | RIG-CMD-003 (conflict) | Open | — |
| 133 | Require focused destructive confirmation. | Terminal + mobile | Pending | Open | — |
| 134 | Expose keyboard actions through slash commands with arguments. | Terminal + mobile | Pending | Open | — |
| 135 | Preserve F1–F10 assignments. | Terminal + mobile | Pending | Open | — |
| 136 | Box temporary panels. | Terminal + mobile | Pending | Open | — |
| 137 | Restore position and focus. | Terminal + mobile | Pending | Open | — |
| 138 | Auto-copy terminal selections and use explicit mobile copy. | Terminal + mobile | Pending | Open | — |
| 139 | Explain disabled actions. | Terminal + mobile | Pending | Open | — |
| **140** | Version public CLI, slash, configuration, evidence, plugin, session and ID contracts. Keep layout and storage internals private. | Rig lead | Pending | Open | — |
| 141 | Preserve canonical aliases. | Rig lead | Pending | Open | — |
| 142 | Version schemas separately. | Rig lead | Pending | Open | — |
| 143 | Ignore unknown optional fields. | Rig lead | Pending | Open | — |
| 144 | Reject unsupported required features. | Rig lead | Pending | Open | — |
| 145 | Validate migrations and preserve recovery. | Rig lead | Pending | Open | — |
| 146 | Namespace provider fields. | Rig lead | Pending | Open | — |
| 147 | Gate previews. | Rig lead | Pending | Open | — |
| 148 | Preserve Dark Mist and semantic overrides. | Rig lead | Pending | Open | — |
| 149 | Gate releases on end-to-end exercises. | Reliability + review | Pending | Open | — |
| 150 | Declare a tested capability matrix. | Reliability + review | Pending | Open | — |
| 151 | Use about 20 fixed real assignments. | Reliability + review | Pending | Open | — |
| 152 | Measure acceptance, cost, median turns and resources. | Reliability + review | Pending | Open | — |
| 153 | Stress concurrency. | Reliability + review | Pending | Open | — |
| 154 | Inject failures. | Reliability + review | Pending | Open | — |
| 155 | Test enforcement through audit end to end. | Reliability + review | Pending | Open | — |
| 156 | Test assistive technology. | Reliability + review | Pending | Open | — |
| 157 | Record results per platform. | Reliability + review | Pending | Open | — |
| 158 | Compare behavior and visual fidelity. | Reliability + review | Pending | Open | — |
| 159 | Maintain executable prototype contract tests. | Reliability + review | Pending | Open | — |
| 160 | Label unfinished capabilities explicitly. | Reliability + review | Pending | Open | — |
