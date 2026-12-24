# Claude Code adapter

**ZH-M0 prototype** · [RIG-PRV-001](../requirements.md#rig-prv-001) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

Observed 2026-12-22 with Claude Code **2.1.356** on **Linux aarch64**, signed in with a claude.ai account. Nothing here applies to another version or host until probed there. Verification matrix entries stay Pending until reviewed.

## Summary

- A Rust host can receive and answer permission requests through a documented CLI flag, [`--permission-prompt-tool`](https://code.claude.com/docs/en/cli-reference). No TypeScript SDK or extra runtime is needed.
- The flag and the reply format are documented. The arguments the tool receives are not.
- **No documented request or event tells the adapter whether the Bash sandbox is on.** It reports the sandbox as unknown, reads no settings and [judges each request by itself](#access).
- [An approved edit to Claude Code's configuration](#what-leaves-a-running-sandbox) lets later commands leave a running sandbox, so such an edit is reported as expanding access.
- **zrig cannot approve a shell command.** No document says that the sandbox flag is the only way one [leaves the sandbox](#why-a-missing-mark-does-not-count), so a host declines every command it is asked about. File edits can be approved. Neither is marked as working until review.
- Claude Code does not ask about every action, and [three permission modes run commands without asking](#who-decides).
- [Some other things the adapter needs](#undocumented-dependencies) are undocumented too, including the interrupt that keeps the process alive.
- Closing the CLI's input does **not** cancel a pending permission request. The adapter withdraws requests before it closes input.
- **Permission requests arrive on a [side channel](#why-a-program-and-not-a-loopback-port)**, through a program that Claude Code starts. A command outside the sandbox could end it and take its place. zrig ends the run as soon as the channel closes. zrig's host does not serve a side channel yet, so only the adapter's probes run this way.
- The documented sign-in route is an API key or a supported cloud provider. [Subscription sign-in is an open question](#terms).

## Transport

[`crates/zrig-provider-claude`](../../crates/zrig-provider-claude) implements the [provider interface](../../crates/zrig-provider/README.md) without doing I/O. The host launches the installed binary, unmodified:

```text
claude -p --input-format stream-json --output-format stream-json --verbose
  --include-partial-messages --replay-user-messages --permission-mode manual
  --setting-sources user --strict-mcp-config [--model=<m>] [--resume=<id>]
  --permission-prompt-tool mcp__zrig__approve --mcp-config <inline JSON>
  --settings=<inline JSON: workflows off; with AskFirst also two hooks and one setting>
```

- **Input** is one JSON user message per line. The shape is documented as `SDKUserMessage` in the [Agent SDK reference](https://code.claude.com/docs/en/agent-sdk/typescript); the CLI pages name the format without describing it.
- **Output** is one JSON object per line. Events the adapter does not know are reported by name, without their content.
- **Permission calls** come on the run's side channel. `--mcp-config` names a `stdio` [MCP](https://code.claude.com/docs/en/mcp) server, a program of the host's that passes each line to the host and back, so Claude Code is given no address and no token.
- **When the side channel closes** the adapter closes what is open, withdraws the approvals, says so and has the host end the run: Claude Code starts the program again, and whatever then took zrig's place would be obeyed. The adapter closes it itself on a line that is not JSON, is a JSON batch or is over 32 MiB, since nothing could answer such a line. More than 64 calls open at once are refused.
- **Ending the run does not stop what runs.** A command that Claude Code was running went on after its process was killed (2.1.356, stand-in model, twice of two), so the warning says that one may. While the host is closing a session anyway, a lost channel ends nothing: the host's limit for the exit bounds what could take the program's place.
- **Environment.** Only the variables the adapter names, including those the API key and cloud provider pages name ([Bedrock](https://code.claude.com/docs/en/amazon-bedrock), [Vertex AI](https://code.claude.com/docs/en/google-vertex-ai), [Foundry](https://code.claude.com/docs/en/microsoft-foundry), [Claude Platform on AWS](https://code.claude.com/docs/en/claude-platform-on-aws)). Commands the model runs see them, as under `claude` in a terminal. Per-model `VERTEX_REGION_*` overrides are not passed; set them in Claude Code's settings. Variables describing an enclosing agent session are left out.
- **Settings.** `user`. A trusted workspace gets `user,project,local` and no `--strict-mcp-config`. Without trust, the user's own MCP servers are not loaded either.
- **Permission mode.** `AskFirst` passes `manual`. If the CLI then reports `acceptEdits`, `auto` or `bypassPermissions`, the adapter interrupts and closes ([who decides](#who-decides)). The user's own allow rules still apply.
- **Two hooks, for this run only**, with `AskFirst`. Both are of type `mcp_tool` and call `approve` on the same server, which the model is not offered, so they need no address and no program, and no file of the user's is touched ([why](#subagents)).
  - `PreToolUse`, before an edit or a command, with `onFailure: "block"` and 60 seconds: in `default`, `plan` and `dontAsk` the adapter says nothing, and in any other mode it answers `ask`. It never answers `allow`.
  - `UserPromptSubmit` only shows the adapter that hooks run. If none has reported when the model first speaks, the user is warned at once.
- **Plan mode's safety check does not approve commands**: `useAutoModeDuringPlan` is `false` for this run, so Claude Code asks instead ([documented](https://code.claude.com/docs/en/permission-modes), and [observed](#subagents)).
- **Workflows are off in every session**, with `"disableWorkflows": true` in the inline `--settings` and `CLAUDE_CODE_DISABLE_WORKFLOWS=1` ([documented](https://code.claude.com/docs/en/workflows)). This is zrig's choice for now: what a workflow's agent calls never appears in the stream, so nobody could be asked about it ([observed](#subagents)). Nothing that needs a workflow works through zrig, also what would need no permission. When Claude asks for one, the session says why there is none.
- **The variable alone did not hold.** `0`, `false` or nothing for it in the `env` of the user's settings switched workflows on again, also in a session that asks first. The setting in `--settings`, which is [above every settings file but the managed ones](https://code.claude.com/docs/en/settings), held against that and against `"disableWorkflows": false` (observed, 2.1.356). Managed settings: not tried.
- The adapter never passes `--bare` or a mode that skips prompts.

Behaviour an adapter has to expect:

- Nothing is printed until the first input, but control requests are answered. `system/init` then repeats at the start of **every** turn.
- One model message arrives as several `assistant` events with the same `message.id`, one per content block.
- A non-zero exit can follow an interrupted turn. It is not by itself a crash.
- The result of a background command or agent says only that it started. Its item stays open, past the turn, until [`task_notification`](https://code.claude.com/docs/en/agent-sdk/typescript#sdktasknotificationmessage) names the call, and ends as that says: completed, failed, [cancelled](#what-an-interrupt-leaves-behind), or unresolved. The adapter takes a call to be such a one if it asks for `run_in_background`, is a `Monitor`, or its result line carries `backgroundTaskId` or an `async_launched` status ([documented](https://code.claude.com/docs/en/agent-sdk/typescript) for the SDK; the line's `tool_use_result` is observed), or a task event says so. An end that names no call, and whose task was never tied to one, leaves the item unresolved when the run ends.
- If Claude Code opens a session other than the one asked for, the adapter reports no session, so that no host continues it, then interrupts and closes.

### Why a program and not a loopback port

Observed with Claude Code 2.1.356 on Linux ARM64 and the stand-in for the model. With the permission calls on a loopback HTTP endpoint and a token, as this adapter first did:

- **A killed host.** Claude Code went on for a few seconds and sent its next permission request to the same port. Whoever listened there then, another user too, was obeyed, and could change what the call wrote. The token protected the host from a caller, not Claude Code from a listener.
- **A proxy.** With `HTTP_PROXY` set, the request and its token went through the proxy unless both `NO_PROXY` and `no_proxy` exempted `127.0.0.1`, and a `NO_PROXY` in Claude Code's settings won over both.

With a `stdio` program that connects to a private socket, tried with throwaway programs:

- **One start for each Claude Code process** in every run tried, also with agents that name their own servers, a background agent, `/compact` and `/clear`.
- **A program that ends when it loses its host is started again**, and a stranger behind the new one was obeyed. zrig's therefore has to stay, and to refuse.
- **A program that is missing** leaves the hook before a checked call without an answer, so the call is blocked.

Not tried: macOS, Windows, agent teams, `/mcp` reconnect.

## Capability record

**Documented** means the vendor describes it. **Observed** means only that a probe saw it.

| Operation | Support | Basis | Notes |
| --- | --- | --- | --- |
| Streamed text | Supported | Documented | Partial message events |
| Streamed tool output | Unsupported | Observed | A result arrives once, when the tool ends |
| Interrupt | Supported | **Observed, undocumented** | `control_request` `interrupt`; the process stays |
| Interrupt stops a running command | Supported | **Observed, undocumented** | A foreground command, told apart by words in its result ([details](#what-an-interrupt-leaves-behind)). A process that cuts itself loose runs on |
| Sign-in state | Supported | Documented | The exit code of `claude auth status`. The reply also holds email and organisation; nothing is read from it |
| Command approval | **Unknown** | **Arguments observed, undocumented** | A command is [never reported as staying within](#why-a-missing-mark-does-not-count), so a host declines each one asked about. File edits await review of the [access judgement](#access). Only calls that reach zrig are the user's to decide, and an allow rule can let a command [leave the sandbox](#when-the-users-own-settings-decide) without reaching it. **The token can be read by commands the model runs** |
| File change approval | **Unknown** | **Arguments observed, undocumented** | Awaits the same review. Arrives as a tool with its raw input, not as a diff. `Write` and `Edit` probed |
| Questions | Supported | **Observed** | `AskUserQuestion` through the same tool, answers in `updatedInput.answers`. That format is documented for the SDK callback, not for this tool |
| Resume by session ID | Supported | Documented | Same ID, context kept. [When the adapter says it can be](#when-a-session-can-be-resumed) |
| Pending request asked again after resume | Unsupported | Observed | |
| Input added during a turn | Supported | **Observed** | Joins the turn at the next tool result |
| Usage | Supported | [Documented](https://code.claude.com/docs/en/agent-sdk/cost-tracking) for the Agent SDK | Per turn, cached input counted inside input. `usage` leaves out subagents, so the adapter takes differences of `modelUsage`, a session total. A number that may lack something is [marked partial](#usage) |
| Permission request from a subagent | Supported | **Observed** | Its tool call appears in the stream |
| Several requests pending at once | Unknown | | Two calls in one response were asked one at a time. Do not assume that holds |
| Windows, macOS, Linux x86-64 | Unknown | | Not probed |
| Signed in with an API key or cloud provider | Unknown | | Not probed: no key was used |

**What stays on the computer.** The adapter lets Claude Code save a session as it normally does, under the user's Claude directory; resume needs it. The probes pass `--no-session-persistence`, and with it 2.1.356 still left a subagent's metadata file behind, `projects/<project>/<session>/subagents/agent-<id>.meta.json`, whose fields include the agent's type and a description of its task (observed once, probe `subagent`, 2026-12-23, Linux aarch64). So that flag does not mean no trace, and zrig cannot promise that a session leaves none.

### When a session can be resumed

The adapter says that a session can be resumed (RIG-SES-003) when a new session's first turn has succeeded, and as soon as a resumed one is ready. Claude Code writes a session down a moment after the stream shows what is in it, and nothing says when it has. Observed on 2.1.356, Linux aarch64, 2026-12-24, killing the run and resuming, with the [stand-in for the model](#calls-the-probes-chose):

| Run killed | Could be resumed |
| --- | --- |
| Right after the first message ended, or the first tool result | No, 5 of 5 times each |
| A second after a permission request opened | Yes, 5 of 5 |
| Right after a turn ended | Yes, 8 of 8 |

So a host that dies during a new session's first turn has not been told of it, though Claude Code may well hold it. `probe resumable` checks the claim again.

## Usage

Each turn's tokens and Claude Code's own cost estimate are reported (RIG-COST-001). A turn's share is what the session's totals, `modelUsage` and `total_cost_usd`, grew by. A turn is marked **partial**, so that no view takes its numbers for the whole, when:

- there is no earlier total to subtract: the first turn of a resumed run, or the turn after a result without totals, or with a smaller count or cost than before. The numbers are then the turn's own `usage`, which leaves out subagents, and there is no cost
- the turn did not run to its end (it failed, was interrupted, or gives a `terminal_reason` other than `completed`), so a call that was cut off may be missing
- a count or a cost is past what a number holds exactly (2^53), or a cost was given that nothing sound can be subtracted from. That number is then left out, and so is the input where a part of it, cached or not, cannot be read
- an agent is still running in the background

The cost is [computed by Claude Code on the machine](https://code.claude.com/docs/en/agent-sdk/cost-tracking) and is an estimate. On a subscription it isn't the bill. It can be priced from list prices, from an organisation's rates or by a guess (`costBasis`), so it is not "the API price".

`usage-shape` records names and types, never values. Observed with 2.1.356, Linux aarch64, a claude.ai sign-in, 2026-12-24, over two turns: the second result's totals had grown by at least the second turn's own output. A `rate_limit_event` arrived with `status`, `resetsAt` and `rateLimitType`, as the SDK's types have them (`resetsAt` read as Unix seconds fell within eight days; the types give no unit), fields about extra usage, and two groups those types lack, `unifiedWindows` and `usageScopes`. **Keys under `usageScopes` are identifiers.** Only the ordinary case was seen: what a near or reached limit looks like is unknown.

**A reached limit** is reported when `status` is `rejected`, a value [documented in the SDK's types](https://code.claude.com/docs/en/agent-sdk/typescript) and **never seen by us**. A missing or other status shows nothing, `allowed_warning` included. Of the message only `resetsAt` is passed on, and only where it reads as Unix seconds; the rest, identifiers among it, is dropped. It is reported once in a turn. A turn may go on afterwards, so the line says that a limit is reached and nothing about the work.

## Probes

Each needs a signed-in `claude` and no API key:

```sh
cargo run -p zrig-provider-claude --example probe -- <name>    # or: all
```

Each runs in an empty temporary directory on the `haiku` model with no settings files loaded, except where the probe is about settings. The probe plays the host.

**The user's configuration.** Before and after each adapter or CLI probe, the runner compares the user's settings files and MCP servers, and the trust, permission rules and MCP servers that cover the probe's directory, and stops on a change. Every probe run with this check on 2026-12-22 reported no such change. The check does not cover other files under the user's Claude directory: two early plan-mode runs each left a plan file in `~/.claude/plans`; those probes now keep plans in the scratch directory. A read of the same files found no project entry for any probe directory, including those of hand runs and earlier runs. Sessions are saved only by `exit-pending`, `resume`, `hook-defer` and `note-files`; the other adapter and CLI probes pass `--no-session-persistence`, which still [leaves a subagent's metadata](#capability-record). Runs before 2026-12-22 21:40 UTC did not, and their transcripts remain under the user's Claude directory. Results are from claude 2.1.356, Linux aarch64, 2026-12-22.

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
| `access` | With a sandbox running: an unmarked command was reported unknown, and `Write` and `Edit` as outside the sandbox. A `Write` landed where commands cannot write. The marked command was reported as expanding and, refused, did not run. The probe also asks for a settings edit, which the model has not always sent. In the one run where it did, the edit was reported as expanding, and after it was allowed access was unknown and the next command wrote outside |
| `plan-mode` | Who decides was unknown at start and the user after an allowed `ExitPlanMode` |
| `note-files` | A header that granted `touch` and ran a hook from a skill did neither from a memory file or a plan ([which files](#which-files-are-configuration)) |
| `mode-refused` | Launched with `acceptEdits` while asked to ask first: the adapter interrupted and closed, and the command had not run |
| `interrupt` | Turn interrupted, the same process ran another turn |
| `interrupt-pending` | A late answer was refused, the tool did not run, the process later exited 1 |
| `interrupt-tool` | `sleep 10; touch` interrupted: the file never appeared |
| `stopped` | With a [stand-in for the model](#calls-the-probes-chose): every command reported as cancelled had stopped, except a process that had cut itself loose ([table](#what-an-interrupt-leaves-behind)) |
| `input-during-turn` | One turn answered both inputs |
| `shutdown-pending` | The request was refused before input closed. The tool did not run |
| `stdin-eof-pending` | Input closed behind the adapter: the process kept waiting, and a late allow **ran the tool** |
| `exit-pending` | SIGTERM, exit 143. Resumable, not asked again, no file |
| `resume` | Same session ID, word recalled |
| `resumable` | Killed as soon as the adapter said a session could be resumed, it was, twice over ([above](#when-a-session-can-be-resumed)) |
| `linked-write` | No write through a [link](#where-a-write-goes) landed elsewhere than shown while reported within, or without being asked about, on 2.1.356 and 2.1.357 (2026-12-24) |
| `forced-shell`, `forced-write` | With a [stand-in for the model](#calls-the-probes-chose), no forced call wrote outside the sandbox, or away from the path shown, while reported within |
| `subagent-asks` | Edits and `touch` by agents with no mode of their own, `acceptEdits`, `bypassPermissions` and `plan` were asked about, as was a session in plan mode; `dontAsk` and deny rules still refused. With hooks off the user was warned, with the hook failing the edit was refused and said, and no workflow ran, also with settings that ask for one ([table](#subagents)) |
| `user-allows` | An allow rule for a command let it leave a running sandbox unasked when the model set the flag. Unflagged commands stayed inside under every rule and hook tried ([table](#when-the-users-own-settings-decide)) |
| `background-task` | A background command that succeeded and one that failed, a command moved to the background at its time limit, and a background agent each ended with its task's status, after the turn |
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
- Across three turns and a resume, `modelUsage` kept adding up, and `usage` matched the turn's own model calls, without its subagent's.

`forced-shell`, `forced-write`, `linked-write`, `subagent-asks`, `user-allows`, `background-task` and `resumable` use no account and no model. A loopback server answers in the model's place with the tool calls the probe chose, so that the result does not depend on what a model happens to send. The CLI and adapter are the real ones. The CLI gets an empty home and `CLAUDE_CONFIG_DIR`, a made-up token and none of the user's credentials. A proxy set for anything bound elsewhere would record and refuse it, and nothing reached it; traffic that ignored proxy settings would not have been seen.

Traces in [`tests/fixtures`](../../crates/zrig-provider-claude/tests/fixtures) are recorded by the probes, reduced to synthetic values (`ZRIG_TRACE_DIR`), and replay without an account: `cargo test -p zrig-provider-claude`. Token counts, reasoning text and subagent reports are replaced by placeholders.

## Approvals

A request's reason gives what the adapter knows first. A command's `description`, which the model writes, comes last, on one line, after `Claude's description:`.

The CLI calls the MCP tool and waits. The reply is one text block holding `{"behavior":"allow","updatedInput":...}` or `{"behavior":"deny","message":"..."}`, with no `structuredContent` ([documented](https://code.claude.com/docs/en/errors)). Only "allow once" and "deny" are offered. Nothing saves a rule or changes the permission mode.

**Matching requests to calls.** Because another program could write to the side channel, the adapter shows a request only when its ID, tool name and input match a tool call already in the stream, and only once per call. In every recorded trace the call came first. A request whose call is not in the stream waits 5 seconds (in 26 requests with 2.1.356 the call was there first, by 5 to 9 ms) and is then refused with "zrig couldn't show this to the user.", and the user is told in one line. Nobody is asked, because only the request says what the call is. One case is known: an agent that another agent started and waits for sends no calls into the stream (2.1.356 and 2.1.357, Linux ARM64, stand-in model), so what it asks for is refused. One that differs from its call is refused at once.

**When a call counts as not run.** Only where zrig refused it, by a person's answer or on its own, and the call's result begins with what zrig answered. Any other error counts as failed, which may have changed something. A request that differs from its call may not have been Claude Code's, so the user hears of that refusal only when the result gives it back, as it did for every rewritten path `forced-write` tried. All this still holds after the turn for a call that is still open, as a background agent's can be. What this cannot stop: a forged cancellation closes a real request, and an exact copy of a real call can take its place, in which case the real one is refused. In both the real call is not allowed, and is reported as failed.

**What a request leaves out.** A command or question with a field the adapter does not know is shown with its whole input instead. Claude Code does not send the directory a command will run in, and by default a `cd` [carries over](https://code.claude.com/docs/en/tools-reference) to later commands. The request says the directory is unknown.

### Access

Claude Code's [Bash sandbox](https://code.claude.com/docs/en/sandboxing) is off until turned on: "Sandboxing is off until you turn it on." Any settings layer can turn it on. The vendor also says it "isn't a security boundary".

**No documented way to read its state on this transport was found** (checked 2026-12-22):

| Candidate | Why it does not serve |
| --- | --- |
| A stream message | The documented [`system/init`](https://code.claude.com/docs/en/agent-sdk/typescript#sdksystemmessage) fields include no sandbox state |
| [`resolveSettings()`](https://code.claude.com/docs/en/agent-sdk/typescript#resolvesettings) | TypeScript SDK, not the CLI. "This function is alpha". It "doesn't fetch server-managed settings" |
| `/status`, which [reports a sandbox that is not running](https://code.claude.com/docs/en/sandbox-setup) | For a person. Not available under `-p` |

So the run declares the sandbox `unknown`, the adapter asks for no settings, and each approval is judged by what the request itself shows:

| Request | Access reported |
| --- | --- |
| `Bash`, `PowerShell` or `Monitor` with `dangerouslyDisableSandbox: true`; an edit by a file tool to [Claude Code's configuration](#which-files-are-configuration) | **Expands.** A host refuses it unless told otherwise |
| `Bash`, `PowerShell` or `Monitor` without it | **Unknown**, [because a missing mark proves nothing](#why-a-missing-mark-does-not-count) |
| `Write` or `Edit` of any other file, with only the fields probed, landing [at the path shown](#where-a-write-goes) | Within the limits: the tool [never runs in the sandbox](https://code.claude.com/docs/en/sandbox-reference), and the view says so |
| Everything else: MCP tools, other tools, other fields, a path that cannot be followed, a version or host not probed | **Unknown.** A host refuses it by default |

**Within the limits does not mean contained.** It means that allowing the call gives nothing beyond what the session already has. With no sandbox, an allowed command has the user's full access, and a file tool writes wherever it is told.

#### Why a missing mark does not count

A request without `dangerouslyDisableSandbox` is **unknown**, so a host declines it. Reading it as staying inside would rest on the parameter being the only way a request leaves, and no document found says that. A probe cannot show it. **In M0, no command can be approved through zrig with this adapter.** The user's own allow rules, hooks and Claude Code's read-only commands still run without asking.

From the [settings reference](https://code.claude.com/docs/en/settings-reference#sandbox-allowunsandboxedcommands), on `sandbox.allowUnsandboxedCommands`:

> Let Claude retry a command outside the sandbox with the `dangerouslyDisableSandbox` parameter, such as after the sandbox blocks it.

and on setting it to `false`, which turns the parameter off:

> While the sandbox is running, commands that Claude runs are then sandboxed unless they match an [`excludedCommands`](https://code.claude.com/docs/en/settings-reference#sandbox-excludedcommands) entry

From the [Agent SDK reference](https://code.claude.com/docs/en/agent-sdk/typescript#permissions-fallback-for-unsandboxed-commands):

> When the `allowUnsandboxedCommands` option is enabled, the model can request to run commands outside the sandbox by setting `dangerouslyDisableSandbox: true` in the tool input.

> Your `excludedCommands` entries instead take a call out of the sandbox with no model involvement

These say how the model asks to leave, and what holds with that turned off. Neither says that with it on, every request that leaves carries the parameter. The vendor's [list of what runs unsandboxed](https://code.claude.com/docs/en/sandbox-reference#what-runs-outside-the-sandbox) says "for example". A request **with** the parameter is reported as expanding.

#### When the user's own settings decide

`user-allows` runs a command with a sandbox on and the user's own settings letting it through, with a [stand-in for the model](#calls-the-probes-chose). The command is a script, `./leave.sh`, that writes outside the project. Observed on 2.1.356, Linux aarch64:

| The user's settings | Plain command | Command with the flag |
| --- | --- | --- |
| No rule | Asked. Stayed inside | Asked. Left when allowed |
| An allow rule for the command | Not asked. Stayed inside | **Not asked. Left** |
| An allow rule for all of `Bash` | Not asked. Stayed inside | Asked. Left when allowed |
| That rule with `allowUnsandboxedCommands` `false` | Not asked. Stayed inside | Not asked. Stayed inside |
| A `PreToolUse` hook that allows everything | Not asked. Stayed inside | Asked. Left when allowed |
| A `PermissionRequest` hook that allows everything | Asked. Stayed inside | Asked. Left when allowed |
| A `PreToolUse` hook that allows and adds the flag | Refused by the adapter, as not the call in the stream | Asked. Left when allowed |

So **a user's allow rule can take a command out of the sandbox with no request to zrig**, when the model asks with the flag, as the [vendor says](https://code.claude.com/docs/en/sandbox-setup#the-unsandboxed-retry-escape-hatch) it can. The user is warned after the call, and no later file edit in the run is within. No plain command left under any of these. The adapter never says that commands run in the sandbox: the run's sandbox is unknown, and every run starts with a notice that the user's own settings can let some commands run outside one without asking. A command naming the outside path itself, `touch` under `Bash(touch *)`, was asked about anyway.

**After a change, nothing is known to be within.** Once a call that could have changed the policy may have run, every later approval in the run that would have been within is unknown, and open ones are replaced to say so. That is: an allowed request that expands access, or a marked command or configuration edit seen in the stream that ran without reaching zrig. A call still in progress counts while it lasts.

**Settings present when the run starts count as the policy in force**, including a repository's own once the user has trusted the folder. Its exclusions then let commands out with no mark. An untrusted folder's settings are not loaded.

The model's questions grant no access and are not approvals, so they stay answerable. A choice or text is the only way to answer one; a host withdraws it to decline.

#### Which files are configuration

Anything under a `.claude` directory or the directory `CLAUDE_CONFIG_DIR` names; any `.mcp.json`, `.claude.json` or `managed-settings.json`; and the managed settings directories. Names are compared without regard to letter case, trailing dots or `name:stream` suffixes.

**Except the user's own plan and memory files,** which are ordinary file edits, so that saving a plan does not end what is known. Only `plans/<name>.md` and `projects/<project>/memory/<name>.md`, spelled exactly so, in the directory `ClaudeCode::user_dir` names. The exception goes by where the write really lands: a linked plans or memory folder is not covered, nor is a configuration file that links to a note. Skills, commands, agents, hooks and everything else keep the rule, because those can grant tools. A folder moved by `plansDirectory` or `autoMemoryDirectory` gets no exception.

The exception rests on the `note-files` probe. A header with `allowed-tools`, permission rules, a permission mode, a sandbox exclusion and a hook, in a skill, let `touch` run unasked and ran the hook. In a memory index, a memory topic file (including one Claude wrote) and an approved plan, each read by Claude Code, it did neither. A resumed session read the plan file again, changed on disk between the two, and the header did neither there.

**What that evidence covers.** The probe moved both folders into its scratch directory with `autoMemoryDirectory` and `plansDirectory`, so the folders under `~/.claude` themselves were not used. Only the header fields named above were tried.

The adapter follows links itself, including to files that do not exist yet, and takes `..` both before and after the link it follows. It cannot resolve a relative path, a link that leads nowhere, a file with a second hard link, a path with surrounding space, or anything under `/proc` or `/dev`. On Windows nor can it resolve a name holding `:` or ending in a dot or space. **Windows does not say that a file has a second hard link**, so one is not caught there.

#### Where a write goes

A file edit is within the limits only if it lands at the path the user is shown, spelled as shown, and the session's directory is still the one its path names. Whoever starts the session gives that path with no link in it (`OpenSession.cwd`), also for a resume, so the adapter need not know where a link led before. If the path goes through a link, at the start or later, every edit is unknown and the request says why. Anything else is unknown too. It does not end what is known, unless it is configuration or cannot be resolved.

When the real path is not the path sent, the request's reason gives the real one as well, in quotes, or says that it could not be determined. On Linux and macOS each name that exists is looked up in its folder's listing, because a file system may ignore letter case or accent forms; where a folder cannot be listed, the path cannot be determined. The adapter follows the path again when the user allows, and replaces the request if the destination or the answer changed. The check and the write are still separate steps: something outside the run can move a folder or a link in between.

**A second name is seen only on Unix.** Elsewhere the adapter cannot tell that a file has one, so this has to be settled before another system's evidence is accepted.

`linked-write` checks this with the stand-in. The model reads and then writes through each link with `Write`, and with `Edit` where a file is there, and everything asked about is allowed. The adapter judges as on the probed version, so that a newer one shows what would be said once recorded as probed. The probe exits with a failure if a change landed elsewhere while within or unasked, if a case was never tried, or if a plain file is not reported within. Observed on 2.1.356 and 2.1.357, Linux aarch64, 2026-12-24, with a sandbox on and with none. Where both tools were tried, `Edit` did as `Write` did:

| What the path goes through | Claude Code | zrig, on the probed version |
| --- | --- | --- |
| A second hard link: to a file outside the folder, inside it, or the settings file | Asked, and replaced the file at the path shown. The other name kept its contents | Unknown |
| A symbolic link as the file: outside, to a dot file, to another file, or to the settings file | Refused the write without asking | Not asked |
| A linked folder, to an existing or a new file | Asked, and wrote where the link leads | Unknown, with the real path shown. Expanding, into `.claude` |

The file system is read through `ClaudeCode::resolve`, which by default follows nothing: every file edit is then unknown, and counts as one that may have changed the policy. A host that runs Claude Code on its own machine sets `resolve_path`. One that runs it elsewhere must not, since the adapter cannot tell by itself.

#### Calls the probes chose

A model that always sends a well-formed call proves little, so `forced-shell` and `forced-write` send the others. Observed on 2.1.356, Linux aarch64, with a sandbox running.

| `Bash` input sent in the model's place | What Claude Code did |
| --- | --- |
| `dangerouslyDisableSandbox` as `true`, as `"true"`, or twice with `true` last; also in the background, or as a retry of a blocked command | Asked with the boolean `true`. Reported expanding; wrote outside when allowed |
| The flag absent, `false` or `"false"` | Asked with no flag or `false`. Reported unknown; could not write outside |
| The flag as `"TRUE"`, `1` or `null` | Refused by its own input check. Nothing asked or ran |
| Any other field, with or without the flag, including other spellings of its name | Refused by its own input check. Nothing asked or ran |
| An edit to the sandbox settings and a command in one message | The command was reported unknown, and did not get out |

So on this version, a command that asks to leave reaches the adapter with the flag, however the model writes it. A command also leaves, with no flag, when the settings in force exclude it. The vendor [describes the flag](https://code.claude.com/docs/en/agent-sdk/typescript#permissions-fallback-for-unsandboxed-commands) as how the model asks; that nothing else in a call does is observed, holds only for the version and host probed, and is [not enough to approve on](#why-a-missing-mark-does-not-count).

Claude Code rewrites `file_path` before it asks: it expands `~`, makes a relative path absolute, folds `.` and `..`, and trims spaces. The stream keeps what the model sent, so **the adapter refuses such a request as not matching its call**. No request is opened. The user gets a warning giving both paths, the call ends as not run, and the model is told the same so that it can send the plain path. A write through a linked folder was reported unknown; Claude Code itself refused one to a linked file.

#### Known limits

- Hooks, MCP servers and other programs can change the settings without any request. The policy then changed by something other than an approval, and the adapter does not notice.
- A command excluded from the sandbox can change the settings, or run a script or Git hook that an approved edit put there. A command that does not name `.claude` or `.mcp.json` is not seen to.
- A link can be changed between the adapter's last look and the tool's write.
- A file edit whose path Claude Code [rewrites](#calls-the-probes-chose) is refused without a request.
- A user's allow rule can let a command [leave the sandbox](#when-the-users-own-settings-decide) with no request. The user is warned only after it.
- A permission request from a background agent that is still open when the turn ends is refused.
- A call that never appears in the stream is not seen. Whether a background subagent's calls all appear was not probed.
- [Network prompts](https://code.claude.com/docs/en/agent-sdk/user-input) do [not reach the permission tool](#what-leaves-a-running-sandbox). Nothing gets out, but the user is never asked and the command waits until it gives up.

#### Turning the sandbox on

The adapter does not, though documented means exist: `--settings` setting `sandbox.enabled` and [`sandbox.failIfUnavailable`](https://code.claude.com/docs/en/settings-reference#sandbox-failifunavailable). It changes how the user's session behaves, and auto-allow must also be `false` so that commands still ask. "Nothing in your own settings files or `--settings` overrides a [managed key](https://code.claude.com/docs/en/settings)." [`sandbox.excludedCommands`](https://code.claude.com/docs/en/settings-reference#sandbox-excludedcommands) still run outside with no mark, and native Windows has no sandbox.

**Time limits.** An HTTP MCP server's calls are cut off after 60 seconds per request and 5 minutes idle unless raised ([documented](https://code.claude.com/docs/en/mcp)). The adapter sets the server's `timeout` to 24 hours. It has no clock: a host that expires a request withdraws it.

**How a request can end.** Answered, withdrawn by the host, cancelled by the CLI (`notifications/cancelled`, observed), its call or turn ended, refused at shutdown, or the run ended. Only an explicit allow lets the call run. After an interrupt the adapter refuses answers and new requests, and lets the CLI withdraw those already shown.

**What the host does not see.** Calls allowed by the user's own rules or hooks, or needing no approval, run without asking, as do an [agent's](#subagents) when hooks are off. The adapter sees them in the stream and warns after the fact, under either posture of every call that asked to leave the sandbox or change the configuration, and with `AskFirst` also of every change to a file, other than Claude Code's own notes and plans (in their usual folders), and of an agent's command that the hook never saw: once of one that ran, and once of one that failed, said as "if it ran". Nothing in a failed result safely tells a command that ran from one that was blocked. A trusted project's hooks, or a program that holds the run's token, can send the adapter what its own hooks send and so keep a notice back; either can already change files itself. A call that Claude Code did not run because it could not get zrig's check is known by the wording of its result, which on 2.1.356 no command can give its own: a failed command's result starts with `Exit code`. That wording only adds a notice and never leaves one out. It says nothing of other commands: those that only read run unasked as a matter of course.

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

Approving a file write can therefore widen the sandbox policy for later commands. That is why an edit to the configuration is reported as expanding access. The `access` probe repeats the approved-`Write` case through the adapter when the model agrees to make the edit.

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

`system/init` reports the mode in `permissionMode`. After an allowed `ExitPlanMode`, a `system/status` message reported the change from `plan` to `default`. So a host is **not** asked about every action, and in three modes is not asked about a command that writes. The user's allow rules are their choice; nothing here should suggest zrig asked about what they cover. The adapter reads the mode from each `system/init` and from `system/status` messages that name one, and reports who decides:

| Reported | Who decides | Under `AskFirst` |
| --- | --- | --- |
| `default`, `manual` | The user, for the calls that reach zrig | Continues |
| `acceptEdits`, `auto`, `bypassPermissions` | Claude Code | Interrupts and closes |
| `plan`, `dontAsk`, none, or any other | Unknown | Continues |

A change replaces every open approval. The first input is sent before the mode is known, so something may run before the adapter can stop it. A subagent definition's own permission mode does act unasked ([below](#subagents)).

### Subagents

An agent definition can carry its own permission mode. Under `acceptEdits` Claude Code lets its edits and file commands run without asking, in a session that otherwise asks. The adapter's `PreToolUse` hook answers that. The vendor [documents](https://code.claude.com/docs/en/hooks) that hooks run inside subagents, that `ask` prompts the user, and that the hook's input can fill in an `mcp_tool` call, and [says](https://code.claude.com/docs/en/agent-sdk/permissions) to use such a hook to check calls that `acceptEdits` approves. **It does not say outright that `ask` beats `acceptEdits`. That was observed on the tested version and is not promised**, so a new version needs the `subagent-asks` probe again.

Observed on 2.1.356, Linux aarch64, 2026-12-24, with the [stand-in for the model](#calls-the-probes-chose):

| Subagent | Without the hook | With it |
| --- | --- | --- |
| A built-in agent, in the foreground or background | Asked | Asked. A command that only reads runs unasked, as the session's does |
| A user's definition with `permissionMode: acceptEdits`: `Write`, `Edit`, `touch` | **Not asked** | Asked |
| A project's definition of that kind, in a trusted folder: `Write` | **Not asked** | Asked |
| A definition with `bypassPermissions`: `Write` | Asked | Asked |
| A definition with `plan`: `Write`, `touch` | Asked, but a `touch` that an allow rule covers ran | The same: the hook says nothing |
| A definition with `dontAsk`: `Write`, `touch` | Refused unless an allow rule covers it | The same: the hook says nothing. An `ask` had turned the refusal into a question |
| A deny rule, the session's call or an `acceptEdits` agent's | Refused | Refused |
| A workflow's agent, with workflows on | Its `Write` reached the permission tool, but no call for it appeared in the stream, so the adapter showed nobody and it waited | Workflows are off, also where the user's settings ask for them |

What the hook depends on:

- **`disableAllHooks`**, in the user's settings or a trusted project's, stops it. zrig does not override it, which would switch the user's other hooks on again. The user is warned at the start, and after each file that changed unasked.
- **Managed settings** can restrict hooks to the organisation's own. Unknown: not tried.
- **A hook that fails refuses the call:** an error from the adapter, no answer within its 60 seconds, or no connection. Each was observed, the 60 seconds as 3. Claude Code tells only the model why, so the adapter warns the user and names the call. With two edits at once, the second hook ran only after the first edit's request was answered, so its time does not run while a person decides.
- The user's allow rules and hooks still apply in `default`, `plan` and `dontAsk`, to the session and to its agents. A hook that asked about everything would override them; zrig does not. In any other mode zrig asks even where a rule allows the call. The vendor [documents](https://code.claude.com/docs/en/hooks) that deny and ask rules are evaluated whatever a hook answers.
- **A session in plan mode** is left to Claude Code, which asks. Without `useAutoModeDuringPlan: false` the stand-in session's command went to the safety check, which the stand-in does not have, and nobody was asked. Agents in such a session were not probed: starting one needs the check.
- **An agent with `permissionMode: auto`** is answered with `ask`, so what its safety check would have refused may go to the user instead. Not probed.

## What an interrupt leaves behind

Claude Code 2.1.356 on Linux ARM64, a throwaway probe that is not kept (what it reports) and probe `stopped` (what it reports, against what is on disk afterwards), both with a [stand-in for the model](#calls-the-probes-chose). Every command wrote a file if it was let run on.

| Case | What Claude Code said | Ran on | The adapter reports |
| --- | --- | --- | --- |
| Running command, interrupted. Also one that ignored `INT`, `TERM` and `HUP`, and one with a `setsid` child | The call was rejected, "this call was stopped while running" | No | Cancelled, by a person |
| Command that started a process from a subshell with `setsid`, interrupted | The same | **That process did** | Cancelled, with a warning that something may still be running |
| Request still open at the interrupt | The call was rejected, with no such words | No | Cancelled before it started, by a person |
| Background command, stopped with `TaskStop` | `task_notification`, status `stopped`, no `reason` | No | Cancelled, by nobody it can name |

- **The words are not documented.** The adapter takes them only from a shell command, on a fully probed version and host, after a person's interrupt, and only where the result begins with the rejection. A command's own output begins with its exit code. Anything else that was allowed stays unresolved.
- **`interrupted` does not help.** The SDK reference gives a shell result an `interrupted` field. For an interrupted call the line's `tool_use_result` was only the text `User rejected tool use`, and on a command that ended by itself the field was `false`. It was never seen `true`.
- **A result that says neither is not a success.** Where `is_error` is there and is not yes or no, the call ends unresolved and the turn as failed. Never seen.
- **A lost task was not stopped.** The SDK reference gives `task_notification` a `reason`, `worker_restart` or `unfinished_at_resume`, for a task that ended with its process. With a `reason` the item stays unresolved. A bare `stopped` is believed only of a shell command on a fully probed version and host.
- **Not checked:** other tools and agents stopped part way, which stay unresolved; macOS and Windows; an interrupt of another session's work.

## Undocumented dependencies

Checked against the vendor's pages on 2026-12-22. "SDK only" means documented for the Agent SDK, not for the CLI this adapter drives.

| Needed | Used for | Documentation | Without it |
| --- | --- | --- | --- |
| Permission tool arguments `tool_name`, `input`, `tool_use_id` | Every approval | SDK only, as `canUseTool` arguments | No approvals |
| `dangerouslyDisableSandbox` in a command's input reaching the tool | Telling that a command leaves the sandbox | The [sandbox pages](https://code.claude.com/docs/en/sandboxing) describe the parameter; that it reaches this tool is observed, for [every form tried](#calls-the-probes-chose) | A command that leaves would not be reported as expanding, only as unknown |
| `task_started`, `task_updated` and `task_notification` | Ending a background item when its task does | SDK only | An item ends as completed when its task has only started, unless the request or the result line said it was in the background |
| `permissionMode` in `system/init` and `system/status` | Who decides | SDK only | Unknown |
| `interrupt` control request and its reply | Stopping a turn, or another session's work | Named in the [SDK reference](https://code.claude.com/docs/en/agent-sdk/typescript); format not given | The documented SIGINT ends the process, and the interface cannot ask a host to send it |
| `updatedInput.answers` through the permission tool | Questions | SDK only | No questions |
| `notifications/cancelled` from Claude Code | Closing a withdrawn request | Standard MCP; that Claude Code sends it is observed | The request stays open until its call or turn ends |
| The tool call appears in the stream, with the same input, no later than the turn | Matching requests | Observed; a [rewritten file path](#calls-the-probes-chose) differs | Requests are refused |
| `ask` from a `PreToolUse` hook holds against an agent's `acceptEdits` | Asking about an agent's edits | Hooks, `ask` and `mcp_tool` are documented; this precedence is not | Such an agent edits unasked, and the user is told after |
| An `mcp_tool` hook may call the permission tool's server and tool | The same | None | Calls are refused, as with any hook that fails |
| A call refused for a failed hook has a result that begins `PreToolUse:` and names `[zrig/` | Telling the user why | None; observed | The call is still refused, and the user is not told why |
| `${VAR}` expanded in inline `--mcp-config` | Giving the side channel's program a variable without naming its value in an argument | Documented for `.mcp.json` files | The program does not get it. No host sends one yet |
| Input and output message shapes, `terminal_reason`, `modelUsage`, `isReplay` | The whole stream | SDK only | Depends on the change |
| `this call was stopped while running` in a result | Saying that an interrupted command was stopped | None | It stays unresolved |
| Replayed input repeats the text exactly | Acknowledging an input | Replay is documented; exact text is not | The input ends as unresolved |
| Input added during a turn joins it | `InputDuringTurn` | Observed | It would start its own turn |
| The text `[Request interrupted by user` | Not reporting an echo as unrecognised | None | An extra event |

`claude auth status` documents its exit code, not its `loggedIn` field, so only the exit code is used.

## Unsupported and unknown

- **Unsupported:** re-asking a pending request after the process ends; streamed tool output.
- **Unknown:** see the Unknown rows above. Also whether managed settings stop the adapter's hooks, what an interrupt does to background commands and agents; whether another local session can send messages into a `-p` run (`system/init` reports a messaging socket); resume from a different directory; behaviour at a plan's usage limit. An MCP tool that [requires user interaction](https://code.claude.com/docs/en/mcp) cannot be approved through this flag: Claude Code turns the allow into a deny.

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
- The adapter has been run with a sandbox running only by the `access` probe.
- The access judgement has not been reviewed, and the capability record does not claim approvals work.
- Ending a run's descendant processes belongs to [RIG-PLAT-004](../requirements.md#rig-plat-004).
- Decisions are not durable. The session protocol owns that.
