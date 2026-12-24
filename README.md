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

It worked if every command exits with status 0. The build ends with a line that starts ``Finished `dev` profile``. The tests print one `test result: ok.` line for each group, and no line says `FAILED`. Some tests are reported as ignored; [`standalone.toml`](standalone.toml) lists them and why. This builds libraries, a simulator and a `zrig` command: `cargo run --locked -p zrig-cli -- demo` starts a session with a scripted provider, which runs nothing, and attaches to it; Ctrl-Q leaves it running. `zrig attach <session directory>` follows another host on this computer. `zrig --provider codex` works with an installed Codex in the folder it is run in ([how](docs/design/terminal.md#starting-and-attaching)). The build installs nothing.

## The first demonstration

A terminal and a phone, both simulated, share one session. The phone leaves while a command runs, comes back, gets what it missed and approves the next command. The host is the real one; the provider follows a script and runs nothing. It takes a few seconds, shows nothing on a screen, and is not yet the whole of the first milestone.

```sh
cargo install --locked --path demo --root target/demo
target/demo/bin/zrig-demo first --json
```

It worked if the second command exits with status 0 and prints a line that says what is simulated, then three lines that each say `"result":"met"`. [`demo/`](demo/README.md) has the other commands.

## See it on a Mac, with the iPhone simulator

A terminal and an iPhone app share one session: the phone leaves while a command runs, comes back to what it missed, and approves the next command. The provider is scripted. **No AI takes part and no command is run.** The phone is a simulator on the same Mac; pairing a real phone does not exist yet.

### What you need

- A Mac with Xcode. Open it once, so that its licence is accepted, and have an iOS simulator installed (iOS 17 or later). The app has been tried by hand with Xcode 27.3 and iOS 26.5; CI builds and tests it with Xcode 26.6.
- [rustup](https://rustup.rs) and Git.

The first run downloads the Rust version named in `rust-toolchain.toml` (with clippy and rustfmt) into rustup's directory, the crates in `Cargo.lock` into Cargo's, and [XcodeGen](https://github.com/yonaskolb/XcodeGen), at a pinned version and checksum, into `ios/.tools`. It also creates a simulator named `zrig-m0`, the only one these scripts use. `rustup toolchain install` updates rustup itself too when there is a newer one (`--no-self-update` stops that).

On an Apple silicon Mac that already had Xcode and a simulator installed, the clone, the toolchain and the first builds took about a minute altogether, and used about 1 GB of disk. A slower machine or connection takes longer.

### Start

In one terminal, which stays your view of the session:

```sh
git clone https://github.com/zestfuldevelopment/zrig.git
cd zrig
rustup toolchain install
cargo run --locked -p zrig-cli -- demo
```

In a second terminal, in the same `zrig` directory, once the first one shows the session:

```sh
ZRIG_LINE="$(cargo run --quiet --locked -p zrig-cli -- demo phone)" ios/scripts/demo.sh
```

A window with an iPhone opens (Device Hub from Xcode 27, Simulator before it), the app is built and started, and it connects. The script then ends; the app stays. The top of the terminal and the top of the phone both name the **Scripted provider**.

### Try it

Read steps 1 to 4 before you start: the script does not wait for you.

1. In the terminal, type any message and press Enter. Both show it, then `make test`.
2. While `make test` runs, which takes about twelve seconds, go to the phone's home screen: drag up from the bottom edge of its screen. The app is now disconnected.
3. Watch the terminal go on until it asks to approve `make install`.
4. Open ZrigApp again on the phone. What happened while it was away is there, each message once, and the request is waiting.
5. On the phone, tap **allow**. The terminal shows that the phone answered, and both show the rest of the turn.

If you were too slow at step 2, answer the request first, then send another message. You can also answer in the terminal (Tab, 1, Enter), and send from the phone. After the phone has answered, the terminal asks you to press Esc before you type again.

### Stop

Press Ctrl-Q in the first terminal, which leaves the view and not the session. Then end the host and the simulator:

```sh
cargo run --locked -p zrig-cli -- demo stop
xcrun simctl shutdown zrig-m0
```

No zrig host, app or simulator is running after that. The window's own program, Device Hub or Simulator, stays open until you quit it. The session is kept (in `~/.local/state/zrig/scripted`), so the next `zrig demo` continues it.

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
