# zrig

**Start a coding session in a terminal and continue it from a phone.**

A single host will connect to a provider and keep terminal and mobile views in sync. If both devices answer the same question, the first valid response wins and both views show the result.

> **Design stage.** This repository contains specifications, acceptance criteria and early libraries. There is no runnable release yet. Provider compatibility and mobile pairing are design targets.

## Proposed usage

```sh
zrig --provider codex
zrig pair
```

## Build and test

You need [rustup](https://rustup.rs), Git and a C toolchain. You need no account and no other repository.

```sh
git clone https://github.com/zestfuldevelopment/zrig.git
cd zrig
rustup toolchain install
cargo fetch --locked
cargo build --workspace --locked
cargo test --workspace --locked
```

`rustup toolchain install` installs the version named in `rust-toolchain.toml`. Everything that needs the network is in the first four commands.

It worked if every command exits with status 0. The build ends with a line that starts ``Finished `dev` profile``. The tests print one `test result: ok.` line for each group, and no line says `FAILED`. Some tests are reported as ignored; [`standalone.toml`](standalone.toml) lists them and why. This builds libraries, a simulator and a `zrig` command: `cargo run --locked -p zrig-cli` starts a session with a scripted provider, which runs nothing, and attaches to it; Ctrl-Q leaves it running. `zrig attach <session directory>` follows another host on this computer. No real provider can be run yet. It installs nothing.

## The first demonstration

A terminal and a phone, both simulated, share one session. The phone leaves while a command runs, comes back, gets what it missed and approves the next command. The host is the real one; the provider follows a script and runs nothing. It takes a few seconds, shows nothing on a screen, and is not yet the whole of the first milestone.

```sh
cargo install --locked --path demo --root target/demo
target/demo/bin/zrig-demo first --json
```

It worked if the second command exits with status 0 and prints a line that says what is simulated, then three lines that each say `"result":"met"`. [`demo/`](demo/README.md) has the other commands.

## Review the design

| Document | What to look for |
| --- | --- |
| [Architecture](docs/architecture.md) | Component boundaries and design choices |
| [Requirements](docs/requirements.md) | Observable behaviour and stable RIG identifiers |
| [Verification matrix](docs/verification-matrix.md) | Planned checks, responsible components and evidence |
| [Milestones](docs/milestones.md) | Acceptance criteria from ZH-M0 onward |

Start with a simulated session, disconnect one renderer mid-turn and replay the missing events. Check that two clients cannot approve the same request twice.

[Contribute](CONTRIBUTING.md) · [Report a security concern](SECURITY.md) · [Apache-2.0](LICENSE)

Part of **Zestful Agents**. The other standalone tools are [zcage](https://github.com/zestfuldevelopment/zcage) and [zexplore](https://github.com/zestfuldevelopment/zexplore).
