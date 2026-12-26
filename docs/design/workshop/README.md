# zrig workshop

**v30 engineering reference** · [Kickoff](KICKOFF.md) · [Approved decisions](HANDOFF.md) · [Implementation matrix](MATRIX.md) · [Command catalog](commands.json)

Run `node out/zrig.cjs` here or open a local copy of `out/zrig.html`. Rebuild both with `node build.cjs`. Use only fictional data. These are simulation fixtures for design review and testing. Shipping behavior is tracked separately in the matrix.


This is the shared local prototype for the zrig design workshops. The browser and terminal use the same state machine, sample data, keyboard handling and 76 × 24 cell renderer. Both run offline. Prompts drive a simulation. The terminal can read an optional project configuration after trust. Providers, other files in the sample repository, sandbox actions and phone responses are simulated.

## v30 · Consistency and completeness

Read HANDOFF.md for the approved product contract, release gates and remaining work. This build is a simulation. The earlier sections are workshop history.

- Run `node out/zrig.cjs commands --json` to regenerate commands.json. Use `node out/zrig.cjs run --scenario 28 --jsonl` for a completion without verified acceptance. Expect exit 6.
- Esc backs out. Use `/stop` to review consequences and select Stop explicitly. Use `/review` to reopen a pending decision, `/runheld` to run a held queue, `/cancelcompact` to cancel pending compaction and `/undotask` to return from an empty boundary.
- Rebuild with `node build.cjs`. Run `node test.cjs`, `node contract-test.cjs` and `python3 tty-test.py` (Unix PTY). The two browser harnesses `node mobile-test.cjs` and `node drop-test.cjs` require @napi-rs/canvas. They use simulated DOM and canvas environments.

## v29 · Mobile conversation

Open the HTML and choose Phone, Tablet or Side by side from Presentation. Auto follows the viewport. On mobile the zrig menu at top left contains presentation choices, simulation events and notification previews. The title and the three dots open session details. First run still asks about repository trust and provider setup.

The conversation is the landing screen. The composer stays open while reading and running, with no bottom navigation. Tap + for project references, local files, photos or the camera. Tap / for the command registry. Queue is the ordinary running action and Steer is explicit. Keyboard users can use Ctrl+G, Ctrl+Enter or Ctrl+K and a number. On touch keyboards Return adds a line. The cost, sandbox and Evidence controls in the header open the corresponding session panels.

### Try an approval from the phone

1. Complete the sample setup. Choose Side by side and start a CSV export task from the terminal.
2. Type an unsent instruction on the phone. Choose Approval request in Simulate if a request has not already appeared.
3. Tap Review, inspect the edit and choose Allow once. Observe the decision in the terminal. Closing the panel leaves the request pending.
4. Simulate another request. On the phone, open zrig and choose Disconnect phone. Resolve the request from the terminal, then reconnect. The original request cannot be submitted again. A draft remains local until explicitly sent.
5. Try Reviewer disagreement in the execution scenarios and inspect Verification and Evidence. Check the task allocation under Budgets.

### Prototype boundaries

The browser renders two views of one in-memory session. The phone has its own unsent text and attachment selections. The active task and most panel selections are shared. Disconnect freezes the mobile view locally. The workshop exercises stale-request rejection and redacted notifications in the same process. Real network transport, durable idempotent delivery, lock-screen authentication, push delivery and cross-device synchronization belong to host integration. No real approvals or inference are issued. Some secondary panels use the existing text actions and shortcut controls. System dictation, camera selection and haptics depend on browser and device support.

Run `node mobile-test.cjs` after building for simulated mobile actions and scenario coverage. This harness uses the bundled scripts and a mock browser surface with a canvas renderer. Verify actual layout, touch targets, software keyboard resizing, screen readers and hardware behavior on devices separately.

## v28 · Mist and accessible presentation

Open **Appearance** in the browser or press **Ctrl+K** followed by **Q** in either build. This works before trust, while composing and over a pending approval. Up and Down select a setting. Left and Right preview it. Enter saves the current row as a personal preference and Esc discards the preview. Home, End and Page Up or Down move through the list. Select Reset appearance, choose Reset and press Enter to clear only the personal appearance section. CLI overrides remain locked. Project files cannot change these preferences.

- **Theme** is independent of Pulse and Minimal. Auto uses browser appearance changes or a recognized terminal COLORFGBG hint at launch, defaulting to Dark. Light uses Mist. Pulse shows a dawn landscape and one shooting star after a second. Minimal has no landscape. Auto motion follows the browser's reduced motion hint. Reduced and Off keep the scene static. The existing Animation switch can disable motion globally.
- **Contrast** strengthens text and inverts selection. The automated test checks rendered foreground and background values for text cells in the truecolor palette at 4.5 to 1 for Standard and 7 to 1 for High. These checks exclude artwork, host font rendering and terminal palette remapping.
- **Keyboard** keeps F1 through F10 and their Ctrl+K number equivalents. Ctrl+K followed by a period or comma can be assigned to Appearance or a function key. The picker rejects duplicate assignments. Use Ctrl+G to steer where Ctrl+Enter is unavailable.
- **Linear view** presents the active screen as text. Browser status announcements are separate from the stream. Terminal updates append changed lines, with native wrapping below 76 columns or 24 rows. In an edit approval, 1 selects Allow once and 2 selects Deny. Space reveals the session option on 3. Enter confirms a selection. No answer is preselected. Inspect the current state with /status and repeat the last notice with /repeat.
- **Terminal** honors nonempty NO_COLOR in Auto. Use --color for an explicit override. Color depth, terminal background and bell behavior depend on the host. The browser provides a truecolor or monochrome preview. The terminal has additional 256 and 16 color encodings. ASCII substitutes simple visual characters and preserves the underlying draft. Use a UTF-8 terminal for multilingual prompts.
- **Shortcuts** include /appearance, /accessibility, /theme light, /contrast high, /motion reduced, /glyphs unicode and /linear on. F8 retains its alphabetical list. /doctor summarizes the current display. These controls run locally and leave the active task and its execution budget alone.

```sh
node out/zrig.cjs --theme light --high-contrast
node out/zrig.cjs --theme dark --minimal --no-motion
node out/zrig.cjs --color 256 --background terminal --glyphs unicode
node out/zrig.cjs --linear
node out/zrig.cjs --plain
```

The app uses the existing simulation. A real screen reader, host font coverage, operating system zoom, bidirectional text and arbitrary terminal palettes still need hands-on validation. Linear view uses the current panel's content and existing pagination. It does not provide an unbounded transcript. Use F3 for history and F9 for recorded evidence. The display controls are personal and can be saved before a provider is configured.

Run `node build.cjs`, `node test.cjs`, `node drop-test.cjs` and `python3 tty-test.py` from this directory. The canvas tests and optional `node assets/sunrise.cjs` artwork rebuild require `@napi-rs/canvas`. The two outputs already include the generated assets.

## v27 · Standalone lifecycle and efficiency

From a connected sample session press **F10 → L**, or use `/lifecycle`. The existing F10 Overview has a Lifecycle row. No new permanent function key. zterm hosting, fleet coordination and multi-client controls are deferred.

Try **Ctrl+K J → Interrupted operation**. Press L, select Restart execution, review the outstanding PR and confirm Restart from snapshot. The restored controller is paused. P resumes it. Space reconciles the existing PR. Inspect F9 Activity for the restart and reconciliation. No remote action occurs.

| Intent | Controls |
|---|---|
| Inspect saved state | `/lifecycle` |
| Save the latest eligible task locally | Lifecycle → Save recovery point |
| Reconstruct the current execution | `/restarttask` → Restart from snapshot |
| Reopen saved execution in a new invocation | `/recover` or `node out/zrig.cjs --recover` |
| Pause, resume or stop | `/pause`, `/resume`, `/stop` with review |
| Leave a running task | `/exit` → Save and exit, Stop and exit, or Cancel |
| Inspect estimates | F6 → M or `/calls` |
| Compare the four workflow variants | `/efficiency` |
| Headless workshop execution | `node out/zrig.cjs run --scenario 1 --json` |

Headless scenarios use numbers 1 through 27 from the execution picker. They run the same scripted controller to completion or a stopping boundary. Exit codes are 0 accepted, 1 verification or execution failure, 2 usage error, 3 blocked, 4 stopped 5 partial and 6 completed without verified acceptance. No shell, repository tool or provider is invoked. `--continue` retains the existing conversation flow. Use `--recover` to inspect recoverable execution state specifically.

**Use fictional data only.** The workshop saves one latest execution snapshot per simulated identity and workspace when eligible. The Node adapter also scopes this slot by working directory. An ordinary scripted task updates it at meaningful boundaries when local history is enabled. Scenarios opt in through Save or Restart. A later task can replace the slot. Ctrl+C exits without presenting an exit review. Recovery uses the last written boundary. Browser storage and private local JSON are not encrypted by this prototype. The snapshot can include submitted prompts, queued text, task context, operations and evidence. Drafts retain their own existing preferences. The secret heuristic is not comprehensive. Attachments and temporary grants are not restored. Tasks dependent on missing attachment content require fresh submission.

Version 2 snapshots restore the execution ledger, reservations, checks, task and conversation. One older fixture format is accepted. Unknown future formats fail closed. Running work resumes only after operator review, and interrupted effects are reconciled through fixtures. No model request occurs on inspection or restoration. This is a single-process design exercise. Production durability, migration guarantees, live provider billing, external reconciliation and durable access control remain future work. See bench/README.md for the measurement protocol.

## v26 · F10 Execution

Use the shared prototype with a sample identity. In a new browser, complete the simulated trust and provider screens first. **F10** or **Ctrl+K 0** opens Execution. **Ctrl+K J** lists 27 execution scenarios. In a browser, the same scenarios appear under Simulate. Each opens a new sample session at a decision or activity boundary. Switching panels leaves automatic playback running. Closing the app ends the simulation.

**Try Reviewer disagreement.** Open Verification with V. The implementation passed its test suite and failed independent review. Step with Space to repair the implementation, invalidate checks, run the suite again, obtain review and evaluate acceptance. Press F9 for evidence. Compare the initial finding with the final outcome.

**Try Budget exhausted.** Press I, move to Approve once and press Enter. The preview shows a proposed increase of $1.50. Select Apply new ceiling to authorise it, then A to continue. Try Decline instead to preserve partial work. A request awaiting a decision consumes no simulated tokens. In Repeated failed tests, close F10 and use Tab to review the amber request in the transcript.

| Control | Action |
|---|---|
| ← → / ↑ ↓ | Switch section / select row |
| Enter / Esc | Inspect or apply the selected action / return |
| Space / A | Advance one scenario step / toggle accelerated playback |
| P / X | Pause or resume / review stopping |
| B / V / I | Budgets / Verification / Intervention |
| T / J / ? | Activity / scenario picker / shortcuts |
| F4–F7 | Scenario-specific views of delegated checks, events, expenditure and routing |
| F9 / F10 | Recorded evidence / execution controller |

The compact 76-column strip abbreviates labels. F1 retains full names. F8 remains global and alphabetical. Execution commands are `/execution`, `/autonomy [profile]`, `/budget [amount]`, `/pause`, `/resume`, `/watchdog`, `/interventions`, `/escalate`, `/handoff`, `/verification` and `/retry`. The existing model-specific commands are now `/routingbudget` and `/modelescalate`. Use `/verify` to inspect recorded verification. Export a handoff or effective policy from its preview. Exports stay local.

```sh
node out/zrig.cjs --profile autonomous --budget 5usd --deadline 2h
node build.cjs
node test.cjs
node drop-test.cjs
python3 tty-test.py
```

The CLI accepts a positive USD amount with up to two decimal places and deadlines in whole minutes or hours. CLI ceilings are locked. Execution settings use the existing preference system. A repository cannot allocate funds. An unset ceiling is a configuration state. Never use this prototype to regulate actual spending.

### What the prototype exercises

Ordinary scripted jobs reserve their known simulated turn cost, support operator pause and record outcomes in F9. The 27 scenarios add deterministic steps, provider and recovery fixtures, approval decisions, estimated token and cost records, a separate reserve for verification and a task deadline. Each fixture has its own in-memory owner pool so one experiment cannot consume another's allocation. Costs are illustrative API-equivalent amounts. No subscription balance, invoice, sandbox, provider, real test suite, repository or external approval service is involved. The scenario picker starts in manual playback. A changes playback speed, P changes execution state.

The in-process allocation owner also has a separate 100-agent contention test. It exercises repeated reservations, overspend rejection, settlement during disconnection, replayed settlement and reuse of unused allocations. It is single-process and serial. It does not establish distributed correctness. See EXECUTION.md for the approved design and remaining production work.

## v25 · F9 Evidence

Press **F9** or **Ctrl+K 9** in a connected workshop session. New tasks collect evidence as they run. Older sample transcripts without records show an empty state. **Ctrl+K V** opens the same 15 scenarios as the browser's Simulate picker. Selecting one creates a separate sample session.

Try **Reviewer disagreement** to see a completed assignment with failed verification. In **External effects**, press ← to open Recovery, select Before first edit and press Enter. Move to the confirmation row and press Enter again. The simulated CSV edit disappears. The push and PR remain, verification goes stale and a new recovery point preserves the prior state. **Overlapping edits** blocks this action.

| Control | Result |
|---|---|
| ← → / ↑ ↓ | Change section / select row |
| Enter / Esc | Inspect a row or expand detail / go back |
| / / t | Filter visible rows / choose a task in this session |
| c / p | Copy a reference / toggle the session pin |
| e / ? | Choose an export / show shortcuts |
| F6 / F8 | Session usage / global commands |

Commands include `/evidence [task]`, `/audit`, `/artifacts`, `/verify`, `/checkpoint [name]`, `/checkpoints` and `/restore`. **F9 → e → full JSON → Enter → e** saves a snapshot. The browser downloads it and the terminal writes to its workshop state directory. Inspect exports before sharing. Use fictional prompts and paths only.

### Deterministic retrieval

The shared reader lives in `src/ledger.js`. Use a full JSON snapshot as input to the Node build. These commands run locally with no model call. The detail view returns up to ten matching events after an exclusive numeric cursor. Filters use exact type and actor names. Use '*' for any type.

```sh
node out/zrig.cjs evidence status < full.json
node out/zrig.cjs evidence summary < full.json
node out/zrig.cjs evidence detail 0 Delegation Tester < full.json
node out/zrig.cjs evidence validate < full.json
```

The validator checks contiguous event IDs, reference ordering and local artifact, delegation and snapshot references. It cannot detect arbitrary changes to content, authenticate a source or establish correctness. A filtered or incremental response is a view. Validate the original full snapshot.

### Scope

The interface uses simulated operations, costs, test outcomes, approvals, delegated actors and file snapshots. A pin lasts for the session. Closing the app loses the in-memory ledger. Export for a durable copy. Restoring changes the fixture's file list and verification state only. It never invokes Git, executes tests, edits a real workspace or reverses network operations. The reader does not contact zc, zterm or providers. F6 is the existing session view. F9's example budgets are illustrative. Missing task usage stays unknown.

## v24 · First run and account setup

Open zrig.html in a browser with scripting enabled. A clean browser starts at the trust decision. Use **First run** to repeat it or launch the terminal with `node out/zrig.cjs --first`. The ordinary terminal workshop opens its returning-user fixtures. The scenario picker is a development control for this shared prototype. There is no customer-facing demo mode or guided sample task.

**Use fictional data only.** Provider identities, sign-in, account storage, device verification, permissions, prices, caps and diagnostics are simulated. Never type or paste a real key. The sample-key screen accepts a generated placeholder only. Drafts and normal input history are separate local storage features. The QR code represents a reserved example.invalid address.

| Path | Keys and result |
|---|---|
| Fast path | Y trusts the sample repository. Enter selects the detected Google connection. Tab then Enter inserts an editable suggestion. |
| Trust | T trusts for the session. R opens restricted conversation. N exits. F1 explains the decision. Use `/trust` to revisit it. |
| Before connection | Filter by typing, move with arrows, or press Esc to draft. Tab returns to the picker. Slash opens essential commands. |
| Browser | `/login google` → Browser sign-in → Enter. Let the timer finish or press Enter to review the identity. X expires the attempt and D declines. |
| Remote | Choose Device authorisation. Q expands the sample QR. Esc returns to the code or cancels the waiting screen. |
| API | `/login openai` → Sample API key. Generate the masked sample, review a spending ceiling, change task or session scope with arrows, and press Y to accept. |
| Local | Choose Local models or launch with `--offline`. The Apple fixture is limited to chat. Qwen uses the on-device profile. |
| Private | Choose Other providers, then T to simulate a connection test and Enter to review the destination. |
| Manage | `/accounts` or F7 → + → A. Inspect a masked identity, switch, reconnect or disconnect. `/logout` reviews local disconnection. |
| Help | F1 → G or `/welcome`. `/privacy` reviews local data settings. `/doctor` → X previews the redacted report, then X writes it. |

Try the **First run and accounts** section of the browser's simulation menu for missing storage, multiple accounts, expired access, a shared reconnect, a private server or a broken sandbox. Each replaces the current workshop session. Setup stores a sample default identity and trust choice for the workshop. Scenario-specific connections are temporary. Trust is a UI simulation, not a security boundary. The terminal still asks before loading a real checkout's optional project settings.

Terminal examples include `node out/zrig.cjs doctor --json`, `auth status`, `models list`, `providers list`, `auth login`, `auth logout` and `providers add`. Status commands report fixture information. Noninteractive setup returns an error instead of waiting. The prototype does not install system components, access real credential stores, launch OAuth, discover live accounts, coordinate multiple hosts or enforce provider-side billing. Account identities and custom endpoint fields are predefined examples.


## v23 · Model routing and local inference

Both builds use the same offline simulation. No models, endpoints, permissions or accounts on your machines are changed. All latency, capabilities, licence text, quotas, hardware, benchmark and price data are examples. The app uses local storage for workshop settings, simulated installs, benchmark state and named assignments. Exports write real files locally. Keep prompts and data fictional.

### Start here

1. F7 still opens the primary model list. Use ↓ to reach local models. With an empty filter, ! opens routing, + providers, = local inference and * a one-prompt override. On terminals that intercept F7 use Ctrl+K then 7.
2. Open `/profile balanced`. Inspect the proposed assignments, use ← → for scope and Enter to apply. The initial profile is Single model. Profile assignments are candidates. The decision panel shows which candidates are actually eligible.
3. Open `/providers`, choose Atlas and press A then Y to allow the simulated destination. Return to `/routing test`. Try O for an outage, R for a different role, or ← → to vary input size. Enter opens the decision and Enter again shows the selected row's requirements.
4. Try the browser simulation menu for a 60-client queue, a private repository, a subscription limit or a failed route. Scenarios start new sample sessions. Demo-only preauthorisations stay with that session.
5. Run `/advise How should we test CSV quoting?`. Esc backgrounds the consultation. F4 A shows consultations. F opens a follow-up. `/evaluate` requests an independent check. The CSV answers are scripted.
6. F6 R opens simulated routing usage. ← → groups by model, role, location, task or provider. H shows decisions in the current session. J and C export JSON and CSV metadata. Session totals elsewhere are independent demo fixtures.

### Other controls

| Command | Workshop behaviour |
|---|---|
| `/routing` | Select a role. Enter edits its Custom assignment. F adds a fallback and B shows role limits. Preview before applying. |
| `/profile` | Seven profiles. N saves a named assignment, I recalls one and X exports it without destination approvals. |
| `/local install` | Enter inspects the sample Coder model. I starts simulated installation. Space pauses, X cancels, D reviews removal. |
| `/benchmark` | Enter inspects a fixture. B runs and R shows illustrative workload results. |
| `/local status` | ← → adjusts the simulated number of clients. O changes Atlas availability. |
| `/providers` | Inspect an endpoint, test it or toggle availability. P applies the private restriction for this conversation. D reviews simulated external data classes. |
| `/routingbudget` | ← → adjusts metered spend, total tokens or consultation count. Enter toggles automatic advice, evaluation and escalation. API routing requires approval and an active cap. |
| `/modelescalate` | Review a stronger candidate and press Y to apply to subsequent steps in this task. |
| `/settings routing` | Review automation defaults, capacity, performance and reserve preferences. |

### Prototype boundaries

The policy simulator compares configured destinations, simplified data labels, context, suitability, authorisation, capacity and budget. It does not enforce real data protection. Profiles are settings, while custom assignments, approvals and demos have simplified scope and persistence. The role catalogue illustrates future assignments. The active demo uses the primary, explorer, test, review, advisor and evaluator paths. The fixed test and review timeline is illustrative even if a simulated worker route pauses.

The catalogue and machines are fixtures. Real inference, service discovery, arbitrary endpoint setup, external model search, weight imports, provider billing, background resource scheduling and benchmark execution are outside this offline build. There is no cross-machine accounting or historical cost comparison. Metadata exports describe the current run only. There is no standalone inference daemon.

## v22 · Context, compaction and task isolation

The eight-cell meter stays next to the percentage on the composer in Pulse and Minimal. Click the meter or press F6 then Enter. Use H for compaction history in the F6 overview. The detailed view sorts categories by estimated size. Enter drills down twice to individual sources. Esc goes back one level.

In the browser's simulation menu, try **Large context · 164k**, **Automatic fresh task** and **Failed compaction**. These are independent fixture sessions, excluded from the resume checkpoint.

| Action | Try it |
|---|---|
| Inspect context | `/context` then Enter twice. P toggles a task pin. G pins across tasks. D removes an optional source. U undoes the last removal. |
| Add a note | `/pin Keep the CLI stable` then `/unpin` to inspect or release it. |
| Inspect costs | F6 → Enter → L cleans redundant results. X previews a simulated request. B shows the separate worker budget. F4 → Enter → B also opens worker context. |
| Compact | `/compact Keep the CSV tests` previews the effect. Enter starts and /cancelcompact cancels while pending. F simulates failure. Retry with Enter. |
| Review | `/context` → S opens the working summary. E adds a user amendment. R restores the prior context if it fits. F6 → H retains the original record. |
| Start over | `/clear` asks before resetting conversational input within a task. History stays accessible. |
| New work | `/task Review CSV tests` starts or queues a task. A bare `/task` opens a boundary. Ordinary Enter queues during a run. Ctrl+Enter steers. |
| Isolation | `/isolation` selects Continuous, Explicit (default) or Automatic. In Automatic, after the first task finishes, try “Investigate the startup crash”. Ordinary follow-ups stay in the task. |
| Task history | `/tasks` or F3 → Tab opens tasks for the current conversation. `/tasks CSV` filters. Enter inspects. R resumes when idle. P references a prompt, E renames, A archives and D deletes an inactive task after confirmation. U in the list returns to the prior task. |
| Fine tuning | Search Settings for context, target, cleanup or subagent budget. Automatic compaction, a 90% warning, a 30% target and the current model are defaults. |

This is an offline interaction prototype. It uses deterministic prompt patterns, fixture tool output, estimated sizes and scripted summaries. The request inspector is illustrative. There are no real provider calls, local inference, filesystem isolation or background worker processes. Worker budgets and routing choices illustrate controls. The fixed model-switch and pressure examples also retain their prepared outcomes.

With input history enabled, the latest eligible conversation in the demo checkout is checkpointed locally per demo agent. Use Continue or `node out/zrig.cjs --continue`. A checkpoint includes task text, history, pins and working summaries. It excludes live jobs, grants and queues. A conversation used with saving disabled stays excluded after saving is re-enabled. Browser storage and terminal state files are separate. Deleting a task does not erase separate recall records, snapshots or copied references. Use sample data only. The credential filter is heuristic.

## Skills, instructions and memory

Try “Review the CSV export tests” and open these panels while the agent runs. Esc returns to the draft. F8 also lists the commands alphabetically.

- `/skills` shows where each skill came from and when it applies. Enter inspects, Space explains the selection, U invokes and D changes availability. Try `/skill review-exports` or `/skill create`. Ctrl+X reviews edits before Y applies them.
- `/instructions` shows personal, project and directory guidance. Press ! to inspect the combined instructions. Review detected compatibility files before adopting them. Use `/init` to draft project guidance.
- `/remember Use the Linux runner for CSV tests` opens a scope chooser. The default is private to this agent in this repository. Repository scope includes other demo agents here. My default spans repositories and agents. Session entries disappear on exit.
- `/memory` lets you inspect and edit entries. Space explains relevance, ! opens the log and ~ opens settings. Try `/forget Linux` and confirm removal. Forgetting leaves prior transcripts alone.
- Memory defaults to Suggest. Automatic recognizes a small set of preference phrases and saves them privately. Off disables memory use. F6 then G shows estimated guidance costs separately from MCP. Budget pressure can exclude optional items. Required instructions stay visible with a warning.

Persistent entries are local Markdown records in browser localStorage or in zrig-knowledge-*.md under $XDG_STATE_HOME/zrig-workshop (default ~/.local/state/zrig-workshop). The browser and terminal have separate stores. Demo identities illustrate scope on a shared device and provide no access control. Use sample data only. Credential detection is a heuristic and drafts can be saved separately.

Discovery, matching, provider behavior and edits to project files are simulated. The demo leaves your checkout untouched. The browser adapter tests exercise a simulated DOM. The terminal suite includes a save, restart and forget sequence across three Node processes.

## Plugins and MCP servers

Open **F8 → Plugins & MCP** or enter `/plugins`. **Tab** cycles through All, Plugins, MCP servers and Needs attention. Type to filter by name or tool. **Enter** inspects the selection. **Space** explains its scope. **+** previews additions. **Esc** steps back. The full F8 catalogue remains alphabetical across panels. The shortcuts `/mcp` and **Ctrl+K then M** open the MCP view directly.

**Try a write.** Enter `/mcp issue`. Use **Space** to inspect the exact sample arguments. Choose with **←** or **→**, then confirm with **Enter**. Enter alone grants nothing. Escape leaves the request pending, and Tab reopens it from the composer. The request shows who is acting, the destination, the demo account and the outgoing fields. Inspect an acknowledged write with **D** or use `/decisions` to see the session journal. Try `/mcp interrupt` for a lost acknowledgement. The outcome stays unknown. Review it in GitHub → Activity and use **V** to clear the warning without changing the record.

**Try a large read.** Enter `/mcp docs`. The session gets a short summary. Open the full result with **Enter**, or browse it alongside the command logs in **F5**. **F6 → X** gives estimated token counts for the catalogue, tool definitions and results. Opening a management screen adds no definition cost. A first successful tool invocation adds a definition and later calls reuse it. The demo uses sample text and an approximate character-based estimator. No provider billing data is involved.

| Fixture | Try it |
| --- | --- |
| Cargo | Use `/replay` in a session with test results. Enable the optional status indicator or use `/plugins update` to review the package change. |
| Documentation | `/docreview` inserts an editable prompt. Type `@mcp/docs` to preview or attach a resource. |
| GitHub | `/mcp github` opens the server. Enter opens Tools. **Shift+R** tries a selected tool. `/mcp search` runs the approved sample read. |
| Linear | `/mcp linear` offers a simulated sign-in. Use `/mcp expire` to expire the account. |
| Release notes | Enable the plugin for `/notes`. The optional after-tests hook offers a draft. It never sends it. |
| zc | Use `/mcp zc` and inspect local tools. Messages and task claims require explicit approval. |

On the **Tools** screen **Enter** edits scoped access and **Space** explains it. Reads support Hidden, Ask and Allowed. External writes always require review when available, including in Auto. Plan blocks writes. The host classifies sample effects independently of the server. Local sandbox rules for shell commands stay separate from approvals for a simulated remote service. In **F4**, inspect a worker and press **M** to see inherited tools. The Test role can read only documentation. All worker roles exclude writes.

The **Connection** screen has an explicit test, local diagnostics and disconnect controls. Connection state belongs to each conversation. On-demand servers become ready after first use. `/mcp drop` simulates an interrupted safe read with retries after one second and then two more seconds. Disconnecting cancels the retry. `/mcp change`, `/mcp executable` and `/mcp capabilities` require a fresh review for a changed endpoint, executable or permission request. `/mcp project` demonstrates separate review of a project suggestion.

**Add** or `/plugins add` offers fixed local and package fixtures. The Build summary plugin demonstrates a command collision. Its command appears as `/local.usage` while `/usage` keeps its usual meaning. `/mcp import` lets you select individual entries in a sample configuration. Enter toggles each entry. Y imports the selection disabled, without credentials. Review a source before enabling it. Additions, sign-in, simulated upgrades, trust decisions and connection state are session demonstrations. The prototype never loads a real package, imports a real MCP file, starts an integration process, opens a sign-in page or sends a request. It has no production proxy or connection pooling.

Search `/settings mcp` or `/settings plugins` to inspect advanced preferences. Enabled states and individual permissions use the same personal TOML store and priority rules as other preferences. Example settings follow.

```toml
[agent.zrig.rig-lead.mcp.github.tools]
get_issue = "allowed"
search_issues = "ask"
create_issue = "hidden"

[repo.zrig.plugins.cargo]
indicator = true
```

In the simulated organization policy, `mcp.github.enabled = false` or `mcp.github.tools.create_issue = "hidden"` locks a restriction. **Space** shows the source. The demo never stores integration credentials in TOML.

Future workshop topics are tracked in **BACKLOG.md**.


## Settings and configuration

Try **F8 → Settings** or type `/settings compact`. Choose **Autocompact → Ask first → This agent in repo**. Press **Space** on the saved row to see each value in priority order. **Delete** on the agent override previews the inherited value. **Enter** removes the override and **Esc** cancels. **Tab** filters the list to overrides. Settings opens over the current conversation and preserves your draft.

| Command | Result |
| --- | --- |
| `/settings` | Search by name, category, TOML key or purpose. Search also finds advanced entries. |
| `/set context.autocompact ask` | Choose a scope and review the change. |
| `/config` | Inspect effective values and their sources in a read-only panel. |
| `/config path` | Show local file locations or browser storage keys. |
| `/config edit` | Open the personal TOML file. Ctrl+X validates and saves in the built-in editor. Esc cancels. |
| `/config check` | Check the three sources for errors and warnings. |
| `/config reload` | Preview changes, then apply them. Sensitive changes require Y. |
| `/config export` | Export portable defaults as TOML. This omits credentials, sensitive settings, grants, policy, session overrides and local paths. |

**Precedence** runs from organization restrictions through launch flags, session, agent in this checkout, repository, personal default, trusted project file and built-in default. Selectable scopes depend on the setting. Personal edits apply here and in new matching sessions. Other live sessions keep their snapshots. Appearance is a window preference. Recall is shared by the agent’s sessions in one checkout. New subagent assignments use the model and concurrency choices at launch. Existing workers finish with their original assignments.

Use **Ctrl+K then A** to switch demo identities. The second agent has its own F2 list. Try setting a repository default and an agent override, then create a new session for each identity. **F4** continues to show only the current session’s subagents.

The browser stores preferences in localStorage if available. The terminal uses `$XDG_STATE_HOME/zrig-workshop/config.toml`, normally `~/.local/state/zrig-workshop/config.toml`. Set `ZRIG_WORKSHOP_CONFIG_HOME` to choose a different directory for config, policy and recovery snapshots. Input history and exports stay in the state directory. The terminal launches `$EDITOR` for an explicit `/config edit` if set. Otherwise both builds have an inline editor. Saving the file persists it. Reload controls when the current conversation adopts its values. Launch override example follows.

```sh
node out/zrig.cjs --set context.autocompact=ask
```

The workshop supports a TOML subset with simple tables, dotted bare keys, single-line quoted strings, decimal integers, booleans and comments. The personal file holds your repository and agent overrides outside the checkout. A sample file follows.

```toml
[appearance]
style = "pulse"

[context]
warning = 90
autocompact = "auto"

[repo.zrig.context]
attachment_warning = 4000

[agent.zrig.rig-lead.context]
autocompact = "ask"

[agent.zrig.rig-review.models]
model = "gemini-flash"

[subagents]
concurrency = 2
review = "gemini-pro"
test = "gemini-flash"
```

The demo identifies its two sample checkouts by `zrig` and `zterm`. The terminal checks for an optional `.zrig/config.toml` under the current working directory. Trust the sample project to load it. The project can suggest only paste folding, wrapping, context and attachment warnings, and search exclusions. The browser uses a separate project storage key. No project file is written.

Place the optional simulated organization restrictions in `policy.toml` beside the personal file. For example, `permissions.mode = "plan"` enforces Plan in the simulation. Policy can also keep tool networking blocked and turn off indexing, automatic copy, input saving or draft recovery. A changed policy pauses simulated work until reviewed. An invalid policy keeps it paused. Personal and project file errors use the last valid preferences where available. Recovery snapshots contain recognized settings only. Unknown personal keys trigger warnings. Inline provider credentials are unsupported. Use sample data only.


## Permissions and sandbox visibility

The green ▣ beside the mode opens **Permissions**. You can also use **Ctrl+O**, **/permissions** or **F8 → Permissions**. Enter applies a selection. Switching to a more permissive mode requires a second, explicit **Y**. Esc backs out without applying the change.

| Mode | Behaviour in the simulated project |
| --- | --- |
| Ask to edit | Default. Read files, run sandboxed commands and ask before edits without a grant. |
| Plan | Explore and propose changes. No edits or test commands. Switching into Plan stops active mutating work and retains earlier changes. |
| Auto | Apply eligible edits automatically. Project and host restrictions still apply. |

**Space** opens the effective sandbox limits. **P** shows their sources. In this sample project, the workspace and toolchain are readable. Writes outside the checkout and outbound tool connections are blocked. Configuration is read-only here. This prototype implements scripted decisions on sample resources. It never runs a real tool or enforces an OS sandbox.

### Try an approval and revoke it

1. Type `Fix CSV quoting` and press Enter. The normal approval strip appears during the run.
2. Press Tab and Space to review the diff. Use the arrows to select **Allow for session**, then Enter. Enter alone on an unselected request grants nothing.
3. Open **Ctrl+O → G**. The grant covers one actor, one operation and one file. Enter shows the original decision. R then Y revokes it for future edits. Revocation leaves earlier edits intact. Auto mode can independently permit edits.
4. In **F4**, open a subagent to see that it inherits the restrictions and receives no temporary grants. **Ctrl+O → D** shows the actors in the log.

### Try a blocked download

The browser’s **Simulate → Sandbox** group and the following shortcuts exercise the same scenarios. Start from the normal composer in Ask to edit or Auto.

| Keys | Scenario |
| --- | --- |
| Ctrl+K then N | Block a download from crates.io and retry from the local cache. Repeat during the turn to see a single transcript row with a count. |
| Ctrl+K then X | Explain the block on the visible turn. The highlighted transcript row is clickable. |
| Ctrl+K then B | Simulate a missing cache entry. Tab reviews the request. C supplies a sample cached dependency, S skips testing, and Esc leaves the request pending. |
| Ctrl+K then Z | Cycle reduced protection, unavailable sandbox and restored isolation for this session. Reduced mode allows read-only work. Loss of the sandbox pauses execution. |
| Ctrl+O then Space | View current access. When the sandbox is degraded, Z restores it in the demo. |

**F5** shows the simulated command output. **/decisions** or **Ctrl+O → D** opens the separate decision log. Select a row and press Enter for the UTC time, turn, actor, resource, action, result, policy and reason. Automatic approvals stay in the log. Repeated blocks retain individual records even when the transcript groups them.

### Export and restart

Use **F8 → Export audit log**, then Enter to confirm. The browser downloads JSON. The terminal creates a new `zrig-decisions-*.json` in `$XDG_STATE_HOME/zrig-workshop/`, defaulting to `~/.local/state/zrig-workshop/`. Each export covers this session’s in-memory decisions, labels them as simulated, and excludes prompts, file bodies and command output. Paths and actor names are included. The journal stays outside the simulated model context.

Each new session starts in Ask to edit. Local keys beginning with `zrig-modes-v1-` store session identifiers, checkout information and modes per demo agent. **Continue** or **--continue** restores the session with the last saved permission choice when available. Sessions created in the workshop can return as shells with recovered drafts. Temporary grants and the decision log expire on restart. Export before closing if you want a copy. Starting a branch creates an independent permissions record.

## File references and attachments

Type `Check quoting in @#quote` and press **Enter**. The composer gains `@src/report/csv.rs:23-31`. A reference costs only the text you see. To supply the implementation as well, type `@#write_record`, press **Space**, then **Tab**. Press **Esc** to return to the draft. The strip shows the attached range and its estimated cost. The total above the prompt includes both text and attachments.

| In the picker | Action |
| --- | --- |
| `@` at the start or after whitespace | Open recent and modified files in the current checkout. Email addresses stay literal. |
| `rptcsv` or `csv.rs` | Fuzzy match file names and paths. Matched characters light up. |
| `#` | Find a definition in the simulated zexplore index. |
| ↑ ↓ or Page Up / Page Down | Navigate results. The Git column shows modified, added, untracked and ignored entries as M, A, ? and !. |
| → or ← | Enter the selected directory or move to its parent. Enter on a directory references its path. |
| `!` | Include ignored examples in this search. Denied material stays excluded. |
| **Enter** | Insert an editable reference at the cursor. Names with spaces are quoted. |
| **Tab** | Attach a snapshot and keep picking. Exact duplicates count once. |
| **Space** | Preview the file. Navigate with arrows or page keys. Left and right pan long lines. |
| **V**, then ↑ or ↓ | Select lines. Press V again to clear. Enter references the range and Tab attaches it. |
| `src/main.rs:42-87` | Specify a range directly. A single line also works. |
| `~` | Set the warning threshold per agent and checkout. Its initial value is 4,000 estimated tokens per item. |
| **Esc** | Back out of a preview or return to the draft. Existing attachments stay put. |

Try `@customers` and press Tab. The large CSV warning offers a reference, a smaller selection or the whole file. The picker uses the current simulated model’s image and PDF support. Unsupported files can be referenced by name. Text estimates use one token per four characters. Image and PDF estimates are illustrative.

Use **Ctrl+K then F** or click the strip to manage attachments. Delete removes the selected one. The strip’s × removes the last one. Enter submits the draft or queues it during a run. Ctrl+Enter steers. Submissions keep their own snapshots. Input recall contains prompt text and inline references only.

**Ctrl+K then I** toggles the demo index. The fallback searches the same sample file tree without symbol information. **Ctrl+K then C** simulates a change to the first attached checkout file. Submit to refresh it, keep the previous snapshot or remove it. Both actions are also in the browser’s Simulate menu. The index, Git state, revisions, policy filtering and provider capabilities are fixtures.

### Browser drops and clipboard images

Drop sample files into the browser or paste an image with the composer focused. Attachment contents stay in the browser, including in local draft storage when available. Text is stored as plain text and images and PDFs use data URLs. A dropped file is a local copy. Drop it again to compare it with a newer copy. On restart, zrig asks you to review recovered local copies before submission. A reference to a dropped file is only a name. The terminal player uses the sample checkout and accepts literal text pastes.

Use non-sensitive samples. Clearing input history leaves pending drafts intact. Remove attachments and erase the draft to clear its saved contents. Browser storage quotas vary. When saving fails, an earlier copy can remain on disk. Picker preferences, recent checkout paths and simulated revisions use the `zrig-picker-v1-` prefix.

## Multiline composer

Type a first line, press **Shift+Enter** (or **Ctrl+J**) and continue writing. **Enter** submits or queues the full draft. **Ctrl+Enter** steers an active turn. The composer soft-wraps and grows to eight rows of the 24-row grid, including borders and the model line. Longer drafts scroll inside it. ↑ and ↓ navigate visual lines. ↑ above the first line starts prefix recall. Ctrl+R searches history from anywhere in the draft.

**Ctrl+X** or **F8 → Open draft editor** opens the near-full-screen editor. Enter there always inserts a newline. **Ctrl+X** applies your edits to the composer. Esc cancels. Applying an edit never sends a prompt. You can also run `/editor`.

### Pasting and inspecting long prompts

Try pasting a log containing six or more lines into the composer. Pasted text is literal, including slashes, file references, indentation, and trailing line breaks. Pasting never submits it. A paste exceeding five lines or 500 characters becomes a coloured marker. Click the marker or use **Ctrl+K then P** to edit the paste nearest the cursor, defaulting to the last one. Arrow keys step across a marker as a unit. Backspace immediately after a marker removes the entire paste, and Undo restores it. In the expanded editor, all text is visible.

The terminal requests bracketed paste mode. Use a terminal that supplies these boundaries for safe paste handling. Unmarked input is indistinguishable from typing. Shift+Enter works when the terminal reports the modifier. Ctrl+J sends a line feed as an alternative. The HTML player supports paste into its canvas and its text field. The cell renderer is designed for single-width glyphs. Tabs and control characters are rendered safely and some wide or combining characters may not align.

There is no fixed draft length limit. Large inputs are subject to available memory and local storage. An estimate appears for folded pastes, inputs of about 100 tokens or more, and inputs approaching the context limit. The estimate uses one token per four characters. The warning appears when estimated input plus simulated context reaches 90% of the model window. Provider billing may differ.

The transcript displays up to six wrapped rows of each submitted prompt under inspection. Click the remaining-line count or press **Ctrl+K then T** to read the whole prompt. Scroll with arrows, Page Up, Page Down, Home and End. Esc returns to the transcript.

### Draft recovery

Unsent text, the cursor, folded ranges and attachment snapshots autosave locally per agent and session. Reopen the same browser page or restart the terminal player to recover the draft. Use F2 to find other drafts. New sessions return as draft entries without their previous runs. A crash while editing preserves the latest edited text when storage is available. Canceling an edit restores the earlier draft. Sending or erasing a draft clears its saved text.

Draft recovery is separate from input history. **/recall off** and **/clearhistory** control submitted inputs. Unsent drafts still autosave as plain text under keys or file names beginning with `zrig-drafts-v1-` in the storage locations below. Use sample data. If saving fails, the composer shows a warning. The first-run simulation uses its own draft set.

## Slash commands

Press / at the start of a prompt to see up to three matching commands above the composer. Use **/ Commands** in the browser or Ctrl+F in the terminal to open suggestions with a draft in progress. F8 always opens the full alphabetical catalogue with five visible rows.

Type `/mo` and press **→** to complete the highlighted command. Commands with arguments add a space and show their suggestions immediately. Type `son` and press **→** again to fill in `/model Claude Sonnet`. Enter opens F7 for confirmation. You can also press Enter directly on the highlighted match.

Right Arrow fills in names for models, effort levels, permissions, usage views and sample Cargo runs. It leaves free text such as a session title alone. It never runs a command.

Try Continue, then Home and /re. Press ↓ to highlight /replay. Enter opens the sample Cargo log and Esc cancels a command search. Neither sends or queues the draft. Tab inserts the literal slash text at the start of the draft. Slashes within normal text remain literal.

Type `/tmp/` to dismiss suggestions on the second slash. Keep typing `report.csv` in the draft. A second slash before the first space makes the whole path literal, even when the first component matches a command. A typo such as `/modle` stays in the menu. A slash in an argument such as `/rename UI/UX` keeps its normal meaning.

Slash commands and F8 share the same catalogue. Alias prefixes take priority in slash mode, then search falls back to the catalogue’s text filter. Type a complete command followed by a space to see its arguments in the same panel. Backspace over the space returns to commands. Enter with no match keeps the panel open.

- `/model` opens F7. Add a space to see models and filter by name or provider. Try `/model sonnet`. Enter reviews the scope, then Enter applies. Account limits and context checks still apply.
- `/effort high` and `/permission plan` preselect a choice for review. `/usage limits` goes straight to the relevant F6 tab.
- `/rename Fix authentication` changes the session title on Enter. The title can contain up to 40 characters.
- In Continue, try `/replay failed`. The simulated Cargo plugin supplies the session’s test runs and opens the chosen log in F5. No tests run. The example provider lives in src/core.js.

## Input history

Type `Check` and press **↑** to recall the most recent input starting with that text. Matching ignores case and uses the text before the cursor. The highlighted prefix stays fixed as ↑ and ↓ browse older and newer matches. A miss leaves the draft in place.

With an empty composer, **↑** browses inputs from this agent’s sessions in the current repository, including other branches. Press **Ctrl+Home** then **↑** to do the same from anywhere in a multiline draft. **Esc** or ↓ past the newest entry restores the draft and cursor. While browsing, Esc leaves a running task alone.

Try sending `Check the release archive.` in zrig. Start a fresh session with `/new`, type `Check the release` and press ↑. The input appears with the repository name. The new session still has zero turns until you submit a prompt. Switch with F2 to **Terminal glyphs** in `~/dev/zterm` and try the same prefix. That repository has its own input history and model default.

Use **Simulate → Switch demo agent** in the browser or **Ctrl+K then A** in either build to switch between `rig-lead` and `rig-review`. Both start in `~/dev/zrig` on `main`. Their input history, drafts and F2 session lists stay separate. Try the same prefix as both agents. Switching back restores the original draft. Reset restarts the live simulation and reloads saved inputs and drafts.

Each demo agent keeps a separate history for each simulated checkout path. The prototype seeds the sample sessions from oldest to newest and records new submissions in order. Drafts, attachments, queues and model context remain local to a session. Use **/recall** or **F8 → Save input history** to choose whether submitted inputs survive a restart. The setting is local to the agent and repository in this build. The check mark shows the current setting. Enter applies the highlighted row. Esc cancels.

- **/recall on** is the default. New prompts and commands are saved locally. Each saved entry contains the submitted text, a prompt or command flag and a local sequence number so identical entries can be removed separately. The setting itself stays out of recall. Reopening the app restores saved entries for ↑ without replaying them or adding turns.
- **/recall off** keeps ↑ available until exit. The setting survives restarts. Previously saved entries stay on disk and are skipped at startup while saving is off. Re-enable saving and restart to load them again. Text submitted while off is never saved retroactively.
- Try submitting `Check the Linux release.`, then reload the page or restart the terminal app. Type `Check the Linux` and press ↑. Now run `/recall off`, send `Check the staging build.` and repeat the restart with the staging prefix.

### Local storage

The browser uses localStorage. Reopen the same page in the same browser profile. Storage availability for downloaded HTML depends on the browser. The terminal stores JSON under `$XDG_STATE_HOME/zrig-workshop/`, defaulting to `~/.local/state/zrig-workshop/`. Each build has separate storage. The terminal creates files with mode 0600 on Unix. If storage fails, the app reports it and keeps recall in memory for the run.

History contains plain text. Use sample data. Demo identities separate what appears in ↑ but share a local OS account or browser profile. To remove saved data, close the demo and remove the corresponding workshop JSON file or the matching browser storage key beginning with `zrig-workshop-v1-`. This also resets that scope’s preference to on. Reset in the UI only restarts the simulation.

### Search anywhere in an input

Press **Ctrl+R** in the composer, choose **F8 → Search input history**, or run **/search**. Type one or more words in any order. Each space-separated term must appear somewhere in the same input. Matching ignores case, accepts partial words and highlights every occurrence. Results stay newest first for this agent and repository. Search uses the same history as ↑, including inputs from earlier launches when saving is on. The query stays out of history.

1. Try **Ctrl+R** and type `linux check` at the opening screen for rig-lead. Reverse it to `check linux` to see the same match. The box shows up to five matches with the matching text highlighted and a full preview of the selected input. Press **Ctrl+R** again or **↓** for an older match. **↑** goes newer. Home, End and Page Up or Page Down move through longer lists.
2. **Enter** or a click recalls the selection into the composer for review. **Enter** again submits it, queues it during a run or opens the usual command flow. **→** edits a copy directly from the list or from recall.
3. **Esc** from search or recall returns to the draft and its original cursor position. A search with no matches stays open on Enter. If ↑ fails to find a prefix, press Ctrl+R to look for those letters anywhere.

Use **Ctrl+K then H** to run a held prompt after stopping a turn. The held queue also has a clickable Run action. The standard **Ctrl+R** key now searches inputs even when a queue is held.

### Removing inputs

In **Ctrl+R**, select a match with the arrows. Press **Delete** (forward delete, often Fn+Backspace on Mac) or click **Del Remove**. Just that occurrence disappears from search and ↑ immediately. Backspace still edits the search query. The selection moves to the next available result.

Use **Ctrl+Z** or click **Undo** in search within eight seconds to restore the entry in its original position. Each removal has its own deadline, with the newest available first. Undo lives only in memory. Restarting ends the undo window. Deleting a saved input updates storage immediately. The app reports storage failures without claiming a successful removal.

Use **/clearhistory** or **F8 → Clear input history** to clear the current agent’s prompts and commands for this repository across all sessions and branches. The panel shows the identity and checkout. **Y** confirms, **Esc** cancels. Enter alone cannot confirm. This clears even previously saved entries hidden by **/recall off**. It preserves the saving preference and has no Undo.

Removing inputs changes recall only. Drafts, queued work, transcripts and session titles can still contain the text. The browser and terminal store their demo histories separately. The workshop tracks removed sample entries by index so they stay out of recall after a restart.

### Recalling and editing

Prompts, queued messages, steering instructions and slash commands share one chronological list. The composer labels each entry **Prompt** or **Command**. **→** edits a copy. **Enter** submits the selected prompt or runs the command through its usual panels and confirmations. Recalled prompts contain text only. A literal prompt beginning with a slash stays a prompt.

Consecutive identical inputs of the same kind share one history entry. Run `/usage` five times and ↑ shows it once. Send a prompt and run `/usage` again and both occurrences remain available, even when a prefix hides the intervening prompt. Every submission still runs or queues normally.

Send `Check the CSV export tests.`, run `/usage limits`, return with Esc, then send `Check the JSON export too.` Type `Check` and press ↑ twice to reach the CSV prompt. Press Esc, Home, ↑, ↑ to reach `/usage limits` instead. While the slash menu is open, arrows still select suggestions. F3 continues to show conversation turns.

## Try a complete session

Open **out/zrig.html** in a browser. The terminal works with the keyboard and mouse. Buttons outside the terminal control the simulation. Select **First run** to explore setup. Alternatively, type a prompt or choose a recent session with Tab, the arrows and Enter.

1. Wait for the amber approval strip. Tab opens the request. Space shows the edit. Pick a choice with the arrows, then confirm with Enter. Enter alone grants nothing.
2. During the run, press Enter on another prompt to queue it. Ctrl+Enter steers the current turn. Confirm /stop to end the turn and hold its queue. The browser’s **Simulate** menu lets you edit or run a held prompt.
3. F4 opens the test and review subagents once the edit has started. Enter inspects the selection and Enter again opens activity. F5 opens the command list. Enter expands the selected log. Try / to search, n and N to navigate, W to wrap and End to return to live output.
4. F8 opens the same alphabetical command list from every main panel. Try typing “cargo”, “tokens” or “F7”. Esc restores your previous view. Typing / at the start of the composer opens the same commands.
5. Press ↓ from the composer to focus transcript operations. Use ↑ and ↓ to move, Enter to open evidence and Esc to return. Page Up and Page Down browse the transcript. F3 shows the turn history.
6. Choose **Home** to return to the mountains, **Continue** to resume the saved permission session or a recent sample or **First run** to restart in an untrusted workspace. First run and Reset replace live demo data. Press Esc to exit, R for restricted mode or Y to proceed. All accounts and permissions are simulated.

Use **Simulate** to trigger a question, answer a pending request from a simulated phone, inject a failed test, raise context pressure or exhaust a model’s allowance. Use **Advance** to move to the next decision or result. The default style is Pulse. Reduced motion disables animations. The style button toggles Minimal. The ASCII button changes the mountains.

## Terminal

Run from the extracted folder using Node.js 18 or newer. No dependencies to install.

```sh
node out/zrig.cjs
node out/zrig.cjs --first
node out/zrig.cjs --offline
node out/zrig.cjs --continue
node out/zrig.cjs --minimal
node out/zrig.cjs --help
```

The full grid uses a UTF-8 terminal with at least 76 columns and 24 rows. Smaller terminals use linear text. zterm supplies the terminal font. The HTML contains its own JetBrains Mono and supplemental glyphs. Use --ascii to force the text landscape, --graphics for a compatible Kitty graphics terminal, or --no-motion to omit the shooting star.

| Shortcut | Action |
| --- | --- |
| F1–F10 | Help, Switch, History, Subagents, Output, Usage, Model, More, Evidence, Execution |
| Shift+Enter / Ctrl+J | Insert a newline |
| Enter / Ctrl+Enter | Send or queue / steer |
| Ctrl+X | Open the full editor or apply changes |
| Ctrl+K then P / T | Edit a paste / inspect the full submitted prompt |
| ↑ ↓ | Navigate wrapped lines. ↑ on the first line recalls matching inputs |
| Ctrl+Home then ↑ | Browse all inputs for this agent and repository |
| Home or Ctrl+A / End or Ctrl+E | Start / end of the logical line |
| Ctrl+Home / Ctrl+End | Start / end of the draft |
| Alt+B / Alt+F or Ctrl+← / Ctrl+→ | Move by word |
| Ctrl+W / Alt+D | Delete previous / next word |
| Ctrl+U / Ctrl+K then K | Cut to the start / end of the line |
| Ctrl+Y | Yank the last cut text |
| Ctrl+Z / Alt+Z | Undo / redo an edit |
| Ctrl+D | Forward delete |
| Ctrl+K then 1–9 or 0 | Alternative for intercepted function keys |
| Ctrl+K then A | Switch demo agent |
| @ or @# | Search checkout paths or symbols |
| Ctrl+K then F | Manage draft attachments |
| Ctrl+G | Steer when the terminal cannot distinguish Ctrl+Enter |
| Ctrl+R | Search inputs, then move to an older match |
| Delete / Ctrl+Z in search | Remove one input / undo within eight seconds |
| Ctrl+K then E / H | Edit queued prompt / run held prompt |
| Ctrl+O / Ctrl+T | Permissions / reasoning effort |
| Ctrl+B / Ctrl+N | Toggle style / advance the simulation |
| Ctrl+P / Ctrl+K then U / Ctrl+L | Context pressure / low allowance / exhaust or refill |
| Ctrl+K then Y / W, Ctrl+H | Question / approval / answer from a simulated phone |
| Ctrl+K then D | Toggle a failed test during a run |
| Ctrl+C | Dismiss selection or active input, then review exit if busy |

Mouse selections copy through the browser clipboard or the terminal’s OSC 52 support. Clipboard availability depends on the host.

## Useful fixtures

**Fix report exports** has earlier turns, historical subagents, a saved draft, detailed usage and compaction history. Open it via Continue on a fresh launch. Use F6, H, Enter, F3 to inspect the original turn behind a summary. F6 opens on Context. Left shows Session and right shows Limits. The T key shows tool results. In Limits, B opens the fallback picker. Select a different provider, review the account, then confirm. Trigger a limit while running. The reset is simulated after eight seconds. A fallback finishes the turn, and the primary returns on a subsequent turn when available.

The examples are scripted, primarily around CSV export. Typed prompts drive sample paths, not model inference. Counts, timings, costs, approvals and tool output are illustrative. The attachment picker uses a fixture list. Drafts and input history persist locally. Running jobs, queues, session-only model choices and mock trust remain in memory. Without a saved checkpoint, --continue opens a prepared conversation. Light theme and a dedicated mobile presentation remain backlog items.

## Continuing the workshops

Use this source tree as the baseline. Develop features in **src/core.js**. It owns the simulation, session state, input, panels and terminal cell grid. **src/extensions.js** handles the integrations catalogue, simulated connections, calls, approvals and usage. **src/config.js** resolves preference sources and reads TOML. **src/settings.js** handles settings, inspection and editing. **src/composer.js** handles visual lines, editing, paste markers and draft recovery. **src/permissions.js** handles simulated decisions, scoped grants, the sandbox panels and audit exports. **src/files.js** handles search, previews, attachment review and snapshots. **src/browser.js** handles canvas drawing and browser input. **src/terminal.js** handles terminal IO, clipboard and graphics. **src/shell.html** contains the external workshop controls and font credits. **assets/** contains the original font files, mountain scene and shooting-star frames. Earlier standalone comparison demos are superseded by the selected designs in this app.

Build and verify both adapters from this folder.

```sh
node build.cjs
node test.cjs
python3 tty-test.py
```

The Node test checks that both builds embed the shared source and exercises both styles. The optional Python 3.11+ terminal test uses a Unix pseudo-terminal and temporary state directories, including a restart test across four processes. The app itself needs no Python. Do not edit the generated files under out/ directly.

With the optional `@napi-rs/canvas` package installed, run `node drop-test.cjs` to exercise the browser adapter with mocked DOM, clipboard, file, settings, TOML and JSON download events.
