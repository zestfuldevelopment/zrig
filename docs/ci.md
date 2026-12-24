# Continuous integration

The workflow is [`.github/workflows/ci.yml`](../.github/workflows/ci.yml). It runs on every pull request and on every push to `main`.

## Jobs

| Job | Runner | What it runs |
| --- | --- | --- |
| `linux-arm64` | `ubuntu-24.04-arm` | fmt, clippy with warnings denied, tests |
| `linux-x86_64` | `ubuntu-24.04` | the same |
| `macos-arm64` | `macos-26` | the same |
| `windows-x86_64` | `windows-2025` | the same |
| `stand-in-simulator` | `ubuntu-24.04` | the fault simulator's fixed seeds, against a stand-in host. It does not cover `zrig-core` or `zrig-host`, and is not a required check |
| `ios` | `macos-26` | `ios/ci.sh`: package tests, type check and simulator tests |

The four host jobs fail unless the runner's CPU architecture and the Rust host triple are the expected ones.

`linux-x86_64` also fails if a workspace member has no row in [CONTRIBUTING.md](../CONTRIBUTING.md), or if [`standalone.toml`](../standalone.toml) does not list exactly the test files that its build leaves out: Rust files with a test marked `ignore`, Swift test files, and Python test files (`*_test.py`, `test_*.py`) outside `.github`.

It also fails if `zrig-proto`, `zrig-core`, `zrig-bridge`, the protocol fixtures or the two protocol design documents name a provider, or if one of those crates depends on a crate of ours that it may not. This finds names and dependencies, not behaviour; [the script](../.github/scripts/require-no-provider-names.py) has the lists.

On Linux and macOS, the host jobs also run `crates/zrig-host/tests/other_user.rs` with `ZRIG_TEST_AS_OTHER` set to `sudo -n -u nobody`. A process of the user `nobody` then tries to read, change and connect to a running session ([RIG-PRIV-004](requirements.md#rig-priv-004), [RIG-AUTH-004](requirements.md#rig-auth-004)). On Windows a step of its own makes a temporary local account and uses it through `crates/zrig-host/tests/as_other.ps1`. Its password is generated in the step, masked and never printed. The steps fail if that process can't start, runs as the same user, or if no test ran. `cargo test --workspace` skips the test, because it needs a second account.

The `ios` job passes without testing anything only while `ios/ci.sh` is neither in the tree nor on the base branch, and says so in a notice. Once the base has it, a tree without it fails. When it runs, the job also fails unless at least one package test (Swift Testing) and one UI test passed. Skipped tests do not count. The test step is limited to 25 minutes.

A pull request that changes only `.md` files, compared with `main`, skips the steps of the `ios` job, and the build and tests of `macos-arm64`. The jobs still pass, because `main` requires them, and show a step named `Skipped: only Markdown changed`. Such a run is not an iOS or macOS pass. The Linux and Windows jobs run in full. On `main` nothing is skipped. When the steps of `ios` and `macos-arm64` run, the Markdown files are removed first, so a build or test there that needs one fails.

To run the host checks locally:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Clippy can also check the code for the other systems without a runner. That finds code that doesn't compile there, and imports that only one system uses. It runs no tests. Run it before you push a change to Rust code:

```sh
rustup target add x86_64-pc-windows-msvc aarch64-apple-darwin x86_64-unknown-linux-gnu
cargo clippy --workspace --all-targets --locked --keep-going \
  --target x86_64-pc-windows-msvc --target aarch64-apple-darwin \
  --target x86_64-unknown-linux-gnu -- -D warnings
```

Tried on ARM64 Linux. To leave your own toolchain as it is, set `RUSTUP_HOME` to a new directory for both commands.

## The `codex` workflow

`.github/workflows/codex.yml` runs the tests that need Codex, which `ci.yml` leaves out. It covers the same four systems on standard runners. It is started by hand and is not a required check:

```sh
gh workflow run codex.yml --ref <branch>
```

It downloads the Codex version that the adapter was tested with, checks npm's published SHA-512 and only then unpacks it. A local server takes the place of the model, so the job uses no account, key or secret. It fails if no test ran.

- `tests/schema.rs` checks the message format once.
- `tests/sandbox.rs` checks what commands may do, five times.
- The `probe` example runs its scenarios twice and compares each operation with what the adapter says about it. Not on Windows, because the scenarios use Unix commands and choose no Windows sandbox.

Codex's own sandbox needs some set-up first. A pass counts only for this set-up, whose versions are in the job's summary:

- **Linux:** the job installs `bubblewrap` and loads the AppArmor profile `bwrap-userns-restrict`, as [OpenAI describes for Ubuntu 24.04](https://learn.chatgpt.com/docs/sandboxing). It uses `sudo` on the temporary runner.
- **Windows:** the tests choose the `unelevated` sandbox in their own configuration, because it needs no administrator. [OpenAI calls it a fallback](https://learn.chatgpt.com/docs/windows/windows-sandbox) with weaker network isolation than `elevated`.
- **macOS:** nothing.

A test also runs where the sandbox does not work, and checks that zrig says so. On Linux and Windows that is before the set-up: the sandbox cannot start on Ubuntu 24.04 and is read-only on Windows. On macOS the test runs inside another sandbox.

Before the sandbox tests, one test checks that a command starts in the sandbox with the access we ask for. If it does not, the job fails with **NOT TESTED**. That says nothing about what commands may do.

To change the Codex version, change `CODEX_VERSION`, the four checksums (`npm view @openai/codex@<version>-<package> dist.integrity`) and `TESTED_VERSION` together. The tests fail if the versions differ.

## Branch protection on `main`

A change reaches `main` only through a pull request whose branch is up to date and on which `linux-arm64`, `linux-x86_64`, `macos-arm64`, `windows-x86_64` and `ios` all pass. This applies to administrators too. Force pushes to `main` and deleting it are blocked.

## Changing the workflow

- **Do not rename or remove any of the five jobs** without first agreeing it with whoever maintains branch protection. The rule refers to jobs by name, so a missing name blocks every merge.
- **Do not add path or branch filters that stop the workflow running on a pull request.** A required job must always report a result.
- A new job is not required until it is added to the branch protection rule.
- Use standard GitHub-hosted runners only. They are [free for public repositories](https://docs.github.com/en/actions/reference/runners/github-hosted-runners); larger runners are billed.
- Pin third-party actions by commit SHA. Keep permissions read-only and use no secrets.
- The workflow uploads no artifacts.

## Long macOS diagnosis

The organisation's repositories share a small number of macOS runners, so a long diagnostic run delays everyone's checks. Only one such run is made at a time, across squads, under the board lease `ci:macos-long`. None is started while a run on `main`, or one that a merge waits for, is waiting for a runner.

## What CI does not show

A green run is not verification evidence for a requirement by itself. In particular, hosted runners give redirected streams only, so they do not cover native terminal behaviour for [RIG-PLAT-001](requirements.md#rig-plat-001). Results are recorded in the [verification matrix](verification-matrix.md).
