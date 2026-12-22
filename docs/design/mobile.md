# Mobile client

**M0 design, in progress** · [Architecture](../architecture.md) · [Requirements](../requirements.md)

A native SwiftUI client of the host's session. It holds a projection and never
originates events. Code: `ios/ZrigKit` (logic, testable without a simulator) and
`ios/ZrigApp` (views and UI tests, project generated from `project.yml`).

## State of this document

| Part | State |
| --- | --- |
| Replay ordering, command outbox | Implemented and unit tested. Rules to be reconciled with the session protocol contract |
| View state and app shell | Provisional field names. Two UI tests on sample data passed on a hosted iOS 26.5 simulator ([run](https://github.com/zestfuldevelopment/zrig/actions/runs/51161293246), 2026-12-22); never run against a host |
| Wire types, projection, golden fixtures | Not started: waiting on the contract draft |
| Connection to a host | Not started: waiting on the host and its local transport |

## Replay and reconnect

- The client keeps `(incarnation, sequence)` for the last applied event and
  resumes after it (RIG-EVT-001, RIG-EVT-002).
- A repeated event is applied once. An event past a gap is held, and the client
  asks for everything after its cursor. The held buffer is bounded.
- A new incarnation discards the projection and starts from a snapshot.
- One sequence with two contents, or one event ID at two sequences, stops
  application. Comparison covers only the events still remembered (4096).
- A command with no answer is sent again with the same command ID (RIG-CMD-001).
  After a new incarnation it is not sent again, because the host may have lost
  its record of the ID. The client reports the outcome as unknown.
- Revocation is terminal: the client stops retrying and offers no action.

## Rendering

- Text from the host is drawn verbatim. Buttons come only from typed requests
  and the projection's list of available actions (RIG-REN-002).
- Nothing is actionable unless the client is caught up and live, so a stale view
  cannot answer a request.
- An unknown event shows as unsupported. Which actions it disables is the
  contract's decision; the views follow the available-actions list.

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

Debug builds launched with `--sample` show fixed, labelled data for layout work.
It is not evidence for any requirement.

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
