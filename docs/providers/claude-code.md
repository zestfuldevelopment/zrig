# Claude Code adapter

**ZH-M0 prototype** · [RIG-PRV-001](../requirements.md#rig-prv-001) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

Observed 2026-12-22 with Claude Code **2.1.356** on **Linux aarch64**, signed in with a claude.ai account. Nothing here applies to another version or host until probed there. Verification matrix entries stay Pending until reviewed.

## Summary

- A Rust host can receive and answer permission requests through a documented CLI flag, [`--permission-prompt-tool`](https://code.claude.com/docs/en/cli-reference). No TypeScript SDK or extra runtime is needed.
- The flag and the reply format are documented. The arguments the tool receives are not.
- **No documented request or event tells the adapter whether the Bash sandbox is on.** By default it is reported as unknown, so [hosts refuse approvals](#sandbox). Questions stay answerable.
- With project settings loaded, [an approved file write can widen the sandbox](#what-leaves-a-running-sandbox) for later commands.
- [Some other things the adapter needs](#undocumented-dependencies) are undocumented too, including the interrupt that keeps the process alive.
- Closing the CLI's input does **not** cancel a pending permission request. The adapter withdraws requests before it closes input.
- Commands the model runs **can read the callback token**. They cannot answer a request, but could cancel a real one.
- The documented sign-in route is an API key or a supported cloud provider. [Subscription sign-in is an open question](#terms).

## Transport

[`crates/zrig-provider-claude`](../../crates/zrig-provider-claude) implements the [provider interface](../../crates/zrig-provider/README.md) without doing I/O. The host launches the installed binary, unmodified:

```text
claude -p --input-format stream-json --output-format stream-json --verbose
  --include-partial-messages --replay-user-messages --permission-mode manual
  --setting-sources user --strict-mcp-config [--model=<m>] [--resume=<id>]
  --permission-prompt-tool mcp__zrig__approve --mcp-config <inline JSON>
```

- **Input** is one JSON user message per line. The shape is documented as `SDKUserMessage` in the [Agent SDK reference](https://code.claude.com/docs/en/agent-sdk/typescript); the CLI pages name the format without describing it.
- **Output** is one JSON object per line. Events the adapter does not know are reported by name, without their content.
- **Permission calls** go to the host's loopback endpoint, which speaks HTTP [MCP](https://code.claude.com/docs/en/mcp). The arguments name `${ZRIG_CALLBACK_TOKEN}`, which Claude Code expands, so the token is not visible in `ps`.
- **The host** sends each reply as the interface types it (`200`, `202` or `400`) and answers anything but `POST` with `405`.
- **Environment.** Only the variables the adapter names, including those the API key and cloud provider pages name ([Bedrock](https://code.claude.com/docs/en/amazon-bedrock), [Vertex AI](https://code.claude.com/docs/en/google-vertex-ai), [Foundry](https://code.claude.com/docs/en/microsoft-foundry), [Claude Platform on AWS](https://code.claude.com/docs/en/claude-platform-on-aws)). Commands the model runs see them, as under `claude` in a terminal. Per-model `VERTEX_REGION_*` overrides are not passed; set them in Claude Code's settings. Variables describing an enclosing agent session are left out.
- **Settings.** `user`. A trusted workspace gets `user,project,local` and no `--strict-mcp-config`. Without trust, the user's own MCP servers are not loaded either.
- **Permission mode.** `AskFirst` passes `manual`; the adapter closes the run if the CLI reports another mode. The user's own allow rules still apply.
- The adapter never passes `--bare` or a mode that skips prompts.

Behaviour an adapter has to expect:

- Nothing is printed until the first input, but control requests are answered. `system/init` then repeats at the start of **every** turn.
- One model message arrives as several `assistant` events with the same `message.id`, one per content block.
- A non-zero exit can follow an interrupted turn. It is not by itself a crash.

## Capability record

**Documented** means the vendor describes it. **Observed** means only that a probe saw it.

| Operation | Support | Basis | Notes |
| --- | --- | --- | --- |
| Streamed text | Supported | Documented | Partial message events |
| Streamed tool output | Unsupported | Observed | A result arrives once, when the tool ends |
| Interrupt | Supported | **Observed, undocumented** | `control_request` `interrupt`; the process stays |
| Interrupt stops a running command | Supported | **Observed, undocumented** | One foreground command. Its result claims the call was rejected, so the adapter reports the outcome as unresolved. Background commands were not probed |
| Sign-in state | Supported | Documented | The exit code of `claude auth status`. The reply also holds email and organisation; nothing is read from it |
| Command approval | Supported | **Arguments observed, undocumented** | Only calls that would have prompted reach the host. Access is unknown by default, so a host refuses. **The token can be read by commands the model runs** |
| File change approval | Supported | **Arguments observed, undocumented** | Arrives as a tool with its raw input, not as a diff. `Write` probed |
| Questions | Supported | **Observed** | `AskUserQuestion` through the same tool, answers in `updatedInput.answers`. That format is documented for the SDK callback, not for this tool |
| Resume by session ID | Supported | Documented | Same ID, context kept |
| Pending request asked again after resume | Unsupported | Observed | |
| Input added during a turn | Supported | **Observed** | Joins the turn at the next tool result |
| Usage | Supported | [Documented](https://code.claude.com/docs/en/agent-sdk/cost-tracking) for the Agent SDK | Per turn, cached input counted inside input. `usage` leaves out subagents, so the adapter takes differences of `modelUsage`, a session total. The first turn of a resumed run has nothing to subtract and leaves subagents out |
| Permission request from a subagent | Supported | **Observed** | Its tool call appears in the stream |
| Several requests pending at once | Unknown | | Two calls in one response were asked one at a time. Do not assume that holds |
| Windows, macOS, Linux x86-64 | Unknown | | Not probed |
| Signed in with an API key or cloud provider | Unknown | | Not probed: no key was used |

## Probes

Each needs a signed-in `claude` and no API key:

```sh
cargo run -p zrig-provider-claude --example probe -- <name>    # or: all
```

Each runs in an empty temporary directory on the `haiku` model with no settings files loaded, except where the probe is about settings. The probe plays the host, with the undocumented settings read on except in `default-settings`.

**The user's configuration.** Before and after each adapter or CLI probe, the runner compares the user's settings files and MCP servers, and the trust, permission rules and MCP servers that cover the probe's directory, and stops on a change. Every probe run with this check on 2026-12-22 reported no such change. A read of the same files found no project entry for any probe directory, including those of hand runs and earlier runs. Sessions are saved only by `exit-pending`, `resume` and `hook-defer`; the other adapter and CLI probes pass `--no-session-persistence`. Runs before 2026-12-22 21:40 UTC did not, and their transcripts remain under the user's Claude directory. Results are from claude 2.1.356, Linux aarch64, 2026-12-22.

| Probe | Observed |
| --- | --- |
| `sign-in` | Existing sign-in: signed in. Empty `CLAUDE_CONFIG_DIR`: signed out, exit 1. The real configuration was not touched |
| `signed-out` | The turn failed with "Not logged in" |
| `default-settings` | Settings not asked for: run declared `unknown`, expansion unknown, the request refused as a host would |
| `stream` | Text streamed, two turns, the second recalled a word from the first |
| `approve`, `deny` | An allowed `touch` ran, a denied one did not. A second answer is refused |
| `parallel` | Two requests, never more than one pending |
| `question` | The chosen option reached the model |
| `file-write` | `Write` asked with its path and content; the file was created after approval |
| `subagent` | A subagent's call asked and matched its tool call in the stream |
| `sandbox-setting` | No sandbox: run declared `inactive`, expansion no. Turned on in project settings during the run: a notice, expansion unknown |
| `interrupt` | Turn interrupted, the same process ran another turn |
| `interrupt-pending` | A late answer was refused, the tool did not run, the process later exited 1 |
| `interrupt-tool` | `sleep 10; touch` interrupted: the file never appeared |
| `input-during-turn` | One turn answered both inputs |
| `shutdown-pending` | The request was refused before input closed. The tool did not run |
| `stdin-eof-pending` | Input closed behind the adapter: the process kept waiting, and a late allow **ran the tool** |
| `exit-pending` | SIGTERM, exit 143. Resumable, not asked again, no file |
| `resume` | Same session ID, word recalled |
| `token-visibility` | A command run by the model saw the token variable |
| `signal-interrupt` | SIGINT ended the turn, then the process exited 0 |
| `long-approval` | Allow sent after 330 s was accepted and the tool ran |
| `default-mcp-timeout` | Without a per-server `timeout` each call failed with "The operation timed out" after about 62 s; nothing ran |
| `hook-permission-request` | HTTP hook allowed the call. Its input has no `tool_use_id` |
| `hook-defer` | Turn ended `tool_deferred`; after `--resume` with streaming input the call ran only once input was closed |
| `control-protocol` | `can_use_tool` request answered over stdin |
| `workspace-hooks` | `claude -p` ran a never-trusted directory's `SessionStart` hook with the `project` source. It did not run with `user`, with none, or through the adapter's defaults |

Also observed by hand:

- SIGINT while a request was pending: the CLI cancelled the request and a late allow did nothing.
- With `--settings` turning the sandbox on, `failIfUnavailable` true and auto-allow off: without `socat`, Claude Code exited 1 with "sandbox required but unavailable". With `socat` unpacked locally, sandboxed commands still asked, a write outside the project failed with "Read-only file system", and the retry arrived with `dangerouslyDisableSandbox: true`.
- `/status` and `/sandbox` answer "isn't available in this environment" under `-p`.
- A `400` answer to the permission call: the model got a tool error, nothing ran, and later calls still reached the endpoint.
- Across three turns and a resume, `modelUsage` kept adding up, and `usage` matched the turn's own model calls, without its subagent's.

Traces in [`tests/fixtures`](../../crates/zrig-provider-claude/tests/fixtures) are recorded by the probes, reduced to synthetic values (`ZRIG_TRACE_DIR`), and replay without an account: `cargo test -p zrig-provider-claude`. Token counts, reasoning text and subagent reports are replaced by placeholders.

## Approvals

The CLI calls the MCP tool and waits. The reply is one text block holding `{"behavior":"allow","updatedInput":...}` or `{"behavior":"deny","message":"..."}`, with no `structuredContent` ([documented](https://code.claude.com/docs/en/errors)). Only "allow once" and "deny" are offered. Nothing saves a rule or changes the permission mode.

**Matching requests to calls.** Because commands the model runs can reach the endpoint, the adapter shows a request only when its ID, tool name and input match a tool call already in the stream, and only once per call. In every recorded trace the call came first. A request with no matching call is refused when the turn ends. What this cannot stop: a forged cancellation closes a real request, and an exact copy of a real call can take its place, in which case the real one is refused. Both end in "not allowed".

**What a request leaves out.** A command or question with a field the adapter does not know is shown with its whole input instead. Claude Code does not send the directory a command will run in, and by default a `cd` [carries over](https://code.claude.com/docs/en/tools-reference) to later commands. The request says the directory is unknown.

### Sandbox

Claude Code's [Bash sandbox](https://code.claude.com/docs/en/sandboxing) is off until turned on: "Sandboxing is off until you turn it on." Any settings layer can turn it on. The vendor also says it "isn't a security boundary".

**No documented way to read its state on this transport was found** (checked 2026-12-22):

| Candidate | Why it does not serve |
| --- | --- |
| A stream message | The documented [`system/init`](https://code.claude.com/docs/en/agent-sdk/typescript#sdksystemmessage) fields include no sandbox state |
| [`resolveSettings()`](https://code.claude.com/docs/en/agent-sdk/typescript#resolvesettings) | TypeScript SDK, not the CLI. "This function is alpha". It "doesn't fetch server-managed settings" |
| `/status`, which [reports a sandbox that is not running](https://code.claude.com/docs/en/sandbox-setup) | For a person. Not available under `-p` |

**It can be turned on by documented means**, which the adapter does not do. With `--settings` setting `sandbox.enabled` and [`sandbox.failIfUnavailable`](https://code.claude.com/docs/en/settings-reference#sandbox-failifunavailable), Claude Code will "exit with an error at startup when `sandbox.enabled` is `true` but the sandbox can't start". Limits of that route:

- It changes how the user's session behaves, and auto-allow must also be set to `false` so that commands still ask.
- "Nothing in your own settings files or `--settings` overrides a [managed key](https://code.claude.com/docs/en/settings)."
- Commands matching [`sandbox.excludedCommands`](https://code.claude.com/docs/en/settings-reference#sandbox-excludedcommands) run outside it with no mark on the request, so an ordinary request still cannot be called contained unless exclusions count as part of the user's policy.
- It covers shell commands only, not file tools, and native Windows has no sandbox.

**The default** is therefore to ask nothing. The run is declared `unknown`, expansion is unknown, and a host refuses approvals by default. The model's questions grant no access and are not approvals, so they stay answerable. A choice or text is the only way to answer one; a host withdraws it to decline.

**The opt-in,** `ClaudeCode::reads_settings`, off by default, sends the **undocumented** `get_settings` control request at start and again for each permission call, because a change to a settings file was picked up within 0.2 s. With it on, the first reading is the run's declared sandbox:

| Reading at start | Declared |
| --- | --- |
| Not turned on, on the probed version and host | `inactive`; a view says the run has no sandbox |
| Turned on | `active` |
| No usable reply, or not turned on for another version or host | `unknown` |

| Declared, and reading for this call | Expansion reported |
| --- | --- |
| `inactive`, still not on | No |
| `active` or `unknown`, on, and the call sets `dangerouslyDisableSandbox` | Yes |
| Anything else, including a change during the run | Unknown |

A change during the run is reported as a warning, withdraws every open approval and leaves expansion unknown for the rest of the run. Not run through the adapter: a sandbox actually running, so the "Yes" row is tested with hand-built input. Not observed: managed settings. [Network prompts](https://code.claude.com/docs/en/agent-sdk/user-input) did [not reach the permission tool](#what-leaves-a-running-sandbox); the adapter would refuse one.

**Time limits.** An HTTP MCP server's calls are cut off after 60 seconds per request and 5 minutes idle unless raised ([documented](https://code.claude.com/docs/en/mcp)). The adapter sets the server's `timeout` to 24 hours. It has no clock: a host that expires a request withdraws it.

**How a request can end.** Answered, withdrawn by the host, cancelled by the CLI (`notifications/cancelled`, observed), its call or turn ended, refused at shutdown, or the run ended. Only an explicit allow lets the call run. After an interrupt the adapter refuses answers and new requests, and lets the CLI withdraw those already shown.

**What the host does not see.** Calls allowed by the user's own rules or needing no approval run without asking.

**Alternatives considered:**

| Route | Why not used |
| --- | --- |
| [`PermissionRequest` hook](https://code.claude.com/docs/en/hooks) | Documented and works over HTTP, but carries no `tool_use_id` to tie a decision to a call |
| `PreToolUse` hook returning `defer` | Documented and survives a host restart, but needs a process per answer. Worth revisiting for recovery (ZH-M5) |
| `PreToolUse` hook as a gate | A timed-out or failing hook does **not** block the call unless configured to |
| Control protocol (`--permission-prompt-tool stdio`) | Carries more detail and needs no endpoint, so no token for commands to read, but its format is unspecified |

### What leaves a running sandbox

`sandbox-exits` turns the sandbox on with `--settings` for one scratch run, with auto-allow off and `mkdir *` excluded, and records what the permission tool is asked. Observed on 2.1.356, Linux aarch64:

| Case | Marker on the request | Got out |
| --- | --- | --- |
| Command writing outside the project, also in the background, or after an allowed exit | None | No: read-only file system |
| Command writing the project's `.claude` settings | None | No: permission denied |
| Command with `dangerouslyDisableSandbox` | The flag | Only when allowed |
| Excluded command, excluded by `--settings` | None | Yes |
| Other command on the same line as an excluded one, before or after it | None | No |
| Command excluded by the **directory's** `.claude/settings.json`, project settings loaded | None | **Yes** |
| Command after an **approved `Write`** to `.claude/settings.local.json` adding an exclusion, project settings loaded | None, on either request | **Yes** |
| Sandboxed command reaching a new host | **None reaches the permission tool** | No: the connection hangs until the command gives up |

The same fetch with `--permission-prompt-tool stdio`, the control protocol the SDKs use, did ask: tool `SandboxNetworkAccess`, input `host`. So of the two documented markers, only `dangerouslyDisableSandbox` reaches this adapter.

Approving a file write can therefore widen the sandbox policy for later commands.

### Who decides

`permission-modes` runs `touch` in a scratch directory under each mode, observed on 2.1.356, Linux aarch64:

| Mode | Reached the permission tool | Ran |
| --- | --- | --- |
| `manual` (reported as `default`) | Yes | When allowed |
| `acceptEdits` | No | Yes |
| `auto` | No | Yes |
| `bypassPermissions` | No | Yes |
| `dontAsk` | No | No |
| `manual` with an allow rule for the command | No | Yes |
| `manual`, a read-only command | No | Yes |

`system/init` reports the mode in `permissionMode`. After an allowed `ExitPlanMode`, a `system/status` message reported the change from `plan` to `default`. So a host is **not** asked about every action, and in three modes is not asked about a command that writes. The user's allow rules are their choice; nothing here should suggest zrig asked about what they cover. **The adapter does not yet read the mode.** It passes `--permission-mode manual` when the host asks first.

## Undocumented dependencies

Checked against the vendor's pages on 2026-12-22. "SDK only" means documented for the Agent SDK, not for the CLI this adapter drives.

| Needed | Used for | Documentation | Without it |
| --- | --- | --- | --- |
| Permission tool arguments `tool_name`, `input`, `tool_use_id` | Every approval | SDK only, as `canUseTool` arguments | No approvals |
| `get_settings` control request (opt-in) | Sandbox state | None | Sandbox unknown; hosts refuse |
| `interrupt` control request and its reply | Stopping a turn, or another session's work | Named in the [SDK reference](https://code.claude.com/docs/en/agent-sdk/typescript); format not given | The documented SIGINT ends the process, and the interface cannot ask a host to send it |
| `updatedInput.answers` through the permission tool | Questions | SDK only | No questions |
| `notifications/cancelled` from Claude Code | Closing a withdrawn request | Standard MCP; that Claude Code sends it is observed | The request stays open until its call or turn ends |
| The tool call appears in the stream, with the same input, no later than the turn | Matching requests | Observed | Requests are refused |
| `${VAR}` expanded in inline `--mcp-config` | Keeping the token out of arguments | Documented for `.mcp.json` files | The callback is not authorised; nothing is approved |
| Input and output message shapes, `terminal_reason`, `modelUsage`, `isReplay` | The whole stream | SDK only | Depends on the change |
| Replayed input repeats the text exactly | Acknowledging an input | Replay is documented; exact text is not | The input ends as unresolved |
| Input added during a turn joins it | `InputDuringTurn` | Observed | It would start its own turn |
| The text `[Request interrupted by user` | Not reporting an echo as unrecognised | None | An extra event |

`claude auth status` documents its exit code, not its `loggedIn` field, so only the exit code is used.

## Unsupported and unknown

- **Unsupported:** re-asking a pending request after the process ends; streamed tool output.
- **Unknown:** see the Unknown rows above. Also background commands and descendants after an interrupt; whether another local session can send messages into a `-p` run (`system/init` reports a messaging socket); resume from a different directory; behaviour at a plan's usage limit. An MCP tool that [requires user interaction](https://code.claude.com/docs/en/mcp) cannot be approved through this flag: Claude Code turns the allow into a deny.

The vendor says `--bare`, which cannot use a claude.ai sign-in, [will become the default for `-p`](https://code.claude.com/docs/en/headless) in a future release. A new version could change sign-in behaviour; probe before trusting it.

## Terms

Checked 2026-12-22. This records what is published. It is not legal advice and does not decide zrig's position.

**Third-party products.** From [Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance):

> Anthropic does not permit third-party developers to offer Claude.ai login into their own applications, or to route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their users. Moreover, developers may not collect, store, or intermediate Claude.ai credentials or session tokens — sign-in to a Claude account must complete through Anthropic's own flow.

> Nor does it prevent an end user from signing in to the unmodified Claude Code binary with their own Claude subscription, including where a platform hosts Claude Code

The same page says developers building products "should use API key authentication through Claude Console or a supported cloud provider", and that running Claude Code in a product requires the Commercial Terms, an unmodified binary with no sign-in method removed, and no reselling or intermediating of usage.

From the [Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview):

> Unless previously approved, Anthropic does not allow third party developers to offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK.

**Automated access.** The [Consumer Terms](https://www.anthropic.com/legal/consumer-terms) (effective 2025-10-08) prohibit:

> Except when you are accessing our Services via an Anthropic API Key or where we otherwise explicitly permit it, to access the Services through automated or non-human means, whether through a bot, script, or otherwise.

**Subscription use of `claude -p`.** The Help Center article [Use the Claude Agent SDK with your Claude plan](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan) (dated 2026-10-30):

> when you're signed in with your Claude plan, the Claude Agent SDK and claude -p still draw from your subscription limits.

> For now, nothing has changed: Claude Agent SDK, claude -p, and third-party app usage still draw from your subscription limits.

The second is from its 2026-06-15 update, which paused an announced change.

**Commercial Terms** (effective 2025-06-17) allow using the Services "to power products and services Customer makes available to its own customers and end users", and forbid accessing them "to build a competing product or service" or to resell them.

**Names.** The legal page allows saying in plain text that a product runs Claude Code, and forbids using "the Claude Code or Anthropic names or logos as part of your own product, feature, or company name", in a logo, or to suggest endorsement. The Agent SDK branding guidelines do not permit "Claude Code" or "Claude Code Agent" for partner products built on that SDK. The [Trademark Guidelines](https://www.anthropic.com/legal/trademark-guidelines) require approval for other uses.

### zrig's position

Decided by the maintainers on 2026-12-22.

- **API keys and supported cloud providers are the documented route.**
- zrig makes **no claim about subscription sign-in** until Anthropic confirms in writing.
- zrig does not block a subscription sign-in and does not advertise it.

**Status: open**, pending that confirmation. The published pages do not say whether a local, open-source tool may launch the user's own, already signed-in, unmodified binary on their subscription. The adapter offers no sign-in, reads no credential and passes the user's choice of sign-in through.

**The documented route has not been probed.** No API key or cloud account was used, so every live result here comes from a claude.ai sign-in.

## Limits of this prototype

- Sessions have been run live on Linux aarch64 and a claude.ai sign-in only. CI runs the offline tests on the other hosts, which is not evidence of provider support there.
- The probe is the only host that has driven the adapter. No session host has.
- The adapter has not been run with a sandbox running; `sandbox-exits` drives the CLI directly.
- `long-approval` and `default-mcp-timeout` were last run on an earlier version of the adapter.
- Ending a run's descendant processes belongs to [RIG-PLAT-004](../requirements.md#rig-plat-004).
- Decisions are not durable. The session protocol owns that.
