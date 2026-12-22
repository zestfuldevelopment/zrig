# Contributing to zrig

Read the [architecture](docs/architecture.md) and [milestones](docs/milestones.md). Early contributions can improve the contracts, example fixtures and acceptance tests. Start with a simulated session, disconnect one renderer mid-turn and replay the missing events. Check that two clients cannot approve the same request twice.

For a behaviour change, describe the use case, identify the milestone and relevant RIG IDs, and explain how a reviewer can reproduce the result. Include a representative failure case. Use synthetic fixtures or data you have permission to share. Keep security reports private as described in [SECURITY.md](SECURITY.md).

Keep IDs stable. When changing an obligation materially, allocate a new ID, retain the old entry with a successor link and update both documents in the same pull request. Report unknown or unsupported results explicitly.

## Development

| Crate | Purpose | Area |
| --- | --- | --- |
| [`zrig-provider`](crates/zrig-provider) | The interface between the session host and a provider | providers |
| [`zrig-provider-codex`](crates/zrig-provider-codex) | Drives Codex through its App Server | providers |
| [`zrig-provider-fake`](crates/zrig-provider-fake) | Scripted provider for simulated sessions | reliability |
| [`zrig-sim`](crates/zrig-sim) | Fault-injection simulator, so far against a stand-in host | reliability |

A pull request that adds a crate adds its row here. CI fails if a directory under `crates/` has none.

With [rustup](https://rustup.rs) installed, `rustup toolchain install` in the checkout installs the pinned toolchain. To build:

```sh
cargo build --workspace --locked
```

The test and lint commands, and what CI runs, are in [docs/ci.md](docs/ci.md). There is no command to run zrig itself yet: no session host or client is on `main`. The simulator runs with `cargo run --release --locked -p zrig-sim`.

The reasons for the main design choices are in [docs/decisions](docs/decisions/README.md).

## License

Contributions are accepted under the [Apache License 2.0](LICENSE).
