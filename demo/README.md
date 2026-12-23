# The ZH-M0 demonstration

```sh
cargo run -p zrig-demo -- run          # add --slow to read along
cargo run -p zrig-demo -- linked       # with a terminal and the iPhone app, on a Mac
```

**It cannot show the demonstration yet.** Every step is reported as blocked, and the exit code is 2. It exits 0 only when every step ran and was met, and 1 when one was not met.

The one part that runs is duplicate and out-of-order delivery, on a log given by hand:

```sh
cargo run -p zrig-demo -- redeliver fixtures/protocol/v0/reorder-and-duplicate.json act_phone
```

It gives a recorded log to a fresh replica again, in the order the matrix row names (events 1, 3, 3, 2) and in shuffled orders with repeats. After each delivery the replica is held to what has arrived: its cursor, any gap, and no action while it is behind. A log whose first three events are not each a whole commit cannot show the row, and is reported as blocked, although the same order is tried on a later three. That says what the replica does. It says nothing about the wire: one healthy stream cannot reorder.

Records of runs go in [docs/evidence](../docs/evidence/README.md).
