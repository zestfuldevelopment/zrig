# Mobile client

**M0 design, in progress** · [Architecture](../architecture.md) · [Requirements](../requirements.md)

A native SwiftUI client of the host's session. It holds a projection and never
originates events. Code: `ios/ZrigKit` (logic, testable without a simulator) and
`ios/ZrigApp` (views and UI tests, project generated from `project.yml`).

## State of this document

| Part | State |
| --- | --- |
| Wire types, projection, replica | A port of `crates/zrig-core` and `zrig-proto` as of `2575953`. It passes the shared fixtures |
| Command outbox, frame codec, handshake proofs | Implemented and unit tested. The proofs match the host owner's port-based vectors |
| Views | Draw the canonical checkpoint. Type-checked; see the pull request for what has run on a simulator |
| Connection to a host | Loopback only. A simulator UI test passes against the host's stand-in program (real log, sockets and authentication; scripted session) |

## Replay and reconnect

The replica is a port of `crates/zrig-core`, and the shared fixtures define
equality (RIG-REN-001). Swift holds the same rules: events apply in sequence
order once (RIG-EVT-002), a gap or a conflict offers no action, and an unknown
event that may not be skipped disables all of them (RIG-EVT-003).

[The session protocol](session-protocol.md) records the rules. In short, for a
client:

- Nothing of a commit shows before its last event.
- Only the answer to the latest attach counts.
- Everything the host says in one history has to agree, also what was ignored or
  only held. While a snapshot is due, positions the host names still count, and
  an older snapshot is an error.
- After a conflict, a change of history or a frame that cannot be read, nothing
  is actionable and no old position is offered until the host accepts a start
  from nothing.
- Once a connection is closed, nothing more from it counts.
- Host JSON is read strictly, and protocol strings compare byte for byte.

A command names the incarnation and the actor's fence that were on screen when
the person acted. If either has changed by the time it would be sent, nothing is
sent and the app says so.

The replica keeps each command until it knows what became of it, by the rules
of [Unanswered commands](session-protocol.md#unanswered-commands), which the
shared fixtures check (RIG-CMD-001, RIG-EVT-005). A command with no answer is
sent again unchanged, once after a lost connection, and only when the host
confirms the position the attach named.

Each command that did not succeed gets a notice in the terminal's words:
"Unknown outcome: your message ‹…›. Check before you do it again.", "Refused,
nothing happened" with the reason, or "Rejected" with the reason. A rejected
message is named too, because the box is empty by then; unlike the terminal, the
app does not put its text back. Unknown outcomes come first, two notices show at
a time, and each stays until the person dismisses it. The app asks VoiceOver to
announce one when it appears; nobody has listened to that yet.

The composer keeps its text unless a command was queued. While a message waits
for its answer, "Send" is off.

## Connection

One connection at a time: handshake, `hello`, `welcome`, `attach`. After a gap
or a conflict the client attaches again on the same connection, up to three
times. A drop or a frame that cannot be read ends the connection, and the client
connects again with a growing delay. After unreadable frames the delay keeps
growing even if the client went live in between.

The client reconnects by itself only after `protocol_error`, `too_slow`,
`host_stopping` or a dropped connection. Every other reason, one it does not
know included, stops it until the person taps "Try again". After `revoked`
there is no such button. A final reason is believed only after the host's proof
has verified, except that an unknown device is told `unauthorized` before it. A
peer that cannot prove it holds the key is sent no proof and cannot mark the
device revoked.

While the connection is not live, the screen shows nothing as going on:
"Running" reads "Was running", and a pending approval is no longer headed as
needed. Once it is closed, one line says that this is the last the phone
received (RIG-REN-001, RIG-AUTH-002).

The client answers `ping` and sends none of its own. It gives up on a silent
connection after 45 seconds only once the host has pinged, because a host that does not ping is silent when nothing
happens.

iOS does not keep a socket for a suspended app, so the client closes it when the
app goes to the background and attaches again from its last event on return.

Debug builds read `ZRIG_PORT`, `ZRIG_SESSION`, `ZRIG_DEVICE_ID` and
`ZRIG_DEVICE_KEY` from the launch environment. These stand in for pairing. A
release build has no way to reach a host.

## Rendering

- Text from the host is drawn verbatim. Controls come only from typed requests
  and the checkpoint's actions (RIG-REN-002).
- It is drawn by the terminal's rules: hidden characters and those that change
  the direction of text are spelled out, as `<U+202E>`, and in what is approved
  nothing is dropped. What is sent and compared is unchanged (RIG-AUTH-003).
  `fixtures/text/untrusted.json` holds the examples.
- When the host does not confirm the position the phone names, the session's
  cards are built again: nothing chosen or typed for a request of the old history
  stands under one with the same ID. An answer is sent only if the request
  still asks what the card showed. A message being written stays.
- A provider's reason for an approval stands under "The provider's reason:" and
  behind a bar, so that it cannot read as something zrig says.
- On an approval or tool card the operation is drawn in the order it is stored,
  left to right, so that what is read is what runs. A right-to-left name or
  sentence in it reads backwards there, which is hard to read. Messages, reasons
  and questions keep their normal order.
- The banner shows the run's label as the host sends it, so that whoever holds the
  phone can tell which provider is behind the session, such as a scripted one.
- A message of only white space cannot be sent, as in the terminal.
- Text typed for an agent, in the message box or an answer field, is not
  corrected or capitalized, straight quotes and hyphens stay as typed, and no
  spaces are added around what is pasted. SwiftUI has no setting for quotes and
  dashes, so both fields are UIKit's.
- An approval shows the exact operation and how long each option holds. One that
  would widen access, or whose basis is unknown or does not fit the run's
  sandbox, says why nothing can be chosen (RIG-AUTH-003). If the basis is new to
  this version of the app, only the denial can be chosen. One for a tool that
  never runs in the sandbox says that it runs outside it.
- An Allow can be pressed only while the line saying how long it holds is on the
  screen. A scroll view takes a tap on whatever part of a button shows, and at
  the large text sizes that can be its name alone. A line taller than what the
  transcript shows can never be whole on it, so it counts once every part of it
  has been on screen, until the request, the option or the line's height
  changes. Until then the button says to scroll.
- The transcript holds the newest 50 entries, and says how many are not shown.
  "Show earlier" adds 50 and keeps the place; a row holds at most 150, and "Show
  later" leads back. An open request, what it is about, and a tool that may still
  be running are shown however old they are, and one that was answered or
  unfolded there stays. While somebody has gone back or has a card unfolded, new
  entries take nothing away. The list is a plain one: a lazy
  list stopped answering for minutes over a long command, and for 47 seconds in
  one run over a long history (ZRIG-125).
- Dragging the transcript down puts the keyboard away. What was typed stays. With
  the phone on its side there can be no transcript left to drag, so a button
  beside Send does it too.
- A decision, its delivery to the provider and the operation's result are shown
  as separate facts.
- When nobody has seen this version of the provider stop, the button says "Try to
  stop", and a line above it says that zrig has not checked it (RIG-PRV-004).
  What is said after it was pressed is the same on every version.
- A pending approval says when the run has no sandbox, or it is not known
  whether it has one. The banner says when the provider may approve requests
  itself, or when nobody knows who approves.
- At the accessibility text sizes no words are cut off: those above and below the
  transcript keep at most a share of the screen each and scroll, the message box
  has the whole width with the buttons below it, and a pending approval says for
  itself who approves. With the keyboard up there is less room, and those words
  give up theirs, down to a line each, before Send or Stop is cut.
- The message box takes at most about a third of the room there is, so it shows
  fewer lines with the keyboard up, and the transcript keeps some height. With the
  phone on its side the buttons stay beside the box, and the words around the
  transcript keep to their shares at every text size.
  No word on Send or Stop is cut short: the box gives up width for them, and only
  where the whole width is too narrow are their words drawn smaller.
- A question with a secret answer is shown but cannot be answered here.
- A newer host can ask with something that this version does not know. The card
  then says that not all of the request is known here, shows the rest, and offers
  nothing to answer it with. It does not judge the access either, and still says
  so once somebody has answered elsewhere. "Stop" does not wait for such a request
  (RIG-AUTH-003, RIG-EVT-003).
- A command's card shows the whole command. A tool that has not finished reads
  as waiting while a pending request names it, as still running once its turn has
  ended, and as running otherwise. The protocol gives an item no waiting state of
  its own.
- A withdrawn request says why. Typing into its answer field stops with it, and
  nothing typed moves to the message box.
- A finished tool says [how it ended](session-protocol.md#how-an-item-ends), such as
  "Stopped by a person", "Not run, cancelled before it started" or "Ended, result
  unknown". What stopped it is named only if the provider said so. An outcome that
  this version does not know is shown with its word. A status that does not fit
  beside the title stands under it.
- After "Stop", the phone says that the turn has not ended for as long as it has
  not, because an answer of the provider does not say that it has stopped
  anything (RIG-CMD-003). Once the host says that the turn goes on, that comes
  first and then what the provider answered. If the attempt failed or takes long,
  the phone also says what a person can do: try again if that is offered, or end
  a host that `zrig` started, on the computer. The reason for a refusal stands
  behind a bar, like the reason for an approval. Only the last attempt is shown.
- Once such a turn has ended, the phone warns for as long as one of its tools may
  still be running. One may if it has no outcome, if nobody knows whether it has
  ended, or if this version does not know the word.
- A request that "Stop" withdrew says that someone asked to stop the turn. The
  turn may still be running.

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

`sim-test.sh` also replays the shared fixtures inside its simulator
(`sim-replay.sh`, RIG-REN-001): the test that `check.sh` runs on the Mac itself,
and once with a checkpoint changed, which has to fail.

CI runs `ios/ci.sh`, which runs both and then `ios/scripts/release-check.sh`: a
release build holds none of the hooks the UI tests use. The UI tests of long
sessions take minutes, so CI leaves them out of that step and runs them in the
next one of the same job. The job requires that the two together account for
every UI test in the source.

A loaded CI simulator sometimes loses a synthesized tap: nothing gets the focus,
or the button's action does not run. The sample tests tap again, twice at most,
and only while the app shows that the tap never arrived, by the field's focus or
by a count of taps that a debug build keeps on sample data. A tap that arrives and
does nothing fails the test, and one test plants such a Send to show that. Every
tap made again is printed and listed in the CI job summary.

A field has let the keyboard go by itself while a test typed (ZRIG-91), cause
unknown. So on sample data a debug build records each loss of focus with the call
stack that took it, and each update of the screen. A failed UI test prints the
record, and the next such failure names the caller. A failed test with a loss
that no release explains is named on a `ZRIG-FOCUS` line in the job's summary,
and CI keeps its record for three days.

`ZRIG_HOST=<program> ios/scripts/host-test.sh [milliseconds]` also runs the disconnect,
reconnect and answer test against a host on the same Mac. The program takes a
new directory and prints the port, device ID, key and session. The test expects the
`demo` example of `zrig-host`: the real session logic with a scripted provider.
Without it that test is skipped, as in CI.
The number slows the host's script, and the test then requires that events were
missed while the app was away and were replayed once. Without it the test only
shows that the app attaches again. `ZRIG_IDLE=60` also checks that a quiet connection
outlives the host's 45 seconds, by answering its pings.

The test leaves the app during a tool call and checks that each message of the
turn shows once after the replay. `ZRIG_LINE=<file>` in place of `ZRIG_HOST`
runs it against a host that is already running, from the line the host printed.
`ZRIG_TESTS=<name>` runs only the tests it names.

To run it beside another view of the session, or to record it, `xcodebuild` takes
these with a `TEST_RUNNER_` prefix: `ZRIG_SENT`, the text of a message that the
other view sends, so the test types none; `ZRIG_AWAY`, the seconds the app stays
away; `ZRIG_MARKS`, a directory in which the test leaves a file at each step; and
`ZRIG_PAUSE`, the seconds it holds the screen at a step. `ZRIG_STOP` is the text
of a second message from the other view, whose turn the test stops while its
request is open.

On a Mac, `python3 -I ios/scripts/linked-run.py A|B <simulator ID> <output folder>`
drives M0's linked run: `zrig-demo linked`, a terminal (A only) and the app, step
by step. It compares the host's record with what each view showed and lists what
is left for a person to look at. At A4 it pauses the host while both views
answer, and the pass fails unless the host took one answer and turned down the
other. `check.sh` tries that comparison on made-up records
(`linked_compare_test.py`, which needs no Mac). When it ends, the phone's key is
taken out of its log and Xcode's test logs are removed. `pass-*.xcresult` can
hold the key and stays on the Mac.

## Watching it

`ios/scripts/demo.sh` puts the app on the simulator, attached to a host, and
leaves it for a person to use. It takes `ZRIG_HOST` or `ZRIG_LINE` as the test
does, and opens a window with the phone in it. Going to the home screen disconnects the
phone, and opening the app again reconnects it. Neither host program,
`stand_in` or `demo`, runs a real provider.

Debug builds launched with `--sample` feed fixed, labelled events through the
real replica for layout work. They are not evidence for any requirement.

The fixture tests read `fixtures/protocol/v0`, and the handshake vector test reads
the host's vectors in `crates/zrig-client/fixtures`. `ZRIG_FIXTURES` and
`ZRIG_HANDSHAKE_VECTORS` point either elsewhere.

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
6. **Outbox across termination.** The outbox and its notices are in memory. If
   iOS ends the app with a message unanswered, nobody is told what became of it,
   and a person may send it again as a new command.
7. **Data at rest.** Any cached events need a Data Protection class and must stay
   out of backups.
8. **Permissions and transport security.** Local network permission and App
   Transport Security apply on a device and are not exercised over loopback.
9. **Accidental or unattended approval.** Decide whether approving from a phone
   needs device authentication (relates to RIG-AUTH-003).
