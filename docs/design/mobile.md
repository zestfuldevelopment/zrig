# Mobile client

**M0 design, in progress** · [Architecture](../architecture.md) · [Requirements](../requirements.md)

A native SwiftUI client of the host's session. It holds a projection and never
originates events. Code: `ios/ZrigKit` (logic, testable without a simulator) and
`ios/ZrigApp` (views and UI tests, project generated from `project.yml`).

## State of this document

| Part | State |
| --- | --- |
| Wire types, projection, replica | Ported from the Rust draft (`98f7a2c`, not yet reviewed), with the stricter rules below |
| Command outbox, frame codec, handshake proofs | Implemented and unit tested. The proofs match the host owner's port-based vectors |
| Views | Draw the canonical checkpoint. Type-checked; see the pull request for what has run on a simulator |
| Connection to a host | Loopback only. A simulator UI test passes against the host draft's stand-in program (real log, sockets and authentication; scripted session). No heartbeat yet |

## Replay and reconnect

The replica is a port of `crates/zrig-core`, and the shared fixtures define
equality (RIG-REN-001). Swift holds the same rules: events apply in sequence
order once (RIG-EVT-002), a gap or a conflict offers no action, and an unknown
event that may not be skipped disables all of them (RIG-EVT-003).

`docs/design/session-protocol.md` on the contract branch records the settled
rules. Swift follows what the Rust draft has built, and also:

- After a conflict or change of history nothing is actionable, and no old
  position is offered, until the replica is rebuilt from nothing and caught up.
- An attach reply or snapshot of the wrong schema or history, or behind the
  position it claims to know, is refused.
- A decision is blocked as `interrupted`, `turn_ended` or `not_ready`, and as
  `expands_access` when allowing it would widen access or might.
- Host JSON is parsed strictly: no duplicate keys (after escapes are decoded),
  member names outside ASCII, fractions, out-of-range integers, or `null` where
  a field does not allow it. Protocol strings compare byte for byte.

**Settled but not yet in Swift**, to follow when the shared fixtures carry them:
commit boundaries (`ends_commit`), attach numbers, the snapshot event ID check,
`gap` for dropped events, `ping`/`pong`, the `closed` dispatch status, separate
interrupt attempts, and the run's sandbox state. Until commit boundaries are in,
a view can show the middle of a commit.

A command with no answer is sent again unchanged (RIG-CMD-001). If the host
says the client's position has diverged, or the incarnation changed, it is not
sent again and its outcome is unknown. A `revoked` or `unauthorized` close is
final, and is believed only after the host's proof has verified.

## Connection

One connection at a time: handshake, `hello`, `welcome`, `attach`. A drop, a gap
or a conflict ends it, and the client connects again with a growing delay.
`unauthorized`, `revoked` and an unsupported schema stop it. A peer that cannot
prove it holds the key is sent no proof and cannot mark the device revoked.

iOS does not keep a socket for a suspended app, so the client closes it when the
app goes to the background and attaches again from its last event on return.

Debug builds read `ZRIG_PORT`, `ZRIG_SESSION`, `ZRIG_DEVICE_ID` and
`ZRIG_DEVICE_KEY` from the launch environment. These stand in for pairing. A
release build has no way to reach a host.

## Rendering

- Text from the host is drawn verbatim. Controls come only from typed requests
  and the checkpoint's actions (RIG-REN-002).
- An approval shows the exact operation, how long each option holds, and whether
  allowing it widens the provider's access.
- A decision, its delivery to the provider and the operation's result are shown
  as separate facts.
- A question with a secret answer is shown but cannot be answered here.

## Build and test

On a Mac with Xcode:

```sh
ios/scripts/check.sh      # package tests, project generation, type-check
ios/scripts/sim-test.sh   # build and UI tests on a simulator named zrig-m0
```

From another machine, `ZRIG_MAC=<ssh destination> ios/scripts/mac.sh
ios/scripts/check.sh`. XcodeGen is fetched at a pinned version and checksum into
`ios/.tools`; nothing is installed globally. `check.sh` needs no simulator and
does not replace running the app and its UI tests on one.

CI's single entry point is `ios/ci.sh`, which runs both.

`ZRIG_HOST=<program> ios/scripts/host-test.sh` also runs the disconnect,
reconnect and answer test against a host on the same Mac. The program takes a
new directory and prints the port, device ID, key and session; today that is the
host draft's `stand_in` example. Without it that test is skipped, as in CI.
The test shows that the app attaches again. Whether events were missed while it
was away depends on the host's timing, so it records that number and does not
require it.

Debug builds launched with `--sample` feed fixed, labelled events through the
real replica for layout work. They are not evidence for any requirement. Until
the shared fixtures and vectors are in the checkout their tests are skipped;
`ZRIG_FIXTURES` and `ZRIG_HANDSHAKE_VECTORS` point them at copies.

## Gaps for M3 pairing

M0 runs the simulator on the host's Mac and reaches it over loopback. None of
the following is solved by that.

1. **Reachability.** A phone cannot reach the host's loopback. A non-loopback
   listener or relay needs explicit enabling (RIG-PRIV-001).
2. **Host authentication.** RIG-AUTH-001 has the host confirm the device. The
   device also has to verify the host, for example by a key carried in the QR
   challenge.
3. **Device credential.** A per-device key held in the Keychain or Secure
   Enclave, in place of M0's locally passed credential.
4. **Revoked device's cache.** RIG-AUTH-002 covers new events and commands. It
   says nothing about content already on the device, or the app switcher image.
5. **Suspension.** iOS suspends apps and drops sockets. Reconnect on return, and
   use a generic push only as a wake-up (RIG-PRIV-002).
6. **Outbox across termination.** The outbox is in memory. If iOS ends the app
   with a message unanswered, a person may send it again as a new command.
7. **Data at rest.** Any cached events need a Data Protection class and must stay
   out of backups.
8. **Permissions and transport security.** Local network permission and App
   Transport Security apply on a device and are not exercised over loopback.
9. **Accidental or unattended approval.** Decide whether approving from a phone
   needs device authentication (relates to RIG-AUTH-003).
