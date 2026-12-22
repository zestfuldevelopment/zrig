# Claude Code adapter

**ZH-M0 prototype** · [RIG-PRV-001](../requirements.md#rig-prv-001) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

Observed 2026-12-22 with Claude Code **2.1.356** on **Linux aarch64**, signed in with a claude.ai account. Nothing here applies to another version or host until probed there. Verification matrix entries stay Pending until reviewed.

## Summary

- A Rust host can receive and answer permission requests through a documented CLI flag, [`--permission-prompt-tool`](https://code.claude.com/docs/en/cli-reference). No TypeScript SDK or extra runtime is needed.
- The flag and the reply format are documented. The arguments the tool receives are not.
- Keeping the process alive through an interrupt needs a control message whose format the vendor does not specify. The documented SIGINT ends the process.
- Closing the CLI's input does **not** cancel a pending permission request. The adapter withdraws requests before it closes input.
- Commands the model runs **can read the callback token**. They cannot answer a request, but could cancel a real one.
- Whether zrig may launch a user's signed-in `claude` is [not settled by the published terms](#terms). That is a product decision.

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
- **Environment.** Only the variables the adapter names. Those describing an enclosing agent session are left out.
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
| Sign-in state | Supported | Documented | `claude auth status --json`, exit 1 when signed out. Also prints email and organisation; the adapter keeps neither |
| Command approval | Supported | Documented | Only calls that would have prompted reach the host. The arguments `tool_name`, `input` and `tool_use_id` are observed, not specified. **The token can be read by commands the model runs** |
| File change approval | Supported | Documented | Arrives as a tool with its raw input, not as a diff. `Write` probed |
| Questions | Supported | **Observed** | `AskUserQuestion` through the same tool, answers in `updatedInput.answers`. That format is documented for the SDK callback, not for this tool |
| Resume by session ID | Supported | Documented | Same ID, context kept |
| Pending request asked again after resume | Unsupported | Observed | |
| Input added during a turn | Supported | **Observed** | Joins the turn at the next tool result |
| Usage | Supported | Documented; subagent share **observed** | Per turn, cached input counted inside input. The result's `usage` leaves out subagents, so the adapter takes differences of `modelUsage`, a session total. The first turn of a resumed run has nothing to subtract and leaves subagents out |
| Permission request from a subagent | Supported | **Observed** | Its tool call appears in the stream |
| Several requests pending at once | Unknown | | Two calls in one response were asked one at a time. Do not assume that holds |
| Windows, macOS, Linux x86-64 | Unknown | | Not probed |
| Signed in with an API key or cloud provider | Unknown | | Not probed: no key was used |

## Probes

Each needs a signed-in `claude` and no API key:

```sh
cargo run -p zrig-provider-claude --example probe -- <name>    # or: all
```

Each runs in an empty temporary directory on the `haiku` model with no settings files loaded, except where the probe is about settings. The probe plays the host. Results are from claude 2.1.356, Linux aarch64, 2026-12-22.

| Probe | Observed |
| --- | --- |
| `sign-in` | Existing sign-in: signed in. Empty `CLAUDE_CONFIG_DIR`: signed out, exit 1. The real configuration was not touched |
| `signed-out` | The turn failed with "Not logged in" |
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
- A `400` answer to the permission call: the model got a tool error, nothing ran, and later calls still reached the endpoint.
- Across three turns and a resume, `modelUsage` kept adding up, and `usage` matched the turn's own model calls, without its subagent's.

Traces in [`tests/fixtures`](../../crates/zrig-provider-claude/tests/fixtures) are recorded by the probes, reduced to synthetic values (`ZRIG_TRACE_DIR`), and replay without an account: `cargo test -p zrig-provider-claude`. Token counts, reasoning text and subagent reports are replaced by placeholders.

## Approvals

The CLI calls the MCP tool and waits. The reply is one text block holding `{"behavior":"allow","updatedInput":...}` or `{"behavior":"deny","message":"..."}`, with no `structuredContent` ([documented](https://code.claude.com/docs/en/errors)). Only "allow once" and "deny" are offered. Nothing saves a rule or changes the permission mode.

**Matching requests to calls.** Because commands the model runs can reach the endpoint, the adapter shows a request only when its ID, tool name and input match a tool call already in the stream, and only once per call. In every recorded trace the call came first. A request with no matching call is refused when the turn ends. What this cannot stop: a forged cancellation closes a real request, and an exact copy of a real call can take its place, in which case the real one is refused. Both end in "not allowed".

**Sandbox.** Claude Code's [Bash sandbox](https://code.claude.com/docs/en/sandboxing) is off by default and any settings layer can turn it on. The adapter asks the running CLI with the `get_settings` control request, which is **undocumented** for this transport, at start and again for each permission call, because a change to a settings file was picked up within 0.2 s.

The first reading is the run's declared sandbox in `SessionReady`:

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

A change during the run is also reported as a warning. Not observed: a sandbox actually running (this host lacks `socat`), so the "Yes" row is tested by hand-built input only; and managed settings, which the vendor ranks above all others.

**Time limits.** An HTTP MCP server's calls are cut off after 60 seconds per request and 5 minutes idle unless raised ([documented](https://code.claude.com/docs/en/mcp)). The adapter sets the server's `timeout` to 24 hours. It has no clock: a host that expires a request withdraws it.

**How a request can end.** Answered, withdrawn by the host, cancelled by the CLI (`notifications/cancelled`, observed), refused at shutdown, or the run ended. Only an explicit allow lets the call run. After an interrupt the adapter refuses answers and lets the CLI withdraw its own request.

**What the host does not see.** Calls allowed by the user's own rules or needing no approval run without asking.

**Alternatives considered:**

| Route | Why not used |
| --- | --- |
| [`PermissionRequest` hook](https://code.claude.com/docs/en/hooks) | Documented and works over HTTP, but carries no `tool_use_id` to tie a decision to a call |
| `PreToolUse` hook returning `defer` | Documented and survives a host restart, but needs a process per answer. Worth revisiting for recovery (ZH-M5) |
| `PreToolUse` hook as a gate | A timed-out or failing hook does **not** block the call unless configured to |
| Control protocol (`--permission-prompt-tool stdio`) | Carries more detail and needs no endpoint, so no token for commands to read, but its format is unspecified |

## Unsupported, undocumented, unknown

- **Unsupported:** re-asking a pending request after the process ends; streamed tool output.
- **Undocumented and used:** the permission tool's arguments; `AskUserQuestion` answers through that tool; `notifications/cancelled`; the `interrupt` and `get_settings` control requests.
- **Unknown:** see the Unknown rows above. Also background commands and descendants after an interrupt; whether another local session can send messages into a `-p` run (`system/init` reports a messaging socket); resume from a different directory; behaviour at a plan's usage limit.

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

**Open decision for the maintainers.** None of these pages says whether a local, open-source tool may launch the user's own, already signed-in, unmodified binary on their subscription. The adapter offers no sign-in, reads no credential, and passes the user's environment through; that does not answer the question. The Help Center wording acknowledges plan use of `claude -p`; the Consumer Terms require explicit permission for automated access outside an API key. An API key or cloud provider sign-in avoids the question for those users. Asking Anthropic would settle it.

## Limits of this prototype

- Sessions have been run live on Linux aarch64 only. CI runs the offline tests on the other hosts, which is not evidence of provider support there.
- The probe is the only host that has driven the adapter. No session host has.
- Ending a run's descendant processes belongs to [RIG-PLAT-004](../requirements.md#rig-plat-004).
- Decisions are not durable. The session protocol owns that.
