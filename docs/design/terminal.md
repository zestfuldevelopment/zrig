# Terminal view

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification](../verification-matrix.md)

`crates/zrig-terminal` draws a session and sends typed commands. `crates/zrig-cli` builds the `zrig` command. Relevant requirements: RIG-REN-001, RIG-REN-002, RIG-PLAT-001, and the client side of RIG-CMD-001 and RIG-CMD-002.

**Status.** Built on the `zrig-proto` types and `zrig-core` projection ([the session protocol](session-protocol.md)). `zrig` attaches to a [session host](host.md) on the same computer. It can start Codex in a person's project, and a scripted provider that runs nothing.

## Starting and attaching

| Command | What it does |
| --- | --- |
| `zrig --provider codex` | Makes this folder's session with Codex if it has none, and goes to it |
| `zrig` | Goes to this folder's session. If no host runs, it [shows what is stored](#a-stopped-session), and starts the host only after another question. Without a session it starts nothing and says how to |
| `zrig new --provider codex` | Makes another session for this folder, which is then the current one, and goes to it. Without `--provider` it names the providers and makes nothing. If the folder has no session, it is `zrig --provider codex` |
| `zrig stop [--yes] [<folder>]` | Ends the host of that session, and with it the provider. What the provider has started ends too, [with few exceptions](host.md#the-provider). The session is kept. With `--yes` also if another folder has replaced the session's own |
| `zrig phone [<folder>]` | Prints the path of the file a phone reads |
| `zrig list` | Shows every session: running or stopped, its provider, its folder, its number there and its age. "Unclear" if nobody can tell, with the reason below |
| `zrig move <old folder>` | After a folder was renamed: goes on with its sessions in this one |
| `zrig demo`, `zrig demo stop`, `zrig demo phone` | The same for one scripted session, which belongs to no folder |
| `zrig attach <session directory>` | Attaches to a host that something else runs |

Four options go with `zrig`, `zrig --provider` and `zrig new`:

- `--program <path>` names the provider's program by its whole path. It also counts inside the project, because somebody chose that very file (RIG-AUTH-003). The session keeps it. No environment variable and no file in the project can set it.
- `--mode reads_and_edits` or `--mode edits` names what the provider may do. A script that names it never gets another mode (see below).
- `--yes` replaces pressing Enter before the provider starts, for a script. It answers no other question, and a new session in which the provider reads by itself needs `--mode reads_and_edits` too.
- `--phone` lets a phone on this computer connect while that host runs. Without it, a session with a real provider opens no TCP port. The demo always does. `zrig` says before the start that commands on this computer could read the phone's key.

### One current session for each folder (RIG-SES-003)

A folder has one current session, and a session has one provider for good. `src/sessions.rs` keeps them in `$XDG_STATE_HOME/zrig/sessions`, or `~/.local/state/zrig/sessions`, and on Windows in `%LOCALAPPDATA%\zrig\sessions`. Nothing is written into the project. Each has a directory with a short random name, because the path of a Unix socket may have only about a hundred bytes. Beside the log is `session.json`: the version of its format, the folder, the session's number there, a counter that says which of them was chosen last, when it was made, the provider, its mode and the program. Only the user can open the directory on Linux and macOS. On Windows it is in the user's own profile.

- **Which folder it is.** Links are followed, and on a disk that does not tell `App` from `app`, both are one folder. One process at a time makes a session, so two commands at once do not make two.
- **Starting over** (RIG-SES-001): `zrig new` makes a session with the next number and chooses it. The one that was chosen last is current, and so far only `zrig new` chooses. Every other command means that one. The older session stays on the disk as it is, byte for byte, with its own ID and keys, so a phone that knows it cannot enter the new one. The one exception: if the folder has another name than the older sessions noted, which a link from the old name can lead to, `zrig new` notes the new name in them. Otherwise the older one would be the current one again if the folder got its old name back. `zrig list` shows it, but no command opens it again yet. Before anything is made, `zrig new` says whether the last run of the older one left a request without an answer, and whether a phone was set up for it. Then it asks as every start does. It reads the older session's log without changing it, and if that is damaged, it says that it does not know and goes on. If another folder has replaced the one that the older session was for, it needs a typed `yes`, also with `--yes`, because `zrig move` can't bring the older one to its own folder after that.
- **Never two providers in one folder.** `zrig new` is refused while the current session has a host. Nothing starts either while any other session of the folder has one. That can be an older session that was opened while the newest one's file could not be read, or the session that the folder had before it was renamed, also if that one's file can't be read any more but says which folder it was for. A host reads its session under the lock that is also needed to make one, and serves only the current one. So if `zrig` and `zrig new` run at once, one of them gives up, says why and leaves nothing half made. A `zrig stop` while `zrig new` still asks doesn't count against it, and one between the answer and the start does.
- **A folder inside** has no session of its own until somebody starts one. `zrig` names the session further up and does not enter it.
- **A renamed folder** has no session until `zrig move`. It is refused while the old folder itself is still at its path, while the host runs, or if the new folder has a session. `zrig stop` and `zrig phone` already work in the renamed folder, because it is the same one.
- **Another folder under the old name** is noticed by its file number and the time it was made. It does not reach the session: `zrig phone` and `zrig stop` say so and do nothing, and `zrig list` marks it. `zrig move` asks for a typed `yes`, except in the session's own folder under its new name. `zrig stop --yes` ends the old folder's host and leaves its session as it is; without it nobody could end that host once the old folder is deleted. If there is a file or nothing at the path, the folder is gone, and `zrig stop <folder>` works as usual. A path can stand for two sessions: a link in the place of one folder leads to another that has a session, or a renamed folder has the path of another one. Then `zrig stop`, `zrig phone` and `zrig move` name both and do nothing, also with `--yes`. `zrig` asks before it goes on there, and after a `yes` it ends a host that still runs for the old folder. A session that was made on Windows by an older zrig has no file number, and neither has a folder on a file system without them. Then only the time counts, and two folders that were made within about a millisecond can have the same one. On FAT and exFAT a new folder can get the old one's number back. So there, too, a folder that a script replaces at once can be taken for the old one, and zrig goes on with its session without asking.
- **A folder with more than one project in it**, which is the home folder, everything around it and the top of a drive, needs a typed `yes` in a terminal, once. A folder that holds the files of zrig, or lies among them, is refused before any question ([why](host.md#authentication)). That is the home folder too, unless `XDG_STATE_HOME`, or `LOCALAPPDATA` on Windows, names a place outside of it. A session that an earlier zrig made there can still be read, and `zrig move` takes it to another folder.
- **Two modes** (RIG-AUTH-003, RIG-CFG-002). The session keeps its mode, and in both of them the person approves each edit that the provider asks for. The person's own rules and hooks for the provider can still let something run unasked, which zrig can't see.
  - **`reads_and_edits`:** the provider reads files, pictures and `.env` files too, without asking, also outside the project, and what it reads goes to the company behind it. Its commands can neither write nor use the network. zrig offers this only where it was checked. With another version of the provider, the session ends before the first message. zrig keeps the provider out of its own files, which hold the other sessions and the key of a phone, and out of common places for keys: `.ssh`, `.gnupg`, `.aws`, `.azure`, `.netrc`, `.npmrc`, `.pypirc`, `.pgpass` and `.vault-token` in the home folder, the folders of `gh` and `gcloud`, the passwords that Git has stored, and the files in which Cargo, Docker, `kubectl`, Codex and Claude Code keep keys, also the two that can hold the keys of MCP servers, `.codex/config.toml` and `.claude.json`. If a variable such as `XDG_CONFIG_HOME`, `CARGO_HOME` or `KUBECONFIG` names another place for one of them, zrig looks there too (`Keys` in `src/providers.rs` has them all; `GNUPGHOME` and the variables of AWS are not followed). It does this again for every run. A place that comes during a run is open until the next one. Keys in any other place can be read. The person's MCP servers are off in this mode, because they run outside the provider's sandbox. If the project itself lies in one of these places, zrig doesn't offer this mode.
  - **`edits`:** commands that the provider asks about are refused. Codex needs commands to read text, so it can't do that then. It can still open pictures by itself, also outside the project, and they go to the company behind it. MCP servers that the person has set up stay on, and can run without asking. Where approvals have not been checked, zrig refuses every edit too, and says so before the start.
  - **A new session** gets `reads_and_edits` where that was checked with its provider, and `edits` everywhere else, unless `--mode` names one. On a Mac it gets `edits` too, although the other mode can be had there: a command [can read other programs' command lines and variables](../providers/codex.md#other-programs-command-lines-and-variables), so nobody gets it unnamed, and an older session there isn't asked. With `--yes` and no `--mode` it gets `edits`, because in a script nobody reads what zrig says first. zrig then says in one line how to get the other mode. A mode that this zrig doesn't have, or that was not checked here, is refused before anything is made.
  - **A session that has `edits`** gets the other mode only after a typed `yes` at a terminal. zrig asks this before the next start of a host, and says what changes. Any other answer keeps the mode. The answer counts together with the Enter that starts the provider, so whoever leaves before that has changed nothing. After that zrig doesn't ask again, but `--mode reads_and_edits` does. `--yes` is no answer to this: with it alone the session keeps its mode, and nobody is asked. A phone can't change the mode.
  - **Back to `edits`** leads `--mode edits`, without a question, because the provider only asks more then. A host keeps the mode that it was started with, so `zrig stop` comes first.
- **Before a provider starts,** zrig names the folder and says what the provider may do. Somebody at a terminal has to press Enter, also with `--plain`. Until then nothing of the provider runs, and nothing is written. Any word but `yes` is a no. Without a terminal, or if the words go elsewhere, no provider starts. Whoever returns to a provider that runs is not asked. If it has ended while its host goes on, `zrig` says how, with the cause, or with the last warning if the provider began nothing after it, and that a new start doesn't know this conversation. It also says that something which the old run had started may still be running, unless the host [can tell that nothing is](host.md#the-provider). On macOS it can't, so there it always says so. A new host says the same if nobody could tell of an earlier run of the session. Then `zrig` asks before it starts the provider again. Without a terminal and without `--yes`, it then only shows the session. The same if that host is from another version of zrig, because it would start the provider by its own rules: `zrig` says so instead of naming rules, and with `--yes` it fails. If the host ends before `zrig` has reached it, was asked to stop, or was started by a faster window and has ended again, `zrig` asks before it starts another one, which then waits until the old one has ended. It also names the program if somebody chose one, and with `--phone` it says what a phone can do. A yes counts for exactly that: the host gets a digest of it and starts nothing if the folder, the provider, its rules or the chosen program are different by then. The same goes for the program's file, also one that was found through `PATH`, and for a run that another window has asked for since. `zrig` then says so, and has to be started again. Only if the other run is in a host that goes on, `zrig` shows that run and says nothing else. A host that runs already is joined only if it serves exactly that; its digest is in `<name>.host` too. For the same reason, `zrig move` and `--program` change nothing that another window has changed since, and a new session is made only for the folder that was shown. `--program` waits for a host that is stopping, as every start does.
- **Every run names its folder** in the session (`run.starting`), in the same short form as in `zrig list`: `~/app`. It is there to be read, and keeps nothing secret: file changes and commands still have whole paths. A folder outside the home folder is named in full. The demo names none, because it works in no folder.
- **An unknown version** of `session.json`, and an unknown member or mode in it, is refused and not changed (RIG-CFG-002). If the file still says which folder it is for, that folder gets no other session, under its new name neither, because this could be its current one, and other folders are not concerned. Otherwise it could be any folder's. So before a folder gets a new one, zrig names the file and asks in a terminal whether the folder is another one. The new session then gets a number above how many there are, so it can't be the number that this file has. Numbers can have gaps. `zrig list` shows the file. If the folder has an older session, `zrig` names the file and goes on with that one. While a host runs for a file that can't be read and may be the folder's, no provider starts there, by no command, also not with `--yes` or a typed `yes`, because it could be the second one. zrig says that a host runs and names `zrig stop`.
- **`zrig stop` with a session that can't be read** ends every host that runs for that folder, also that of an older session, and then names the file. It doesn't matter for that which session is the current one. If the file names no folder, only a typed `yes` ends its host. `zrig stop "<the directory of that session>"`, from any folder, asks about that host and ends no other one. It is the command that zrig names where such a host keeps it from starting a provider.

If the provider's program is not found, nothing is made, and the message says where zrig looked and names `--program`. An existing session can still be opened and read then.

### A stopped session

`zrig` without a host first shows the session as it was stored, and starts nothing for that (RIG-SES-001, RIG-LIFE-001). It reads a copy of the session's files, never repairs or writes one, and holds nothing while somebody reads, so a host can start meanwhile ([the store](store.md)). What it finds goes through the same replica and the same drawing as a session with a host, so the same rules hold for the provider's text.

- **It is past.** The view says STOPPED, and what was going on is told in the past tense. A turn without an end was lost. A request that was open when the session stopped got no answer, and it offers no choices.
- **Nothing can be sent.** Scrolling, details and leaving work. All other keys and pasted text do nothing.
- **`Enter` starts nothing yet.** It leads to the question that comes before every start, which also says that a new start doesn't know this conversation. What was typed before half a second of quiet doesn't count, so an `Enter` that was pressed twice is no yes.
- **With `--plain`** the session is printed, and the question follows. Without a terminal, or if the output goes elsewhere, it is printed, nothing is started, and `zrig` succeeds.
- **With `--yes`, `--provider`, `--program` or `--phone`** somebody has asked for a start, and goes to the question at once.
- **If a host runs by then,** `zrig` joins it as always. A view that is open doesn't hear of one that starts later, so it says what was so when it read the session.
- **A session without a turn** has nothing to show, and `zrig` goes to the question at once. So `zrig stop`, and leaving a view whose host has ended, say that `zrig` shows the session only where it will. If the session can't be read just then, as while a host is still stopping, they say only that it has stopped.
- **What may still be running** of an earlier run is said also where nothing is started: after the printed session, and on leaving the view (RIG-LIFE-001).
- **If events are lost,** what is left is not shown as if it were all. `zrig` says why, and asks as before. A last line that was cut off in the middle of writing is no loss: it was never confirmed, and it stays in the file.

An older session of the folder can't be shown yet, nor the one of a folder that was replaced. In plain mode the conversation is printed again after a start.

### The host in the background

`zrig` starts itself again as the host (`zrig_host::service`), in a process group of its own, so that leaving the view or closing the terminal does not end the session. Files prove nothing about a host, because a killed one leaves them behind, and file times do not tell two hosts apart. So a host keeps `<name>.alive`, beside the session's directory, locked for as long as it lives. In `<name>.host` it says who it is: a random ID, whether clients can find it, whether a phone may connect, and whether it was asked to stop or for another run. That file is written whole, and read and written only under a lock of its own (`<name>.host.lock`). A host takes the directory under the same lock and puts its new ID in at once, so nobody reads what a killed host said as if it were from this one.

`zrig` starts a host only if none runs, and has started once the running host says that it is ready, whoever started it. If two start at once, the slower one ends, and `zrig` waits for the other; if that one fails, it asks for another yes before it starts one again. But a stop that comes after the yes ends the start, wherever it is by then: `<name>.host` counts the stops, each host hands the number on to the next one, and a host takes its session only if the number is still the one that was noted at the yes. So nobody starts a host again after a stop, and a host that is on its way ends by itself. A yes that comes after the stop counts. Only `zrig stop` is counted. A window that takes over the session of a replaced folder also ends the old host, but that does not end the start of another window: only one gets the session, and the others say that it has changed. `zrig stop` writes its request for the ID that it found. So it never ends a host that somebody else starts right after, and a request during the start is not lost. The host looks for it every 50 ms. `zrig stop` says "stopped" only once that host has ended. After 10 s it says that the host has not ended yet, and fails. The host also says there which run has ended and how. After a yes, `zrig` asks this one host for another run after that one. Both check first that no other folder has the path now. If the host doesn't take that up within 2 s, `zrig` shows the session as it is. `<name>.log` has the errors of the last host.

If a phone may connect, `phone.json` in the session directory, which only the user can open, holds the loopback port, the device name `phone`, its key and the session ID, on one line, for a phone on the same computer or its simulator. `zrig phone` prints its path only while a host runs that has said that a phone may connect, so files left by a killed host are not offered.

The demo is in `zrig/scripted` beside `sessions`, with the scripted provider's own count in `scripted.provider.txt` and an empty folder, `scripted.work`, as its project. That provider waits 3 s before each step, long enough to leave in the middle of a turn. `zrig demo` says on standard error that the provider is scripted. The line at the top of the screen names the provider of the run, so nobody takes what the script shows for real work.

The line at the top also ends with the folder that the run works in, where the run names it (RIG-SES-003): quoted like any text from outside, and cut at the front, because the end says the most. With less than 16 columns left for a longer name, the folder has the next row to itself. Plain mode says it once, and again if a later run works elsewhere. The demo names none.

No view can start another run. So once a run has ended, however it ended, the view names the way to a new one (RIG-LIFE-001). After a run that has ended, that is: leave, then run `zrig` again, which asks before it starts the provider in the same host. A provider that hasn't finished starting makes no room for another, so there it is: leave, run `zrig stop`, then `zrig`. The view also says that the new start doesn't know this conversation: the session is kept, and the new provider run begins without it. It says "if `zrig` started this host", because these commands reach no other, and it says it only while the view is current. A lost turn asks for the message again only while sending is offered.

The program that opens a view hands it the commands that start over (`Here`): `zrig stop` and `zrig` for the session of a folder, `zrig demo stop` and `zrig demo` for the demo. A view names only commands it was handed. `zrig attach` hands over none, because who started that host is not known.

## State and actions

The view draws core's `State` and `Sync` and offers only the actions core's `Controls` lists, less those this client already has in flight. It derives no session state and does not filter actions of its own accord. It keeps scroll, focus, drafts, the choice not yet sent, and the commands sent and not yet answered.

## Library choice

[crossterm](https://crates.io/crates/crossterm) 0.29 (MIT) for raw mode, key events and cursor control. Layout and wrapping are our own.

| Option | Why not |
| --- | --- |
| ratatui over crossterm | Its widgets wrap and clip for us. Which column provider text starts in is a safety property here, and plain mode needs the same rows without a screen buffer. |
| termion | No Windows support. |
| termwiz | A larger surface than this view needs. |

Width comes from `unicode-width`, grapheme boundaries from `unicode-segmentation`, character categories from `unicode-general-category`, and direction classes, and nothing else, from `unicode-bidi` (MIT or Apache-2.0).

## Provider text

Every string in the state may come from a provider or the network. It reaches a row only through the functions in `text.rs`; `paint` and plain mode replace anything invisible that got past them. The examples in `fixtures/text/untrusted.json` are read by this view's tests and by the phone's.

- **Controls are spelled out.** C0, C1, DEL, line and paragraph separators, bidirectional overrides and isolates, and other invisible characters appear as `<U+XXXX>`. A lone carriage return counts as a control.
- **Colour is dropped, except where a person approves it.** Well-formed colour (SGR) sequences are removed from messages and tool output. In the operation a request asks about nothing is removed: every invisible or look-blank character is spelled out, including joiners, tabs and unusual spaces. Nothing of it is clipped either: a tool name or kind of file change is wrapped in full and counts towards what has to be read.
- **Stacked combining marks are capped** at eight per character.
- **Provider text cannot pose as a control.** A row holding it either starts with the gutter `│ `, or is our own wording with the text quoted in `‹ ›` and clipped. `‹` and `›` inside provider text are escaped. We wrap it ourselves, and the full-screen mode turns the terminal's own wrapping off.
- **Controls come from typed state only.** Actions come from core's `Controls`. Nothing reads message or tool text to offer one (RIG-REN-002).

## Answering

An approval is hard to take back, so it takes deliberate input.

- Nothing is preselected. Full screen: `Tab` to the request, a number to choose, `Enter` to confirm. A new request never takes the keyboard by itself.
- The whole request must have been written out, and 500 ms must have passed since its last unseen rows were; the choice must have been marked for 100 ms. So type-ahead and pasted keystrokes decide nothing, however slow the terminal. A key pressed before then is refused even if it is taken afterwards. A resize starts the reading again. This does not rely on bracketed paste, which crossterm does not provide on the Windows console API.
- The whole request must have been scrolled into view. Where the card of a request goes on below the screen, a line above the panel says so.
- Some terminals reorder right-to-left letters, and what stands between them: a command that moves one Hebrew-named file to another can read with the two names swapped. So where an operation holds a character whose direction class is R, AL or AN, the card shows the whole operation a second time, with each such character and the marks on it written as `<U+XXXX>` (RIG-AUTH-003). Nothing in that copy can be reordered.
- A key meant for an answer is never sent as a message. While a request waits, the message line takes no typing; what was written before it stays. When a request that was on screen stops waiting without an answer from here, because another device answered or stopped the turn, or after `Ctrl-C` here once an answer was begun, typing stays off until `Esc`. In plain mode a message needs `say`, so a stray line sends nothing.
- An `Enter` that comes before all of a request has been on the screen confirms nothing: the view goes to the first row not seen and marks it, and takes the mark off the choice, so that pressing `Enter` again leads nowhere.
- The options are the ones `offered()` in core lists. They are numbered in one order whatever the provider's: allow, deny, deny and end the turn, the narrower scope first. Nothing is marked until a person marks it, and an answer names the choice by its ID. Each is shown with its effect and scope in our own words before the provider's label, so a label cannot disguise a grant; a label that only repeats our words is left out.
- A request that widens access, that does not say how its adapter knows it does not, or whose reason the run's sandbox does not bear out, cannot be allowed: the view says why, offers no choice and shows the host's refusal when it comes (RIG-AUTH-003). Where only a lasting grant was withheld, it says that too. No request is ever called safe.
- If that reason is new to this version, the denial can still be chosen and nothing else. The host may be a newer one that waits for a person (RIG-AUTH-003, RIG-EVT-003).
- A request of a newer host can hold something that this version does not know. Then the view says so before the rest, offers no choice and says nothing about its access. It still says so once another device has answered (RIG-AUTH-003, RIG-EVT-003).
- A decision repeats the request ID, revision and digest of what was shown. A new revision clears the choice.
- A file change that also moves a file shows both paths.
- When the run says it has no sandbox, the session and each waiting approval say that whatever is allowed runs with the user's own access. When a ready run does not say whether it has one, they say that this is not known, in the words the phone uses. Plain mode says this of the session once, not with every change of the banners. A tool that the sandbox never covers is marked as running outside it. If a sandbox warning first appears after a request was shown, the request has to be read again: plain mode gives it a new number.
- When the run says the provider may approve in the user's place, or does not say who decides approvals, the view says so.
- **A line says in what mode the latest run was started,** for as long as the session is open, also once the run has ended and in a stopped session that is only read (RIG-AUTH-003). The app uses the same words; both read them from `fixtures/text/mode.json`. A word that this version does not know is shown as any text from outside, quoted, without control characters and clipped.

  | Mode | Line |
  | --- | --- |
  | `edits` | Asks before edits, except what your own rules or hooks allow. |
  | `reads_and_edits` | Reads files by itself, also outside the project. Asks before edits, except what your own rules or hooks allow. |
  | `sandbox` | Edits files and runs commands in its sandbox without asking. |
  | Another word | The mode ‹…› isn't known to this version of zrig. |
  | None, although a run has started | This session doesn't say which mode it runs in. |
  | No run has started yet | No line |
- Several questions are answered one at a time, each shown before it can be answered. A secret cannot be given here.
- A request whose turn was interrupted or is over offers no choices, and the view says why.
- While the state is not current (catching up, gap, resync, disconnected, closed) or holds an unsupported event that cannot be skipped, core blocks every action, interrupt included. The view says why.
- While the state is not live, nothing is said to be going on (RIG-REN-001): "running" reads "was running", "approval needed" reads "approval request", and so on, in the words the phone uses where it has them. A closed connection says that this is the last state received, once anything was. Redirected output is append-only, so what it wrote earlier stays; the banners it writes when the state stops being live are in the past tense.
- Losing a decision race shows the committed answer and who gave it.

## What became of things

Core keeps what was decided, whether the provider took it and what the operation did apart, and so does the view. A provider that only closed a request is not said to have used the answer. Once a tool's own line says how it ended, the answered approval about it is one sentence under that line, such as "You allowed this once." (`fixtures/text/answered.json`, for the phone too). It does not say that anything ran. The whole card stays in the details, and wherever it holds something that counts: an end that is not known, an answer that the provider may not have, a tool that did something although it was denied, or an operation other than the one asked about. A tool says [how it ended](session-protocol.md#how-an-item-ends), and what stopped it only if the provider said so. An outcome that this version does not know is quoted. For interrupts the latest attempt is shown, with a count of the earlier ones by what became of them, and with a warning as long as a tool of that turn may still be running. If the host says that the turn goes on, that comes first, then what the provider answered, then what a person can do: try again if that is offered, or end a host that `zrig` started, with the stop command the view was handed (`Here`); a view that was handed none names none. With it comes that a new start doesn't know the conversation, so nobody gives that up unawares to stop one turn. A question that an interrupt withdrew says that someone asked to stop the turn, because the turn may still run. A run on a provider version and system that nobody tested is marked as untested.

## After a new start

A provider that was started anew has never heard of what is still on the screen (RIG-SES-003, RIG-REN-001). The conversation says so where it happened, at the state's `fresh_start`. If the latest turn was lost in an earlier run, and the latest run does not go on with that one's session, the words about the turn say that the provider doesn't remember the conversation, and ask to say again what is needed only while a message would be taken. `fixtures/text/restart.json` has the sentences, for this view and the phone's.

Plain mode prints the warnings again when they change. What it has said of an ended turn it says again only if that says something new, so it does not stand under a newer message as if it were about that one.

## Commands in flight

A command is built by `Replica::command`, so it names the incarnation and the actor's fence in the state the person acted on, and it takes a new random ID. The replica keeps it. The view has no list of its own: it asks the replica which commands are still open, which to send again after a lost connection (`resend`) and what became of each (`settled`), by the rules in [Unanswered commands](session-protocol.md#unanswered-commands) (RIG-CMD-001, RIG-EVT-005).

Each command that was not accepted gets a note of its own, by what the person did and without IDs. A refused one says that nothing happened, and why. An unknown one says to check before doing it again. A quoted message stays on one row, so no part of it can pass for a line of ours.

In the full screen the notes never take what the request and the composer need: they get a quarter of the screen at most. Unknown outcomes come first, the newest of each kind first, and the rest are counted. A note goes when the person moves on (Esc, Tab, a number, or sending), and only if that key came 500 ms or more after the note was painted, as for an answer. So a key typed earlier takes nothing away, and a note that was never shown stays. Leaving writes out the notes still there and the commands still open.

A note also leaves the foot by itself, so that it does not stay below the steps that came after it in the view of someone who only watches (RIG-REN-001). It goes once it has been on every screen for 5 seconds and a tool, a request or a message has appeared that is newer than the command it is about, even where the news came after it. It goes only where the conversation holds what it said, and stays there for this view: a lost answer under its question, a rejection or a refusal where it happened. The conversation shows it except while it is at the foot with nothing after it, where a second copy would read as a second event; so no redraw has it in neither place, also not one that a newer note pushed it off the foot. An unknown outcome stays at the foot until the person moves on, because it asks them to check. "The request you were answering is no longer waiting" goes the same way where the request shows how it ended; the other one-line notices stay. Leaving also writes out the notes that left by themselves. Plain mode only appends, so its lines already stand where they happened.

Whenever the host does not confirm where the view was, after it has shown the session as current, the session is loaded again. Its history may be another one, so one rule holds, however the history came to be read again (RIG-EVT-005, RIG-AUTH-003): nothing from before counts, also where a name, a revision and the content are the same.

- At the start of the reload the full screen closes an open request. If one was open or a message begun, typing is held back until `Esc`.
- Until the state is current, or the host closes the session for good, lines about commands are not drawn and only `Ctrl-C`, `Ctrl-D` and `Ctrl-Q` are taken.
- A close after which the host is reached again ends nothing: the reload goes on.
- Once the new state is there, a line about a command from before names no request or step. A lost answer says that it was from before and quotes no answer. Its place is after everything that the loaded state holds: at the foot, and from there, like any such line, in the conversation. A reload cut off before what was shown is gone leaves the line as it was.
- Plain mode voids every number. A request that waits, or did before, is printed again once, under a new one; another is printed again when there is news of it.

A reconnect that the host confirms keeps all of it, unless a request's revision or digest changed meanwhile: then it is read and chosen again. The first load takes nothing back, and keys typed during it count.

A message the host turned down goes back to the composer; if something else is being written there, it is kept and Enter on an empty line brings it back. One whose outcome is unknown does not go back, because sending it again could run it twice. Nothing in flight survives a restart of the client.

## What a session has used

One sentence, for the whole session, out of the way of the work (RIG-COST-001): at the end of the conversation while the details show, and once on leaving the view, in plain mode too. `fixtures/text/usage.json` has its words case by case, and the phone uses the same. The sum is `total_usage` in `zrig-core`. A number that is not whole says "at least", and one that nobody reported says "not reported", never 0. A view that is not up to date says "at least" of every number, because more may have been used. Before a turn has ended the line says that it is not known yet; leaving a session in which no turn ever began says nothing. The cost is the provider's estimate and is called that, with the run's label for its name.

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

Input is read once the state is current, so a `say` or `interrupt` written in advance is not turned down merely for being early. The line that says what can be done now has `interrupt (unchecked)` where the full screen has it.

## What zrig does not know

Where the provider sends something that zrig cannot take in, the host writes a notice for each, with names that only its makers can use. The full screen says once in a session that the provider sent something that zrig doesn't know, and shows every notice in full in the details (`fixtures/text/unknown.json`, for the phone too). Plain mode has no details and prints each. Nothing is dropped: one may be the only trace of a request that zrig refused.

## Paths

A path inside the session's folder is shown from there on, as `./src/main.rs`, and a command's directory that is the folder itself as "in the session's folder". That holds only where it leaves no doubt which file is meant: the path starts with the folder as it is written, has no `..` in it, and no part of it below the folder is a link. Everything else is shown whole, and so is every path in the details. A view that does not know the folder on its own machine shows every path whole.

## Keys

| Key | Effect |
| --- | --- |
| `Tab` | Go to the next waiting request, then back to the composer. The footer offers it only where it leads to one |
| `1`–`9`, `↑`, `↓` | Choose |
| `Space` | Mark or unmark, where a question takes several answers |
| `Enter` | Confirm a choice, or send the message |
| `Esc` | Back to the composer |
| `PgUp`, `PgDn` | Scroll. While something goes on below the screen, a line says so |
| `End` | Go to the newest, while nothing is being typed |
| `Alt-Enter`, `Ctrl-J` | A new line in what is being typed. Neither sends nor confirms. A terminal that sends the same for `Alt-Enter` as for `Enter` cannot be told apart; `Ctrl-J` works there |
| `←`, `→`, `Home`, `End` | Move in what is being typed |
| `Ctrl-O` | Show or hide details: tool input and output, request revisions and IDs, the event position, the session ID and [what the session has used](#what-a-session-has-used) |
| `Ctrl-C` | Interrupt the turn. `(unchecked)` next to it means that nobody has seen this provider version stop, so it is only an attempt. While a turn runs it never leaves: it says that the turn goes on. With no turn running, leave |
| `Ctrl-Q`, `Ctrl-D` | Leave (detach). The session goes on |

The line that names these keys takes a second row where it does not fit, so that none of them is cut off (RIG-REN-001).

Where a request stops waiting while a person has it on screen, typing is held back until `Esc`, so that a key meant for the answer is never sent as a message. Not so where their own `Ctrl-C` asked to stop its turn and they had not begun to answer it. Until something has been said in a session, the empty message line says how to send.

A message that was never marked as ended stops being "streaming" once its turn has ended, and reads "cut off here" (`fixtures/text/cut-off.json`). Plain mode prints its last line then. A tool can go on past its turn, so this is not said of one.

A command that zrig refused is its tool's line, with the whole command, and one sentence (`fixtures/text/refused.json`). The card stays in the details, and on the screen where the tool's line does not say that nothing ran, or the command holds letters that a terminal may reorder. Wherever a line can be typed, the footer names `Ctrl-J`, the key for a new line that every terminal sends, as far as it fits.

A view that closed on `Ctrl-C` would look like a turn that stopped (RIG-CMD-003), so while a turn runs only `Ctrl-Q` and `Ctrl-D` leave. That holds where no interrupt is offered, and while the state is not current and the last one heard had a turn running; it no longer holds once the host has closed for good. While the session is loaded, for the first time or again, over a connection that is there, what is at hand does not say whether a turn runs, so `Ctrl-C` stays then too and says so. So it does while the view catches up after a reconnect and the last state heard had no turn running: one may run by now. Plain mode takes `Ctrl-C` as any program does and ends, and `zrig` says on standard error that the session goes on.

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
- In the full screen, the tests do not reach approval-like text from a provider, a paste, or a terminal that is slow to write.
- On Windows, a `zrig` whose output is piped leaves the pipe open in the host it started, so a reader sees no end of input until the host stops.
- Native terminal behaviour has been observed only on Linux ARM64 under tmux. macOS and Windows native terminals are untried; automated tests are headless.
- Right-to-left text: a left-to-right mark keeps the gutter on the left, but many terminals reorder Hebrew, Arabic and other right-to-left letters within a row. iTerm2, mintty, Konsole and terminals built on VTE, such as GNOME Terminal, do this by default according to their documentation or source; the terminal working group's survey says the same of Terminal.app. `zrig` does not try to switch it off: `CSI 8 l` does so in iTerm2 and mintty, but none of it was found in Konsole's source, Apple documents no switch, and `tmux` does not pass it on. Only an operation on an approval card is shown again in the order stored. The provider's reason, the labels of the choices, messages, tool cards and tool output can still be reordered. Read in documentation and source on 2026-12-24; not tried on any of these terminals.
- Terminals disagree about some character widths. With wrapping off, an over-wide row loses its end rather than spilling. Operations and scopes are wrapped using the wider measure to avoid this; messages and tool output are not.
- Plain output shown on a terminal is wrapped by us; a terminal that draws characters wider than assumed could still wrap a row and lose the gutter on the continuation.
- Look-alike letters from other scripts are not flagged.
- A process killed by a signal leaves the terminal in raw mode; `reset` restores it.
- Over a slow link, a key typed before a request arrived can count if it reaches the client more than 500 ms after the request was drawn.
- `Ctrl-C` in the full-screen mode needs the program to be running its input loop; it is not a process signal.

## Tests

`cargo test -p zrig-terminal -p zrig-cli`. Golden files under `tests/golden` record the screen, the offered and blocked actions and the plain output at each checkpoint of the shared fixtures in `fixtures/protocol/v0` and of the unhappy states they do not yet reach; regenerate with `ZRIG_UPDATE_GOLDEN=1` and review the diff.

`crates/zrig-cli/tests/terminal.rs` runs the built command full screen in a pseudo-terminal on Linux and macOS and in ConPTY on Windows, against the real host and the scripted provider: leaving and returning, a resize while choosing, keys that arrive all at once, a stopped host, and on Unix the line settings afterwards.

`tests/projects.rs` and `tests/named_program.rs` try the commands for folders without a real provider. For a stopped session, `tests/projects.rs` uses the conversation of the demo, compares every file of the sessions before and after, and `crates/zrig-terminal/tests/stopped.rs` compares the whole screen. `tests/codex.rs` runs an installed Codex through `zrig --provider codex`, with a local server in the place of the model, and is left out unless it is asked for: `cargo test -p zrig-cli --test codex -- --ignored`. It has a whole task with an approval, an interruption and a return, two folders of the same name, one of them worked on by a phone, and a refused command after which the turn goes on. In a new session, Codex lists the files of the project without asking, where zrig allows that. There it gets neither a made-up key nor zrig's own files, but another file outside the project.
