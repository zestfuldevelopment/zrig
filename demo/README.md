# The ZH-M0 demonstration

```sh
cargo run -p zrig-demo -- first        # the first demonstration; add --slow to read along
cargo run -p zrig-demo -- run          # the M0 run without a screen
cargo run -p zrig-demo -- linked       # for a terminal and the iPhone app, on a Mac
cargo run -p zrig-demo -- revoke       # by hand: join, then revoke the phone
```

The host, the session logic, the bridge and the two transports are the real ones. The provider follows a script and runs nothing. The terminal and the phone are simulated clients. A command that runs a step says so before the first one. A command exits 0 only when every step of it ran and was met, 1 when one was not met, and 2 when one is blocked.

- `first`: two clients attach, the phone leaves during a tool call, returns and gets each missed event once, and approves; both end with the same state. **It is not M0.**
- `run`: the twelve steps of M0's demonstration, each with the matrix rows it bears on. It exits 0 when all are met. **That alone is not M0's evidence:** the provider is scripted, the clients are simulated and draw no screen, and every row stays Pending until its evidence is recorded and reviewed.\n- `linked`: the host of M0's [linked run](../docs/verification-matrix.md#zh-m0), which a person drives with `zrig attach` and the iPhone app. It hosts, revokes the phone at Enter, and at the second Enter prints from the session's log who answered and interrupted what. It judges nothing and exits 2: the person who watched does that.

## Revoke the phone by hand

On a Mac, set up as in [See it on a Mac, with the iPhone simulator](../README.md#see-it-on-a-mac-with-the-iphone-simulator), in three windows of the `zrig` folder:

1. `cargo run --locked -p zrig-demo -- revoke` hosts a session and prints the two commands for the other windows, with their paths.
2. The first of them joins with a terminal.
3. The second joins with the iPhone app.

Another program can start the host with `revoke --json`: its first line is `{"session_folder": …, "phone_line": …}`. It writes a line to the program's input to revoke and another to stop; closing the input stops the host and removes the folder.

Type a message in the terminal. When the phone shows it, press Enter in the first window. The phone should say **Access revoked**, offer no controls and not reconnect. The terminal carries on: it can approve the request that follows. Press Enter in the first window again to stop the host. End it that way. Ctrl-C, or closing its window, kills it and leaves its folder, with the phone's key, in the temporary folder.

Revocation does not survive everything: if an older copy of the whole session folder is restored, the phone can have its access back without the host noticing.

Duplicate and out-of-order delivery also runs on a log given by hand:

```sh
cargo run -p zrig-demo -- redeliver fixtures/protocol/v0/reorder-and-duplicate.json act_phone
```

It gives a recorded log to a fresh replica again, in the order the matrix row names (events 1, 3, 3, 2) and in shuffled orders with repeats. After each delivery the replica is held to what has arrived: its cursor, any gap, and no action while it is behind. A log whose first three events are not each a whole commit cannot show the row, and is reported as blocked, although the same order is tried on a later three. That says what the replica does. It says nothing about the wire: one healthy stream cannot reorder.

Records of runs go in [docs/evidence](../docs/evidence/README.md).
