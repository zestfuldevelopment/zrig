# Evidence

[Verification matrix](../verification-matrix.md) · [Requirements](../requirements.md) · [Milestones](../milestones.md)

Records of checks that were run. A row of the matrix points here once it has one. The first records are ZH-M0's, at revision `506c39c`; every outcome stays `Pending` until reviewed.

## Files

One file for each run on one target, named `<date>T<time>Z-<short revision>-<target>.md` with the UTC time the run started, for example `2027-01-05T143207Z-0a1b2c3-linux-arm64.md`. Where one target has several kinds of run, the target takes a suffix, such as `linux-arm64-demo`. A file is not edited after review, apart from adding the reviewer and the outcome. A later run gets a new file, and the earlier one stays. Rerun after a relevant change.

## What a run records once

| Field | What to write |
| --- | --- |
| Revision | The full commit SHA. The working tree has no changes |
| Date | UTC, date and time |
| Host | OS and version, CPU |
| Toolchain | Rust version. For Swift, Xcode, simulator runtime and device model |
| Clients | Each view's build, and whether it used a terminal, pipes, a local socket or loopback |
| Provider | The scripted fake, or a live provider and its version |
| Commands | What was run, as typed |

## What each check records

| Field | What to write |
| --- | --- |
| Row | Requirement ID and the matrix row, saying if it is a simulated or a linked-run row |
| Component | The component or symbol under test |
| Test | Test or step name |
| Input | Fixture path, script name or seed |
| Expected | What the matrix row asks for |
| Observed | What happened, in enough detail to compare |
| Met | `yes` or `no`: did the observed result match the expected one |
| Outcome | `Pending`, `Passed`, `Failed`, `Blocked` or `Unsupported` |
| Reviewer | Empty until reviewed |
| Limits | What this check does not show |

## Outcomes

- **The person or program that runs a check records `Met` and leaves the outcome `Pending`.** `Passed` or `Failed` is written only with a reviewer's name.
- `Blocked`: a runner or a dependency is missing. Say which.
- `Unsupported`: the capability is not there. A correct refusal can pass its own check while the capability stays unsupported.
- A cell with no record is `Pending`.
- A native target counts only with a native run. A cross-compile or an emulator does not.
- No record claims more than the check showed. A check of the scripted provider says nothing about a live one. A check with stand-in session logic is not evidence for the session host.
- Nothing here claims RIG-AUTH-002 for access revoked after an older copy of the session directory was made ([why](../verification-matrix.md#definitions-for-rig-evt-005)).

## What never goes in a record

Home-directory paths, host names, account identifiers, device keys, provider transcripts and private content. Use synthetic values.

## Template

```markdown
# Run <date>, <short revision>, <target>

| Field | Value |
| --- | --- |
| Revision | |
| Date | |
| Host | |
| Toolchain | |
| Clients | |
| Provider | |
| Commands | |

## <RIG ID>: <row>

| Field | Value |
| --- | --- |
| Component | |
| Test | |
| Input | |
| Expected | |
| Observed | |
| Met | |
| Outcome | Pending |
| Reviewer | |
| Limits | |
```

## ZH-M0 at `506c39c`

The revision is `506c39cd319a3f5aa71fb34f621da2546b8cb04f`. rig-review accepted the first eight records on 2026-12-23 ([review](https://github.com/zestfuldevelopment/zrig/pull/95#issuecomment-8013068957)) and the one on streamed tool output on 2026-12-24 ([review](https://github.com/zestfuldevelopment/zrig/pull/99#issuecomment-8014308309)). Each row's outcome is in its record. A row stays `Pending` where its job did not exercise what the matrix row asks for. The [verification matrix](../verification-matrix.md#zh-m0) says which rows have passed.

| Record | Covers |
| --- | --- |
| [Linux ARM64](2026-12-23T224335Z-506c39c-linux-arm64.md), [Linux x86-64](2026-12-23T224333Z-506c39c-linux-x86_64.md), [macOS ARM64](2026-12-23T224358Z-506c39c-macos-arm64.md), [Windows x86-64](2026-12-23T224333Z-506c39c-windows-x86_64.md) | The matrix rows, by this repository's CI |
| [iOS simulator](2026-12-23T224334Z-506c39c-macos-arm64-ios.md) | The rows the phone's tests reach |
| [`zrig-demo run`](2026-12-23T224447Z-506c39c-linux-arm64-demo.md) | What each step of the demonstration observed, Linux ARM64 |
| [Claude Code probes](2026-12-23T224435Z-506c39c-linux-arm64-claude-code.md) | RIG-PRV-001, live, Linux ARM64 |
| [Codex probes without an account](2026-12-23T224428Z-506c39c-linux-arm64-codex-no-account.md) | RIG-PRV-001, a local server in the model's place, Linux ARM64 |
| [Claude Code, streamed tool output](2026-12-24T001319Z-506c39c-linux-arm64-claude-code-tool-output.md) | RIG-PRV-001, live, Linux ARM64, with a probe from a later commit |
| [Linked run](2026-12-24T003102Z-506c39c-macos-arm64-linked.md) | RIG-SES-001 and RIG-REN-001: the terminal client and the iPhone app, in the simulator, on one running session. Accepted on 2026-12-24 ([review](https://github.com/zestfuldevelopment/zrig/pull/99#issuecomment-8015200482)) |

Since those records were reviewed, the platform squad's isolated build passed at `17140f939e1280a3ed94388c920268848b7fd873`, and their review accepted that record. That commit differs from `506c39c` only in `standalone.toml`, one CI script and `docs/ci.md`. It does not cover the tests that the isolated build leaves out, among them the four tracing tests, nor the phone's tests.

Earlier records say that the linked run is not recorded yet. It was run after they were reviewed: see the [linked run](2026-12-24T003102Z-506c39c-macos-arm64-linked.md).

## Codex with a real model, at `d2fc386b`

| Record | Covers |
| --- | --- |
| [Codex probes with a real model](2026-12-26T033807Z-d2fc386-linux-arm64-codex-model.md) | RIG-PRV-001, live, Linux ARM64. Accepted on 2026-12-26 ([review](https://github.com/zestfuldevelopment/zrig/pull/156#issuecomment-8083834749)) |

Neither of the Codex runs for RIG-PRV-001 covers a change to a file through a link. What the adapter does with links is described in [providers/codex.md](../providers/codex.md#which-file-an-edit-reaches).
