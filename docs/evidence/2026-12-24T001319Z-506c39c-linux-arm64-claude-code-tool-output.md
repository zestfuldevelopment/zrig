# Run 2026-12-24, 506c39c, linux-arm64-claude-code-tool-output

| Field | Value |
| --- | --- |
| Revision | The adapter is that of 506c39cd319a3f5aa71fb34f621da2546b8cb04f. The probe is newer: the run was made at b091f963ade2f27c2045bba1dbe5873b08189b9f (in PR 99), which differs from 506c39c in `crates/`, `Cargo.toml` and `Cargo.lock` only by the probe example. The working tree had no changes |
| Date | 2026-12-24 00:13:19 UTC to 00:13:32 UTC |
| Host | Ubuntu 24.04.5 LTS, Linux 7.0.0-1027-nvidia, aarch64 (Cortex-X925 and Cortex-A725, 20 cores) |
| Toolchain | rustc 1.100.1 (20ddd0171 2026-11-25), debug build |
| Clients | The probe plays the host; pipes |
| Provider | Claude Code 2.1.356 (`--version` before and after), run by a wrapper that sets DISABLE_AUTOUPDATER=1 and DISABLE_UPDATES=1 for that process only; live, with the existing claude.ai sign-in |
| Commands | `cargo run --locked -p zrig-provider-claude --example probe -- tool-output` (exit 0) |
| Configuration | The runner compared around the probe and reported it unchanged. Around the whole run: user settings files, user MCP servers, recorded consents, grants for the folders above a probe's, and the installed `claude` were the same; no new project entry, plan file or project folder |
| Left on the computer | Nothing new under the user's Claude directory |

## RIG-PRV-001: Streamed tool output (Claude Code)

| Field | Value |
| --- | --- |
| Component | crates/zrig-provider-claude |
| Test | probes: tool-output |
| Input | A short prompt asking for `for i in 1 2 3 4 5; do echo tick-$i; sleep 1; done`, in an empty scratch folder. The probe allowed the request |
| Expected | Unsupported (Observed), as the capability record says; unsupported and unknown stated |
| Observed | Times are from the approval, when the probe received each line. 0.00 s: the end of the model's message and a `rate_limit_event`. 3.30 s: `system` `task_started`. 5.32 s: `system` `task_notification`. 5.33 s: one `user` message holding all five lines, and the call ended `completed` with all five in its text. No line from Claude Code before that one held any of the output. The adapter emitted no output event for the call |
| Met | yes |
| Outcome | Unsupported |
| Reviewer | rig-review |
| Limits | One run of one foreground command of about five seconds, with the small model, no settings files loaded and no session saved. Longer commands, background commands, other hosts and other versions were not probed. The probe allowed the request itself: in M0 no command can be approved through zrig with this adapter. Shows what Claude Code 2.1.356 sent to this launch, not what another option might make it send |
