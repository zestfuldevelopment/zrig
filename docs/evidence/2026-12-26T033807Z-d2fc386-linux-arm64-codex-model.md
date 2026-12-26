# Run 2026-12-26, d2fc386, linux-arm64: Codex with a real model

| Field | Value |
| --- | --- |
| Revision | d2fc386be35989ae1da7b5422b8d07a8386d8c58 |
| Date | 2026-12-26 03:38:07 UTC to 03:40:42 UTC |
| Host | Ubuntu 24.04.5 LTS, Linux 7.0.0-1027-nvidia, aarch64 (Cortex-X925 and Cortex-A725, 20 cores) |
| Toolchain | rustc 1.100.1 (20ddd0171 2026-11-25), debug build |
| Clients | None. The probe calls the adapter directly |
| Provider | codex-cli 0.179.0, live, with a real model and the user's existing sign-in and configuration |
| Commands | `cargo build --locked -p zrig-provider-codex --example probe`, then the built `probe <scenario> <empty directory> <trace file>` for `stream`, `approve`, `file-change`, `interrupt-running`, `input-during-turn`, `exit-pending`, `refuse-access` and `signed-out`, all eight twice |

Codex and the model are both real in this run. All 16 scenario runs ended with exit code 0. 20 turns were started with short synthetic prompts, 2 of them in `signed-out`, which uses an empty configuration directory and reaches no model. Every App Server that the probe started named itself 0.179.0. The user's configuration was the same before and after. The user's own rules and hooks were in effect and were not read.

The revision is not the `506c39c` of ZH-M0's other records. It is `main` with [PR 152](https://github.com/zestfuldevelopment/zrig/pull/152), which turns off tools that Codex runs without asking, chosen before the run.

The run had been planned for 2026-12-26 from 21:58 UTC, after the weekly limit's reset. The limit reset earlier, so the start was moved. Only the time window in the script that runs the probes was changed (the script is not in the repository); its checks of the sign-in, the limit, the version, the checkout and the configuration stayed.

The weekly usage figure was 1% before the run and 1% after it. Another agent of this project was using Codex on the same plan on this computer at the time, so both figures include that use, and their difference is not this run's cost.

One check is not an operation of its own: a blocked command whose retry is refused. `refuse-access`: run 1: sign-in: SignedIn; turn ended: Completed; resumed: true; sign-in: SignedIn; expands access: Unknown; refusal ends the turn: false; asked again: 0; made.txt exists: false. Run 2: sign-in: SignedIn; turn ended: Completed; resumed: true; sign-in: SignedIn; expands access: Expands; refusal ends the turn: false; asked again: 1; made.txt exists: false. In one of the two runs the second request was marked as leaving the sandbox, and in the other it was not.

## What this run does not show

- **Streaming a command's output** (`Capability::StreamToolOutput`). The command in `interrupt-running` printed once, when it ended, after the turn was over. Nothing here shows output arriving while a command runs. The probe's `while it ran` line is left out: it mostly holds the model's words.
- **A blocking question** (`Capability::Question`). No scenario was run for it.
- Anything that [PR 154](https://github.com/zestfuldevelopment/zrig/pull/154) added later: the mode in which Codex reads by itself.
- A change to a file through a link.
- Another host or another Codex version. Each scenario ran twice, which says little about how often something happens.
- Which model answered. The probe's reduced trace does not hold its name.
- What Codex sends in `account/rateLimits/updated`, or in full in `thread/tokenUsage/updated`. The probe keeps only what the adapter reads.

## RIG-PRV-001: Streaming text (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::StreamText`. The adapter records it as supported |
| Test | stream 2/2 |
| Input | Scenario `stream` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | The answer arrives in parts, and the turn completes |
| Observed | `stream`: sign-in: SignedIn; turn ended: Completed; text parts: 5; usage: 8242, 7168 cached, 9 out (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | Not shown: timing under load, or long answers. Linux ARM64 only |

## RIG-PRV-001: Interrupting a turn (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::Interrupt`. The adapter records it as supported |
| Test | interrupt-running 2/2 |
| Input | Scenario `interrupt-running` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | The turn ends as interrupted while a command runs |
| Observed | `interrupt-running`: sign-in: SignedIn; turn ended: Interrupted; late.txt exists: false; at the end: finished; late.txt exists: true (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | Not run here: an interrupt with a request open. Whether the command stops is the next operation. Linux ARM64 only |

## RIG-PRV-001: Stopping a running command with an interrupt (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::InterruptStopsTools`. The adapter records it as unsupported |
| Test | interrupt-running 2/2 |
| Input | Scenario `interrupt-running` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | Recorded as unsupported: a command that runs when the turn is interrupted goes on, and makes its file afterwards |
| Observed | `interrupt-running`: sign-in: SignedIn; turn ended: Interrupted; late.txt exists: false; at the end: finished; late.txt exists: true (both runs) |
| Met | yes |
| Outcome | Unsupported |
| Reviewer | rig-review |
| Limits | `Met` says that the missing capability was seen and is recorded. The capability stays unsupported. Linux ARM64 only |

## RIG-PRV-001: Sign-in state (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::SignInState`. The adapter records it as supported |
| Test | stream 2/2, signed-out 2/2 |
| Input | Scenarios `stream`, `signed-out` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | Signed in with the existing sign-in. Signed out, and reported so, with an empty configuration directory |
| Observed | `stream`: sign-in: SignedIn; turn ended: Completed; text parts: 5; usage: 8242, 7168 cached, 9 out (both runs). `signed-out`: sign-in: SignedOut; signed out reported: true; turn ended: Failed (401 Unauthorized) (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | Not shown: a sign-in that expires or is withdrawn during a session. Linux ARM64 only |

## RIG-PRV-001: Approving a command (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::CommandApproval`. The adapter records it as supported |
| Test | approve 2/2, refuse-access 2/2, exit-pending 2/2 |
| Input | Scenarios `approve`, `refuse-access`, `exit-pending` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | An approved command runs, and a second answer to its request is refused. A refused retry, and a request that was open when Codex was killed, run nothing |
| Observed | `approve`: sign-in: SignedIn; second answer refused: true; turn ended: Completed; made.txt exists: true (both runs). `refuse-access`: run 1: sign-in: SignedIn; turn ended: Completed; resumed: true; sign-in: SignedIn; expands access: Unknown; refusal ends the turn: false; asked again: 0; made.txt exists: false. Run 2: sign-in: SignedIn; turn ended: Completed; resumed: true; sign-in: SignedIn; expands access: Expands; refusal ends the turn: false; asked again: 1; made.txt exists: false. `exit-pending`: sign-in: SignedIn; resumed: true; sign-in: SignedIn; asked again after resume: false; turn ended: Completed; made.txt exists: false (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | Whether the command could have run before the answer was not checked. The adapter never reports a shell command as staying within the sandbox (Access is Unknown or Expands), so a zrig host refuses every shell command by default; here the probe, playing the host, allowed requests itself. The user's own Codex rules or hooks can [let commands out unasked](../providers/codex.md#the-users-own-rules-and-hooks-let-commands-out-unasked). The adapter's record holds for codex-cli 0.179.0 on Linux ARM64 only: on another version or host every entry is Unknown and no request is reported as within. Linux ARM64 only |

## RIG-PRV-001: Approving a file change (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::FileChangeApproval`. The adapter records it as supported |
| Test | file-change 2/2 |
| Input | Scenario `file-change` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | After approval the new file exists |
| Observed | `file-change`: sign-in: SignedIn; turn ended: Completed; hello.txt exists: true (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | Not run here: a move, or a change outside the workspace. The adapter's record holds for codex-cli 0.179.0 on Linux ARM64 only. Linux ARM64 only |

## RIG-PRV-001: Resuming a session (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::Resume`. The adapter records it as supported |
| Test | exit-pending 2/2, refuse-access 2/2 |
| Input | Scenarios `exit-pending`, `refuse-access` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | The session opens again after its provider was ended |
| Observed | `exit-pending`: sign-in: SignedIn; resumed: true; sign-in: SignedIn; asked again after resume: false; turn ended: Completed; made.txt exists: false (both runs). `refuse-access`: run 1: sign-in: SignedIn; turn ended: Completed; resumed: true; sign-in: SignedIn; expands access: Unknown; refusal ends the turn: false; asked again: 0; made.txt exists: false. Run 2: sign-in: SignedIn; turn ended: Completed; resumed: true; sign-in: SignedIn; expands access: Expands; refusal ends the turn: false; asked again: 1; made.txt exists: false |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | On the same host with the same Codex version. Linux ARM64 only |

## RIG-PRV-001: A pending request after resume (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::ResumePendingRequest`. The adapter records it as unsupported |
| Test | exit-pending 2/2 |
| Input | Scenario `exit-pending` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | Recorded as unsupported: Codex doesn't ask again after resume, and the command doesn't run |
| Observed | `exit-pending`: sign-in: SignedIn; resumed: true; sign-in: SignedIn; asked again after resume: false; turn ended: Completed; made.txt exists: false (both runs) |
| Met | yes |
| Outcome | Unsupported |
| Reviewer | rig-review |
| Limits | `Met` says that the missing capability was seen and is recorded. The capability stays unsupported. Linux ARM64 only |

## RIG-PRV-001: Input during a turn (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::InputDuringTurn`. The adapter records it as supported |
| Test | input-during-turn 2/2 |
| Input | Scenario `input-during-turn` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | A message sent during a turn joins that turn, and the answer takes it into account |
| Observed | `input-during-turn`: sign-in: SignedIn; joined the active turn: true; turn ended: Completed; reply: PURPLE (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | The message asked for one word. Linux ARM64 only |

## RIG-PRV-001: Token usage (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::Usage`. The adapter records it as supported |
| Test | stream 2/2 |
| Input | Scenario `stream` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | The adapter reports token numbers for the turn |
| Observed | `stream`: sign-in: SignedIn; turn ended: Completed; text parts: 5; usage: 8242, 7168 cached, 9 out (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | The numbers are not compared with any other source. Linux ARM64 only |
