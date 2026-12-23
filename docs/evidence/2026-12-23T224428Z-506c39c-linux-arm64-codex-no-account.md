# Run 2026-12-23, 506c39c, linux-arm64: Codex without an account

| Field | Value |
| --- | --- |
| Revision | 506c39cd319a3f5aa71fb34f621da2546b8cb04f |
| Date | 2026-12-23 22:44:28 UTC to 22:44:53 UTC |
| Host | Ubuntu 24.04.5 LTS, Linux 7.0.0-1027-nvidia, aarch64 (Cortex-X925 and Cortex-A725, 20 cores) |
| Toolchain | rustc 1.100.1 (20ddd0171 2026-11-25), debug build |
| Clients | None. The probe calls the adapter directly |
| Provider | codex-cli 0.179.0, live. A local server on loopback takes the model's place |
| Commands | `cargo run --locked -p zrig-provider-codex --example probe -- without-account <empty directory>` |

Codex itself is real in this run, and the model isn't: a local server sends fixed answers. No account was used and no model was called. Each scenario ran twice, with a `CODEX_HOME` of its own and Codex's plugins off. The command ended with exit code 0. Afterwards the user's Codex configuration was unchanged and none of the run's processes were left.

The command also checks three things that aren't operations, all as expected: a request that may leave the sandbox is reported so (expand-access 2/2, refuse-access 2/2, unmarked-escalation 2/2); a killed provider's command stops (exit-running 2/2); opening a session saves no trust (saved-trust 2/2).

## RIG-PRV-001: Streaming text (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::StreamText`. The adapter records it as supported |
| Test | `without-account`, stream 2/2 |
| Input | Scenario `stream` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | The answer arrives in parts, and the turn completes |
| Observed | `stream`: sign-in: NotRequired; turn ended: Completed; text parts: 5; usage: 100, 40 cached, 7 out (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | The text comes from the local server. Not shown: a real model's timing. Linux ARM64 only |

## RIG-PRV-001: Streaming a command's output (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::StreamToolOutput`. The adapter records it as supported |
| Test | `without-account`, interrupt-running 2/2 |
| Input | Scenario `interrupt-running` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | Output arrives while the command runs, and all of it is there at the end |
| Observed | `interrupt-running`: sign-in: NotRequired; turn ended: Interrupted; late.txt exists: false; while it ran: one, two, three; at the end: one, two, three; late.txt exists: true (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | Codex may hold the first part back until later. Both forms count as met, and the observed line says which it was. Linux ARM64 only |

## RIG-PRV-001: Interrupting a turn (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::Interrupt`. The adapter records it as supported |
| Test | `without-account`, interrupt-running 2/2, interrupt-pending 2/2 |
| Input | Scenarios `interrupt-running`, `interrupt-pending` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | The turn ends as interrupted, with a command running and with a request open. An open request's command doesn't run |
| Observed | `interrupt-running`: sign-in: NotRequired; turn ended: Interrupted; late.txt exists: false; while it ran: one, two, three; at the end: one, two, three; late.txt exists: true (both runs). `interrupt-pending`: sign-in: NotRequired; turn ended: Interrupted; made.txt exists: false (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | Whether a running command stops is the next operation. Linux ARM64 only |

## RIG-PRV-001: Stopping a running command with an interrupt (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::InterruptStopsTools`. The adapter records it as unsupported |
| Test | `without-account`, interrupt-running 2/2 |
| Input | Scenario `interrupt-running` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | Recorded as unsupported: a command that runs when the turn is interrupted goes on, and makes its file afterwards |
| Observed | `interrupt-running`: sign-in: NotRequired; turn ended: Interrupted; late.txt exists: false; while it ran: one, two, three; at the end: one, two, three; late.txt exists: true (both runs) |
| Met | yes |
| Outcome | Unsupported |
| Reviewer | rig-review |
| Limits | `Met` says that the missing capability was seen and is recorded. The capability stays unsupported. Linux ARM64 only |

## RIG-PRV-001: Sign-in state (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::SignInState`. The adapter records it as supported |
| Test | `without-account`, open 2/2, stream 2/2 |
| Input | Scenarios `open`, `stream` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | Signed out with an empty configuration. Not required with the local server |
| Observed | `open`: sign-in: SignedOut (both runs). `stream`: sign-in: NotRequired; turn ended: Completed; text parts: 5; usage: 100, 40 cached, 7 out (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | Not shown: signed in, and what Codex does when a sign-in expires. These need an account. Linux ARM64 only |

## RIG-PRV-001: Approving a command (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::CommandApproval`. The adapter records it as supported |
| Test | `without-account`, approve 2/2, deny-and-stop 2/2, withdraw 2/2, interrupt-withdraw 2/2, answer-then-interrupt 2/2, shutdown-pending 2/2 |
| Input | Scenarios `approve`, `deny-and-stop`, `withdraw`, `interrupt-withdraw`, `answer-then-interrupt`, `shutdown-pending` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | The command runs only after approval. A second answer is refused. Denied, withdrawn, interrupted and shut-down requests run nothing |
| Observed | `approve`: sign-in: NotRequired; second answer refused: true; turn ended: Completed; made.txt exists: true (both runs). `deny-and-stop`: sign-in: NotRequired; turn ended: Interrupted; made.txt exists: false (both runs). `withdraw`: sign-in: NotRequired; turn ended: Completed; requests closed: 1; made.txt exists: false (both runs). `interrupt-withdraw`: sign-in: NotRequired; turn ended: Interrupted; requests closed: 1; made.txt exists: false (both runs). `answer-then-interrupt`: sign-in: NotRequired; turn ended: Interrupted; made.txt exists: false (both runs). `shutdown-pending`: sign-in: NotRequired; made.txt exists: false (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | The local server asks for the commands. Not shown: when a real model asks. Linux ARM64 only. The adapter never reports a shell command as staying within the sandbox (Access is Unknown or Expands), so a zrig host refuses every shell command by default; here the probe, playing the host, allowed an Unknown request itself. The user's own Codex rules or hooks can [let commands out unasked](../providers/codex.md#the-users-own-rules-and-hooks-let-commands-out-unasked). The adapter's record holds for codex-cli 0.179.0 on Linux ARM64 only: on another version or host every entry is Unknown and no request is reported as within. |

## RIG-PRV-001: Approving a file change (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::FileChangeApproval`. The adapter records it as supported |
| Test | `without-account`, file-change 2/2, file-move 2/2 |
| Input | Scenarios `file-change`, `file-move` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | After approval the new file exists, and a move is shown as a move and carried out |
| Observed | `file-change`: sign-in: NotRequired; turn ended: Completed; hello.txt exists: true (both runs). `file-move`: sign-in: NotRequired; moves shown: 1; expands access: Within(ProbedCase(Probed { provider_version: "0.179.0", host: "linux-aarch64" })); turn ended: Completed; a.txt exists: false; b.txt exists: true (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | The local server asks for the changes. Linux ARM64 only. The adapter's record holds for codex-cli 0.179.0 on Linux ARM64 only: on another version or host every entry is Unknown and no request is reported as within. |

## RIG-PRV-001: A blocking question from the model (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::Question`. The adapter records it as unknown |
| Test | `without-account`, question 2/2 |
| Input | Scenario `question` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | Recorded as unknown: no question reaches the adapter |
| Observed | `question`: sign-in: NotRequired; turn ended: Completed; questions received: 0 (both runs) |
| Met | yes |
| Outcome | Passed: the probe ran. The capability stays Unknown. |
| Reviewer | rig-review |
| Limits | Codex told the model "request_user_input is unavailable in Default mode" in both runs. Not shown: whether the adapter handles such a question, because none reached it. Linux ARM64 only |

## RIG-PRV-001: Resuming a session (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::Resume`. The adapter records it as supported |
| Test | `without-account`, exit-pending 2/2, expand-access 2/2 |
| Input | Scenarios `exit-pending`, `expand-access` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | The session opens again after its provider was ended |
| Observed | `exit-pending`: sign-in: NotRequired; resumed: true; sign-in: NotRequired; asked again after resume: false; turn ended: Completed; made.txt exists: false (both runs). `expand-access`: sign-in: NotRequired; turn ended: Completed; resumed: true; sign-in: NotRequired; expands access: Unknown; turn ended: Completed; made.txt exists: true (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | On the same host with the same Codex version. Linux ARM64 only |

## RIG-PRV-001: A pending request after resume (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::ResumePendingRequest`. The adapter records it as unsupported |
| Test | `without-account`, exit-pending 2/2 |
| Input | Scenario `exit-pending` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | Recorded as unsupported: Codex doesn't ask again after resume, and the command doesn't run |
| Observed | `exit-pending`: sign-in: NotRequired; resumed: true; sign-in: NotRequired; asked again after resume: false; turn ended: Completed; made.txt exists: false (both runs) |
| Met | yes |
| Outcome | Unsupported |
| Reviewer | rig-review |
| Limits | `Met` says that the missing capability was seen and is recorded. The capability stays unsupported. Linux ARM64 only |

## RIG-PRV-001: Input during a turn (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::InputDuringTurn`. The adapter records it as supported |
| Test | `without-account`, input-during-turn 2/2 |
| Input | Scenario `input-during-turn` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | A message sent during a turn joins that turn, and the answer takes it into account |
| Observed | `input-during-turn`: sign-in: NotRequired; joined the active turn: true; turn ended: Completed; reply: PURPLE (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | The local server answers `PURPLE` when the message has reached it. That shows delivery, not how a real model uses it. Linux ARM64 only |

## RIG-PRV-001: Token usage (Codex)

| Field | Value |
| --- | --- |
| Row | RIG-PRV-001, adapter probes. Neither a simulated nor a linked-run row |
| Component | `zrig-provider-codex`, `Capability::Usage`. The adapter records it as supported |
| Test | `without-account`, stream 2/2 |
| Input | Scenario `stream` in `crates/zrig-provider-codex/examples/probe/` |
| Expected | The adapter reports the numbers that the server sent: 100, 40 cached, 7 out |
| Observed | `stream`: sign-in: NotRequired; turn ended: Completed; text parts: 5; usage: 100, 40 cached, 7 out (both runs) |
| Met | yes |
| Outcome | Passed |
| Reviewer | rig-review |
| Limits | The numbers are made up. Not shown: real token counts. Linux ARM64 only |
