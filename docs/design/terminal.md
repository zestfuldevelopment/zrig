# Terminal view

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

`crates/zrig-terminal` draws a session and sends typed commands. `crates/zrig-cli` builds the `zrig` command. Relevant requirements: RIG-REN-001, RIG-REN-002, RIG-PLAT-001, and the client side of RIG-CMD-001 and RIG-CMD-002.

**Status.** Built on the `zrig-proto` types and `zrig-core` projection ([the session protocol](session-protocol.md)). `zrig` attaches to a [session host](host.md) on the same computer. It can start Codex in a person's project, and a scripted provider that runs nothing.

## Starting and attaching

| Command | What it does |
| --- | --- |
| `zrig --provider codex` | Makes this folder's session with Codex if it has none, and goes to it |
| `zrig` | Goes to this folder's session, and starts its host if none runs. Without a session it starts nothing and says how to |
| `zrig new --provider codex` | Makes another session for this folder, which is then the current one, and goes to it. Without `--provider` it names the providers and makes nothing |
| `zrig stop [<folder>]` | Ends the host of that session. The session is kept |
| `zrig phone [<folder>]` | Prints the path of the file a phone reads |
| `zrig list` | Shows every session: running or stopped, its provider, its folder, its number there and its age |
| `zrig move <old folder>` | After a folder was renamed: goes on with its sessions in this one |
| `zrig demo`, `zrig demo stop`, `zrig demo phone` | The same for one scripted session, which belongs to no folder |
| `zrig attach <session directory>` | Attaches to a host that something else runs |

Two options go with `zrig`, `zrig --provider` and `zrig new`:

- `--program <path>` names the provider's program by its whole path. It also counts inside the project, because somebody chose that very file (RIG-AUTH-003). The session keeps it. No environment variable and no file in the project can set it.
- `--phone` lets a phone on this computer connect while that host runs. Without it, a session with a real provider opens no TCP port. The demo always does.

### One current session for each folder (RIG-SES-003)

A folder has one current session, and a session has one provider for good. `src/sessions.rs` keeps them in `$XDG_STATE_HOME/zrig/sessions`, or `~/.local/state/zrig/sessions`, and on Windows in `%LOCALAPPDATA%\zrig\sessions`. Nothing is written into the project. Each has a directory with a short random name, because the path of a Unix socket may have only about a hundred bytes. Beside the log is `session.json`: the version of its format, the folder, the session's number there, when it was made, the provider, its mode and the program. Only the user can open the directory on Linux and macOS. On Windows it is in the user's own profile.

- **Which folder it is.** Links are followed, and on a disk that does not tell `App` from `app`, both are one folder. One process at a time makes a session, so two commands at once do not make two.
- **Starting over** (RIG-SES-001): `zrig new` makes a session with the next number, and the highest number is the current one. Every other command means that one. The older session stays on the disk as it is, byte for byte, with its own ID and keys, so a phone that knows it cannot enter the new one. `zrig list` shows it, but no command opens it again yet. `zrig new` says if the last run of the older one left a request without an answer, and if a phone was set up for it. It reads that from the log without changing it, and if the log is damaged, it says that it does not know and goes on.
- **Never two providers in one folder.** `zrig new` is refused while the current session has a host. A host starts under the lock that is also needed to make a session, and only for the current one. So if `zrig` and `zrig new` run at once, one of them gives up, says why and leaves nothing half made.
- **A folder inside** has no session of its own until somebody starts one. `zrig` names the session further up and does not enter it.
- **A renamed folder** has no session until `zrig move`. It is refused while the old folder exists, while the host runs, or if the new folder has a session.
- **Another folder under the old name** is noticed by its file number and the time it was made. zrig then asks before it goes on. On Windows only the time counts, and Windows gives a folder made within about 15 seconds of the old one's removal the old time.
- **A folder with more than one project in it**, which is the home folder, everything around it and the top of a drive, needs a typed `yes` in a terminal, once.
- **One mode so far, "approve edits"** (RIG-AUTH-003): the provider is told to ask before it changes files. The person approves each edit that it asks for, and commands that it asks about are refused. The person's own rules for the provider can still let something run unasked, which zrig can't see. zrig says so at each start.
- **An unknown version** of `session.json`, and an unknown member or mode in it, is refused and not changed (RIG-CFG-002). If the file still says which folder it is for, that folder gets no other session, and other folders are not concerned. Otherwise it could be any folder's. So before a folder gets a new one, zrig names the file and asks in a terminal whether the folder is another one. `zrig list` shows the file.

If the provider's program is not found, nothing is made, and the message says where zrig looked and names `--program`. An existing session can still be opened and read then.

### The host in the background

`zrig` starts itself again as the host (`zrig_host::service`), in a process group of its own, so that leaving the view or closing the terminal does not end the session. It always starts one and lets a second one end on finding the directory in use, which also takes over after a host that was killed. Beside the session's directory are `<name>.log`, the errors of the last host, and for a moment `<name>.stop`, which `zrig stop` creates; the host removes it and ends itself.

If a phone may connect, `phone.json` in the session directory, which only the user can open, holds the loopback port, the device name `phone`, its key and the session ID, on one line, for a phone on the same computer or its simulator. `zrig phone` prints its path only while a host holds the session, so files left by a killed host are not offered.

The demo is in `zrig/scripted` beside `sessions`, with the scripted provider's own count in `scripted.provider.txt`. That provider waits 3 s before each step, long enough to leave in the middle of a turn. `zrig demo` says on standard error that the provider is scripted. The line at the top of the screen names the provider of the run, so nobody takes what the script shows for real work.

## State and actions

The view draws core's `State` and `Sync` and offers only the actions core's `Controls` lists, less those this client already has in flight. It derives no session state and does not filter actions of its own accord. It keeps scroll, focus, drafts, the choice not yet sent, and the commands sent and not yet answered.

## Library choice

[crossterm](https://crates.io/crates/crossterm) 0.29 (MIT) for raw mode, key events and cursor control. Layout and wrapping are our own.

| Option | Why not |
| --- | --- |
| ratatui over crossterm | Its widgets wrap and clip for us. Which column provider text starts in is a safety property here, and plain mode needs the same rows without a screen buffer. |
| termion | No Windows support. |
| termwiz | A larger surface than this view needs. |

Width comes from `unicode-width`, grapheme boundaries from `unicode-segmentation`, and character categories from `unicode-general-category`.

## Provider text

Every string in the state may come from a provider or the network. It reaches a row only through the functions in `text.rs`; `paint` and plain mode replace anything invisible that got past them.

- **Controls are spelled out.** C0, C1, DEL, line and paragraph separators, bidirectional overrides and isolates, and other invisible characters appear as `<U+XXXX>`. A lone carriage return counts as a control.
- **Colour is dropped, except where a person approves it.** Well-formed colour (SGR) sequences are removed from messages and tool output. In the operation a request asks about nothing is removed: every invisible or look-blank character is spelled out, including joiners, tabs and unusual spaces. Nothing of it is clipped either: a tool name or kind of file change is wrapped in full and counts towards what has to be read.
- **Stacked combining marks are capped** at eight per character.
- **Provider text cannot pose as a control.** A row holding it either starts with the gutter `│ `, or is our own wording with the text quoted in `‹ ›` and clipped. `‹` and `›` inside provider text are escaped. We wrap it ourselves, and the full-screen mode turns the terminal's own wrapping off.
- **Controls come from typed state only.** Actions come from core's `Controls`. Nothing reads message or tool text to offer one (RIG-REN-002).

## Answering

An approval is hard to take back, so it takes deliberate input.

- Nothing is preselected. Full screen: `Tab` to the request, a number to choose, `Enter` to confirm. A new request never takes the keyboard by itself.
- The whole request must have been written out, and 500 ms must have passed since its last unseen rows were; the choice must have been marked for 100 ms. So type-ahead and pasted keystrokes decide nothing, however slow the terminal. A key pressed before then is refused even if it is taken afterwards. A resize starts the reading again. This does not rely on bracketed paste, which crossterm does not provide on the Windows console API.
- The whole request must have been scrolled into view.
- A key meant for an answer is never sent as a message. While a request waits, the message line takes no typing; what was written before it stays. When a request that was on screen stops waiting without an answer from here, because another device answered or stopped the turn, or after `Ctrl-C`, typing stays off until `Esc`. In plain mode a message needs `say`, so a stray line sends nothing.
- The options are the ones `offered()` in core lists, numbered in that order. Each is shown with its effect and scope in our own words before the provider's label, so a label cannot disguise a grant.
- A request that widens access, that does not say how its adapter knows it does not, or whose reason the run's sandbox does not bear out, cannot be allowed: the view says why, offers no choice and shows the host's refusal when it comes (RIG-AUTH-003). Where only a lasting grant was withheld, it says that too. No request is ever called safe.
- A decision repeats the request ID, revision and digest of what was shown. A new revision clears the choice.
- A file change that also moves a file shows both paths.
- When the run says it has no sandbox, the session and each waiting approval say that whatever is allowed runs with the user's own access. A tool that the sandbox never covers is marked as running outside it. If a sandbox warning first appears after a request was shown, the request has to be read again: plain mode gives it a new number.
- When the run says the provider may approve in the user's place, or does not say who decides approvals, the view says so.
- Several questions are answered one at a time, each shown before it can be answered. A secret cannot be given here.
- A request whose turn was interrupted or is over offers no choices, and the view says why.
- While the state is not current (catching up, gap, resync, disconnected, closed) or holds an unsupported event that cannot be skipped, core blocks every action, interrupt included. The view says why.
- While the state is not live, nothing is said to be going on (RIG-REN-001): "running" reads "was running", "approval needed" reads "approval request", and so on, in the words the phone uses where it has them. A closed connection says that this is the last state received, once anything was. Redirected output is append-only, so what it wrote earlier stays; the banners it writes when the state stops being live are in the past tense.
- Losing a decision race shows the committed answer and who gave it.

## What became of things

Core keeps what was decided, whether the provider took it and what the operation did apart, and so does the view. A provider that only closed a request is not said to have used the answer. For interrupts the latest attempt is shown, with a count of earlier refused and unresolved ones. A run on a provider version and system that nobody tested is marked as untested.

## Commands in flight

A command is built by `Replica::command`, so it names the incarnation and the actor's fence in the state the person acted on, and it takes a new random ID. The replica keeps it. The view has no list of its own: it asks the replica which commands are still open, which to send again after a lost connection (`resend`) and what became of each (`settled`), by the rules in [Unanswered commands](session-protocol.md#unanswered-commands) (RIG-CMD-001, RIG-EVT-005).

Each command that was not accepted gets a note of its own, by what the person did and without IDs. A refused one says that nothing happened, and why. An unknown one says to check before doing it again. A quoted message stays on one row, so no part of it can pass for a line of ours.

In the full screen the notes never take what the request and the composer need: they get a quarter of the screen at most. Unknown outcomes come first, the newest of each kind first, and the rest are counted. A note goes when the person moves on (Esc, Tab, a number, or sending), and only if that key came 500 ms or more after the note was painted, as for an answer. So a key typed earlier takes nothing away, and a note that was never shown stays. Leaving writes out the notes still there and the commands still open.

A message the host turned down goes back to the composer; if something else is being written there, it is kept and Enter on an empty line brings it back. One whose outcome is unknown does not go back, because sending it again could run it twice. Nothing in flight survives a restart of the client.

## Lost events

After a gap or a state that cannot be continued, the client attaches again, once for each cause. `receive` only takes a frame; `recover` then gives the attach to send, so the shared fixtures can stop between the two. The gap itself is over before a full screen is drawn, so the view also says in words that events were lost. Plain mode prints the warning first.

## Plain mode

Used when input or output is not a terminal, or with `--plain`. It writes no escape sequences and only appends; text that changes after it was printed is printed again with a note. A streaming line appears once it can no longer change.

```
say <text>
answer <request> <choices> [; <choices>]
text <request> <answer>
interrupt
detach
```

Requests are numbered as printed, and a new revision gets a new number. An answer is refused unless it arrives at least 500 ms after the output holding that number was written, so `yes |`, or a line prepared in advance, decides nothing. `answer` takes one part per question, separated by `;`: choice numbers, joined by `,` where several may be chosen, or `=words` for a typed answer. `text` answers a single question with the rest of the line.

Input is read once the state is current, so a `say` or `interrupt` written in advance is not turned down merely for being early.

## Keys

| Key | Effect |
| --- | --- |
| `Tab` | Go to the next waiting request, then back to the composer |
| `1`–`9`, `↑`, `↓` | Choose |
| `Space` | Mark or unmark, where a question takes several answers |
| `Enter` | Confirm a choice, or send the message |
| `Esc` | Back to the composer |
| `PgUp`, `PgDn` | Scroll |
| `Ctrl-O` | Show or hide details: tool input and output, request revisions and IDs, the event position and the session ID |
| `Ctrl-C` | Interrupt the turn; leave if there is nothing to interrupt |
| `Ctrl-Q`, `Ctrl-D` | Leave (detach). The session goes on |

## Connecting a host

```rust
pub trait Session {
    fn connect(&mut self, deliver: Deliver) -> io::Result<()>;
    fn send(&mut self, frame: &ClientFrame) -> io::Result<()>;
}
```

The implementation owns the socket. It says `hello`, answers `ping`, delivers the `welcome` and every later `HostFrame` in order, reports a drop as `Incoming::Disconnected`, and connects again only after a reason that is not final (`CloseReason::is_final`), so a reason it does not know never causes a loop. A frame it cannot read it reports as `Incoming::Unreadable`, then drops the connection and waits longer after each such failure; the next attach then starts from nothing. What to attach and what to resend is decided in this crate. `send` failing with `InvalidInput` means the frame can never be sent: the command is forgotten and the person is told that nothing happened. After any other failure the command stays unanswered, and may be sent again after a reconnect. `zrig attach <session directory>` implements it with `zrig-client`, over the local transport to a host on the same computer.

## Comparing views

`cargo build -p zrig-cli --features dump` makes a test build that, with `ZRIG_DUMP=<directory>` set, writes `<incarnation>-<sequence>.json` there after each commit or snapshot: core's checkpoint in the form the protocol fixtures expect, with `session` and `viewer`. The files hold what the session says, so `cargo build` leaves the switch out. The tests' own pace is kept out in the same way: only a test build (`fast-script`) reads `ZRIG_TEST_PACE_MS`. `cargo test` leaves such a build of `zrig` in `target/debug` until the next `cargo build`; each switch still does nothing unless its variable is set. `crates/zrig-terminal/tests/native.rs` replays `fixtures/protocol/v0/fenced.json` on screen and redirected, and holds both to what the fixture expects.

## Limitations

- After a final close the view offers no way to try again; the command has to be started again.
- A sandbox is warned about only when the run says it has none, or reports a state this version does not know. A run that does not say is not warned about.
- In the full screen, the tests do not reach approval-like text from a provider, a paste, or a terminal that is slow to write.
- On Windows, a `zrig` whose output is piped leaves the pipe open in the host it started, so a reader sees no end of input until the host stops.
- Native terminal behaviour has been observed only on Linux ARM64 under tmux. macOS and Windows native terminals are untried; automated tests are headless.
- Right-to-left text: a left-to-right mark keeps the gutter on the left, but a terminal that reorders text can still rearrange characters within a row. Not tried on such a terminal.
- Terminals disagree about some character widths. With wrapping off, an over-wide row loses its end rather than spilling. Operations and scopes are wrapped using the wider measure to avoid this; messages and tool output are not.
- Plain output shown on a terminal is wrapped by us; a terminal that draws characters wider than assumed could still wrap a row and lose the gutter on the continuation.
- Look-alike letters from other scripts are not flagged.
- A process killed by a signal leaves the terminal in raw mode; `reset` restores it.
- Over a slow link, a key typed before a request arrived can count if it reaches the client more than 500 ms after the request was drawn.
- `Ctrl-C` in the full-screen mode needs the program to be running its input loop; it is not a process signal.

## Tests

`cargo test -p zrig-terminal -p zrig-cli`. Golden files under `tests/golden` record the screen, the offered and blocked actions and the plain output at each checkpoint of the shared fixtures in `fixtures/protocol/v0` and of the unhappy states they do not yet reach; regenerate with `ZRIG_UPDATE_GOLDEN=1` and review the diff.

`crates/zrig-cli/tests/terminal.rs` runs the built command full screen in a pseudo-terminal on Linux and macOS and in ConPTY on Windows, against the real host and the scripted provider: leaving and returning, a resize while choosing, keys that arrive all at once, a stopped host, and on Unix the line settings afterwards.

`tests/projects.rs` and `tests/named_program.rs` try the commands for folders without a real provider. `tests/codex.rs` runs an installed Codex through `zrig --provider codex`, with a local server in the place of the model, and is left out unless it is asked for: `cargo test -p zrig-cli --test codex -- --ignored`. It has a whole task with an approval, an interruption and a return, and two folders of the same name, one of them worked on by a phone.
