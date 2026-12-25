# Session host, store and local transport

**Proposed for ZH-M0** · [Architecture](../architecture.md) · [Requirements](../requirements.md)

Covers RIG-SES-001, RIG-SES-002, RIG-EVT-001, RIG-EVT-005, RIG-EVT-006, RIG-PRIV-001 and RIG-PLAT-001, and the durability that RIG-CMD-001 and RIG-CMD-002 rely on. Event and command meanings belong to the session protocol, not to this page.

Status: the store, framing, authentication, listeners, the host struct, its driver, the client connection and the provider's process exist with tests. The host and its tests run the session logic of `zrig-core`. Real providers have not been run by this host yet, only a scripted one. A frame that was already handed to a connection when its device is revoked may still arrive.

## Shape

The host is a synchronous, single-threaded struct whose only I/O is through `Disk`. A thin driver around it owns sockets, threads and the provider process. The simulator is another driver, so it tests this host and not a copy.

| Call | Meaning |
| --- | --- |
| `input(now, Input)` | Stage a connection, frame, disconnect, provider event or tick. Nothing becomes visible. |
| `commit()` | Write everything staged as one batch, sync once, then release events and effects. An error ends the process. |
| `next_frame(conn)` | The next frame for one connection. This is the send boundary. |
| `next_effect()` | The next provider operation. Never one from an uncommitted step. |

Time is an argument. IDs and incarnations come from an entropy source passed to `open`.

**Subscriptions are cursors.** The host keeps no event queue per client. `next_frame` reads the next event at that connection's cursor from the shared committed history, and checks authorization at that moment. The consequences:

- A revoked connection gets a bare close from the next call on, even if a reply was queued earlier in the same commit. It does not receive the event that revoked it.
- A client that falls behind the retained history gets a snapshot, then the events after it.
- Snapshot, replay and live delivery join without a gap, because all three are one cursor.
- A stalled client holds one frame and its cursor. It cannot delay another client.

Only direct replies are queued per connection. That queue is bounded, and reading from the client stops while it is full. While a client is attached, a command's result waits until the client has every event up to the result's sequence.

`next_frame` and `next_effect` return nothing after a failed commit. `next_frame` also returns nothing while input is staged, because the state is then ahead of what is durable.

### Session logic

The host calls the session logic through one trait. `decide` turns an input into events, effects and an optional reply without changing anything. `apply` folds an event into the state. One decision is one log record and one commit, so its events are kept or lost together. The host marks the last one with `ends_commit`. The snapshot is the logic's own serialized state plus the host's position and device keys. Command results are part of that state and are kept for the life of the session in v0.

Device keys are in the same log, in a field outside the events, so no client receives them. They are protected by the permissions of the session directory and are not encrypted.

### Attaching

A client names the last event it has by cursor and event ID. An event ID contains a random value chosen at each start of the host, and the host keeps the first sequence of every start. It can therefore check any position, including one older than its retained events. The history always starts with a whole commit.

| The client's position | Answer |
| --- | --- |
| None, or an event this log has, with everything after it retained | `events` |
| None, or an event this log has, with later events no longer retained | `snapshot` |
| Another incarnation, or an event this log does not have | `diverged`, then a snapshot. The actor gets a new fence first. |
| Inside a commit | `snapshot`. Never `events`. |

`attached` and every snapshot repeat the number of the attach they answer. A client gives up on a commit of more than 256 events, so the host drops such a commit from the history, with everything before it. Clients then get past it with a snapshot.

A diverged position affects only the actor that named it. Events from before a loss of history are never replayed one by one, because they carry the old incarnation. They are part of the snapshot.

### After a loss of history

The lost part may have held a decision or a revocation. So the host:

- starts a new incarnation with `history.lost` and refuses commands from the old one with `wrong_incarnation`, without recording them
- lets nobody in until access is given again. `history.lost` clears the list of actors. The host writes it itself, as the first event of the restart record. If the session logic admits a device in the same record, the session does not open and nothing is written. A device that comes back is told `unauthorized`, and it can be admitted again under the same name. The user of this computer gets access again when the host starts, because the operating system vouches for them.

### After an older copy was put back

Nothing in the log shows this. A client shows it, by naming an event that the log does not have. The host then writes `actor.fenced` for that actor and syncs it, and only then answers `diverged`. A command that names an earlier fence is refused as `fenced`. The host checks this itself, before the session logic can look for a receipt. The [session protocol](session-protocol.md#fences) says why this is enough and what it can't notice.

The host also does this for a position in an earlier incarnation. Otherwise a copy from that incarnation, put back later, could let a command through that is older still.

### Limits

**What the host queues for one client (RIG-EVT-006)** is limited in events and in bytes: 10,000 events or 32 MiB of them, whichever comes first, and 64 answers. The events are the shared history, so ten slow clients need no more memory than one. The latest commit is always kept, even if it alone is larger. A client that falls further behind has no events waiting. It gets one snapshot, which is made when the client reads. Beyond this, each connection has one frame that is being written.

`Host::waiting` says how much waits for a connection.

| What | Limit | When it is reached |
| --- | --- | --- |
| Events kept for replay | 10,000 or 32 MiB, as encoded JSON | A client further behind gets a snapshot |
| Log before compaction | 5,000 records or 64 MiB | The host writes a snapshot |
| Answers waiting for one client | 64 | The host stops reading from that client |
| Frames from one client waiting for the host | 1 | The same |
| Clients per listener that have proved themselves | 64 | Further ones wait with those below |
| Clients per listener that have not, or that wait | 16 | A newer one pushes out the oldest |
| Provider events waiting for the host | 1,024 | The provider's reader blocks |
| New fences for one actor | 8 in a minute | The connection is closed with `protocol_error`, and nothing is written |
| Time to take one frame | 45 seconds | The connection is dropped |
| Text of one item from the provider | 256 KiB | While the item goes on, people see its beginning. Once it has ended, they see 64 KiB of its beginning and 192 KiB of its end, and between them how many bytes are left out. |
| What one run has in the session | 8 MiB of JSON | The provider is stopped, and a notice says why |
| Time without news about a dispatch | 30 seconds | It is `unresolved`. What the provider says later still counts. |
| Time for a turn to end after an interrupt | 10 seconds | The session says that the turn goes on, and a person can try again. The provider is told nothing. |
| Time for a provider to exit after it was asked to | 5 seconds | It is killed |
| Time that a stop of the host waits for the provider's thread | 18 seconds | The host stops without it. The next start records the run as `lost`. |

**A provider can send an output in pieces, as a whole or both.** It counts once, with what the session shows of it in the end. The errors of a build are at the end of its log, so more of the end stays than of the beginning. No character is cut in two, and no line if one ends near the cut.

A state larger than 64 MiB is not compacted and the log grows. Not handled yet:

- A snapshot over the 16 MiB frame limit makes a client disconnect each time it gets there. One run cannot cause it, but several long ones in the same session can.
- What zrig leaves out of an output is not kept anywhere.
- An output can contain the same words as zrig's remark about what is left out. Views can't tell them apart.
- A provider can leave out a part of an output before zrig gets it. zrig doesn't know how much that was, so its remark says "at least".
- If the host dies while a command runs, or stops the provider at 8 MiB, only the beginning of that command's output stays.

## The provider

`Hosted` runs a host together with a provider that is a process. The provider has a thread of its own. It gets the tasks of the session logic, and its output goes to the session through the [bridge](bridge.md).

| Part | What it does |
| --- | --- |
| `run.rs` | One run without I/O or clock. It decides what to write, report and stop, and when. |
| `process.rs` | Starts the process, moves the bytes and says what time it is |
| `program.rs` | Says whether the file of the running program was replaced, and names the one that somebody agreed to |
| `logic.rs` | Connects the session logic of `zrig-core` to the host |

**One start for each run (RIG-SES-001).** Only the session logic starts a run, and only when none is live. Another view, or asking twice, starts nothing.

**Another run after the last one has ended (RIG-LIFE-001).** The host goes on without a provider, so that the session can still be read. It starts no other run by itself. A person gets one by starting `zrig` again: that asks the running host. A view that only connects again asks for nothing, or a provider that always fails would be started again and again. The new run knows nothing of the conversation so far.

**Each start needs a yes of its own (RIG-AUTH-003).** Between two starts, the provider's settings and the program itself can change. So a yes names the program's file (path, size, time of writing and number on the disk) as it was before the question, and for another run in the same host also the run that has ended. The host compares the file right before it starts the program. If it is another one, or if there was none, the run ends without a start and says why. If another run has been asked for since, the yes has no effect. The folder and the mode cannot change through `zrig` while a host runs. The yes is also for the rules of the zrig that asked. So a host notes the file that it was started from, and `zrig` compares that with its own. It asks for no run in a host from another version, for example one from before an update, and says that `zrig stop`, then `zrig`, starts the provider by its own rules. If zrig is replaced between the question and the start of a host, nothing starts. What this does not notice: a change in files that the program loads by itself, such as the real program behind a script, and in the provider's own settings between the yes and the start. On Windows also a file of the same size and with the same time of writing, if it takes the place of the old one within about 15 seconds: Windows then gives it the old time of creation too. The demo needs no yes, because it starts no real provider.

**A dispatch is `sent` once its bytes are written and flushed,** never before. If the write fails, it is not reported as sent. The provider can answer before the host has seen that its own write is done, so a view may show the answer while the message is `pending` for a moment.

**The host outlives its provider.** Neither the host nor a client waits for it.

| The provider | What happens |
| --- | --- |
| Can't be started | The run ends as `not_started`, with the reason |
| Has not opened the session yet | The run stays `starting`, and messages are refused. Its adapter says so with `opening`. After 30 seconds the host tells the session once that this takes long. Nothing is stopped or started again. A provider that says nothing before its first message is ready at once. |
| Exits | The run ends as `exited`, with its code. The output is read to its end first, for up to 1 second. What it leaves running is then stopped. |
| Doesn't exit when it is asked to | It is killed after 5 seconds |
| Closes its output and goes on | The same |
| Says more than a run may add | It is stopped |
| Makes its adapter or the bridge panic | The run ends as `lost`, the process is killed, and another run can start |
| Is too fast for the host | Its thread waits, and the full pipe slows it down |
| Loses its host, short of a kill of the host | It is killed |

**A stop always comes back from a provider.** An adapter that panics while the host stops does not hold it up. One that is stuck does so for 18 seconds at most. `zrig stop`, and a `zrig` that waits for an old host to go, say after 3 seconds that they are still waiting. Its process is not killed then, but its input closes when the host's process ends. Only the host's own thread is waited for without a limit, until its last write to the disk is done.

**The host also ends what a provider has started,** whether the provider was killed or has exited by itself. An example is a download that it began in the background. Nobody can choose yet to let something finish.

**zrig never ends what you may have started yourself.** A command of the provider can start a server, and you can then work in it. So a process of a run is ended only for one of two reasons (`src/tree.rs`):

- **It is in the provider's session.** On Unix the provider leads a session of its own, and what it starts stays in it until it makes another one.
- **It hangs on the provider by its parents:** its parent, or the parent of that one, and so on, is the provider.

**Except for what has given somebody a terminal.** A program of the run that has started a session with a terminal of its own, such as a `tmux` server that a command still runs, or an editor with a terminal in it, is left with all under it. The terminals that the provider itself makes for its commands don't count.

**The host looks while the provider runs,** because the children of a provider that is gone have other parents. It looks when a command starts or ends, every second while a turn runs or something of a command is there, and before it ends the provider. While nothing runs, it doesn't look. Once the provider is gone, also because zrig has ended it, what the last look found is ended, if it still has the parent that it had then, or if that was one of the provider's own. What was started since, and what had already left its parents, is left, except as follows.

**While a command runs, everything in its session belongs to it, however the end comes:** after a crash and after `zrig stop` alike. So if a command had a session of its own at the last look, all that is in that session is ended, also what the command has started since, because its shell can end with the provider before anybody looks. What has a session of its own and has left its parents stays, and so does what is left of a command that had already ended. The session says that these may still be running, with their names.

In a rare case that ends something that was meant to go on: a `server &` whose shell ends in the same second as the provider. And if the command's number has passed to another session whose leader has gone too, zrig can't tell the two apart. The system would have to go round all its numbers within that second.

**So a command that had only just started can go on** if the provider is killed or crashes by itself before a look has seen it, up to a second after its start. The session then says that something may still be running. Before zrig itself ends the provider, it looks once more. If the host is killed, its guard looks when it hears of that, which can be too late.

**The name of a run ends nothing.** Each run has one, `ZRIG_RUN`, which everything that the provider starts inherits, also what you start inside one of its programs. By it, zrig notices what it has left. The session then says that something may still be running, with the names of the programs.

**Each is asked to end first.** It gets `SIGTERM`, so that for example an editor can save what it holds, and `SIGKILL` if it is still there: a second later in the provider's session, and 5 seconds later outside it. The provider's own process group is killed at once. Right before each signal, the host looks again whether it is still the same process, because its number can have passed to another one. On Linux a handle makes sure that the signal goes to the process that was looked at. macOS has none, but gives out numbers in order up to 99999, so a number doesn't come back within that moment.

**Some of what is ended, you may care about:** a program that a running command opened, such as an editor that the command waits for, or a browser that a development server has started, with the tabs that you have opened in it since. So the session says when zrig has ended anything outside the provider's session, with the names of up to three programs, and you know why yours has closed. It doesn't say it on Windows, and nobody hears it of what the guard ends.

| | What is ended | What goes on |
| --- | --- | --- |
| Unix | What is in the provider's session or hangs on the provider, as above (`src/left.rs`) | What has left the provider's parents and session, such as a server or `ssh-agent`, also a command's `server &` once its shell has ended. What a service starts for the run, such as with `docker run -d`, `systemd-run` or `at`, or a program that was running already |
| Windows | The provider starts paused, is put into a job object and only then runs, so everything that it starts is in the job. The host ends the job. **That is more than on Unix:** also a server or a browser that a command has left open | What somebody else starts for the provider, such as a service |

If the provider has exited by itself, what it has started first gets a second to close down. On Windows the second passes all the same, unless the host itself killed it.

**When zrig says that something may still be running.** The session says it after a run if something of it is there, or nobody can look. `zrig stop` prints the same words. A program that zrig may not signal, such as one of another user, is one that is still there, and is not said to have been ended. On Linux that also counts a program whose environment the system doesn't show, such as `ssh-agent`, if it was started during the run and its parents don't say where it came from. A program that has removed `ZRIG_RUN` from its environment and left its parents between two looks isn't noticed. zrig keeps a note beside each session from before a provider starts until the host or its guard can tell that nothing is left. So the next `zrig` says it, also if the host and the guard were both killed. A later run can tell only about itself, so a note that was there before one stays: from then on `zrig` says it before every new start of that session.

**On macOS, zrig says it before every new start of a session.** With System Integrity Protection on, which is how Macs are delivered, Apple's kernel leaves out the environment of the system's own programs, such as `/bin/sh`, when another process asks for it (`sysctl_procargsx` in `bsd/kern/kern_sysctl.c` of XNU). So zrig can't tell that nothing is left. Which process hangs on which is in the process list, which the protection doesn't restrict, so ending doesn't depend on it. Both are read from Apple's source and not tried on such a Mac.

**If the host itself is killed or crashes,** Windows ends the job, and with it the provider and all that it started. On Unix a second `zrig` process stands beside the host as its guard. The host tells it of each run, and of what its last look has found. A pipe tells the guard when the host has gone, and then it ends what the host would have ended. It doesn't look for Codex's own variable (below). It ends itself after that, also after `zrig stop`. If the guard is killed, the host starts another one. If both are killed at the same moment, nobody ends anything. Only the hosts that `zrig` starts have a guard. The provider's input closes too, so one that hides its environment, as Codex does on Linux, still learns that it has to exit.

Observed with Codex 0.179.0 and a stand-in for the model (ZRIG-110, ZRIG-118). Each command that Codex runs has a session of its own:

- After `zrig stop`, and after the host was killed, Codex ended its command itself, within about 0.3 seconds, on Linux and on an ARM64 Mac.
- **If Codex itself is killed, a command that prints nothing can go on** unless zrig ends it. On a Mac it did so in 10 of 10 runs. On Linux the command's shell ended, but a program that the shell had started went on. With the rules above it ended on Linux ARM64 with each of four `shell_environment_policy` settings, if Codex was killed 1.5 seconds after the command had started. Killed at once, it went on in some runs, and the session said so. Without ending all in the session of a command that was seen, a program that the command's shell had started went on, because nobody had seen it. Not observed on a Mac with these rules.
- **Codex can keep `ZRIG_RUN` from its commands,** if the person's settings give them a smaller environment. So the host starts Codex with an argument that sets it for every command (`Provider::hand_on`). That changes nothing in the person's files, and variables that they set themselves stay. It is enough for `inherit` and `exclude`, but not for `include_only`, which Codex applies last. Which process is ended doesn't depend on it.
- For that case Codex's own variable helps, which has the session's ID and comes after all filters (`Provider::sign`). If a process has it after the end, the session says that something may still be running. The host doesn't end that process, because the same session can be open in another Codex.
- **An MCP server gets neither variable from Codex,** but stays in Codex's session. One that ignores that its input closes ended after Codex was killed, after the host was killed, and after `zrig stop`.

The process gets only the environment variables that its adapter names, and `ZRIG_RUN` on Unix.

**Only a mode that has a name and that the adapter keeps to is started (RIG-AUTH-003).** The host refuses a mode that no view could show, whatever the adapter says, such as one that is left to the user's own configuration. Then it asks the adapter whether it can run the session's mode on this computer. If not, the run ends without a start and says so. An adapter that doesn't know a mode could otherwise treat it like the user's own configuration, which may let anything run. Tests: `a_mode_that_is_not_known_as_safe_is_refused` and `nothing_starts_with_a_posture_that_the_adapter_does_not_name` in `tests/process.rs`.

**Which program is started (RIG-AUTH-003, RIG-PLAT-002).** An adapter names a program, such as `codex`, and the host looks for it (`src/find.rs`):

- It searches the folders of its own `PATH` in their order and starts the first match by its whole path. Two kinds of folder are left out:
  - Entries that are empty or relative, because they depend on the working directory, which is the project.
  - Folders in the project, such as `node_modules/.bin`. The project is the outermost repository around the working directory, or the working directory itself if there is none. An empty `.git` does not make a repository. Links are followed, for a folder and for the program in it. A link in the project that leads outside counts as the project too, because the project chooses where it goes. A folder that has the user's home folder in it never counts as the project, because the user's own programs are there.
- An absolute path counts also in the project, because somebody has chosen that very file. It has to be a program that the user can start. A relative one, such as `./codex`, is refused.
- A script is refused if the project would choose what runs it: its interpreter is given by a relative path, is in the project, or the first one in `PATH` is there. Codex from npm is such a script and starts with `#!/usr/bin/env node`. The reason names the file. This is checked at every start, also for an absolute path, and the search does not go on to the next match, which would be another program than expected.
  - Only what decides the start counts. On Unix that is the first line, with every word after `env`. On Windows it is the line `SET "_prog=…"` in the command scripts that npm writes.
- On Windows, a name matches with the endings `.com`, `.exe`, `.bat` and `.cmd`, in the order of `PATHEXT`.
- If the provider gets `PATH`, it gets the absolute folders, also those in the project. Without them, a command that the provider runs would take the system's `python` instead of the one of an active virtual environment, and nobody would notice. On Windows, `NoDefaultCurrentDirectoryInExePath` is set as well, so that command scripts don't look in the working directory first.
- If nothing is found, the run ends as `not_started`. The reason names the folders that were searched and those that were left out.
- **Known limits:** if `PATH` has a folder in the project, these can still come from there:
  - a program that the provider itself looks up by its name, such as `git`
  - an interpreter that a script calls further down, such as `exec node "$0"` after `#!/bin/sh`, or that another command script on Windows calls
  - the interpreter of an interpreter that is a script itself
  - a program outside, if a link outside leads to it through a link in the project. The project can choose it then, but not bring it along

**If the program is replaced during a run (RIG-AUTH-003),** for example by an update, zrig no longer knows what its sandbox limits. A provider can start its own program again for the sandbox of a command, and that is then another program than the one that described itself.

- The host notes the file before it starts it (`src/program.rs`) and compares it before it hands over a message or an answer. A message can also wait for the provider to open the session. Then the host compares again before the message goes out. Links are followed once, at the start, so the file that was really started counts.
- It compares the size, the time of the last write and which file it is: the file number on Linux and macOS, the time at which the file was made on Windows. Reading or starting a program changes none of them. A file that is missing or can't be read counts as changed.
- After a change, the sandbox is unknown and so is the access of every request, whatever the adapter says. The session then refuses each approval, also one that still waits for an answer. Questions can still be answered. One notice tells the person.
- The host restarts nothing by itself. The next run looks for the program again, follows its link again and notes the file that it finds. Everything then counts again.

What this can't see:

- A change in the middle of a turn, until the next message or answer.
- A program behind a script. npm installs `codex` that way: the host starts a script, which starts the real program from another package. In a trial with a stand-in package on Linux ARM64, an ordinary npm update wrote the script anew too, so the host notices it. If only the real program is replaced, it doesn't.
- A provider that looks up its own name again, when an update has only pointed a link at the new version.
- A file that was written over with the same size and with the old time put back. On Windows, also a new file like that, if it was made within seconds of the old one's removal, because Windows then keeps the old time.

The tests are `tests/run.rs` for one run without I/O, `tests/opening.rs` for a provider that doesn't finish opening, `tests/process.rs` with processes that misbehave, `tests/find.rs` and `tests/launch.rs` for the program that is started, `tests/recording.rs` for the arguments, folder and variables that it gets, and `tests/demo.rs` with the scripted provider.

**Not covered:**

- A provider that calls back, such as Claude Code, is refused.
- On Unix, a process that has made a session of its own goes on after the provider has ended, if the host can't see the run's name on it.
- The provider's `PATH` keeps the folders in the project, because its tools can be there. If the provider is a script, its interpreter, such as `node`, can come from such a folder too.
- A user cannot set the path of a provider's program yet.
- What the provider writes to its standard error is discarded.
- The provider's own session ID is not stored, so a new run does not resume it.

## Guarantees

What the protocol types cannot ensure by themselves. Tests are in `crates/zrig-host/tests/host.rs` unless another place is given. `tests/session.rs` has what depends most on the session logic, and `tests/demo.rs` adds a provider process and real sockets.

All of them use the real session logic. A stand-in remains for what the real one never does: a commit of more than 256 events, access given again right after a loss, an effect without an event, and a log with an event that the session logic would not write.

| Guarantee | How | Test |
| --- | --- | --- |
| Receipt and dispatch intent are one durable record, and dispatch follows it | One decision is one record. Effects are released after the sync. | `everything_published_or_dispatched_survives_every_crash` in `tests/session.rs`, `nothing_is_visible_before_the_commit`. At a provider process: `rig_cmd_004_a_crash_around_the_send_leaves_it_unresolved_and_sends_nothing_again` in `tests/demo.rs` |
| A loss fences old commands and grants | See above | `after_a_loss_no_device_keeps_its_access`, `a_command_from_a_lost_history_is_refused_and_leaves_no_trace`, `a_session_that_keeps_access_after_a_loss_does_not_open` |
| A client that is ahead of the log reveals an older copy, and its earlier commands are refused (RIG-EVT-005) | See above. Event IDs have a random part that is new at every start. | `a_command_from_before_a_restored_copy_is_refused`, `a_fence_counts_before_a_recorded_answer`, `a_client_hears_of_its_fence_only_once_it_is_durable`, `a_client_cannot_cause_fences_without_limit`, `a_client_from_a_future_that_was_rolled_back_is_told_and_others_are_not` |
| An approval whose effect on access is unknown can't be allowed (RIG-AUTH-003) | The session logic declines it and refuses a decision | `an_approval_with_unknown_access_is_declined_and_nobody_can_allow_it` in `tests/session.rs` |
| A command that can't be used is refused in the order the protocol gives, and leaves no trace | The host checks everything up to the fence. A command that it can't read is refused as `malformed` if it names its session and ID. | `a_command_that_cannot_be_used_is_refused_and_leaves_no_trace` |
| A retry is never run again | Results are part of the snapshot and kept for the life of the session, so none is ever too old | `rig_cmd_001_a_retry_dispatches_once_even_after_compaction_and_restart` |
| The actor is authorized before a stored result is returned | Checked when the frame arrives and again when the result is sent | `a_revoked_device_gets_nothing_more_and_changes_nothing_more` |
| A revoked device's queue is dropped | Checked in `next_frame`, for every frame | The same, and `a_revoked_client_is_told_and_does_not_come_back` in `tests/serve.rs` |
| Snapshot, replay and live delivery join without loss | They are one cursor | `snapshot_replay_and_live_delivery_join_without_loss` |
| Each session has its own cursor, and an event ID is used once (RIG-EVT-001) | The host counts the events of one session. Event IDs have a random part that is new at every start. | `rig_evt_001_two_sessions_written_in_turn_have_their_own_cursors` in `tests/session.rs` |
| A client that stops reading stays in its limit, holds nobody up and converges later (RIG-EVT-006) | See above | `rig_evt_006_a_client_that_stopped_reading_stays_in_its_limit_and_converges_later` in `tests/session.rs`, with small limits. With the limits above: `rig_evt_006_the_default_limit_of_10_000_events_is_reached_and_not_exceeded` and `rig_evt_006_the_default_limit_of_32_mib_is_reached_and_not_exceeded`. Over sockets, in `tests/serve.rs`: `a_client_that_does_not_read_holds_nobody_up`, `a_client_that_reads_again_gets_a_snapshot_and_converges` |
| Other limits in bytes and in number | See above | `history_and_log_are_limited_by_size_too`, `a_client_that_ignores_its_answers_is_not_read_from`. In `tests/serve.rs`: `strangers_who_say_nothing_do_not_keep_a_local_client_out`, `a_device_cannot_open_connections_without_limit`, `a_provider_that_is_faster_than_the_host_is_slowed_down` |
| Events of one commit are delivered as a unit | One input makes one record, whose last event has the mark. No position inside a commit is continued. The client holds events until the mark. | `a_commit_is_marked_on_its_last_event_only`, `no_position_inside_a_commit_is_continued`, `a_commit_that_is_too_long_for_clients_does_not_stop_them` |
| Secrets and rejected content stay out of the log, debug output and other clients | **Partly met.** Keys are never in an event or in debug output, and the host's debug output has no session content. `command.recorded` has a digest in place of the content. The digest is keyed, because a short command could be guessed from a plain hash, and no client gets the key. The host makes the key, keeps it in the first record and in its snapshots, and computes the digest itself. Requests with secret questions cannot be answered. | `a_device_key_survives_restart_and_revocation_and_is_never_sent`, `debug_output_has_no_session_content`, `a_rejected_command_leaves_no_content`, `the_digest_of_a_command_has_a_key_that_no_client_sees` |
| Tests can count dispatches | Every dispatch passes through `next_effect`, and the scripted provider writes down what it gets | `rig_cmd_001_…`. At the process: `tests/demo.rs` |

## Store

The log and the snapshots are in the session directory, together with `sock` and `endpoint.json`, which exist while the host runs: a socket on Unix, the pipe name and key on Windows. The host thread removes both before it releases the lock on the directory, however it ends short of a kill. So a host never removes the files of the next one. [Session store](store.md) has the format, the rules, the crash table and what is not covered.

**Partly covered:** a whole directory restored from an older copy, as described above. While no client names a newer event, nobody can notice. Access that was revoked after the copy was made then comes back, and a command can run twice.

## Local transport

A default start opens no TCP socket. Local clients use a Unix socket or a Windows named pipe. A loopback listener on 127.0.0.1, for the iPhone simulator, needs an explicit flag. There is no option for any other address.

`tests/privacy.rs` checks this for a whole run with a provider process, two views, a command and a decision (RIG-PRIV-001). The host, its views and the provider are watched from before the host opens the session until it has stopped. A connection planted in the host or in the provider makes the check fail.

| Where | What is watched | What that misses |
| --- | --- | --- |
| Every system, in every test run | The open internet sockets of both processes, listed again and again. macOS uses `lsof`, Windows `netstat`. | A connection that opens and closes between two lists |
| Linux, in a CI step of its own | Every system call of every thread, for new sockets, binds, connects and addresses that something is sent to | A socket that another program hands over |

A process has one tracer at most, so the second way fails where the whole build is traced. `standalone.toml` names the five tests that are left out there.

The provider is the scripted one. This says nothing about what a real provider connects to.

### Frames

A 4-byte big-endian length, then that many bytes of UTF-8 JSON holding one object. The same on every transport.

| Limit | Bytes |
| --- | --- |
| Either direction before authentication | 4 KiB |
| Client to host | 1 MiB |
| Host to client | 16 MiB |

A zero length, an excessive length or invalid JSON closes the connection. The host never skips ahead to look for a valid frame. A web page can reach a loopback port, and the first four bytes of any HTTP request or TLS handshake read as a length far above the limit.

### Authentication

On a Unix socket the socket's directory is accessible to its owner only and the host checks the peer's user ID. The actor is then the device `local`. On a named pipe and on loopback both sides prove that they hold the device's 32-byte key. The key never crosses the connection.

```text
client  {"kind":"auth","body":{"device_id":"phone-1","nonce":"<hex>"}}
host    {"kind":"challenge","body":{"nonce":"<hex>","proof":"<hex>"}}
client  {"kind":"proof","body":{"proof":"<hex>"}}
```

The session protocol follows, starting with the client's `hello`, which the client may send together with its proof. A refused peer gets `{"kind":"closed","body":{"reason":"unauthorized"}}` instead. Hexadecimal digits are lowercase.

A proof is `HMAC-SHA256(key, label 00 device_id 00 client_nonce host_nonce endpoint)`. The label is `zrig-host-v0` or `zrig-client-v0`. Nonces are 32 bytes. The endpoint is the port as two big-endian bytes, or the pipe name in UTF-8. The client uses the endpoint it dialled and the host the one it listens on. This stops a process that took over an old port from relaying the exchange to the host's new port. A device ID follows the session protocol's rule for IDs, because the device is the actor.

[Test vectors](../../crates/zrig-client/fixtures/handshake-v0.json) come from a separate implementation.

An unknown device gets a challenge like any other and is refused after it answers. A device that was revoked, or that lost its access with lost history, completes the exchange and is told so in answer to `hello`. That is why its key is kept.

The exchange must finish within 5 seconds. At most 16 connections may be in it at once. When one more arrives, the oldest has to go, so clients that say nothing do not keep others out.

A named pipe's name is random. The name and its key are in `endpoint.json` in the session directory, which only the owner can read. On every platform that file also names the session. The pipe refuses remote clients. Other local users can open it for reading under the default pipe access, but the host sends nothing before the first message, which they cannot write. They cannot add an instance of the pipe either, so they get none of its clients. If the name were taken before the host starts, the host would refuse to start. A client that is sent to someone else's pipe by the file of a crashed host sends only its own challenge, because it demands the host's proof first.

**Known limit on Windows, accepted for M0:** a user who opens the pipe for reading very often can push out new local clients before they have proved themselves, or keep the pipe busy, and so delay them. Clients that are already connected are not affected. This was worked out from the code. A sustained attack has not been tried. It has to be closed before the first Windows release. That needs an access list on the pipe, which the standard library and tokio only offer through unsafe calls. The crate [interprocess](https://github.com/kotauskas/interprocess) 2.4.11 looks like a candidate: a safe function reads an access list from text, a listener option applies it, and it supports tokio. It has not been reviewed or tried.

**A client on this computer also shows that it can write to a folder of the host's (RIG-AUTH-003).** A command that a provider runs has the same user as the person, and its sandbox lets it read every file. So neither the user nor a key in a file tells the two apart. What the sandbox takes away is writing outside the project, for whatever the command does itself.

```text
client  {"kind":"ask","body":{}}
host    {"kind":"show","body":{"nonce":"<hex>"}}
client  makes an empty file, named SHA-256("zrig-shown-v0" 00 nonce endpoint) in hexadecimal
client  {"kind":"shown","body":{}}
```

- This comes first on a Unix socket, where the endpoint is the path of the session directory without links, and right after the proof on a named pipe. The loopback listener doesn't have it.
- The host looks for a plain file with that name, removes it, and only then hears the session protocol. The nonce is for one connection, and the limit of 5 seconds includes this step. Until then the host says nothing about the session.
- The folder is private, and `endpoint.json` names it as `shown`. On Linux it is in the user's runtime folder (`XDG_RUNTIME_DIR`), if that is private and not in a folder for temporary files. Otherwise, and on every other system, it is `shown` in the session directory. The host makes it anew at its start and removes it at its end.
- If the project holds that folder or the session directory, no provider starts, and the run says why. Otherwise a command could put itself between a client and the host, or change the session's files. The home folder usually holds them. `zrig` makes no session in a folder that holds the session directories, and none among its own files. If a project holds only the folder that clients show themselves in, a session is made, and the run says why nothing started.
- A host can also refuse at the first step. The view then hears the reason, like any other.
- So a client lets in only itself: the name says which socket it talks to. For that it resolves the links in the path once and uses only the result. If that path is too long for a socket, `zrig` says so before it starts a host, and what to do: another `XDG_STATE_HOME` for a new session, and a shorter path for zrig's folder for one that is there already.
- A `zrig` in a container needs that folder too, not only the session directory, and both at the same path as outside. If one of them doesn't fit, the view says that it was refused.
- An earlier zrig, on either side, is recognised, and the view says that the versions differ.

Tests: `whoever_cannot_write_beside_the_host_is_refused`, `a_client_answers_only_for_the_socket_that_it_talks_to`, `an_earlier_zrig_is_told_that_it_is_one` and `a_refusal_at_the_first_step_reaches_the_view` in `tests/listen.rs`. In `tests/projects.rs` of `zrig-cli`: `no_provider_starts_in_a_project_that_holds_the_files_of_zrig`, `no_session_is_made_where_zrig_keeps_its_files` and `clients_show_themselves_in_the_runtime_folder_if_it_is_private`.

**Known limits:**
- A command that runs outside any sandbox can do all that the user can, and nothing here protects against it.
- With network access, a command in a sandbox may reach other programs of the user that run things for it. What they run is outside of the sandbox. So this step alone is not enough: while commands have network access, zrig must count the sandbox as unknown.
- The same goes for a sandbox that the user's own settings, or the provider, let write where zrig has its files. That includes a session directory in a folder for temporary files.
- A key in a file, such as the phone's, can be read by every command of a provider. `zrig --phone` says so.
- Whoever can connect to the socket can keep new views out by connecting again and again. They get in nowhere themselves, views that are in already stay, and `zrig stop` still works, because it doesn't use the socket.

### Closing

The reasons belong to the session protocol. A client believes a reason only after the host has proved itself. Before that, any close is an ordinary connection failure, so another process on the port cannot make a phone give up.

### The client's side

`zrig-client` keeps a connection: it authenticates, says `hello`, delivers every frame in order and connects again after a loss, with pauses from 0.1 to 2 seconds. It stops for good after every reason but `protocol_error`, `too_slow` and `host_stopping`, also after one that it doesn't know. It never attaches or sends a command again by itself, because that depends on the replica, which the view holds. When a frame can't be read, it tells the view before it reports the loss. The view then attaches without a position, or it would get the same frame again. A frame is never carried over to the next connection.

A local client reads the session ID from `endpoint.json` before it connects, and does not connect if a host of another session runs in that directory later.

### Liveness

Either side may send a `ping` and the other answers with a `pong`. After `welcome` the host sends one every 15 seconds, also to a client that is busy reading. Either side drops the connection after 45 seconds without receiving anything. `zrig-client` answers pings itself, does not deliver them to the view, and sends none.

## Trying a client

`cargo run -p zrig-host --example demo -- <directory> [milliseconds]` runs the real host with a scripted provider in a process of its own. It listens in that directory and on 127.0.0.1, and prints one line of JSON with `port`, `device_id`, `key` and `session`. Started again in the same directory, it goes on with the same session and the same key. Ctrl-C stops it. The provider runs nothing. Every message gets a command that needs no approval and one that does. Another program can do the same with `demo::serve` or `demo::serve_until`, behind the feature `demo`.

There is also a host with stand-in session logic and without a provider's process:

`cargo run -p zrig-host --example stand_in -- <new directory> [milliseconds]` runs a host with the real log, sockets and authentication, and with stand-in session logic. It listens in that directory and on 127.0.0.1, and prints one line of JSON with `port`, `device_id`, `key` and `session`. The key is new for every run.

A script stands in for the provider and nothing is executed. Every message starts a turn with a tool, some output and an approval. The turn ends once the approval is answered. The script waits before each step, 300 milliseconds unless another number is given, so a client can be away while something happens. The logic refuses `interrupt`.

## Open questions

- Where a diverged client is reported. The client is told, but nothing tells the user on the host's side yet.
