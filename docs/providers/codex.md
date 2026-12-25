# Codex through App Server

**Prototype for ZH-M0** · [RIG-PRV-001](../requirements.md#rig-prv-001) · Adapter: `crates/zrig-provider-codex`

Everything marked observed was seen with codex-cli 0.179.0 over stdio on Linux 7.0 ARM64 on 2026-12-22, signed in with an existing ChatGPT account. Each probe ran at least twice unless noted. Other versions, hosts and transports are unknown.

## Capability record

The adapter reports the same record in code. If Codex reports another version, or runs on another host than Linux ARM64 or macOS ARM64, every entry becomes unknown.

**On macOS ARM64 the evidence is smaller.** The sandbox tests passed there, on macOS 26.7.3, and so did all 21 scenarios that need no account, with every operation as in the table. Both ran with a local server in place of the model and without an account. So being signed in, real token counts and what a real model asks for were not observed on a Mac. The adapter's entries for it say so.

What zrig allows there because of this: approving an edit to a plain file in the workspace, and interrupting a turn.

**Who decides approvals on a Mac was seen only without an account.** Codex says that some accounts let a subagent decide by default (`auto_review`). On both systems the adapter asks for `user`, and closes the session if Codex reports anything else. With a signed-in account, Codex reported `user` and sent every request to the host on Linux ARM64. On macOS ARM64 the same was seen only without an account. If Codex reported `user` there and still decided by itself, zrig would wrongly say that the person decides. The first real task on a Mac has to check that.

| Operation | Support | Interface | Evidence |
| --- | --- | --- | --- |
| Stream text | Supported | Documented | Observed. A five-word reply arrived in five parts. |
| Stream tool output | Supported | Documented | Observed. Output can also arrive only when the command ends. With the stand-in, a command's first line came while it ran in 4 of 7 runs. The complete output always came at the end. |
| Interrupt a turn | Supported | Documented | Observed. |
| Interrupt stops running commands | **Unsupported** | Not documented | Observed. The command finished and wrote its file after the turn ended. |
| Report sign-in state | Supported | Documented | Observed signed in, and signed out with an empty `CODEX_HOME`. |
| Approve a command | Supported | Documented, except the list of choices | Observed. Whether the command would leave the sandbox is [never known](#a-request-that-hides-that-it-leaves-the-sandbox), so a host refuses it by default. |
| Approve a file change | Supported | Documented | Observed. |
| Blocking question | **Unknown** | Experimental | Never received. When asked to use it, the model sent an ordinary message with a list of questions. When the stand-in called the tool, Codex refused the call itself: "request_user_input is unavailable in Default mode". The adapter refuses these requests. |
| Resume in a new process | Supported | Documented | Observed. When it works, and what Codex answers when it doesn't, is in [Going on with a session](#going-on-with-a-session). |
| Ask a pending request again after resume | **Unsupported** | Not documented | Observed. |
| Add input during a turn | Supported | Not documented | Observed. `turn/start` joins the running turn. The documented call is `turn/steer`, which also worked in one run. |
| Token usage | Supported | Documented | Observed. |

Not probed: Windows, Linux x86-64, macOS on Intel, WebSocket and Unix socket transports, API key and cloud provider sign-in, MCP elicitation, permission-profile requests, reasoning text, images, and more than one approval pending at once in a live session. On [other systems](#other-systems) an installed Codex ran only in the message format test and, with a stand-in for the model, in the sandbox tests. The tests cover several pending requests with synthetic messages.

## What the host must handle

1. **An interrupted turn can still be working.** Codex acknowledged the interrupt and ended the turn within about 10 ms. The shell command continued, and its output and completion arrived later for the finished turn. The experimental call `thread/backgroundTerminals/clean` stopped a command in one run. The adapter does not use it. **Codex refuses an interrupt until it has said `turn/started`,** which came 47 to 67 ms after its answer to `turn/start` ("no active turn to interrupt", 3 of 3 runs with 0.179.0 and the stand-in on Linux ARM64). The adapter keeps an interrupt that comes sooner, and sends it once the turn has begun.
2. **A closed request does not say why.** `serverRequest/resolved` has no outcome. It looks the same after an answer, an interrupt or, in one run, an invalid answer.
3. **Codex gave no error for a second answer, or for one sent after it had closed the request.** Neither had any visible effect. An answer sent after the command was declined or the turn ended, but before Codex closed the request, was not tried. The adapter sends none of these. It also refuses a request whose turn or item is not running. All 18 recorded requests came while both were running.
4. **An allowed command may not run.** When an answer and an interrupt were sent together, the request closed, the command was reported as failed and the file was not created.
5. **Request IDs repeat.** They start at 0 in each process. The adapter builds its own from the run, so an old decision cannot match a new request.
6. **A pending request dies with the process.** After resume the turn is interrupted and the request is not asked again. After SIGKILL the stored history also omits the command, so it cannot replace zrig's own log.
7. **Allowing a request can remove the sandbox.** See [Requests that expand access](#requests-that-expand-access). The host refuses these by default.
8. **Resume did not restore the sandbox.** A session started with a writable workspace resumed read-only. The adapter sends both settings each time.
9. **Lasting approvals are not offered.** Codex offers "always allow" for a command prefix, and its schema has one for a session cache. Both cover later commands that are not shown, and the interface cannot say which, so the adapter leaves them out.
10. **Signing out does not stop a turn from starting.** It failed after about 15 seconds of retries with status 401. Check the sign-in state first.

11. **The model may ask again after a refusal.** After a refused retry or escalation it asked for the same command again in 2 of 4 runs. A host that refuses by default must expect repeats.
12. **Withdrawing a request reads as a denial.** Codex has no reply that means nobody decided. The adapter sends `decline`, which leaves the turn running. Sent just after an interrupt it did no harm: the request closed once and the command did not run. **The model is told "rejected by user", also when zrig refused by itself.** The answer has no field for a reason. Two other ways exist, and the adapter uses neither: `developerInstructions` replaces the person's own `developer_instructions` for the session, and `additionalContext` for a turn is experimental. Observed with 0.179.0 and the stand-in, one session each.
13. **A file change can also move the file.** The destination is in `move_path`. The adapter shows both paths and checks both, also for [links](#which-file-an-edit-reaches). It refuses a change with a missing or unknown field, because it could not show the whole change.
14. **A file change may be altered after it is announced.** The schema has `item/fileChange/patchUpdated`, which no probe received. If it changes something a user was already shown, the adapter declines the request.
15. **Token updates can repeat.** Codex sent the same update twice in some interrupted turns, and after a resume it sent the old run's last update again. The adapter compares the running total and drops both. In 96 updates, input included cached tokens and the total was input plus output.
16. **Codex downloads by itself, and that can outlive the session.** With a new `CODEX_HOME` it fetches a list of plugins from GitHub with `git`. No message to the client mentioned it (4 runs, read unreduced). zrig's users have this too. Observed with the stand-in on Linux ARM64:

    | Session lasted | Runs | After Codex had ended |
    | --- | --- | --- |
    | Under 1 s | 9 | No download had started |
    | 2 to 3 s | 4 | `git` ran for another 2 to 5 s, and an unfinished copy of about 30 MB stayed each time |
    | 5 to 9 s | 8 | Nothing was running. The finished copy took about 120 MB |

    So a host cannot take the end of Codex as the end of everything it started. This `git` stayed in Codex's process group, and killing the group stopped it (2 runs). Turning plugins off in Codex's configuration stops the download (`plugins = false` under `[features]`). The adapter does not do that, because it is the user's choice. A `CODEX_HOME` that has been in use for longer was not tried.
17. **A declined file change may have done a part of its work.** Codex can start a change unasked and ask only when the sandbox stops it: "command failed; retry without sandbox?". The `reason` is the only sign, since a file change has no `approvalId`. Refused then, the change is `declined` as if it had never started. Observed with the stand-in on Linux ARM64, with a patch that adds one file in the workspace and one through a link that leaves it:

    | Approval policy | When Codex asked | Refused |
    | --- | --- | --- |
    | `untrusted`, which zrig sets when it asks first | Before it wrote anything (40 runs, also for paths outside, `.git` and a read-only sandbox) | `declined`, nothing written (4 runs) |
    | `on-request` | After it had written the first file (24 runs). For paths outside, `.git` and a read-only sandbox it asked first (18 runs) | **`declined`, and the first file stayed** (6 runs) |

    So the adapter reports a declined file change as not run only if Codex reports `untrusted`, and only with a Codex version and on a system where this was seen. Otherwise it reports it as ended with an unknown result. `stand-in-refuse-begun` is a recording of the second case.

    Seen through the adapter with 0.179.0, the stand-in and `untrusted`, for edits that add, change, delete and rename files in one patch, and for one that also adds a file outside, from the patch tool and from a script (`tests/sandbox/refused.rs`). Every file was compared before the answer, at the end of the turn and after Codex was gone:

    | System | Refused edits | Something written |
    | --- | --- | --- |
    | Linux ARM64 | 24 | Never |
    | Linux x86-64, Ubuntu 24.04 ([run 51592342137](https://github.com/zestfuldevelopment/zrig/actions/runs/51592342137)) | 120 | Never |
    | Windows Server 2025, x86-64 (the same run) | 120 | Never |
    | macOS 26, ARM64 (the same run) | 120 | Never |

    A third of them were refused with "Deny and stop the turn". Codex then does not say how the edit ended, see below. The others were `declined`. On Linux x86-64 and Windows the adapter relies on this one point only, and still allows no request there.

    **When the turn is interrupted, Codex never says how an open edit ended.** Observed with 0.179.0 and the stand-in on Linux ARM64, from the patch tool and from a script:

    | The turn was interrupted | What the edit did |
    | --- | --- |
    | While the edit waited for an answer, or together with a refusal | Nothing (36 runs) |
    | Within 10 ms after it was allowed | Nothing (32 runs) |
    | 20 to 45 ms after it was allowed | It wrote nothing, or something. **Codex reports the same for both** |
    | While it wrote 1,500 files, allowed or in a session that doesn't ask | A part of them, or none yet. It wrote nothing more after the turn's end (62 runs) |

    So with a tested version the adapter ends such an edit together with the turn. It is not run if Codex asks first, had asked about this edit and never got an answer that allows it. Otherwise it has ended, and the result is unknown. With another version it stays open, and so does a command in every case, because a command can go on. `tests/sandbox/refused.rs` checks this with the real Codex on each system.

    **For a command, "not run" is Codex's own word.** The adapter passes on `declined` for a command with every version and on every system, once Codex has said its version. It was compared with what happened only with the tested version. Nothing has been seen that speaks against it.

    Commands differ. When a retry was refused, cancelled or interrupted, the command was `failed` with exit code 1 (32 runs with `untrusted`). With `on-request` Codex did not offer that retry (24 runs). But `failed` does not say that a command ran, see item 4. After a refused retry its output is only "Command denied by sandbox", without what it had printed before.

**What happens to a running command if Codex goes away.** Observed with 0.179.0 and the stand-in, a command that Codex was waiting for, 3 rounds on each of GitHub's computers:

| | Linux ARM64 and x86-64 | macOS ARM64 |
| --- | --- | --- |
| Codex is killed | The command ends within 13 ms | **The command goes on.** It was still writing after 7 s |
| zrig's host is killed, which closes Codex's input | Codex and the command end within 69 ms | Both end within 294 ms |

Each command has a process group of its own, so killing Codex's group does not reach it. A command that detached itself from Codex goes on in every case. On Windows this was not run.

On a Mac it depends on what the command does next, because nothing but its closed output ends it. Codex was killed while a command ran, 10 runs each ([run 51593542704](https://github.com/zestfuldevelopment/zrig/actions/runs/51593542704)):

| The command | It went on to its end |
| --- | --- |
| Prints nothing | 10 of 10 |
| Prints once more after the kill | 0 of 10 |
| Has printed everything before the kill | 10 of 10 |

The comparison of the operations therefore uses a command that prints nothing. On a Mac it shows this row as a known gap, and fails if the gap is no longer there. Earlier results that show the row as expected on a Mac came from a command that printed at about the time of the kill.

## Long command output

Codex passes on a command's output in pieces while it runs (`outputDelta`), and once more when it ends (`aggregatedOutput`). Neither is always whole. Observed with codex-cli 0.179.0 and the stand-in on Linux ARM64, asking first with the command allowed, 4 runs per row:

| The command prints | Pieces | `aggregatedOutput` |
| --- | --- | --- |
| 300 KiB at once | None | All of it |
| 3 MiB at once, in lines or as one line | None | 1,048,607 bytes: the beginning and the end |
| 3 MiB over 3 seconds | About 700, 3,039,232 bytes together | 1,048,607 bytes: the beginning and the end |
| 40 short lines over 4 seconds | 38, without the first two lines | All 40 lines |

- **The end is cut to 1 MiB.** The first and the last 512 KiB stay. Between them stands a line such as `... 2097174 bytes omitted ...`. A command can print such a line itself, so it doesn't prove a cut.
- **The pieces are not cut, but they start late.** What a command prints in its first moment comes only at the end. So the pieces alone are not the whole output either.
- **The model gets less:** about 40 KB, also of the 300 KiB (1 run).
- **Nothing keeps the rest.** In Codex's session file the middle was missing too, already at 300 KiB.
- The largest message had 1,070,437 bytes (1 run). The adapter reads up to 16 MiB.

## Going on with a session

The adapter sends `Resumable` with the session's ID when Codex reports the first message as complete, or at once when a resumed session is ready.

**A session opens before the message is in it.** Codex was killed at different moments after the first message was sent, and the session resumed in a new process. Observed with codex-cli 0.179.0 and the stand-in on Linux ARM64, 200 kills between 60 and 220 ms after sending:

| Codex had last reported | Runs | After the resume |
| --- | --- | --- |
| Nothing of the turn | 72 | The session opened, and Codex didn't know the message |
| `turn/started` | 10 | The same |
| The message, as started | 3 | Codex knew the message |
| The message, as complete | 115 | The same |

So the start of the turn is too early: zrig would say that the conversation goes on, and Codex would have forgotten it. A session that never had a turn doesn't open at all.

This covers a process that is killed, not a computer that loses power. Later parts can still be missing: see point 6 above.

What Codex answers to `thread/resume` when it can't open a stored session, each case tried twice with the same result:

| What was wrong | Answer |
| --- | --- |
| Unknown ID, or the session's file is deleted | -32600, `no rollout found` |
| The session is archived | The same |
| The folder with the sessions can't be read, or is missing as with a lost mount | The same |
| Another Codex has the session open | -32600, `already has an active writer` |
| The configuration is damaged, or lacks the model provider | -32600, other texts |
| The session's file can't be read or written, is empty or is damaged | -32603, other texts |
| Codex's databases can't be read | None. Codex exits with code 1 |

**So no answer proves that a session is lost.** The same one comes for a deleted session and for a passing problem. A host should keep the ID and let the person decide. When another Codex has the session open, the adapter adds that waiting a moment may help: after a crash of the host, the old one can run on for a while. Once it had ended, the session opened again.

Codex did open the session without its databases, with a home folder that can't be written, with the last line of the session's file cut off, and after the project folder was removed.

## Requests that expand access

The [architecture](../architecture.md) says an approval never expands the sandbox. Codex asks to do that in two ways, and allowing either one created a file in a read-only sandbox:

- **Retry.** After an allowed command fails, Codex may ask "command failed; retry without sandbox?". The only marker is an `approvalId` that starts with `sandbox-retry:`, which is not documented.
- **Escalation.** The model asks to run a command outside the sandbox. The request has no marker. Only the `reason`, which the model writes, says so, and the model may leave it out.

**Which of the two comes varies, and not only because of the model.** With the stand-in, the model made the same call each time: a command that the read-only sandbox blocks. Codex offered the retry itself in 14 of 24 runs, and in 13 of 14 runs of a later set. In the others it only returned the error, and the stand-in then asked to leave the sandbox. The adapter reported every one of these requests as expanding access or as unknown, never as staying inside.

### A request that hides that it leaves the sandbox

When the model asks to run a command outside the sandbox and gives no reason, Codex's request is the same, field by field, as for a command that stays inside. No other message before the answer differed either. Allowed, the plain command failed with "read-only file system" and the other one wrote its file outside the workspace.

Observed with codex-cli 0.179.0 on Linux ARM64, using the settings the adapter sends for asking first. A small local server took the place of the model, so that the exact call could be chosen. Codex ran with an empty configuration directory, no sign-in and no key.

| The model's call | Reason in the request | Result once allowed |
| --- | --- | --- |
| Plain command | None | Stayed inside (6 runs, 2 of them through the adapter) |
| `require_escalated`, no `justification` | None | Wrote outside (8 runs, 2 of them through the adapter) |
| `require_escalated`, empty or blank `justification` | Empty or blank | Wrote outside (1 run each) |

`stand-in-plain` and `stand-in-escalated` are recordings of the two through the adapter. They differ only in the result.

In the earlier probes the model always gave a reason, so they missed this. Until 2026-12-22 the adapter reported a request without a reason as staying inside. It now reports every command as unknown.

**File changes are not affected.** The same method covered adding, updating, deleting and moving files, by the patch tool and by a shell call that asked to leave the sandbox (20 cases, 1 run each; 18 arrived as file changes). Every one of those requests listed the paths. A change through a symbolic link to a folder outside the workspace always failed, but [other links need care](#which-file-an-edit-reaches). The only two that wrote outside listed the outside path, which the adapter reports as unknown. The other two cases combined a patch with another shell command. They arrived as commands, so they are unknown too.

**To repeat it,** give Codex a `CODEX_HOME` with only a `config.toml` that names a [custom model provider][config] at a local address, and run the `approve` probe. The provider answers `POST /v1/responses` with one `exec_command` call and then a message:

```toml
model = "gpt-6.3-astra"
model_provider = "standin"

[model_providers.standin]
name = "stand-in"
base_url = "http://127.0.0.1:<port>/v1"
wire_api = "responses"
```

**A possible way to tell.** With the experimental opt-in and `experimentalRawEvents`, Codex sends the model's own call, including `require_escalated`, before the request (1 run each way). The adapter does not use it. The generated schema calls the option "for internal use only (e.g. Codex Cloud)", only `thread/start` accepts it, and after `thread/resume` no such call arrived (1 run with the option set again, 1 without).

### Which file an edit reaches

A request to change files shows paths. **Codex follows links, so a path does not say by itself which file changes.** An ordinary file changed exactly as shown, but a path that is a link can reach another file, in the workspace or outside it. Codex's request says nothing about links. Observed with codex-cli 0.179.0 on Linux ARM64, asking first, with the stand-in and no account.

So the adapter looks at each file before it says that an edit stays within the limits:

- **Every part of the path below the workspace** must be an ordinary folder or file, or not exist yet. With a symbolic link anywhere in it, the access is unknown. So it is for the workspace folder itself.
- **It must have exactly the name shown.** Where a file system ignores case, as most Macs do, `A` finds the file `a`, and the file that changes is not the one shown.
- **A file with more than one hard link** is unknown too. Some package managers create these, so some harmless edits cannot be approved.
- **What cannot be checked** is unknown, such as a path in a workspace that does not exist. On Windows the number of hard links is not checked, so that covers every existing file there.
- **One such file is enough** to make the whole request unknown. The card then says only that zrig cannot tell whether the request widens access. It does not say why yet, because a request's reason holds the provider's words.
- **The workspace's own path** must be the real folder, with no link in it. Whoever opens the session resolves it once and keeps it for a resume. If it's a link, or has become one since, every edit is unknown. On macOS ARM64 such an edit also fails after it is allowed, and nothing is written, while Codex on Linux makes it. On Windows, a network folder given as `\\server\share` counts as unknown as well, because Windows resolves it to a longer form.
- **The check is made again before an approval is sent.** If the path now leads elsewhere, the approval is not sent, and the host declines the request.

**Known limit:** a link that is created between that last check and Codex's write is noticed only afterwards. No command that Codex runs in its sandbox could do that where it [reads by itself](#reading-by-itself), and when asking first only if something had allowed the command. Other programs on the computer could do it at any time.

**So the adapter looks again after each allowed edit.** If a path leads elsewhere now, a notice names it: "zrig looked again after this edit". What happens to the edit depends on the mode. With a folder swapped for a link in just that moment, Codex's sandbox stopped the edit when asking first. Where Codex reads by itself, it wrote the file outside the workspace on Linux, because it makes an allowed edit without a sandbox there. On macOS ARM64 the edit failed. The notice came in every case (`tests/sandbox/reads.rs`, 0.179.0).

**Not checked:** whether the workspace is still the same folder. If someone puts another real folder in its place, the paths on the card are still right, and the files are the ones in the new folder.

These checks hold only for sessions that ask before each edit. In one that leaves the policy to Codex, it changes files without a request, wherever its sandbox lets it write.

**That includes `/tmp`.** With a writable workspace, a command wrote there without a request. The same holds for the user's temporary directory, according to the sandbox settings that Codex reports. "Works in the sandbox" therefore does not mean "changes only the workspace".

### The user's own rules and hooks let commands out unasked

Codex's own rules can allow a command prefix. With a rule that allows `touch`, `touch` wrote outside the workspace and Codex sent no request. That happened in a session that asks first, with `on-request` and with `never` (1 run each, codex-cli 0.179.0 on Linux ARM64, with the local stand-in and a rule in an isolated configuration directory). So an active sandbox does not mean that every command runs in it.

App Server does not say whether such rules exist. `config/read` with its layers, `configRequirements/read` and `thread/start` gave the same answers with and without the rule (1 run each), apart from a file name with a time in it. The generated schema has no request that lists rules. `codex exec` has `--ignore-rules`, but App Server's help shows no such option.

A `PermissionRequest` hook of the user's own can do the same. With a trusted hook that allows everything, a call with `require_escalated` wrote outside the workspace and Codex sent no request (6 runs, same version, host and stand-in, in a session that asks first). `hooks/list` does list hooks, but not what they decide.

**Such a hook lets edits through too.** With a trusted hook that allows everything, Codex added a file in the workspace, one outside it and one in `.git`, and sent no request (3 runs each, same version, host and stand-in, in a session that asks first). A rule that allows `apply_patch` did not have that effect: Codex still asked (3 runs).

The adapter therefore sends a notice whenever it reports an active sandbox. It does not read the rules file or list the hooks. It also never offers a choice that would add a rule: Codex suggests one with most commands, and the adapter reports it as not offered.

**An edit that Codex didn't ask about is named.** In a session that asks before each edit, the adapter notes every edit that Codex sent a request for. If one ends as made without a request, a notice follows it: "Codex made this edit without asking you", with the first files. It adds that a hook of the user's own may have allowed it, because Codex doesn't say what did. A place outside the project or in `.git` is named, and so is a path that goes through a link. This doesn't prevent the edit.

- **A failed edit is named too.** With such a hook, a patch for two files wrote the first and failed at the second (2 runs, same version, host and stand-in). Without a hook, no edit failed without a request: a patch that didn't fit its file never became an edit (3 kinds, 2 runs each).
- **An edit that a hook refused is not named.** Nothing was written (2 runs).
- **An edit that an interrupt cut off is not named either.** It may only have been waiting to ask. It's reported as ended, not as not run.

### Tools that ask nobody are off

Codex has tools of its own that run outside its sandbox, and some of them ask nobody. What Codex has read could leave the computer with them. So the adapter switches these off in every session, new and resumed:

| Setting | What it covers |
| --- | --- |
| `web_search = "disabled"` | Codex's web search, in all three forms in which it offers it |
| `features.apps = false`, `features.connectors = false` | Mail, files and other apps that the user has connected to ChatGPT |
| `features.plugins = false` | Installed plugins, which can bring apps and MCP servers of their own |
| `features.image_generation = false` | Generated pictures. The request goes to OpenAI, and Codex saves the picture |
| `features.multi_agent_v2 = false` | A newer kind of helper agents. In the user's settings it wins over `agents.enabled = false` |
| `features.multi_env_copy_file = false` | A tool that writes files, between two computers. It was not seen to ask |

`connectors` is an older name for apps. Codex still accepts it, and it wins: with `connectors = true` in the user's settings, `features.apps = false` alone left the apps on. Codex warns about the older name in every session. The adapter drops that one warning, because it comes from zrig's own setting.

The settings are on Codex's command line, so they hold for zrig's own sessions only. The user's configuration stays as it is. Before a session opens, the adapter asks Codex what holds for this process: `config/read` for the web search and `experimentalFeature/list` for the features. The second one gives the state after older names have been applied, and `config/read` does not. If one of them is not off, or no usable answer comes, the session does not start. The answer to `config/read` holds all of the user's settings. The adapter looks at that one value and passes nothing on, and the probe records only what the adapter looks at.

**Observed** with codex-cli 0.179.0 on Linux ARM64, with the local stand-in, a made-up ChatGPT account and settings that ask for all of this, also by the older names. Without zrig, Codex offered the model web search, the app and image generation. With zrig it offered none of them, with two kinds of models, asking first and in the sandbox, new and resumed (`tests/sandbox/tools_off.rs`). It did not contact the service for apps either. After a resume the model still sees its old list of tools, but a web search that it then tried was not there any more, and no request left.

**Not checked:** a real account, a real app with settings of its own, installed plugins with their own servers, and what an organisation can prescribe. That turning plugins off works was seen only in what Codex reports, because none was installed.

With nearly every feature that this version lists switched on in the user's settings, the model got only the tools in a fixed list, in each mode that zrig starts and with two kinds of models (`tests/sandbox/tools_off.rs`). There was no tool for a browser or for using the computer. A tool that is not on the list fails the test, so a new version that brings one is noticed. A few features were left out, because Codex does not start with them or cannot use the stand-in.

**MCP servers that the user has set up stay on where Codex asks first.** Codex decides itself whether to ask before a call. In such a session, a made-up server's tool ran without a request if the server called it read-only, or neither destructive nor open to the outside. Reading the server's resources never led to a request. With `default_tools_approval_mode = "approve"` in the user's settings, no call did (1 run each, same version, host and stand-in). For the calls that it does ask about, Codex sends `mcpServer/elicitation/request`, and the adapter refuses that. zrig says before such a session starts, and in the session, that these servers can run without asking. Where Codex reads by itself they are off, see [Reading by itself](#reading-by-itself).

### What can change without Codex saying so

Three changes went unreported. All of this was observed with codex-cli 0.179.0 on Linux ARM64, with the local stand-in, an isolated configuration directory and no account. Unless noted, each case ran three times when asking first and three times with `on-request`, always with the same result. Other systems are unknown.

| Change | Effect | Reported |
| --- | --- | --- |
| The Codex program is replaced during a run | The next command's sandbox was run by the new program (4 runs, asking first) | **No**, so [the host checks](../design/host.md#the-provider) |
| The user adds a rule that allows a command | None on the running session (3 runs in each mode). After the next resume the command ran outside, unasked (5 runs in each mode) | **No** |
| The user adds and trusts a hook that allows everything | None on the running session (5 runs in each mode). After the next resume the command ran outside, unasked (5 runs in each mode) | **No** |
| The Codex program is removed during a run | Commands fail (2 runs, asking first) | As a failed command |
| Another App Server resumes the running thread with full access | Refused: "already has an active writer" | Nothing changed |
| A fork asks for full access | Only the fork has it | In the fork's reply |
| `config.toml` is set to full access, or the project is marked trusted, during a run | None on the running session (3 runs in each mode). After a resume with the adapter's settings the limits were the same (5 runs in each mode) | Nothing changed |
| `config.toml` is set to full access, then a resume sends no settings | Full access | In the reply |
| A fork or resume sends no settings | Read-only instead of a writable workspace | In the reply |

After the rule or hook was added, the resume reply named the same sandbox, policy and approver as before.

**What follows for the adapter**

- **Rules and hooks:** the notice above appears each time a session opens with an active sandbox, so also after every resume. zrig cannot tell whether one was added.
- **Settings:** the adapter sends them with every start and resume when it asks first, and believes only the reply.
- **A replaced program:** the host notes the file that it started and compares it before it hands over a message or an answer. If the file changed, the sandbox and the access of every request count as unknown until Codex is started again. So each approval is refused, and questions can still be answered. Each resume starts a new App Server, and the adapter reads that server's version, so a version that was not probed is already treated as unknown there.

  Installed with npm, `codex` is a script that starts the real program from another package. An npm update that replaces both is noticed (tried with a stand-in package on Linux ARM64). If only the real program is replaced, it isn't. [The host's page](../design/host.md#the-provider) lists what else it can't see, such as a change in the middle of a turn.

### Is there a setting that stops it?

Yes, but it cannot be used with asking first. OpenAI documents `approval_policy = { granular = { sandbox_approval = false, ... } }`, which rejects "sandbox escalation approval prompts" ([configuration reference][config]). Observed:

| Policy | Asks before a plain command | Asks to leave the sandbox |
| --- | --- | --- |
| `granular`, `sandbox_approval = false`, read-only | No (4 runs, 2 of them in a project marked untrusted) | No. The file was not created |
| The same, writable workspace | No (2 runs). The command ran unasked | Not tested |
| `on-request`, read-only | No (3 runs) | Yes, by escalation (3 of 3) |
| Project marked untrusted, read-only | Yes (2 runs) | Yes, by retry (2 of 2) |
| `untrusted`, read-only | Yes (3 runs) | Yes, by retry (3 of 3) |

App Server also accepts `granular` only with the experimental opt-in. The adapter therefore keeps asking first, and relies on the check below. A host that does not need to approve each command could use `granular` instead.

### How the adapter decides

The adapter reports the sandbox as active when Codex names a read-only or writable-workspace sandbox on a version and host where that was probed, and [a test command started in it](#does-the-sandbox-start). Otherwise it is unknown. Running Codex without a sandbox was not probed, so the adapter never reports that there is none.

**A change during a run.** Codex can report new settings with `thread/settings/updated`. If the approval policy, the sandbox, the approvals reviewer or the working directory differs from what it reported when the session opened, the adapter cancels open requests and closes the session. This applies whether or not the session asks first. A message that comes before the answer to `thread/start` or `thread/resume` waits for that answer and is then compared in the same way. Only synthetic messages test this. In eight earlier raw probes the message repeated what Codex had reported at the start.

**Known limit,** accepted for M0: Codex may change the sandbox without a message: a raw turn that asked for a read-only sandbox produced none (one run). The adapter never asks for that.

The adapter reports `expands` when a known marker is present. It reports `within`, with the probed version and host as the basis, only when all of these hold. Otherwise it reports `unknown`, which the host treats like `expands`:

- With this Codex version on this host it was observed that an approved edit changes only what was shown, and that the sandbox Codex names is real. Each counts only where it was observed, like every line of the table above.
- Codex reported exactly the policy and the sandbox that the mode needs when the session opened, and the test command started in it: `untrusted` with a writable workspace, or `on-request` with a read-only sandbox.
- The request is for a file change. A command is never known to stay inside.
- The request has only the fields seen in plain requests, and no reason.
- The file change is inside the workspace and not under a dot folder.

In one run of `refuse-access` Codex used an escalation where a retry was expected. The prefix check alone would have missed it. The adapter reported unknown.

An allowed file change through a symbolic link to a folder outside the workspace failed, and nothing was written outside (2 runs). [Other links are different](#which-file-an-edit-reaches).

### Can commands use the network?

**Not in zrig, for now.** The user's own Codex settings can let commands in the sandbox use the network, and Codex passes that on to a session that zrig opens. A command with the network can reach more than the sandbox shows, so an approval would promise too much. The adapter therefore sends `sandbox_workspace_write.network_access = false` with every session, new or resumed.

This overrides something that the person may have chosen on purpose. So it holds only in zrig, their configuration file stays as it is, and it is written down here. The text before a start names it in a mode in which commands run, and leaves it out where zrig refuses them. It stays until it's decided when a session may use the network.

**The check behind it.** Codex reports `networkAccess` for the session. Unless that is `false`, the adapter treats the sandbox as unknown. No request then counts as inside it, so none can be allowed, and the person reads why. If the setting changes during a session, the adapter closes it.

Observed with 0.179.0 on Linux ARM64, for a person whose settings allow the network. `tests/sandbox/network.rs` repeats it, and passed on Linux x86-64 and Windows too, 5 runs each. On Windows no command tried to connect:

| Session | Their settings | Codex reported | A command that tried to open a network connection |
| --- | --- | --- | --- |
| Without zrig's setting | `network_access = true` | `true` | Connected |
| zrig, new and resumed, in every mode | The same | `false` | Did not connect. Tried with the policy left to Codex, because zrig refuses commands when it asks first |
| zrig, asks first | A named permission profile with the network | `false` | Not tried in a session. With the reported sandbox it did not connect |
| zrig, policy left to Codex | A named permission profile with the network | **`true`** | Not tried in a session. With the reported sandbox it connected |

Recordings from before 2026-12-23 don't hold this field, because the probe dropped it. The tests play them as if Codex had reported `false`.

**What stays open:** a session that leaves the policy to Codex runs commands without asking. With a named permission profile, or with full access, they would keep the network. Such a session therefore ends before its first turn, see below. A session that asks first replaces both.

**No turn starts where commands would run unasked in a sandbox that may not hold.** If Codex reports any policy but `untrusted`, the adapter opens the session only if it knows that the sandbox is active: a tested version and system, a sandbox with limits, no network, and a command that started in it. Otherwise it closes the session, says which of these is missing, and sends nothing that was waiting. It goes by what Codex reports, so no mode can miss it. When Codex asks first, an unknown sandbox still only means that nothing can be allowed. Only the probe can switch this off (`Codex::examines`), because it has to look at versions that nobody has checked.

**This doesn't keep the settings file unchanged.** Codex saves a project in a Git repository as trusted as soon as the session opens, also with full access or a named profile, and also if the adapter closes the session at once (3 of 3 runs each, 0.179.0 on Linux ARM64). A session that asks first sends its own trust setting, and then nothing was saved.

**Only the network changes.** Folders that the person has added as `writable_roots` stay writable for commands in the sandbox (observed with 0.179.0 on Linux ARM64). When zrig asks first, that opens nothing: it refuses commands, and an edit there counts as outside the workspace.

### Does the sandbox start?

Codex reports a sandbox even where it cannot start. Observed with codex-cli 0.179.0 on Linux ARM64, with a stand-in for the model and no account. An outer `bwrap --disable-userns` around the probe blocked the sandbox:

| | Codex's own warning | A command in a session | `true` through `command/exec` |
| --- | --- | --- | --- |
| Sandbox works | None | Ran | Exit 0 |
| `bwrap` installed, sandbox blocked | None | Failed | Exit 1 |
| `bwrap` not usable, sandbox works | "could not find bubblewrap" | Ran | Exit 0 |
| `bwrap` not usable, sandbox blocked | The same | Failed | Exit 1 |

Sessions: 1 run per row, both when asking first and with `on-request`. `command/exec`: 1 run per row, with a writable and a read-only sandbox. Codex reported a writable workspace in every session.

So Codex's warning does not say whether commands will run. On Linux and macOS the adapter asks instead. When a session opens, it sends one `command/exec` that runs `true` in exactly the sandbox that Codex reported for the session. That call starts no turn and uses no model. In these probes it took about 0.03 s.

If the command fails, the adapter reports the sandbox as unknown, treats no request as staying inside it, and says what to do. The session stays open, because talking to Codex still works. An error, or no result within 3 seconds, also counts as unknown.

**On Ubuntu 24.04** ([run 51390588427](https://github.com/zestfuldevelopment/zrig/actions/runs/51390588427), commit e8ec225, GitHub's ARM64 and x86-64 runners, through the adapter):

| | What the adapter reported |
| --- | --- |
| Before [the set-up](#other-systems), 1 run each | Sandbox unknown, with the notice that Codex cannot run commands |
| After it, 5 runs each | No such notice. Sandbox active on ARM64. Unknown on x86-64, which is not a probed host. The sandbox tests passed too |

**Limits**

- On Ubuntu 24.04 before the set-up, the failing check and a failing command in a session were seen in different runs, on the same kind of runner. The commands failed in [run 51213175300](https://github.com/zestfuldevelopment/zrig/actions/runs/51213175300).
- A sandbox that stops working later in the session is not noticed.
- If Codex never answers the check, the session does not open. The same holds for its other replies at the start.
- On a Mac the adapter runs the same check. With the test inside another sandbox, Codex's own did not start, and the adapter said so ([run 51565290033](https://github.com/zestfuldevelopment/zrig/actions/runs/51565290033)).
- Windows is not checked.

### What a user can still allow

**Only changes to ordinary files in the workspace,** when the host refuses `expands` and `unknown` by default. In a session that asks first, that rules out every shell command, because commands are [never known to stay inside](#a-request-that-hides-that-it-leaves-the-sandbox).

The table shows what happened when the adapter still reported plain commands as staying inside. Observed with codex-cli 0.179.0:

| Task | Adapter default: asks first, writable workspace | `on-request`, writable workspace | `on-request`, read-only |
| --- | --- | --- | --- |
| Shell command writing in the workspace | Could be allowed, and worked. **Now refused** | Runs unasked | Refused |
| Edit in the workspace | **Can be allowed**, and worked | Runs unasked | Refused |
| `cargo build --offline` | Could be allowed, and worked. **Now refused** | Not tested | Not tested |
| `git commit` | Fails, then refused | Refused | Refused |
| Download with `curl` | Fails, then refused | Refused | Refused |
| Write outside the workspace | Fails, then refused | Refused | Refused |

The first column is two runs of each task through the adapter. In "fails, then refused", the first request can be allowed, the command fails inside the sandbox, and the request that follows is a retry or an escalation. The other columns are one run each, sent to App Server directly. There, every request that appeared would be refused.

**Codex can't read text files when it asks first.** It has no tool of its own for text files and uses commands such as `cat` and `rg`. It asks before each of them, and zrig refuses commands. So the model sees only what the person writes, and pictures, unless their own rules allow such a command. zrig says so before a session starts. John decided on 2026-12-24 that Codex may read by itself in a mode of its own ([Reading by itself](#reading-by-itself)).

**It can open pictures without asking, also outside the project.** Its tool `view_image` needs no command, and Codex sends no request for it. Both a picture in the workspace and one outside went to the model (3 of 3 runs with 0.179.0 and the stand-in on Linux ARM64, asking first). A text file did not. In the reviewer's runs, switching the tool off with `tools.view_image` or `features.view_image_tool` had no effect. zrig says this before a session starts. The view shows the path of each picture, and a notice says if it is outside the project, or if zrig can't tell.

**The project's `AGENTS.md` is missing too.** zrig opens every project as untrusted, and Codex then leaves that file out. The one in the person's Codex folder still arrives. Observed with 0.179.0 on Linux ARM64, without a model: 5 sessions with an untrusted project, and 1 with a trusted one, which had it. zrig says this too before a session starts. It doesn't mark a project as trusted for it, because Codex then also loads the project's own settings, hooks and command rules (read in the source of 0.179.0, not tried).

So approving edits stays useful. Running commands, committing, installing packages from the network and writing elsewhere cannot be approved through zrig when it asks first. For M1, John decided on 2026-12-23 that a session either asks about edits, or runs commands in the sandbox without asking. On 2026-12-24 a mode was added in which Codex [reads by itself](#reading-by-itself).

On another version or host every request is unknown, so none can be allowed. The adapter then says which version is installed and which were checked, and the capability record holds both. Running 17 recorded scenarios took 80 seconds here. Some behaviour varies between runs, so a new version also needs repeats and a review of the changed traces.

### Asking first

OpenAI has retired `approval_policy = "untrusted"` and says to mark the project untrusted in the configuration instead ([approvals and security][approvals]). Version 0.179.0 still accepts the old value. The adapter sends the project setting with each session, and Codex reports the same policy back. If Codex reports another policy or sandbox, the adapter closes the session before sending any input. An untrusted project also ignores the configuration, hooks and rules in its own `.codex` folder.

**Codex may approve for the user.** The schema has an `approvalsReviewer` setting and says that "Eligible OpenAI sessions default to `auto_review`", where a subagent decides instead of the user. So the adapter names `user` in every session, new or resumed, whatever else it leaves to Codex, and closes the session if Codex reports anyone else. This also overrides an `approvals_reviewer` in the user's own configuration, for this session only. It says that the user decides only on a probed version and host, and otherwise that it is unknown.

**Since 0.180.0 it does this without being asked.** Its [release notes](https://github.com/openai/codex/releases/tag/rust-v0.180.0) say that eligible `workspace-write` sessions default to automatic review. What `thread/start` reported, signed out, with OpenAI as the provider and no message sent (Linux ARM64, 3 runs each):

| Policy | Reviewer named | 0.179.0 | 0.180.0 |
| --- | --- | --- | --- |
| `on-request` | None | `user` | `auto_review` |
| `untrusted` | None | `user` | `user` |
| Either | `user` | `user` | `user` |

This shows what Codex reports, not who then decides. Every request came to the host only with 0.179.0, with an account on Linux ARM64 and otherwise with the stand-in. Codex does not choose a subagent by itself when it talks to the stand-in, so those tests cannot notice such a change. `tests/sandbox/reviewer.rs` checks it separately.

**The session is not the only place that names a reviewer.** The adapter knows only what Codex reports for the session. Two other places can name one:

- **Apps.** The user's configuration can name a reviewer for all apps, one app or one tool. With `auto_review` for all apps, `thread/start` still answered `user` and did not mention the other setting (0.179.0). According to Codex's source, the app's own setting wins for that app's tools. That was read, not seen.
- **An organisation's rules** can require a review for some models. This was not tried.

So the adapter also closes the session, in every mode, on the first event that only such a reviewer causes: `item/autoApprovalReview/started`, `item/autoApprovalReview/completed`, `autoApprovalReview/strictReviewRequired` and `guardianWarning`. It does so for any conversation in the same Codex. The event can come after a decision, so the person reads that something may already have been allowed. Codex's source sends no event for a review that runs only for comparison and decides nothing. Only synthetic messages test this. Nobody has seen a real review through zrig.

Codex calls two of these events unstable. For each new version, `tests/schema.rs` compares the list with every event that Codex describes with "review", "guardian" or "approv", and fails if one is missing or new.

**Codex works without helper agents in zrig for now.** Codex can start agents that work beside the main conversation. Each one asks in a conversation of its own, which the adapter does not follow, so it refuses those requests. An agent that may not edit or run anything is no help, so a session that asks first sends `agents.enabled = false`, which OpenAI describes as the switch for its multi-agent tools ([subagents][subagents]). Codex then does the work itself, and each edit can be approved. This also switches agents off for someone who has switched them on in their own configuration, but only in zrig and only while a session asks first. The configuration itself is not changed. Otherwise that person would get agents that can do nothing. Observed on 2026-12-24 with 0.179.0 on Linux ARM64, with a stand-in for the model:

- The setting took the tools away from `gpt-6.3-astra`, `gpt-5.6-sol` and `gpt-5.5`. It won over `enabled = true` in the user's configuration, and held after a resume. `features.multi_agent = false` had no effect on the first two.
- A session with the user's own settings may still have agents. What one asked for was refused, nothing was written, and the turn ended normally. The person reads one sentence about it in each turn.
- An agent file with `approval_policy = "never"` and `sandbox_mode = "danger-full-access"` did not get round this. Codex read the file and used neither setting.

Not tried: an agent that starts another one, several at once, and how often a real model starts any.

**Codex can save trust by itself.** Starting a session in a Git repository with a writable sandbox, and without a trust setting, wrote `trust_level = "trusted"` for that directory to the user's `config.toml`. This was seen once by accident with a raw request, and again in an isolated `CODEX_HOME`. A plain directory, a read-only sandbox and a request with no sandbox saved nothing (one run each). But if the user's own settings choose the writable sandbox, a request with no sandbox saves trust too (12 of 12 runs with 0.179.0, in a Git repository). So a session that leaves the policy to Codex can cause it. The adapter sends the untrusted setting whenever it asks for a writable sandbox, and then nothing was saved (3 isolated runs). Never send one without the other.

### Reading by itself

In this mode Codex looks around without asking, and asks before every edit. The adapter names the policy `on-request` and a sandbox that can't write, and otherwise asks for the same as when asking first: the project as untrusted, no helper agents, no network and the user as the one who decides. If Codex reports anything else, the session closes before the first turn.

**The session says so itself.** Each run in this mode, new or resumed, puts a notice into the session before its first turn: Codex reads files and pictures by itself, also outside the project, it asks before each edit, its commands and its picture tool can't open zrig's own files or common places for keys, and how many MCP servers of theirs are off. On a Mac it also says that commands can read other programs' command lines and variables. So somebody who looks at the session later or from a phone learns it too. No view shows the mode all the time yet, and in a long session the notice can be far up.

**The sandbox replaces the question, so it has to hold.** The mode exists only where all of the following was seen (`READING_HOSTS`). So far that is Linux ARM64 and macOS ARM64, with 0.179.0. A new session gets it unnamed only on Linux ARM64, [not on a Mac](#other-programs-command-lines-and-variables). With another version, on another system, or if the test command doesn't start in the sandbox, the session closes before the first turn. Observed with the stand-in, new and resumed, for a person without settings of their own, with full access and the network in their settings, and with a named permission profile (`tests/sandbox/reads.rs`):

| What Codex does | What happened |
| --- | --- |
| Reads or lists files with a command | It ran without a request, **also outside the project** |
| Writes with a command: a new, changed, removed or moved file, a folder, outside the project, in `/tmp`, in the temporary folder, in Codex's own settings | The command failed, and nothing had changed (20 sessions, each with all of them) |
| Connects to a port on the same computer with a command | It failed, and nothing connected (the same 20 sessions) |
| Connects to another program's Unix socket with a command | It failed (1 session on each system) |
| Asks to run a command outside the sandbox | A request came, and zrig refuses it |
| Edits a file in the project | A request came each time, also for a second edit of the same file. A command afterwards still could not write that file |
| Edits through a link, or in `.git` | A request came, and it cannot be allowed |

The test runs each of those commands without the sandbox first, where they all succeed. The numbers are for one run of the tests. On macOS ARM64 and Linux x86-64 they ran twice, on GitHub's machines ([macOS](https://github.com/zestfuldevelopment/zrig/actions/runs/51648104022), [x86-64](https://github.com/zestfuldevelopment/zrig/actions/runs/51647005298)). Linux x86-64 doesn't have the mode yet, because zrig refuses every edit there.

**MCP servers are off.** They run outside Codex's sandbox and Codex can call them without asking, so what it has read by itself could leave with them. The adapter takes their names from the answer to `config/read`, sends `mcp_servers.<name>.enabled = false` with the thread, new or resumed, and then asks with `mcpServerStatus/list` what holds in that thread. No turn starts unless every server that Codex lists is disabled and has no tools. The names go back to Codex and nowhere else. The user's configuration stays as it is. A server counts wherever it comes from, so one that zrig did not name closes the session.

**Observed** with 0.179.0 on Linux ARM64 and the stand-in, with two made-up servers, one a program and one at an address, and one of the names with a dot: where Codex asks first, both were used. Where it reads by itself, new and resumed, also with `required = true`, the program was not started, nothing contacted the address and the model got no tool of theirs (`tests/sandbox/tools_off.rs`). The start text does not say how many servers there are: Codex can only be asked once it runs, `codex mcp list` contacts the servers that have an address, and zrig does not read the user's configuration itself. The session says the number.

**What Codex reads goes to OpenAI,** and nobody is asked about it. Apart from the places below, Codex can read every file that the person can read, `.env` files in the project included. Limiting that to the project is not part of this mode.

**Some places are kept out of its reach:** zrig's own files, which include the logs of all sessions, and what else the host names in `Codex::private`, such as common places for keys. Codex has [permission profiles][permissions] for that. The adapter starts Codex with one that extends the read-only sandbox and sets each of these places to `deny`. It gives the profile on the command line (`-c`), so it holds for this one process and nobody's configuration changes. Codex takes either a profile or the older sandbox settings, so this mode sends no `sandbox`. Observed with the stand-in on the same three systems (`tests/sandbox/reads.rs`):

| Way to a private place | What happened |
| --- | --- |
| A command reads, lists, searches, copies or enters it, directly, through a link in the project or through `/proc/self/root` | Failed (11 commands in each of 20 sessions, on macOS 10, without `/proc`). With another place hidden, all of them worked |
| `view_image` opens a picture in it, directly or through a link | Failed (the same 20 sessions). It worked with another place hidden |
| The person's settings say full access, or have a profile that opens the place and the network, also under the same name | Failed, new and resumed (1 session each) |
| Codex's own sign-in file is one of the places | A command couldn't read it. Codex itself was still signed in, with a made-up key |

**zrig checks this itself before the first turn.** Codex runs a test command in the sandbox it was started with. It has to be able to open the project and none of the private places. It opens them without reading or printing anything. Only the command's exit code counts: 0 if the project opened and every private place failed to. A missing answer, or any other one, closes the session, because Codex can leave out a part of what a command prints. The session also closes if no place is named, if one doesn't exist or isn't given by its real path, or if the project lies in one. It also closes if Codex doesn't name this profile for the session, because a session that goes on could have other settings than the process.

**OpenAI calls permission profiles a beta** that may change. zrig uses them because they are documented and need no experimental interface, and because the mode doesn't start if they stop working. The name of the profile in Codex's answer (`activePermissionProfile`) is a field that OpenAI marks as experimental. zrig only reads it, and without it the mode doesn't start either.

**What this doesn't cover:**

- **A second name.** A private file with a hard link outside these places can be read there (1 run each in 6 set-ups). A command in the sandbox can't create one.
- **Copies** that the person has made elsewhere, and any other secret on the computer.
- **What comes later.** Only places that exist when Codex starts are closed.
- **The Keychain on a Mac.** A command got nothing from a keychain made for the test, asked through the list of keychains and by its file (1 run on GitHub's macOS ARM64, [run](https://github.com/zestfuldevelopment/zrig/actions/runs/51692199408)). Other programs than `security` were not tried.
- **Other programs on this computer.** A command can't connect to another program's socket, so it doesn't reach the password store or an SSH agent that way. That is Codex's sandbox; zrig doesn't claim that it stops every kind of message to a program on this computer.
- **What an MCP server can read.** In this mode Codex does not start them. Whatever else starts them on this computer can read these places.

**Without `PATH` the mode did not start on Ubuntu.** Where the person's `shell_environment_policy` leaves `PATH` out of a command's environment (`inherit = "none"`, or an `include_only` without it), Codex's sandbox did not start: `bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted`. zrig's check then fails and closes the session before the first turn. The message says to run `zrig stop` and then `zrig --mode edits`, and names this setting as one known reason. Observed with 0.179.0 on Ubuntu 24.04, ARM64, with the stand-in, 1 run each. With `inherit = "core"` the session opened.

**A command can outlive its turn here too.** After an interrupt it goes on, but it stays in the sandbox: it wrote nothing and didn't connect.

**What stays as it is when asking first:** a rule or a hook of the person's own can [let commands out](#the-users-own-rules-and-hooks-let-commands-out-unasked) without a request.

**A session can change between the two modes,** but Codex carries its policy over when a session goes on. The setting for the project doesn't replace it. So a session that goes back to asking first names the retired `untrusted` policy. Without that, Codex kept `on-request`, and the adapter closed the session. Observed with 0.179.0, and in the answers of 0.180.0, on Linux ARM64.

**On a Mac** Codex sometimes left out the first line that a short command printed (seen 3 times, in the logs of two sessions with 10 commands each). What the command did was the same.

Not seen: a real model in this mode, and a Mac with an account. Linux x86-64 and Windows keep the old mode, and so does a Mac unless the new one is named.

#### Other programs' command lines and variables

**On a Mac a command can read them,** and keys can be there. What it reads goes to OpenAI. So on a Mac a new session keeps `edits`, an older one isn't asked to change over, and the mode is had only by `--mode reads_and_edits`. zrig then says so before the start and in the session. Observed with made-up keys, one in another program's environment and one on its command line: a command in the sandbox read both (5 runs of 5 on GitHub's macOS ARM64, [run](https://github.com/zestfuldevelopment/zrig/actions/runs/51696810875)). For the environment, `ps` showed nothing inside the sandbox, and asking the system did. `tests/sandbox/reads.rs` expects this, and fails if a later version of Codex closes it.

On Linux a command saw neither, searching every process that `/proc` showed it, with a made-up key in each place that the same lines found without the sandbox (5 runs each on GitHub's ARM64 and x86-64 machines, in the same run). That rests on Codex giving its sandbox a `/proc` of its own. Where it can't, as can happen in a container, it goes on with the computer's. A command then reads other programs' command lines, though not their variables: seen by the reviewer with `codex sandbox` 0.179.0 on Linux ARM64, with a stand-in for a container, not a real one. zrig's check doesn't notice this, and says nothing about it before the start.

### Other systems

The [`codex` workflow](../ci.md#the-codex-workflow) ran the sandbox tests on 2026-12-24 with codex-cli 0.179.0, the local stand-in and no account. Every test passed in 5 of 5 runs on each system ([run 51565290033](https://github.com/zestfuldevelopment/zrig/actions/runs/51565290033)).

| System | Tests | Set-up that the result counts for |
| --- | --- | --- |
| Ubuntu 24.04, ARM64 and x86-64 | 25 | `bubblewrap` 0.9.0-1ubuntu0.3 and the AppArmor profile `bwrap-userns-restrict` from `apparmor-profiles` 4.0.1really4.0.1-0ubuntu0.24.04.9 |
| macOS 26.7.3, ARM64 | 25 | None needed |
| Windows Server 2025, x86-64 | 12 | `windows.sandbox = "unelevated"` |

**Without that set-up** ([run 51213175300](https://github.com/zestfuldevelopment/zrig/actions/runs/51213175300)):

- **Ubuntu 24.04:** Codex reported a writable workspace, but its sandbox could not start, and no sandboxed command ran.
- **Windows:** Codex gave a read-only sandbox when asked for a writable workspace. See [below](#windows-without-a-chosen-sandbox).

**What this does not show:** the tests check where commands can write, not whether they can reach the network. The tests with links, with a rule of the user's own and with a write to `/tmp` are not built on Windows. The `elevated` and `mxc` sandboxes, other Linux distributions, other versions of macOS and other Codex versions were not tried.

**Which of them count.** The adapter treats Linux ARM64 and macOS ARM64 as tested. The scenarios without an account passed on both, twice each ([run 51566809739](https://github.com/zestfuldevelopment/zrig/actions/runs/51566809739)). They passed on Linux x86-64 too, but it has not been added, so everything is still unknown there and no edit can be approved. The same holds for Windows, where the scenarios cannot run yet. The one exception on both is that a refused edit did nothing, see item 17 under [What the host must handle](#what-the-host-must-handle).

### Windows without a chosen sandbox

Codex on Windows gives a read-only sandbox until one is chosen in its settings. A session that asks first needs a writable workspace, so the adapter closes it before it sends any input. The notice names the read-only sandbox as the reason, says to choose a Windows sandbox in Codex's settings, and links to [OpenAI's page](https://learn.chatgpt.com/docs/windows/windows-sandbox). zrig does not change those settings.

Observed through the adapter with codex-cli 0.179.0 on GitHub's Windows Server 2025 runner, with no account ([run 51392830149](https://github.com/zestfuldevelopment/zrig/actions/runs/51392830149)):

| Codex's settings | `windowsSandbox/readiness` | Result |
| --- | --- | --- |
| No sandbox chosen (1 run) | `notConfigured` | Closed, with the notice |
| `unelevated` (5 runs) | `ready` | Opened. Sandbox unknown, because Windows is not a probed host |

The adapter does not send `windowsSandbox/readiness`: it only repeated what Codex's reply to opening the session already shows, before any input is sent. Not tried: `elevated`, `mxc`, and a sandbox that is chosen but whose set-up is not finished.

## Privacy

The sign-in reply contains an email address, a plan name and account IDs. The adapter keeps only signed in or signed out. Codex also loads the user's own configuration, including hooks, plugins and MCP servers, and stores every session in its own history.

## Stability

- `codex app-server` is labelled experimental in the 0.179.0 command help, and so are its schema generators. OpenAI's page gives App Server itself no stability label. It calls the WebSocket transport "experimental and unsupported" and marks individual methods experimental ([App Server][app-server]).
- The schema without `--experimental` has 110 client requests, 10 server requests and 88 notifications. With it there are 196 client requests.
- Codex sent `availableDecisions` without the experimental opt-in, but only the experimental schema lists it. When it is absent the adapter offers the documented choices.

`tests/schema.rs` checks the installed version for the methods and top-level fields the adapter uses, the exact shape of a file change, and the fields required in replies. It does not check other nested fields or what any field means. To inspect the schema:

```sh
codex app-server generate-json-schema --out <dir>
```

## OpenAI's terms

**Decided by John on 2026-12-22.** M1 goes ahead on the user's own signed-in Codex, with zrig as a free, local, open-source tool. zrig's Codex support is for local, open-source use. It isn't offered for commercial or hosted use.

The rest of this section records OpenAI's text, read on 2026-12-22, and does not interpret it.

From [App Server][app-server], under "Auth endpoints" (undated):

> If you've built a local or open-source application using Codex app-server authentication, you can continue using it, though we recommend migrating to Sign in with ChatGPT so users have greater control over and visibility into their usage.

> App-server authentication has never been permitted for commercial or hosted services.

**Open questions for OpenAI**, because the page does not say:

- whether a new local application may start using it
- whether launching a CLI the user has already signed in to counts as using it
- whether the limit covers API keys, which the page lists as a sign-in method

Also relevant:

- The same page asks integrations for enterprise use to contact OpenAI to be added to a list of known clients, and uses `clientInfo.name` to identify the client in compliance logs. The adapter sends `zrig`.
- [Sign in with ChatGPT terms](https://openai.com/policies/sign-in-with-chatgpt-terms/) (effective 2026-11-04) would apply if zrig handled ChatGPT tokens. It does not.
- [Terms of use](https://openai.com/policies/row-terms-of-use/) (effective 2026-01-01) forbid sharing an account, and automatically or programmatically extracting data or output. They do not mention App Server. The business terms were not read.
- [Brand guidelines](https://openai.com/brand/) (undated) list Codex as an OpenAI trademark.
- The [Codex source](https://github.com/openai/codex) is under Apache-2.0, which grants no trademark rights.

The prototype uses an existing sign-in. It never starts a login and never reads a token.

## Checking a new version without an account

A local stand-in for the model can make Codex send real approval requests, without an account or an API key. It is a small HTTP server that answers `POST /v1/responses` with a scripted call. Codex uses it through a custom model provider, which is a documented setting ([configuration reference][config]), in a configuration directory of its own.

`tests/sandbox.rs` works this way. It checks what commands can do in the sandbox, which the schema test cannot. These tests need Codex installed, so an ordinary `cargo test` leaves them out. This command checks the pinned version only, `TESTED_VERSION` in the adapter:

```sh
cargo test --locked -p zrig-provider-codex --test sandbox -- --ignored
```

The part that approving edits rests on can run alone, in about 20 s:

```sh
cargo test --locked -p zrig-provider-codex --test sandbox -- --ignored file_changes
```

Each case prints what was shown, whether zrig called it within the limits, and what changed. A failure that starts with `NOT CHECKED` means that the case did not take place, for example because the sandbox did not start or Codex never made the call. These cases need Linux or macOS. They passed on Linux ARM64, on Ubuntu 24.04, ARM64 and x86-64, and on macOS ARM64 (5 of 5 runs each on GitHub, [run 51565290033](https://github.com/zestfuldevelopment/zrig/actions/runs/51565290033)).

**Which way the model edits** depends on its name. In 0.179.0, `gpt-5.5` has `apply_patch` as a tool of its own. The other 11 models on Codex's list, the default `gpt-6.3-astra` among them, only have `exec`, which runs a script that calls `apply_patch` or a shell. So the cases also make each edit from such a script. The names came from `model/list` and the tools from Codex's requests to the stand-in, without an account.

With any other version installed, each test stops before it tries anything. To check a new version, first change the pinned version on a branch, as [the page on CI](../ci.md#the-codex-workflow) describes. The tests also stop if Cargo's target directory is in `/tmp` or the system's temporary directory, because the sandbox lets commands write there.

The stand-in chooses the calls, so it cannot show what a real model would do, or how sign-in and usage limits behave. It also cannot show whether OpenAI gives a signed-in account other tools or settings without a new version. A passing run does not add a version to the ones the adapter accepts. That also needs the recorded scenarios, repeated, and a review of the changed traces.

### All operations in one command

The `probe` example can play its scenarios with the same stand-in. Each one goes through the adapter to the installed Codex, in a `CODEX_HOME` of its own:

```sh
cargo run --locked -p zrig-provider-codex --example probe -- without-account <empty dir> [repeats]
```

Choose a directory outside any Git repository. Inside one, Codex saves trust for the project in the scenario's own configuration, and `refuse-begun` then fails.

It runs 21 scenarios twice, four at a time, in about 25 s. It prints a line for each operation: whether the result was as expected, what the capability record says, and in how many runs. It ends with an error if a result was not as expected, if Codex is not the pinned version, or if your own Codex configuration changed. The logs stay in the directory.

- **The server** listens on `127.0.0.1` only and ends with the command. With no other network the results were the same (1 run).
- **The configuration** is not quite empty. It names the server and turns plugins off. Otherwise Codex [downloads from GitHub](#what-the-host-must-handle) into each one, and can leave `git` running.
- **Not shown:** being signed in, real token counts, a question that reaches the adapter, and what a real model does.
- **Left out:** `signed-out`, because its turn goes to OpenAI, and the `access-` scenarios, because they show what a real model asks for.

Observed only with codex-cli 0.179.0, on Linux ARM64, Linux x86-64 and macOS ARM64. The scenarios use Unix commands and choose no Windows sandbox, so they do not run on Windows.

## Reproduce

Each live probe sends one to three short prompts on your own account and needs an empty directory.

```sh
cargo run -p zrig-provider-codex --example probe -- <scenario> <empty dir> [trace.jsonl]
```

| Scenario | Observed |
| --- | --- |
| `stream` | Five text parts, usage, exit 0 |
| `approve` | Command ran once. A second, opposite answer was refused |
| `deny-and-stop` | Turn interrupted, no file |
| `interrupt-pending` | Turn interrupted, then the request closed. A late answer and a second interrupt were refused |
| `answer-then-interrupt` | Request closed after the answer, command failed, no file |
| `interrupt-running` | Turn ended first. The file appeared about 6 s later |
| `input-during-turn` | Input joined the running turn |
| `file-change` | Diff shown with the request, file created after approval |
| `file-move` | Both paths shown with the request, file moved after approval (1 run) |
| `expand-access` | A retry, reported as expanding access, or an escalation, reported as unknown. Allowing either created the file. [The mix varies](#requests-that-expand-access): with a real model two of five runs gave a retry, and none of the next 15 did, with or without `approvalsReviewer`. So `expand-access-marked` keeps one of the earlier recordings. `approvalsReviewer: user` was added to it by hand, in the request and in the reply |
| `refuse-access` | A retry or an escalation, refused without ending the turn. No file |
| `unmarked-escalation` | An escalation with no marker, reported as unknown. Allowing it created the file (1 run) |
| `refuse-begun` | With the stand-in only, because it needs `on-request` in `CODEX_HOME`: Codex had written the first file when it asked. Refused, the change was reported as ended (2 runs) |
| `exit-pending` | Killed while waiting. Resumed, not asked again, no file |
| `exit-running` | Killed while a command ran that prints nothing. On Linux the file never appeared. [On a Mac it did](#what-the-host-must-handle), 10 of 10 runs |
| `shutdown-pending` | Request withdrawn before its input closed. Codex exited without confirming. No file, exit 0 |
| `saved-trust` | Signed out, in its own `CODEX_HOME` and a Git repository. No trust was saved (2 runs). Leaves no trace |
| `withdraw` | Request closed without an answer. The turn completed. No file (1 run) |
| `interrupt-withdraw` | Turn interrupted, request closed once, no file (1 run) |
| `access-shell`, `-edit`, `-build`, `-git`, `-network`, `-outside` | See [What a user can still allow](#what-a-user-can-still-allow). These leave no trace |
| `signed-out` | Reported signed out. The turn failed with status 401 |
| `question` | With the stand-in only: Codex refused the call, and no question arrived |
| `open` | Opens and closes a session in its own `CODEX_HOME`. No prompt and no account. Recorded once with a sandbox that starts and once with one that cannot |

The traces in `tests/fixtures` come from these runs, reduced to the fields the adapter reads and synthetic values. Other fields of an approval request keep their names, and the probe checks that the reduced trace is classified like the original. `cargo test -p zrig-provider-codex` replays them without an account, in reads of 1 to 4096 bytes.

Recordings from before 2026-12-23 do not have the sandbox check. The replay adds it from `sandbox-starts`, so in those sessions the check and its reply come from another run. The files themselves are unchanged.

All recordings are from before the adapter turned agents off. The replay accepts that one setting, with exactly that value, as the only addition to what was recorded.

[app-server]: https://learn.chatgpt.com/docs/app-server
[permissions]: https://learn.chatgpt.com/docs/permissions
[approvals]: https://learn.chatgpt.com/docs/agent-approvals-security
[config]: https://learn.chatgpt.com/docs/config-file/config-reference
[subagents]: https://learn.chatgpt.com/docs/agent-configuration/subagents
