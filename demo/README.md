# The ZH-M0 demonstration

```sh
cargo run -p zrig-demo -- first        # the first demonstration; add --slow to read along
cargo run -p zrig-demo -- run          # the M0 run without a screen
cargo run -p zrig-demo -- linked       # with a terminal and the iPhone app, on a Mac
```

The host, the session logic, the bridge and the two transports are the real ones. The provider follows a script and runs nothing. The terminal and the phone are simulated clients. A command that runs a step says so before the first one. A command exits 0 only when every step of it ran and was met, 1 when one was not met, and 2 when one is blocked.

- `first`: two clients attach, the phone leaves during a tool call, returns and gets each missed event once, and approves; both end with the same state. **It is not M0.**
- `run`: **it cannot show M0 yet.** Eight of its steps are not written and are reported as blocked, so it exits 2.
- `linked`: blocked until a terminal and the iOS app can take part. This command does not run yet. To try the two together by hand, follow [See it on a Mac, with the iPhone simulator](../README.md#see-it-on-a-mac-with-the-iphone-simulator).

Duplicate and out-of-order delivery also runs on a log given by hand:

```sh
cargo run -p zrig-demo -- redeliver fixtures/protocol/v0/reorder-and-duplicate.json act_phone
```

It gives a recorded log to a fresh replica again, in the order the matrix row names (events 1, 3, 3, 2) and in shuffled orders with repeats. After each delivery the replica is held to what has arrived: its cursor, any gap, and no action while it is behind. A log whose first three events are not each a whole commit cannot show the row, and is reported as blocked, although the same order is tried on a later three. That says what the replica does. It says nothing about the wire: one healthy stream cannot reorder.

Records of runs go in [docs/evidence](../docs/evidence/README.md).
