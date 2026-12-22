# Claude Code adapter

**ZH-M0 prototype** · [RIG-PRV-001](../requirements.md#rig-prv-001) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

Observed 2026-12-22 with Claude Code **2.1.356** on **Linux aarch64**, signed in with a claude.ai account. Nothing here applies to another version or host until probed there. Verification matrix entries stay Pending until reviewed.

## Summary

- A Rust host can receive and answer permission requests through a documented CLI flag, [`--permission-prompt-tool`](https://code.claude.com/docs/en/cli-reference). No TypeScript SDK or extra runtime is needed for the adapter.
- The flag and the reply format are documented. The arguments the tool receives are not.
- The documented way to interrupt a turn, SIGINT, ends the process afterwards. Keeping the process alive needs a control message whose format the vendor does not specify.
- Closing the CLI's input does **not** cancel a pending permission request. The host must deny or interrupt first.
- Whether zrig may launch a user's signed-in `claude` is [not settled by the published terms](#terms). That is a product decision.

## Transport

The adapter in [`crates/zrig-provider-claude`](../../crates/zrig-provider-claude) launches the installed binary, unmodified:

```text
claude -p --input-format stream-json --output-format stream-json --verbose
  --include-partial-messages --replay-user-messages --permission-mode manual
  --permission-prompt-tool mcp__zrig__approve --mcp-config <private file>
  --setting-sources user --strict-mcp-config [--model <m>] [--resume <id>]
```

- **Input** is one JSON user message per line. The shape is documented as `SDKUserMessage` in the [Agent SDK reference](https://code.claude.com/docs/en/agent-sdk/typescript); the CLI pages name the format without describing it.
- **Output** is one JSON object per line. The adapter splits on newlines across reads and keeps unrecognised events with their payload.
- **Permission server.** A loopback HTTP [MCP](https://code.claude.com/docs/en/mcp) server inside the host, with a random bearer token in a file only the user can read.
- **Environment.** The child gets an explicit list of variables. Variables describing an enclosing agent session are dropped.
- **Settings.** `user` by default. A trusted workspace gets `user,project,local` and no `--strict-mcp-config`. In the default, the user's own MCP servers are not loaded either.
- The adapter never passes `--bare` or a mode that skips prompts.

Behaviour an adapter has to expect:

- Nothing is printed until the first input. `system/init` then repeats at the start of **every** turn.
- One model message arrives as several `assistant` events with the same `message.id`, one per content block, each before its `content_block_stop`.
- A non-zero exit can follow an interrupted turn. It is not by itself a crash.

## Capability record

**Documented** means the vendor describes it. **Observed** means only that a probe saw it.

| Operation | Support | Basis | Notes |
| --- | --- | --- | --- |
| Streaming with partial messages | Supported | Documented | Text and tool-input deltas |
| Several turns in one process | Supported | Documented | Context carried over |
| Sign-in state | Supported | Documented | `claude auth status --json`, exit 1 when signed out. Also prints email and organisation; the adapter keeps neither |
| Approve or deny a tool call | Supported | Documented | Only calls that would have prompted reach the host |
| Permission request fields `tool_name`, `input`, `tool_use_id` | Supported | **Observed** | Not specified by the vendor |
| Answer a question from the model | Supported | **Observed** | `AskUserQuestion` through the same tool, answers in `updatedInput.answers`. The answer format is documented for the SDK callback, not for this tool |
| Interrupt, process then exits | Supported | Documented | SIGINT. Unix only |
| Interrupt, process stays | Supported | **Observed, undocumented** | `control_request` with subtype `interrupt` |
| Interrupt acknowledgement | Supported | **Observed, undocumented** | `control_response`; only for the control message |
| Resume by session ID | Supported | Documented | Same ID, context kept. Flags must be passed again |
| Pending request asked again after resume | Unsupported | Observed | Not re-asked after SIGINT, SIGTERM or a control interrupt |
| Permission request from a subagent | Unknown | | Not probed |
| Several requests pending at once | Unknown | | Two calls in one response were asked one at a time. Do not assume that holds |
| File-edit approvals | Unknown | | Only Bash and `AskUserQuestion` were probed |
| Input added during a running turn | Unknown | Documented for the SDK | `priority` on the message; not probed |
| Usage and estimated cost | Supported | Documented | On the `result` event. Cost is a client-side estimate |
| Windows, macOS, Linux x86-64 | Unknown | | Not probed. No documented interrupt signal on Windows |
| Signed in with an API key or cloud provider | Unknown | Documented | Not probed: no key was used |

## Probes

Each needs a signed-in `claude` and no API key:

```sh
cargo run -p zrig-provider-claude --example probe -- <name>    # or: all
```

Each runs in an empty temporary directory on the `haiku` model. Apart from `workspace-hooks`, no settings files are loaded. Results below are from claude 2.1.356, Linux aarch64, 2026-12-22.

| Probe | Observed |
| --- | --- |
| `sign-in` | Existing sign-in: `logged_in: true`, `claude.ai`. Empty `CLAUDE_CONFIG_DIR`: `false`, `none`. The real configuration was not touched |
| `streaming` | Text deltas, two turns, the second recalled a word from the first |
| `approval` | Allowed `touch` ran; denied one did not and appears in `permission_denials`. A second answer to either request is refused by the adapter |
| `parallel-approvals` | Two requests, never more than one pending |
| `question` | Chosen option reached the model |
| `interrupt-signal` | Turn ended `aborted_streaming`, then the process exited 0 |
| `interrupt-control` | Acknowledged, turn ended `aborted_streaming`, the same process ran another turn |
| `pending-interrupt` | Late allow refused, tool did not run, turn Interrupted, process later exited 1 |
| `pending-close` | `close` denied the request; tool did not run |
| `pending-stdin-eof` | Process still waiting 8 s after input closed; a late allow **ran the tool** |
| `pending-terminate` | SIGTERM, exit 143. The CLI recorded that the tool "may have run" (it had not). Not re-asked on resume |
| `resume` | Same session ID, word recalled |
| `long-approval` | Allow sent after 330 s was accepted and the tool ran |
| `default-mcp-timeout` | Without a per-server `timeout` the call failed with "The operation timed out" after about 62 s |
| `hook-permission-request` | HTTP hook allowed the call. Its input has no `tool_use_id` |
| `hook-defer` | Turn ended `tool_deferred`; after `--resume` with streaming input the call ran only once input was closed |
| `control-protocol` | `can_use_tool` request answered over stdin |
| `workspace-hooks` | `claude -p` ran a never-trusted directory's `SessionStart` hook with the `project` source. It did not run with `user`, with none, or through the adapter's defaults |

SIGINT while a request was pending was also observed by hand: the CLI cancelled the request, a late allow did nothing, and the turn ended `aborted_tools`.

Traces in [`tests/fixtures`](../../crates/zrig-provider-claude/tests/fixtures) are reduced by hand to synthetic values and replay without an account: `cargo test -p zrig-provider-claude`.

## Approvals

The CLI calls the MCP tool and waits. The reply is one text block holding `{"behavior":"allow"}` or `{"behavior":"deny","message":"..."}`, with no `structuredContent` ([documented](https://code.claude.com/docs/en/errors)).

**Time limits.** An HTTP MCP server's calls are cut off after 60 seconds per request and 5 minutes idle unless raised ([documented](https://code.claude.com/docs/en/mcp)). The adapter sets the server's `timeout` to its approval expiry (24 hours by default) plus a minute. Expiry denies.

**How a request can end.** Answered, cancelled by the CLI (`notifications/cancelled`, observed), interrupted, expired, or session ended. All but an explicit allow deny, and the first one wins.

**What the host does not see.** Calls allowed by the user's own rules or needing no approval run without asking. `permission_denials` also lists calls cancelled by an interrupt, so it does not prove a user refused.

**Alternatives considered:**

| Route | Why not used |
| --- | --- |
| [`PermissionRequest` hook](https://code.claude.com/docs/en/hooks) | Documented and works over HTTP, but carries no `tool_use_id` to tie a decision to a call |
| `PreToolUse` hook returning `defer` | Documented and survives a host restart, but needs a process per answer. Worth revisiting for recovery (ZH-M5) |
| `PreToolUse` hook as a gate | A timed-out or failing hook does **not** block the call unless configured to |
| Control protocol (`--permission-prompt-tool stdio`) | Carries more detail and fits a stdin/stdout interface, but its format is unspecified |

## Unsupported, undocumented, unknown

- **Unsupported:** re-asking a pending request after the process ends.
- **Undocumented and used:** the permission tool's arguments; `AskUserQuestion` answers through that tool; `notifications/cancelled` on interrupt.
- **Undocumented and opt-in:** `Interrupt::ControlMessage` and its acknowledgement. The default documented path is `Interrupt::Signal`.
- **Unknown:** see the Unknown rows above. Also whether an interrupt stops a command already running and its descendants; whether another local session can send messages into a `-p` run (`system/init` reports a messaging socket); resume from a different directory; behaviour at a plan's usage limit.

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

- Not yet behind the `zrig-provider` interface (ZRIG-14). Its draft carries stdin and stdout only, and the permission server needs a second channel.
- `Drop` and `close` kill only the direct child. Managing descendants belongs to [RIG-PLAT-004](../requirements.md#rig-plat-004).
- Sessions have been run live on Linux aarch64 only. CI runs the offline tests on the other hosts, which is not evidence of provider support there.
- Decisions are not durable. The session protocol owns that.
