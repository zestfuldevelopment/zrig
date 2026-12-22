# Codex through App Server

**Prototype for ZH-M0** · [RIG-PRV-001](../requirements.md#rig-prv-001) · Adapter: `crates/zrig-provider-codex`

Everything marked observed was seen with codex-cli 0.179.0 over stdio on Linux 7.0 ARM64 on 2026-12-22, signed in with an existing ChatGPT account. Each probe ran at least twice unless noted. Other versions, hosts and transports are unknown.

## Capability record

The adapter reports the same record in code. If Codex reports another version, or runs on another host, every entry becomes unknown.

| Operation | Support | Interface | Evidence |
| --- | --- | --- | --- |
| Stream text | Supported | Documented | Observed. A five-word reply arrived in five parts. |
| Stream tool output | Supported | Documented | Observed. Output can also arrive only when the command ends. |
| Interrupt a turn | Supported | Documented | Observed. |
| Interrupt stops running commands | **Unsupported** | Not documented | Observed. The command finished and wrote its file after the turn ended. |
| Report sign-in state | Supported | Documented | Observed signed in, and signed out with an empty `CODEX_HOME`. |
| Approve a command | Supported | Documented, except the list of choices | Observed. |
| Approve a file change | Supported | Documented | Observed. |
| Blocking question | **Unknown** | Experimental | Never received. When asked to use it, the model sent an ordinary message with a list of questions. The adapter refuses these requests. |
| Resume in a new process | Supported | Documented | Observed. |
| Ask a pending request again after resume | **Unsupported** | Not documented | Observed. |
| Add input during a turn | Supported | Not documented | Observed. `turn/start` joins the running turn. The documented call is `turn/steer`, which also worked in one run. |
| Token usage | Supported | Documented | Observed. |

Not probed: Windows, macOS, Linux x86-64, WebSocket and Unix socket transports, API key and cloud provider sign-in, subagent threads, MCP elicitation, permission-profile requests, reasoning text, images, and more than one approval pending at once in a live session. The tests cover several pending requests with synthetic messages.

## What the host must handle

1. **An interrupted turn can still be working.** Codex acknowledged the interrupt and ended the turn within about 10 ms. The shell command continued, and its output and completion arrived later for the finished turn. The experimental call `thread/backgroundTerminals/clean` stopped a command in one run. The adapter does not use it.
2. **A closed request does not say why.** `serverRequest/resolved` has no outcome. It looks the same after an answer, an interrupt or, in one run, an invalid answer.
3. **Codex ignores late and duplicate answers without an error.** The adapter refuses them before they are sent.
4. **An allowed command may not run.** When an answer and an interrupt were sent together, the request closed, the command was reported as failed and the file was not created.
5. **Request IDs repeat.** They start at 0 in each process. The adapter builds its own from the run, so an old decision cannot match a new request.
6. **A pending request dies with the process.** After resume the turn is interrupted and the request is not asked again. After SIGKILL the stored history also omits the command, so it cannot replace zrig's own log.
7. **Allowing a request can remove the sandbox.** After an allowed command failed in a read-only sandbox, Codex asked "command failed; retry without sandbox?" in 3 of 5 identical runs. Allowing it ran the command and created the file. The adapter marks this request `expands_access`, using an undocumented ID prefix. The [architecture](../architecture.md) says an approval never expands the sandbox, so the host needs a rule for it.
8. **Resume did not restore the sandbox.** A session started with a writable workspace resumed read-only. The adapter sends both settings each time.
9. **An approval can create a permanent rule.** Codex offers "always allow" for a command prefix. The adapter gives it the scope `persistent`.
10. **Signing out does not stop a turn from starting.** It failed after about 15 seconds of retries with status 401. Check the sign-in state first.

Running commands died with the process on Linux when it was killed, and in one run when its input closed. This is unknown elsewhere.

## Privacy

The sign-in reply contains an email address, a plan name and account IDs. The adapter keeps only signed in or signed out. Codex also loads the user's own configuration, including hooks, plugins and MCP servers, and stores every session in its own history.

## Stability

- `codex app-server` is labelled experimental in the 0.179.0 command help, and so are its schema generators. OpenAI's page gives App Server itself no stability label. It calls the WebSocket transport "experimental and unsupported" and marks individual methods experimental ([App Server][app-server]).
- The schema without `--experimental` has 110 client requests, 10 server requests and 88 notifications. With it there are 196 client requests.
- Codex sent `availableDecisions` without the experimental opt-in, but only the experimental schema lists it. When it is absent the adapter offers the documented choices.

`tests/schema.rs` pins the fields the adapter uses against the installed version. To inspect the schema:

```sh
codex app-server generate-json-schema --out <dir>
```

## OpenAI's terms

Read on 2026-12-22. John decides the product position. This section records the text and does not interpret it.

From [App Server][app-server], under "Auth endpoints" (undated):

> If you've built a local or open-source application using Codex app-server authentication, you can continue using it, though we recommend migrating to Sign in with ChatGPT so users have greater control over and visibility into their usage.

> App-server authentication has never been permitted for commercial or hosted services.

**Unknown**, because the page does not say:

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
| `expand-access` | Second request in 3 of 5 runs. Allowing it created the file |
| `exit-pending` | Killed while waiting. Resumed, not asked again, no file |
| `exit-running` | Killed while a command ran. The file never appeared |
| `shutdown-pending` | Request withdrawn before its input closed. Codex exited without confirming. No file, exit 0 |
| `signed-out` | Reported signed out. The turn failed with status 401 |

The traces in `tests/fixtures` come from these runs, reduced to the fields the adapter reads and synthetic values. `cargo test -p zrig-provider-codex` replays them without an account, in reads of 1 to 4096 bytes.

[app-server]: https://learn.chatgpt.com/docs/app-server
