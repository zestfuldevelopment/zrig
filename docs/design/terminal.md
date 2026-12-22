# Terminal view

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

`crates/zrig-terminal` draws a session and sends typed commands. `crates/zrig-cli` builds the `zrig` command. Relevant requirements: RIG-REN-001, RIG-REN-002, RIG-PLAT-001, and the client side of RIG-CMD-001 and RIG-CMD-002.

**Status.** The view and command types in `view.rs` are stand-ins for the `zrig-core` projection and `zrig-proto` commands, and are to be replaced by them. There is no session host to attach to yet, so the only session is `zrig demo`, which is scripted and runs nothing.

## Library choice

[crossterm](https://crates.io/crates/crossterm) 0.29 (MIT) for raw mode, key events and cursor control. Layout and wrapping are our own.

| Option | Why not |
| --- | --- |
| ratatui over crossterm | Its widgets wrap and clip for us. Which column provider text starts in is a safety property here, and plain mode needs the same rows without a screen buffer. |
| termion | No Windows support. |
| termwiz | A larger surface than this view needs. |

Width comes from `unicode-width`, grapheme boundaries from `unicode-segmentation`, and character categories from `unicode-general-category`.

## Provider text

Anything from a provider, a tool or the network is held as `Untrusted`, which has no `Display`. The only ways to get a printable string are in `text.rs`.

- **Controls are spelled out.** C0, C1, DEL, line and paragraph separators, bidirectional overrides and isolates, and other invisible characters appear as `<U+XXXX>`. A lone carriage return counts as a control.
- **Colour is dropped, except where a person approves it.** Well-formed colour (SGR) sequences are removed from messages and tool output. In a request's operation and scope nothing is removed: every invisible or look-blank character is spelled out, including joiners, tabs and unusual spaces.
- **Stacked combining marks are capped** at eight per character.
- **Provider text cannot pose as a control.** A row holding it either starts with the gutter `│ `, or is our own wording with the text quoted in `‹ ›` and clipped. `‹` and `›` inside provider text are escaped. We wrap it ourselves, and the full-screen mode turns the terminal's own wrapping off.
- **Controls come from typed state only.** `actions()` reads the pending requests and availability in the view and the commands in flight. Nothing reads message or tool text to offer an action (RIG-REN-002).

## Answering

An approval is hard to take back, so it takes deliberate input.

- Nothing is preselected. Full screen: `Tab` to the request, a number to choose, `Enter` to confirm. A new request never takes the keyboard by itself.
- The request must have been on screen for 500 ms and the choice for 100 ms, so type-ahead and pasted keystrokes decide nothing. This does not rely on bracketed paste, which crossterm does not provide on the Windows console API.
- The whole request must have been scrolled into view.
- A command names the request ID and the revision that was shown. A new revision clears the choice.
- Gap, stale, disconnected, revoked and unsupported states remove the answer actions and say why. Interrupting stays available across a gap or stale state.
- Losing a decision race shows the committed answer and who gave it.

## Commands in flight

The client keeps no session state beyond scroll, focus and drafts, with one addition: the commands it has sent and has no result for. After a reconnect it sends them again with the same command ID, so the host can treat them as retries (RIG-CMD-001). They are dropped on revocation or when the view is of another session. They do not survive a restart of the client.

## Plain mode

Used when input or output is not a terminal, or with `--plain`. It writes no escape sequences and only appends; text that changes after it was printed is printed again with a note. A streaming line appears once it can no longer change.

```
say <text>
answer <request> <choice>
text <request> <answer>
interrupt
detach
```

Requests are numbered as printed, and a new revision gets a new number. An answer is refused unless it arrives at least 500 ms after that number was printed, so `yes |`, or a line prepared in advance, decides nothing.

## Keys

| Key | Effect |
| --- | --- |
| `Tab` | Go to the next waiting request, then back to the composer |
| `1`–`9`, `↑`, `↓` | Choose |
| `Enter` | Confirm a choice, or send the message |
| `Esc` | Back to the composer |
| `PgUp`, `PgDn` | Scroll |
| `Ctrl-O` | Show or hide tool input and output |
| `Ctrl-C` | Interrupt the turn; detach if there is nothing to interrupt |
| `Ctrl-Q`, `Ctrl-D` | Detach. The session goes on |

## Connecting a host

```rust
pub trait Session {
    fn subscribe(&mut self, updates: Updates) -> io::Result<()>;
    fn send(&mut self, envelope: &Envelope) -> io::Result<()>;
}
```

The implementation delivers the current view, then every newer view and each command result. Reconnecting and resuming from the cursor are its job; while disconnected it delivers a view marked `Disconnected`. The client library in `crates/zrig-client` (ZRIG-13) is to implement this, and `zrig-cli` to wire it in.

## Limitations

- Native terminal behaviour has been observed only on Linux ARM64 under tmux. macOS and Windows native terminals are untried; automated tests are headless.
- Right-to-left text: a left-to-right mark keeps the gutter on the left, but a terminal that reorders text can still rearrange characters within a row. Not tried on such a terminal.
- Terminals disagree about some character widths. With wrapping off, an over-wide row loses its end rather than spilling. Operations and scopes are wrapped using the wider measure to avoid this; messages and tool output are not.
- Plain output shown on a terminal is wrapped by us; a terminal that draws characters wider than assumed could still wrap a row and lose the gutter on the continuation.
- Look-alike letters from other scripts are not flagged.
- A process killed by a signal leaves the terminal in raw mode; `reset` restores it.
- Over a slow link, a key typed before a request arrived can count if it reaches the client more than 500 ms after the request was drawn.
- `Ctrl-C` in the full-screen mode needs the program to be running its input loop; it is not a process signal.

## Tests

`cargo test -p zrig-terminal -p zrig-cli`. Golden files under `tests/golden` record the screen, the offered actions and the plain output at each checkpoint; regenerate with `ZRIG_UPDATE_GOLDEN=1` and review the diff. They cover the local view model, not the shared protocol fixtures, which do not exist yet.
