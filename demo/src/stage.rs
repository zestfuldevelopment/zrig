//! A running host with the scripted provider, two clients, and the first
//! demonstration on them. The host, the session logic, the bridge and the
//! transports are the real ones; only the provider follows a script.

mod conflict;
mod ending;
mod hand;
mod interrupt;
mod lost;
mod revoke;
mod talk;

use crate::redeliver::Log;
use crate::script;
use crate::view::{Left, View};
use serde_json::Value;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zrig_bridge::Bridge;
use zrig_client::auth::Key;
use zrig_client::connect::Target;
use zrig_core::proto::{
    ActorId, CommandBody, CommandKind, Decide, Item, ItemOutcome, Operation, Request,
    RequestStatus, RunStatus, SessionId, State, Submit, TurnOutcome,
};
use zrig_core::{Session, Sync};
use zrig_host::demo::{Scripted, play};
use zrig_host::host::{Host, Ids, Input, Limits};
use zrig_host::process::{Hosted, Setup};
use zrig_host::run;
use zrig_provider::{ApprovalPosture, OpenSession};
use zrig_provider_fake::OnInterrupt;
use zrig_store::FsDisk;

/// The argument that makes this program the scripted provider.
pub const PROVIDER: &str = "play-the-provider";
/// The same for a session that a person uses, which plays the demo host's turn
/// for every message, as `zrig` does.
pub const PLAIN_PROVIDER: &str = "play-the-plain-provider";
/// One that plays the demo host's turn and never acknowledges an interrupt, or
/// does so after the milliseconds that follow.
const DEAF_PROVIDER: &str = "play-a-deaf-provider";
const SLOW_PROVIDER: &str = "play-a-provider-that-stops-after-";
/// Those whose turn asks at once, for a request that something then happens to.
const WAITING_PROVIDER: &str = "play-a-waiting-provider";
const ENDING_PROVIDER: &str = "play-a-provider-that-ends-its-turn";
const UNHEEDING_PROVIDER: &str = "play-an-unheeding-provider";
/// One whose turn only talks, and runs a command meanwhile.
const TALKING_PROVIDER: &str = "play-a-provider-that-only-talks";
/// One whose turns ask for an approval and put a question in turn.
const LINKED_PROVIDER: &str = "play-the-linked-provider";

/// Whether an argument of this program makes it a scripted provider.
pub fn is_provider(word: &str) -> bool {
    word == PROVIDER
        || word == PLAIN_PROVIDER
        || word == DEAF_PROVIDER
        || word == WAITING_PROVIDER
        || word == ENDING_PROVIDER
        || word == UNHEEDING_PROVIDER
        || word == TALKING_PROVIDER
        || word == LINKED_PROVIDER
        || word.starts_with(SLOW_PROVIDER)
}
/// The device that stands for the phone.
const PHONE: &str = "phone";
/// How long the provider's record may take to say what it should.
const PATIENCE: Duration = Duration::from_secs(30);
/// The actor of a client on the host's own machine.
const TERMINAL: &str = zrig_host::listen::LOCAL_DEVICE;

/// Plays the script on standard input and output, and returns the exit code.
pub fn play_the_provider(word: &str, record: PathBuf, pace_ms: u64) -> Result<i32, String> {
    let pace = Duration::from_millis(pace_ms);
    let asks = [WAITING_PROVIDER, ENDING_PROVIDER, UNHEEDING_PROVIDER].contains(&word);
    if asks {
        // It exits when the demo says so, whatever it is doing.
        let exit = ending::exit_file(&record);
        std::thread::spawn(move || {
            while !exit.exists() {
                std::thread::sleep(Duration::from_millis(10));
            }
            std::process::exit(3);
        });
    }
    let plan = if word == PROVIDER {
        script::plan(pace)
    } else if word == LINKED_PROVIDER {
        script::linked(pace)
    } else if word == TALKING_PROVIDER {
        script::talking(pace)
    } else if asks {
        let mut plan = script::asking(pace, word == ENDING_PROVIDER);
        if word == UNHEEDING_PROVIDER {
            plan.on_interrupt = OnInterrupt::Ignore;
        }
        plan
    } else {
        let mut plan = zrig_host::demo::plan(pace);
        if word == DEAF_PROVIDER {
            plan.on_interrupt = OnInterrupt::Ignore;
        } else if let Some(after) = word.strip_prefix(SLOW_PROVIDER) {
            let after: u64 = after.parse().map_err(|_| "not a number of milliseconds")?;
            plan.on_interrupt = OnInterrupt::Ack {
                after: after * 1000,
                late: 0,
            };
        }
        plan
    };
    play(plan, Some(record)).map_err(|error| error.to_string())
}

/// How the host starts the scripted provider.
struct Launch {
    /// This program, which the host starts again as its provider.
    program: PathBuf,
    provider: String,
    pace: Duration,
    late: Duration,
    limits: run::Limits,
}

pub struct Stage {
    launch: Launch,
    runtime: tokio::runtime::Runtime,
    hosted: Option<Hosted>,
    terminal: View,
    terminal_target: Target,
    phone: Option<View>,
    phone_target: Target,
    sent: Sent,
    session: SessionId,
    /// The provider's own count of what reached it.
    record: PathBuf,
    /// The session and the provider's record go when the stage does.
    root: tempfile::TempDir,
}

/// What the provider has to have counted so far.
#[derive(Default)]
struct Sent {
    messages: usize,
    answers: usize,
    interrupts: usize,
    /// Answers that allowed `make install`.
    runs: usize,
    /// Starts of the host after the first, each with a provider of its own.
    restarts: usize,
}

impl Stage {
    /// Starts the host and its provider, and two clients. `program` is this
    /// program, which the host starts again as the provider.
    pub fn open(program: &Path, pace: Duration) -> Result<Self, String> {
        Self::open_late(program, pace, Duration::ZERO)
    }

    /// The same, with a provider that takes `late` before it does anything.
    pub fn open_late(program: &Path, pace: Duration, late: Duration) -> Result<Self, String> {
        Self::open_with(program, PROVIDER, pace, late, run::Limits::default())
    }

    /// The stage of a session that a person uses.
    pub fn open_by_hand(program: &Path, pace: Duration) -> Result<Self, String> {
        let limits = run::Limits::default();
        Self::open_with(program, PLAIN_PROVIDER, pace, Duration::ZERO, limits)
    }

    /// The stage of M0's linked run.
    pub fn open_linked(program: &Path, pace: Duration) -> Result<Self, String> {
        let limits = run::Limits::default();
        Self::open_with(program, LINKED_PROVIDER, pace, Duration::ZERO, limits)
    }

    /// The stage of a session whose provider acknowledges an interrupt late or
    /// never, on a host that waits `news` to hear of what it sent.
    fn open_interrupted(
        program: &Path,
        pace: Duration,
        acknowledges: Option<Duration>,
        news: Duration,
    ) -> Result<Self, String> {
        let provider = match acknowledges {
            Some(after) => format!("{SLOW_PROVIDER}{}", after.as_millis()),
            None => DEAF_PROVIDER.into(),
        };
        let limits = run::Limits {
            news: u64::try_from(news.as_millis()).map_err(|error| error.to_string())?,
            ..run::Limits::default()
        };
        Self::open_with(program, &provider, pace, Duration::ZERO, limits)
    }

    /// The stage of a session whose turn asks for one approval at once.
    fn open_ending(
        program: &Path,
        pace: Duration,
        provider: ending::Provider,
    ) -> Result<Self, String> {
        let provider = match provider {
            ending::Provider::Waits => WAITING_PROVIDER,
            ending::Provider::EndsTurn => ENDING_PROVIDER,
            ending::Provider::Deaf => UNHEEDING_PROVIDER,
        };
        let limits = run::Limits::default();
        Self::open_with(program, provider, pace, Duration::ZERO, limits)
    }

    /// The stage of a session whose turn only talks.
    fn open_talking(program: &Path, pace: Duration) -> Result<Self, String> {
        let limits = run::Limits::default();
        Self::open_with(program, TALKING_PROVIDER, pace, Duration::ZERO, limits)
    }

    fn open_with(
        program: &Path,
        provider: &str,
        pace: Duration,
        late: Duration,
        limits: run::Limits,
    ) -> Result<Self, String> {
        let said = |error: &dyn std::fmt::Display| error.to_string();
        let root = tempfile::tempdir().map_err(|e| said(&e))?;
        let directory = root.path().join("s");
        let record = root.path().join("provider.txt");
        let (mut host, now) = open_host(&directory)?;
        let phone = actor(PHONE)?;
        let key = Key(zrig_host::listen::random().map_err(|e| said(&e))?);
        let admit = Input::Admit {
            actor: phone.clone(),
            label: "Phone".into(),
            can: vec![
                CommandKind::Submit,
                CommandKind::Decide,
                CommandKind::Interrupt,
            ],
            key: Some(key),
        };
        host.input(now, admit)
            .map_err(|error| format!("the phone is not admitted: {error:?}"))?;
        host.commit()
            .map_err(|error| format!("the host does not commit: {error:?}"))?;
        let session = host.session().clone();
        let launch = Launch {
            program: program.to_owned(),
            provider: provider.into(),
            pace,
            late,
            limits,
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| said(&e))?;
        let hosted = serve(&runtime, host, root.path(), &record, &launch)?;
        let port = hosted.server().port().ok_or("no loopback listener")?;
        let phone_target = Target::Loopback {
            port,
            device: phone.clone(),
            key,
        };
        let local = Target::local(&directory).map_err(|e| said(&e))?;
        let terminal = View::attach(local.clone(), actor(TERMINAL)?, session.clone())?;
        let phone = View::attach(phone_target.clone(), phone, session.clone())?;
        Ok(Self {
            launch,
            runtime,
            hosted: Some(hosted),
            terminal,
            terminal_target: local,
            phone: Some(phone),
            phone_target,
            session,
            sent: Sent::default(),
            record,
            root,
        })
    }

    /// Both clients see a provider that is ready, and it was started once.
    pub fn attach(&mut self) -> Result<String, String> {
        let phone = self.phone.as_mut().ok_or("no phone")?;
        for view in [&mut self.terminal, phone] {
            view.until("a provider that is ready", |replica| {
                let run = replica.state().run.as_ref();
                *replica.sync() == Sync::Live
                    && run.is_some_and(|run| run.status == RunStatus::Ready)
            })?;
        }
        let sessions = |view: &View| {
            let mut ids: Vec<Value> = view
                .had
                .events
                .iter()
                .map(|e| e["session"].clone())
                .collect();
            ids.dedup();
            ids
        };
        let (desk, mobile) = (
            sessions(&self.terminal),
            sessions(self.phone.as_ref().ok_or("no phone")?),
        );
        if desk.len() != 1 || desk != mobile {
            return Err(format!("sessions seen: {desk:?} and {mobile:?}"));
        }
        self.expect_record("started", 1)?;
        Ok("both are live on one session; the scripted provider counts one start".into())
    }

    /// The phone leaves while a command runs, and comes back.
    pub fn leave_and_return(&mut self) -> Result<String, String> {
        self.ask_for_work()?;
        let mut phone = self.phone.take().ok_or("no phone")?;
        phone.until("a running command", |replica| running(replica.state()))?;
        let had = phone.leave();
        let left_at = had.replica.cursor().map_or(0, |cursor| cursor.sequence);
        let before = had.events.len();
        // The command ends and the next one is asked for while it is away.
        self.terminal
            .until("a request", |replica| pending(replica.state()).is_some())?;
        let (phone, missed) = self.come_back(had, left_at)?;
        self.phone = Some(phone);
        Ok(format!(
            "it left at event {left_at} with `make test` running, and on return got the {missed} \
             of {} events that it had not had, from {} on, each once and in order, with no snapshot",
            before + missed,
            left_at + 1
        ))
    }

    /// The client that sent the message leaves during the tool call, and the
    /// other one completes it.
    pub fn sender_leaves(&mut self) -> Result<String, String> {
        let mut phone = self.phone.take().ok_or("no phone")?;
        phone.until("a session that takes a message", |replica| {
            *replica.sync() == Sync::Live
        })?;
        phone.send(message())?;
        self.sent.messages += 1;
        phone.until("a running command", |replica| running(replica.state()))?;
        let had = phone.leave();
        let left_at = had.replica.cursor().map_or(0, |cursor| cursor.sequence);
        self.terminal
            .until("a request", |replica| pending(replica.state()).is_some())?;
        let request = pending(self.terminal.state()).ok_or("no request")?;
        let allow = decide(request, conflict::allowed(request, true)?);
        self.terminal.send(allow)?;
        self.sent.answers += 1;
        self.sent.runs += 1;
        self.terminal
            .until("the end of the turn", |replica| done(replica.state()))?;
        let (phone, missed) = self.come_back(had, left_at)?;
        if phone.state() != self.terminal.state() {
            return Err("the two hold different state".into());
        }
        self.installed(self.terminal.state(), TERMINAL)?;
        self.phone = Some(phone);
        self.counted()?;
        Ok(format!(
            "the phone sent the message and left at event {left_at} with `make test` running; the \
             terminal approved and the turn completed; the phone returned to the same state and got \
             the {missed} events from {} on, each once and in order, with no snapshot",
            left_at + 1
        ))
    }

    /// Reconnects the phone, which must get what it missed, and every event
    /// once. Returns it, and how many events it missed.
    fn come_back(&mut self, had: Left, left_at: u64) -> Result<(View, usize), String> {
        let head = self.terminal.cursor();
        if head <= left_at {
            return Err("nothing happened while the phone was away".into());
        }
        let before = had.events.len();
        let mut phone = View::resume(self.phone_target.clone(), actor(PHONE)?, had)?;
        phone.until("what it missed", |replica| {
            *replica.sync() == Sync::Live
                && replica
                    .cursor()
                    .is_some_and(|cursor| cursor.sequence >= head)
        })?;
        let sequences: Vec<u64> = phone
            .had
            .events
            .iter()
            .filter_map(|event| event["cursor"]["sequence"].as_u64())
            .collect();
        let each_once: Vec<u64> = (1..=sequences.len() as u64).collect();
        if sequences != each_once || phone.had.snapshots != 0 {
            return Err(format!(
                "over both connections it got events {sequences:?} and {} snapshots",
                phone.had.snapshots
            ));
        }
        let missed = phone.had.events.len() - before;
        Ok((phone, missed))
    }

    /// The phone approves a request, and the terminal sees what came of it.
    pub fn answer(&mut self) -> Result<String, String> {
        if pending(self.terminal.state()).is_none() {
            self.ask_for_work()?;
        }
        let phone = self.phone.as_mut().ok_or("no phone")?;
        phone.until("an open request", |replica| {
            *replica.sync() == Sync::Live && pending(replica.state()).is_some()
        })?;
        let request = pending(phone.state()).ok_or("no request")?;
        let allow = decide(request, conflict::allowed(request, true)?);
        phone.send(allow)?;
        self.sent.answers += 1;
        self.sent.runs += 1;
        let head = self.finished()?;
        self.installed(self.terminal.state(), PHONE)?;
        self.counted()?;
        let number = |count, what: &str| match count {
            1 => format!("one {what}"),
            _ => format!("{count} {what}s"),
        };
        Ok(format!(
            "`make install` completed once; both hold the same state at event {head}; the scripted \
             provider counts one start, {} and {}",
            number(self.sent.messages, "message"),
            number(self.sent.answers, "answer")
        ))
    }

    /// The terminal sends a message, which starts a turn.
    fn ask_for_work(&mut self) -> Result<(), String> {
        self.terminal
            .until("a session that takes a message", |replica| {
                *replica.sync() == Sync::Live
            })?;
        self.terminal.send(message())?;
        self.sent.messages += 1;
        Ok(())
    }

    /// Waits until both see the turn completed, and compares what they hold.
    /// Returns the event that both are at.
    fn finished(&mut self) -> Result<u64, String> {
        let phone = self.phone.as_mut().ok_or("no phone")?;
        for view in [&mut self.terminal, phone] {
            view.until("the end of the turn", |replica| done(replica.state()))?;
        }
        let head = self.terminal.cursor().max(phone.cursor());
        for view in [&mut self.terminal, phone] {
            view.until("the same place", |replica| {
                replica
                    .cursor()
                    .is_some_and(|cursor| cursor.sequence >= head)
            })?;
        }
        for view in [&mut self.terminal, phone] {
            let replica = &mut view.had.replica;
            if replica.unsettled().next().is_some() || !replica.settled().is_empty() {
                return Err("a replica still holds a command".into());
            }
        }
        if self.terminal.state() != phone.state() {
            return Err("the two hold different state".into());
        }
        Ok(head)
    }

    /// The last request was decided by `by`, and its command completed.
    fn installed(&self, state: &State, by: &str) -> Result<(), String> {
        let decided = state.requests.last().and_then(|r| r.decision.as_ref());
        if decided.map(|decision| decision.by.as_str()) != Some(by) {
            return Err(format!("decided by {decided:?}"));
        }
        let outcome = command(state, "make install").and_then(|item| item.outcome.clone());
        if outcome != Some(ItemOutcome::Completed) {
            return Err(format!("`make install` ended as {outcome:?}"));
        }
        Ok(())
    }

    /// The matrix row's own log, then the log the phone was sent.
    pub fn redeliver(&mut self) -> Result<String, String> {
        let row = include_str!("../../fixtures/protocol/v0/reorder-and-duplicate.json");
        let row: Value = serde_json::from_str(row).map_err(|error| error.to_string())?;
        let events = row["events"].as_array().ok_or("no events")?.clone();
        let row = Log::new(events, "act_phone")?.redeliver()?;
        if row.row != Some([1, 1, 1, 3]) {
            return Err(format!("the row's own log gave {:?}", row.row));
        }
        let phone = self.phone.as_ref().ok_or("no phone")?;
        let recorded = Log::new(phone.had.events.clone(), PHONE)?.redeliver()?;
        let also = if recorded.row == Some([1, 1, 1, 3]) {
            " and on what the phone was sent"
        } else {
            ""
        };
        Ok(format!(
            "events 1, 3, 3, 2 gave cursors 1, 1, 1, 3 on the row's fixture{also}; the {} events \
             the phone was sent gave the same state in {} shuffled orders",
            recorded.events, recorded.shuffles
        ))
    }

    /// Stops the provider and the host, and counts the provider's record once
    /// more, when nothing can be added to it.
    pub fn close(&mut self) -> Result<(), String> {
        if self.stop()? {
            self.count(Duration::ZERO)?;
        }
        Ok(())
    }

    /// Stops the host, and says whether there was one to stop.
    fn stop(&mut self) -> Result<bool, String> {
        self.phone = None;
        self.halt()
    }

    /// Stops the host, and leaves the clients what they have.
    fn halt(&mut self) -> Result<bool, String> {
        let Some(hosted) = self.hosted.take() else {
            return Ok(false);
        };
        let stop = async { tokio::time::timeout(Duration::from_secs(20), hosted.stop()).await };
        match self.runtime.block_on(stop) {
            Ok(Ok(())) => Ok(true),
            Ok(Err(error)) => Err(format!("the host failed: {error:?}")),
            Err(_) => Err("the host did not stop".into()),
        }
    }

    /// Stops the host and its provider, and starts them again on the same
    /// session. Both clients are disconnected afterwards.
    fn restart(&mut self) -> Result<(), String> {
        self.terminal.disconnect();
        self.phone.as_mut().ok_or("no phone")?.disconnect();
        if !self.halt()? {
            return Err("there was no host to stop".into());
        }
        let directory = self.root.path().join("s");
        let (host, _) = open_host(&directory)?;
        let root = self.root.path();
        let hosted = serve(&self.runtime, host, root, &self.record, &self.launch)?;
        let new = hosted.server().port().ok_or("no loopback listener")?;
        let Target::Loopback { port, .. } = &mut self.phone_target else {
            return Err("the phone does not use the loopback".into());
        };
        *port = new;
        self.hosted = Some(hosted);
        self.sent.restarts += 1;
        Ok(())
    }

    /// Waits for the provider to have counted what was sent, and no more.
    fn counted(&self) -> Result<(), String> {
        self.count(PATIENCE)
    }

    fn count(&self, within: Duration) -> Result<(), String> {
        let received = self.sent.messages + self.sent.answers + self.sent.interrupts;
        for (what, count) in [
            ("started", 1 + self.sent.restarts),
            ("received ", received),
            ("ran make install", self.sent.runs),
        ] {
            expect_record(&self.record, what, count, within)?;
        }
        Ok(())
    }

    fn expect_record(&self, what: &str, count: usize) -> Result<(), String> {
        expect_record(&self.record, what, count, PATIENCE)
    }
}

/// The host of the session in `directory`, and the time it was opened at.
fn open_host(directory: &Path) -> Result<(Host<Session, FsDisk>, u64), String> {
    let said = |error: &dyn std::fmt::Display| error.to_string();
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    let now = since.map_err(|e| said(&e))?.as_millis();
    let now = u64::try_from(now).map_err(|e| said(&e))?;
    let ids = Ids::new(|| {
        let random = zrig_host::listen::random().expect("the system has random numbers");
        random.0[..16].try_into().expect("16 bytes")
    });
    let disk = FsDisk::open(directory).map_err(|e| said(&e))?;
    let host = Host::open(disk, ids, Limits::default(), now)
        .map_err(|error| format!("the host does not open: {error:?}"))?;
    Ok((host, now))
}

/// Serves the session in `root`, with the scripted provider.
fn serve(
    runtime: &tokio::runtime::Runtime,
    host: Host<Session, FsDisk>,
    root: &Path,
    record: &Path,
    launch: &Launch,
) -> Result<Hosted, String> {
    let setup = Setup {
        provider: Scripted {
            program: launch.program.clone(),
            args: vec![
                launch.provider.clone().into(),
                record.to_owned().into(),
                launch.pace.as_millis().to_string().into(),
                launch.late.as_millis().to_string().into(),
            ],
            env: vec![],
            confirms: true,
        },
        bridge: Bridge::new,
        open: OpenSession {
            cwd: root.to_owned(),
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        },
        label: "Scripted provider".into(),
        directory: None,
        limits: launch.limits,
    };
    runtime
        .block_on(Hosted::start(host, &root.join("s"), true, setup))
        .map_err(|error| error.to_string())
}

/// The provider's record must hold `count` lines that start with `what`. It is
/// written by another process, which the host does not wait for, so this waits
/// for as many, and then takes no other number.
fn expect_record(record: &Path, what: &str, count: usize, within: Duration) -> Result<(), String> {
    let deadline = Instant::now() + within;
    loop {
        let text = match std::fs::read_to_string(record) {
            Ok(text) => text,
            // The provider has not written its first line.
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.to_string()),
        };
        let found = text.lines().filter(|line| line.starts_with(what)).count();
        if found == count {
            return Ok(());
        }
        if found > count || Instant::now() >= deadline {
            return Err(format!(
                "the provider counts {found} lines of `{what}`, not {count}: {text:?}"
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn actor(name: &str) -> Result<ActorId, String> {
    ActorId::new(name).map_err(|error| format!("{error:?}"))
}

/// The last item that runs `wanted`.
fn command<'a>(state: &'a State, wanted: &str) -> Option<&'a Item> {
    state.items.iter().rev().find(|item| {
        matches!(&item.operation, Some(Operation::Command { command, .. }) if command == wanted)
    })
}

fn message() -> CommandBody {
    CommandBody::Submit(Submit {
        text: "Please install it.".into(),
    })
}

fn running(state: &State) -> bool {
    command(state, "make test").is_some_and(|item| item.outcome.is_none())
}

/// Whether the turn that asked last has completed.
fn done(state: &State) -> bool {
    let turn = state.turns.last();
    turn.is_some_and(|turn| turn.outcome == Some(TurnOutcome::Completed))
}

/// The request that waits for an answer.
fn pending(state: &State) -> Option<&Request> {
    let mut requests = state.requests.iter();
    requests.find(|request| request.status == RequestStatus::Pending)
}

fn decide(request: &Request, answer: zrig_core::proto::Answer) -> CommandBody {
    CommandBody::Decide(Decide {
        request: request.id.clone(),
        revision: request.revision,
        digest: request.digest.clone(),
        answer,
    })
}

#[cfg(test)]
mod tests {
    use super::expect_record;
    use std::time::Duration;

    #[test]
    fn rig_ses_001_no_other_count_of_the_provider_is_taken() {
        let directory = tempfile::tempdir().expect("a directory");
        let record = directory.path().join("provider.txt");
        let wait = Duration::from_millis(50);
        let one = || expect_record(&record, "started", 1, wait);
        assert!(one().is_err(), "no record");
        std::fs::write(&record, "received a\n").expect("written");
        assert!(one().is_err(), "no start");
        std::fs::write(&record, "started\n").expect("written");
        assert_eq!(one(), Ok(()));
        std::fs::write(&record, "started\nstarted\n").expect("written");
        assert!(one().is_err(), "two starts");
    }
}
