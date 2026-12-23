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
