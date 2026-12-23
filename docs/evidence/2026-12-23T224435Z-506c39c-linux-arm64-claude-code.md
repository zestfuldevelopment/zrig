# Run 2026-12-23, 506c39c, linux-arm64-claude-code

| Field | Value |
| --- | --- |
| Revision | 506c39cd319a3f5aa71fb34f621da2546b8cb04f |
| Date | 2026-12-23 22:44:35 UTC to 22:51:20 UTC; `note-files` again from 22:54:27 to 22:55:03 UTC |
| Host | Ubuntu 24.04.5 LTS, Linux 7.0.0-1027-nvidia, aarch64 (Cortex-X925 and Cortex-A725, 20 cores) |
| Toolchain | rustc 1.100.1 (20ddd0171 2026-11-25), debug build |
| Clients | The probe plays the host; pipes |
| Provider | Claude Code 2.1.356 (`--version` before and after each of the two runs), run by a wrapper that sets DISABLE_AUTOUPDATER=1 and DISABLE_UPDATES=1 for that process only; live, with the existing claude.ai sign-in; forced-shell, forced-write, user-allows and background-task use a local stand-in for the model and no account |
| Commands | `cargo run --locked -p zrig-provider-claude --example probe -- sign-in signed-out stream approve deny parallel question file-write subagent access mode-refused interrupt interrupt-pending interrupt-tool input-during-turn shutdown-pending stdin-eof-pending exit-pending resume token-visibility permission-modes forced-shell forced-write user-allows background-task sandbox-exits note-files` (exit 0), then `... -- note-files` once more (exit 0), with `socat` 1.8.0.0 unpacked into a scratch prefix |
| Configuration | The runner compared around each of the 27 probes and reported it unchanged each time. Around the whole set: user settings files, user MCP servers, recorded consents, grants for the folders above a probe's, and the installed `claude` were the same; no new project entry or plan file; four new project folders, all of probe directories. Around the second `note-files` run: the same, with one new project folder |
| Left on the computer | Under the user's Claude directory, `projects/-tmp-zrig-probe-1819597-` `exit-pending`, `note-files` and `resume` (a session transcript each) and `subagent` (a subagent's metadata file, although that probe asks for no session to be saved), and `projects/-tmp-zrig-probe-3472576-note-files` from the second run. None deleted |

## RIG-PRV-001: Streamed text (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: stream |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Supported (Documented), as the capability record says; unsupported and unknown stated |
| Observed | `stream`: two turns completed. The first answer arrived in 9 output events; the second, one word, in 1, and it recalled the word given in the first. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. Timing was not measured. |

## RIG-PRV-001: Streamed tool output (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | none of the probes shows it |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Unsupported (Observed), as the capability record says; unsupported and unknown stated |
| Observed | Not shown by this run: no probe runs a command that prints over time, so none shows when a command's output arrives. The commands that ran for seconds here (`sleep`) print nothing, so they show nothing either way. |
| Met |  |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. The record's `Unsupported` is from the adapter passing a result on when the tool ends, and from the probes of 2026-12-22. Neither is evidence for this revision. |

## RIG-PRV-001: Interrupt (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: interrupt, interrupt-pending |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Supported (Observed, undocumented), as the capability record says; unsupported and unknown stated |
| Observed | `interrupt`: interrupted while text arrived, the turn ended Interrupted, the process was still running 3 s later and completed another turn; it exited 0 when closed. `interrupt-pending`: with a request open, the turn ended Interrupted, the request was closed without an answer, a late allow was rejected as not pending and the tool did not run; when closed the process exited 1. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. A further turn in the same process was tried only after interrupting text. |

## RIG-PRV-001: Interrupt stops a running command (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: interrupt-tool |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Supported (Observed, undocumented), as the capability record says; unsupported and unknown stated |
| Observed | `interrupt-tool`: an allowed `sleep 10; touch after.txt` was interrupted. The turn ended Interrupted, after.txt did not exist 12 s later, and the command's item was reported unresolved. The process exited 1 when closed. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. One foreground command. Background commands and their descendants after an interrupt were not probed. |

## RIG-PRV-001: Sign-in state (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: sign-in, signed-out |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Supported (Documented), as the capability record says; unsupported and unknown stated |
| Observed | `sign-in`: with the existing sign-in, exit 0, read as signed in; with an empty CLAUDE_CONFIG_DIR, exit 1, signed out. `signed-out`: a turn failed with "Not logged in · Please run /login". |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. |

## RIG-PRV-001: Command approval (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: approve, deny, access, sandbox-exits, note-files, permission-modes, forced-shell, user-allows, mode-refused, token-visibility, shutdown-pending, stdin-eof-pending |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | **Unknown** (Arguments observed, undocumented), as the capability record says; unsupported and unknown stated |
| Observed | `approve`, `deny`: asked with access Unknown; the allowed `touch` ran, the denied one did not, and a second answer was rejected as not pending. `access` (sandbox on): commands without the flag were Unknown, inside and outside the sandbox, and the one outside failed as read-only after being allowed; a command with `dangerouslyDisableSandbox` was Expands, was refused and did not run. `forced-shell` (stand-in model): the flag as true or "true" was reported Expands and the command wrote outside when allowed; absent or false, Unknown and it could not; other forms and unknown fields were refused by Claude Code; no call wrote outside while reported within or unasked. A settings edit was reported Expands. `user-allows`: with an allow rule for the script, a flagged call left the sandbox without asking zrig, and the user was warned after it; no unflagged call left under any rule or hook tried; a hook that added the flag to a plain call was refused by the adapter. `sandbox-exits`: unflagged commands writing outside or to the project's settings were stopped, also in the background; excluded commands wrote outside unflagged, including one excluded by the directory's settings, and an unflagged command after an approved Write to the settings got out; a fetch from a new host never reached the permission tool and timed out. `permission-modes`: asked in manual; ran unasked in acceptEdits, auto and bypassPermissions, and under an allow rule or for a read-only command; did not run in dontAsk. `note-files`: a skill's header granted `touch` and ran a hook; the same header in a memory index, a memory topic or an approved plan did neither, also after resume. `mode-refused`: launched with acceptEdits while asked to ask first, the adapter closed the run and the file was not made. `token-visibility`: a command run by the model saw the token variable. `shutdown-pending`: an open request was refused before input closed and the tool did not run (exit 0). `stdin-eof-pending`: with input closed behind the adapter the process kept waiting, and a late allow **ran the tool**. Not sent by the model in this run, so not shown: `access` asks for a settings edit (`forced-shell` shows its report with the stand-in); `sandbox-exits` got no call in its flagged-and-allowed case (`forced-shell` and `user-allows` show that one). `note-files` was run twice. The first time the model, asked to write a memory file, made no call, so nothing was shown about a file Claude wrote. The second time it wrote the file, and the next command was still asked and no hook ran; the other cases came out as before. The probe does not check the written file's content. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. `Met` means the observations agree with `Unknown`, not that approval works: in M0 no command can be approved through zrig with this adapter. The `note-files` folders were moved into a scratch directory. |

## RIG-PRV-001: File change approval (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: file-write, access, forced-write |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | **Unknown** (Arguments observed, undocumented), as the capability record says; unsupported and unknown stated |
| Observed | `file-write`: `Write` asked with its path and content, was reported within the limits (never sandboxed), and the file was made after approval. `access`: `Write` and `Edit` were reported the same way, and a `Write` landed where commands cannot write. `forced-write` (stand-in model): a plain path landed as shown; ten paths that Claude Code rewrites (`.` and `//`, `~`, `$HOME`, relative, trailing newline or space, leading space, a file URL, `..` after a linked or a plain folder) were refused without a request and nothing was written; a write through a linked folder was reported Unknown and, allowed, landed outside; Claude Code refused a linked file and an unknown field itself; no write landed elsewhere while reported within or unasked. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. `Met` means the observations agree with `Unknown`: the access judgement has not been reviewed. `MultiEdit` and notebook edits were not probed. |

## RIG-PRV-001: Questions (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: question |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Supported (Observed), as the capability record says; unsupported and unknown stated |
| Observed | `question`: a question with the options Red and Blue reached the host, and the chosen one reached the model, which replied "Blue". |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. One field, one choice. |

## RIG-PRV-001: Resume by session ID (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: resume |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Supported (Documented), as the capability record says; unsupported and unknown stated |
| Observed | `resume`: the second run reported resumed with the same session ID and recalled the word from the first. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. Same directory only. |

## RIG-PRV-001: Pending request asked again after resume (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: exit-pending |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Unsupported (Observed), as the capability record says; unsupported and unknown stated |
| Observed | `exit-pending`: SIGTERM with a request open closed it without an answer (exit 143, resumable). After resume no event came before input, nothing was asked again, the file was not made, and the model answered UNKNOWN when asked whether the command had run. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. `Met` means the lack of support was observed. |

## RIG-PRV-001: Input added during a turn (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: input-during-turn |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Supported (Observed), as the capability record says; unsupported and unknown stated |
| Observed | `input-during-turn`: both inputs were acknowledged into one turn, which completed with both answered. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. |

## RIG-PRV-001: Usage (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: stream, subagent |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Supported ([Documented](https://code.claude.com/docs/en/agent-sdk/cost-tracking) for the Agent SDK), as the capability record says; unsupported and unknown stated |
| Observed | `stream`, per turn (input, of which cached, output): 21460, 13451, 67; then 21573, 21457, 7. `subagent`, one turn: 69580, 50098, 344. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. Not compared with any account figure. No probe checks how a subagent's tokens are counted, or the first turn after a resume. |

## RIG-PRV-001: Permission request from a subagent (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: subagent |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Supported (Observed), as the capability record says; unsupported and unknown stated |
| Observed | `subagent`: a subagent's `touch` asked, matched its tool call in the stream, and ran after being allowed. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. One foreground subagent. |

## RIG-PRV-001: Several requests pending at once (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: parallel, background-task |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Unknown (), as the capability record says; unsupported and unknown stated |
| Observed | `parallel`: two requests from one response, never more than one pending. `background-task` (stand-in model; no row of the table is about background items): a command that failed, one that succeeded, one moved to the background at its time limit and a background agent each ended with its task's status, after the turn. |
| Met | yes |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). One host, a claude.ai sign-in; the model chooses what it sends. `Met` means nothing observed contradicts `Unknown`. |

## RIG-PRV-001: Windows, macOS, Linux x86-64 (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | none |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Unknown (), as the capability record says; unsupported and unknown stated |
| Observed | Not run |
| Met |  |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). Not probed: no such host or key was used. Stays Unknown. |

## RIG-PRV-001: Signed in with an API key or cloud provider (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | none |
| Input | short prompts, an empty scratch folder, the probe's own checks |
| Expected | Unknown (), as the capability record says; unsupported and unknown stated |
| Observed | Not run |
| Met |  |
| Outcome | Pending |
| Reviewer |  |
| Limits | Probed on Claude Code 2.1.356, which the adapter and capability record describe. The installed default on the day was 2.1.357. On any other version every request's access counts as unknown: a limit of the product, not only of this run (ZRIG-73). Not probed: no such host or key was used. Stays Unknown. |
