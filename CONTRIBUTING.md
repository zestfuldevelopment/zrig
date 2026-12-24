# Contributing to zrig

Read the [architecture](docs/architecture.md) and [milestones](docs/milestones.md). Early contributions can improve the contracts, example fixtures and acceptance tests. Start with a simulated session, disconnect one renderer mid-turn and replay the missing events. Check that two clients cannot approve the same request twice.

For a behaviour change, describe the use case, identify the milestone and relevant RIG IDs, and explain how a reviewer can reproduce the result. Include a representative failure case. Use synthetic fixtures or data you have permission to share. Keep security reports private as described in [SECURITY.md](SECURITY.md).

Keep IDs stable. When changing an obligation materially, allocate a new ID, retain the old entry with a successor link and update both documents in the same pull request. Report unknown or unsupported results explicitly.

## Development

| Crate | Purpose | Area |
| --- | --- | --- |
| [`zrig-proto`](crates/zrig-proto) | Session protocol types, with no I/O | protocol |
| [`zrig-core`](crates/zrig-core) | Deterministic session logic | protocol |
| [`zrig-bridge`](crates/zrig-bridge) | Translates between a provider adapter and the session logic | protocol |
| [`zrig-store`](crates/zrig-store) | Durable log and snapshots for one session | host |
| [`zrig-host`](crates/zrig-host) | The session host | host |
| [`zrig-client`](crates/zrig-client) | Client side of the local transport, and the wire format both sides share | host |
| [`zrig-provider`](crates/zrig-provider) | The interface between the session host and a provider | providers |
| [`zrig-provider-codex`](crates/zrig-provider-codex) | Drives Codex through its App Server | providers |
| [`zrig-provider-claude`](crates/zrig-provider-claude) | Drives Claude Code through its command line | providers |
| [`zrig-provider-fake`](crates/zrig-provider-fake) | Scripted provider for simulated sessions | reliability |
| [`zrig-sim`](crates/zrig-sim) | Fault-injection simulator, against the real host, session logic and replica, and a stand-in | reliability |
| [`zrig-terminal`](crates/zrig-terminal) | Terminal view of a session: full screen and plain text | terminal |
| [`zrig-cli`](crates/zrig-cli) | The `zrig` command | terminal |
| [`zrig-demo`](demo) | Runs the ZH-M0 demonstration without a screen | demo |

A pull request that adds a crate adds its row here. CI fails if a workspace member has none.

With [rustup](https://rustup.rs) installed, `rustup toolchain install` in the checkout installs the pinned toolchain. To build:

```sh
cargo build --workspace --locked
```

The test and lint commands, and what CI runs, are in [docs/ci.md](docs/ci.md). `cargo run --locked -p zrig-cli -- demo` starts a session with a scripted provider and attaches to it (Ctrl-Q leaves; `-- demo stop` ends its host); `zrig attach <session directory>` follows another host on this computer. `zrig --provider codex` starts Codex in the folder it is run in ([terminal.md](docs/design/terminal.md#starting-and-attaching)). The simulator runs with `cargo run --release --locked -p zrig-sim`.

If you change `zrig-provider-codex`, or how zrig starts Codex, also run the tests that need the real Codex, on Linux and Windows and on the last commit of the pull request. CI leaves them out, so nothing else shows when they break. Link the run in the pull request. [docs/ci.md](docs/ci.md#the-codex-workflow) says how to start it. It needs no account.

If you change what an adapter reports, or its recordings, also run the tests of `zrig-bridge`, which replays every adapter's recordings. `zrig-cli` reads some of them too.

The reasons for the main design choices are in [docs/decisions](docs/decisions/README.md).

## License

Contributions are accepted under the [Apache License 2.0](LICENSE).
