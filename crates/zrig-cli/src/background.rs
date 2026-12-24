//! The hosts that `zrig` starts by itself, so that a person needs no directory
//! and no second terminal: one for each session, and one for the demo.

use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, OnceLock};
use std::thread::sleep;
use std::time::{Duration, Instant};

use tokio::sync::oneshot;
use zrig_core::Session;
use zrig_core::proto::{RunEnd, State};
use zrig_host::demo;
#[cfg(unix)]
use zrig_host::left::{Guard, stand_guard};
use zrig_host::process::{Over, Runs};
use zrig_host::program::Exactly;
use zrig_host::service::{self, Error};
use zrig_host::{demo, host};
use zrig_store::FsDisk;

use crate::hold::{self, Again, Hold, Taken};
use crate::providers;
use crate::sessions::{About, Place, Sessions, has_changed, has_room, private_directory};

/// The arguments that make `zrig` the host itself.
pub const SERVE_DEMO: &str = "--serve-scripted";
pub const SERVE: &str = "--serve";
/// After [`SERVE`] and the directory: a phone may connect.
const WITH_PHONE: &str = "--phone";

/// How long the scripted provider waits before each step: long enough for a
/// person to put a phone away in the middle of a turn.
const PACE: Duration = Duration::from_millis(3000);
/// How long a host may take to appear.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long it may take to go. Its provider gets time to end, and so does what that has
/// started.
const GOING: Duration = Duration::from_secs(20);
/// From then on, whoever waits for it to go is told so.
const SLOW: Duration = Duration::from_secs(3);
const LOOK: Duration = Duration::from_millis(50);
/// How long a running host may take to see that it is asked for another run.
const NOTICE: Duration = Duration::from_secs(2);
const STOPPED: &str = "the host was asked to stop while it started, so none was started again";
/// What somebody has agreed to are the rules of the zrig that asked them.
const REPLACED: &str = "zrig itself has been replaced since this command began, by an update for \
                        example, so nothing was started. Try again";
/// For a session that is about to change or to be left behind.
pub const STOPPED_SINCE: &str = "somebody has stopped this session in the meantime, so nothing \
                                 was started or changed. Try again";
/// How a host ends if another one has the directory.
const IN_USE: u8 = 3;

/// Where everything of `zrig` is kept, for this user only.
fn state() -> io::Result<PathBuf> {
    let set = |name: &str| {
        env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    #[cfg(windows)]
    let state = set("LOCALAPPDATA");
    #[cfg(not(windows))]
    let state = set("XDG_STATE_HOME").or_else(|| set("HOME").map(|h| h.join(".local/state")));
    let state = state.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no home directory to keep a session in",
        )
    })?;
    Ok(state.join("zrig"))
}

/// The same as a real path, for the host of the session in `directory`. Fails if that is
/// not where this process keeps its sessions: then it doesn't know what is private.
pub fn state_of(directory: &Path) -> io::Result<PathBuf> {
    let own = state()?.canonicalize()?;
    let sessions = directory.canonicalize()?.parent().map(Path::to_owned);
    if sessions == own.join("sessions").canonicalize().ok() {
        return Ok(own);
    }
    Err(io::Error::other(format!(
        "{} is not where this zrig keeps its sessions",
        directory.display()
    )))
}

pub fn demo_directory() -> io::Result<PathBuf> {
    Ok(state()?.join("scripted"))
}

pub fn sessions() -> io::Result<Sessions> {
    Ok(Sessions::new(state()?.join("sessions")))
}

/// It is there from before a provider starts until somebody can tell that nothing of it
/// is left. So it stays behind however the host and its guard end. On Windows, the job of
/// a host that ends takes everything along (RIG-LIFE-001).
fn unconfirmed(directory: &Path) -> PathBuf {
    directory.with_added_extension("unconfirmed")
}

/// Call this before a provider starts.
fn may_leave_something(directory: &Path) {
    let note = unconfirmed(directory);
    // One that is there is about an earlier run. No later run can tell about that one, so
    // from then on the note stays.
    let words = if note.exists() { "earlier\n" } else { "" };
    if cfg!(unix)
        && let Err(error) = fs::write(note, words)
    {
        eprintln!("zrig could forget that something may still be running: {error}");
    }
}

/// Call this once nothing of a run is left. On macOS, nobody can tell that.
fn nothing_is_left(directory: &Path) {
    let is_of_that_run = fs::read(unconfirmed(directory)).is_ok_and(|note| note.is_empty());
    if is_of_that_run && !cfg!(target_os = "macos") {
        let _ = fs::remove_file(unconfirmed(directory));
    }
}

/// Whether something that an earlier host's provider had started may still be running.
pub fn may_be_left(directory: &Path) -> bool {
    unconfirmed(directory).exists()
}

fn log_file(directory: &Path) -> PathBuf {
    directory.with_added_extension("log")
}

/// What a phone needs to reach the running host. It holds the phone's key, so
/// it lies in the session directory, which only this user can open.
fn phone_file(directory: &Path) -> PathBuf {
    directory.join("phone.json")
}

/// Whether a host has `directory`.
pub fn running(directory: &Path) -> io::Result<bool> {
    Ok(hold::current(directory)?.is_some())
}

/// What the session in `directory` has stored, if anything. It has no host, and nothing is
/// changed.
pub fn look(directory: &Path) -> Result<Option<State>, Box<dyn std::error::Error>> {
    // Without a lock no host has ever been here, and opening makes one.
    if !directory.join("lock").exists() {
        return Ok(None);
    }
    Ok(host::look::<Session, _>(&mut FsDisk::open(directory)?)?)
}

/// The run of a host that goes on without a provider.
#[derive(Clone, Debug)]
pub struct Ended {
    /// The host's ID.
    host: String,
    over: hold::Over,
    /// This zrig cannot tell by which rules that host would start the provider again.
    pub is_of_another_zrig: bool,
}

impl Ended {
    pub fn how(&self) -> &str {
        &self.over.how
    }

    pub fn said(&self) -> Option<&str> {
        self.over.said.as_deref()
    }

    /// Something that the provider had started may still be running.
    pub fn left(&self) -> bool {
        self.over.left
    }

    /// What the host has found as the provider's program. It may look in other folders
    /// than this process.
    pub fn program(&self) -> Option<&Path> {
        self.over.program.as_deref().map(Path::new)
    }
}

/// What the host that was stopped last has said that it left.
pub fn left_behind(directory: &Path) -> io::Result<Option<String>> {
    let over = hold::last(directory)?.and_then(|(host, _)| host.over);
    Ok(over.and_then(|over| over.left_words))
}

/// `None` also if no host goes on in `directory`.
pub fn ended(directory: &Path) -> io::Result<Option<Ended>> {
    let host = hold::current(directory)?.filter(|host| !host.stop);
    Ok(host.and_then(|host| {
        let is_of_another_zrig = !hold::is_this_zrig(&host.zrig);
        let (host, over) = (host.id, host.over?);
        Some(Ended {
            host,
            over,
            is_of_another_zrig,
        })
    }))
}

/// Whether a host goes on in `directory` that goes by the rules of another zrig, such as one
/// from before an update.
pub fn is_of_another_zrig(directory: &Path) -> io::Result<bool> {
    let host = hold::current(directory)?.filter(|host| !host.stop);
    Ok(host.is_some_and(|host| !hold::is_this_zrig(&host.zrig)))
}

/// What somebody is asked to agree to: everything that decides what starts, and where. It is
/// one start (RIG-AUTH-003).
#[derive(Clone, Debug)]
pub struct Offer {
    pub about: About,
    /// A phone may connect.
    pub phone: bool,
    /// How often somebody had said stop when this was agreed to, or when a host ran and
    /// nobody was asked. Any stop after that means this start too.
    pub since: u64,
    /// The provider's program as it was before the question, so that a change after that
    /// counts. The host compares it right before the start.
    pub program: Exactly,
    /// For another run in a host that goes on: the one that they were told of. If another
    /// one has followed it, nothing starts.
    pub after: Option<Ended>,
}

/// Somebody has agreed to this offer. Only whoever has asked them, or has got `--yes`,
/// makes one. The host starts nothing else on it.
#[derive(Debug)]
pub struct Yes(pub Offer);

/// Whether a host has `directory` that nobody has asked to stop.
pub fn goes_on(directory: &Path) -> io::Result<bool> {
    Ok(hold::current(directory)?.is_some_and(|host| !host.stop))
}

/// What to say when a view of the session in `directory` has ended.
///
/// One that is asked to stop does not go on, even if it has not ended yet.
pub fn left(directory: &Path, goes_on: &str, has_ended: &str) -> String {
    match self::goes_on(directory) {
        Ok(true) => goes_on.into(),
        Ok(false) => has_ended.into(),
        Err(error) => format!("zrig: cannot tell whether the session goes on: {error}"),
    }
}

/// Where a phone finds the host of `directory`, or why it does not.
pub fn phone(directory: &Path) -> io::Result<Result<PathBuf, NoPhone>> {
    Ok(match hold::current(directory)? {
        None => Err(NoPhone::NoHost),
        Some(host) if host.stop => Err(NoPhone::Stopping),
        Some(host) if !host.ready => Err(NoPhone::Starting),
        Some(host) if !host.phone => Err(NoPhone::NotAllowed),
        Some(_) => Ok(phone_file(directory)),
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum NoPhone {
    NoHost,
    Starting,
    Stopping,
    NotAllowed,
}

/// Written whole, and for this user only.
fn tell_the_phone(directory: &Path, line: &[u8]) -> io::Result<()> {
    let new = directory.join("phone.new");
    let _ = fs::remove_file(&new);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&new)?;
    file.write_all(line)?;
    file.write_all(b"\n")?;
    drop(file);
    fs::rename(new, phone_file(directory))
}

pub fn start_demo(directory: &Path) -> io::Result<()> {
    let since = hold::stops(directory)?;
    // It starts no real provider, so nobody has to agree.
    let arguments = [
        SERVE_DEMO.into(),
        directory.into(),
        since.to_string().into(),
    ];
    let wanted = Wanted {
        serves: String::new(),
        phone: false,
        since,
    };
    loop {
        let ended = ended(directory)?;
        if start(directory, &wanted, Some(&arguments))? != Started::NeedsYes {
            return ended.map_or(Ok(()), |ended| {
                let program = Exactly::of(ended.program());
                ask_for_a_run(directory, &ended, program)
            });
        }
    }
}

/// Starts a host for exactly what somebody has agreed to, or finds the one that serves it.
/// If the yes is for another run in the host that goes on, that one is asked for it.
pub fn start_session(directory: &Path, Yes(offer): &Yes) -> io::Result<Started> {
    let wanted = Wanted::of(offer);
    let mut arguments = vec![
        SERVE.into(),
        directory.into(),
        wanted.serves.clone().into(),
        wanted.since.to_string().into(),
        offer.program.as_str().into(),
        hold::this_zrig().as_str().into(),
    ];
    arguments.extend(wanted.phone.then(|| WITH_PHONE.into()));
    // The host would only say that it can't listen there.
    has_room(directory)?;
    let started = start(directory, &wanted, Some(&arguments))?;
    if started == Started::Ready
        && let Some(ended) = &offer.after
    {
        // The host looks too, right before the start, but only this process can say why.
        if offer.about.place() != Place::Same {
            return Err(has_changed(&offer.about.folder));
        }
        ask_for_a_run(directory, ended, offer.program.clone())?;
    }
    Ok(started)
}

/// Finds the host that serves this, and waits until it is ready. Starts none.
pub fn join_session(directory: &Path, offer: &Offer) -> io::Result<Started> {
    start(directory, &Wanted::of(offer), None)
}

/// The host that somebody waits for.
struct Wanted {
    /// The digest of what it serves.
    serves: String,
    phone: bool,
    since: u64,
}

impl Wanted {
    fn of(offer: &Offer) -> Self {
        Self {
            serves: offer.about.digest(),
            phone: offer.phone,
            since: offer.since,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Started {
    /// Clients can find it.
    Ready,
    /// None runs, and nobody has agreed to start one. Also if another window was faster and
    /// its host has ended again: the yes was for the start before that.
    NeedsYes,
    /// One runs, but it serves something else: another folder, or another program.
    Another,
}

/// Starts a host in `directory` unless one runs there, and returns once clients
/// can find it, and a phone if one may. It goes on after this process has ended.
///
/// Without `arguments` it starts none: the one that ran when nobody was asked can have
/// ended since.
fn start(directory: &Path, wanted: &Wanted, arguments: Option<&[OsString]>) -> io::Result<Started> {
    let parent = directory.parent().expect("it is below the state directory");
    private_directory(parent)?;
    start_with(directory, wanted, arguments.is_some(), PATIENCE, || {
        spawn(directory, parent, arguments.expect("somebody has agreed"))
    })
}

fn start_with(
    directory: &Path,
    wanted: &Wanted,
    agreed: bool,
    patience: Duration,
    mut spawn: impl FnMut() -> io::Result<(Child, File)>,
) -> io::Result<Started> {
    let mut until = Instant::now() + patience;
    let mut is_ending = false;
    let mut waiting = Waiting(None);
    let mut was_slower = false;
    let mut child: Option<(Child, File)> = None;
    loop {
        // This process's own one, or one that somebody else has started.
        let last = hold::last(directory)?;
        // One that was asked to stop before this start has to end first. A stop after that
        // means everybody who waits for a host, also if it was somebody else's.
        if last.as_ref().map_or(0, |(host, _)| host.stops) != wanted.since {
            return Err(io::Error::other(STOPPED));
        }
        let host = last.and_then(|(host, runs)| runs.then_some(host));
        // A view of one that is asked to stop would only show how it ends.
        let was_ending = is_ending;
        is_ending = host.as_ref().is_some_and(|host| host.stop);
        if is_ending && !was_ending {
            // Going takes longer than appearing, see [`GOING`].
            until = Instant::now() + patience * 2;
            waiting = Waiting::new(Instant::now());
        }
        if is_ending {
            waiting.say_if_slow(Instant::now());
        }
        if let Some(host) = host.as_ref().filter(|host| host.ready && !host.stop) {
            if host.serves != wanted.serves {
                return Ok(Started::Another);
            }
            if wanted.phone && !host.phone {
                let words = "a host runs here, and no phone can connect to it";
                return Err(io::Error::other(words));
            }
            return Ok(Started::Ready);
        }
        was_slower |= child.is_none() && host.is_some() && !is_ending;
        if (!agreed || was_slower) && (host.is_none() || is_ending) {
            return Ok(Started::NeedsYes);
        }
        if let Some((process, log)) = &mut child
            && let Some(status) = process.try_wait()?
        {
            if status.success() {
                return Err(io::Error::other(STOPPED));
            }
            if status.code() != Some(IN_USE.into()) {
                let said = read_again(log).unwrap_or_default();
                let why = said.lines().last().unwrap_or("it did not say why");
                return Err(io::Error::other(format!("the host did not start: {why}")));
            }
            // Its host may have ended by now. The next look tells.
            child = None;
            was_slower = true;
            continue;
        }
        if was_ending && !is_ending {
            // The new one has all the time for itself.
            until = Instant::now() + patience;
        }
        if Instant::now() > until && is_ending {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the host that ran here was asked to stop and has not ended yet. `zrig list` \
                 shows whether it still runs",
            ));
        }
        if Instant::now() > until {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the host has not finished starting. It may still do so: `zrig list` shows \
                 whether it runs",
            ));
        }
        if child.is_none() && host.is_none() {
            child = Some(spawn()?);
        }
        sleep(LOOK);
    }
}

/// Another run after this one. If that host has ended, no other one is asked.
fn ask_for_a_run(directory: &Path, ended: &Ended, program: Exactly) -> io::Result<()> {
    let id = &ended.host;
    let run = ended.over.run;
    let until = Instant::now() + NOTICE;
    let mut asked = hold::ask_for_a_run(directory, id, Again { run, program })?;
    // Without an answer the session can still be read, so that is no reason to fail.
    while asked && Instant::now() < until {
        sleep(LOOK);
        let host = hold::current(directory)?;
        asked = host.is_some_and(|host| host.id == *id && host.again.is_some());
    }
    Ok(())
}

/// A log for one start. The next one takes its name and not its content, or a window could
/// not say why its host did not start if another one starts at that moment.
fn new_log(directory: &Path) -> io::Result<File> {
    let log = log_file(directory);
    let new = log.with_added_extension(std::process::id().to_string());
    let _ = fs::remove_file(&new);
    let mut options = File::options();
    let file = options
        .read(true)
        .append(true)
        .create_new(true)
        .open(&new)?;
    fs::rename(new, log)?;
    Ok(file)
}

fn read_again(log: &mut File) -> io::Result<String> {
    log.rewind()?;
    let mut said = String::new();
    log.read_to_string(&mut said)?;
    Ok(said)
}

/// If another one is faster, this one ends with [`IN_USE`]. What it says is in the file.
fn spawn(directory: &Path, parent: &Path, arguments: &[OsString]) -> io::Result<(Child, File)> {
    if !hold::is_this_zrig(&Exactly::of(env::current_exe().ok().as_deref())) {
        return Err(io::Error::other(REPLACED));
    }
    let log = new_log(directory)?;
    let mut command = Command::new(env::current_exe()?);
    command
        .args(arguments)
        .current_dir(parent)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log.try_clone()?);
    apart(&mut command);
    Ok((command.spawn()?, log))
}

/// Keeps Ctrl-C in the terminal, and closing it, away from the host.
fn apart(command: &mut Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let flags = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
        std::os::windows::process::CommandExt::creation_flags(command, flags);
    }
}

/// [`PACE`], unless a test build is told another.
fn pace() -> Duration {
    #[cfg(feature = "fast-script")]
    if let Some(ms) = env::var("ZRIG_TEST_PACE_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
    {
        return Duration::from_millis(ms);
    }
    PACE
}

/// The process beside a host that ends what the provider has started if the host is killed.
/// Windows does that by itself.
#[cfg(unix)]
const GUARD: &str = "--guard";

#[cfg(unix)]
fn guard(directory: &Path) -> io::Result<Guard> {
    let directory = std::path::absolute(directory)?;
    let mut command = Command::new(env::current_exe()?);
    let command_line = command.arg(GUARD).arg(directory);
    command_line.current_dir("/").stdout(Stdio::null());
    Guard::start(command)
}

/// The host itself, in the process that [`start`] made. `None` if the arguments are not
/// for that.
pub fn serve(arguments: &[OsString]) -> Option<ExitCode> {
    let (word, rest) = arguments.split_first()?;
    #[cfg(unix)]
    if word == GUARD
        && let [directory] = rest
    {
        return Some(match stand_guard() {
            None => ExitCode::SUCCESS,
            Some(true) => {
                nothing_is_left(Path::new(directory));
                ExitCode::SUCCESS
            }
            Some(false) => ExitCode::FAILURE,
        });
    }
    let number = |since: &OsString| since.to_str()?.parse::<u64>().ok();
    if let [directory, since] = rest
        && word == SERVE_DEMO
    {
        let directory = Path::new(directory);
        return Some(until_stopped(
            directory,
            number(since)?,
            "",
            |asked, ready| demo::serve_started(directory, pace(), asked, ready),
        ));
    }
    let (rest, phone) = match rest {
        [rest @ .., word] if word == WITH_PHONE => (rest, true),
        _ => (rest, false),
    };
    let [directory, agreed, since, program, zrig] = rest else {
        return None;
    };
    let (directory, agreed) = (Path::new(directory), agreed.to_str()?);
    let since = number(since)?;
    let program = Exactly::from(program.to_str()?.to_owned());
    let zrig = Exactly::from(zrig.to_str()?.to_owned());
    (word == SERVE).then(|| {
        if !hold::is_this_zrig(&zrig) {
            eprintln!("{REPLACED}");
            return ExitCode::FAILURE;
        }
        until_stopped(directory, since, agreed, |asked, ready| {
            let session = Sessions::to_serve(directory, agreed);
            let session = session.map_err(|error| Error::Other(error.into()))?;
            providers::serve(&session, phone, program, asked, |started| ready(started))
        })
    })
}

/// Runs `host` until somebody asks it to stop with [`stop`].
fn until_stopped(
    directory: &Path,
    since: u64,
    serves: &str,
    host: impl FnOnce(oneshot::Receiver<()>, &mut dyn FnMut(&service::Started)) -> Result<(), Error>,
) -> ExitCode {
    let hold = match Hold::take(directory, since, serves) {
        Ok(Taken::Its(hold)) => Arc::new(hold),
        Ok(Taken::InUse) => return ExitCode::from(IN_USE),
        Ok(Taken::Stopped) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    // Where an earlier build put the key, with less to protect it.
    let _ = fs::remove_file(directory.with_added_extension("phone.json"));
    // Before anything of a provider runs.
    #[cfg(unix)]
    let mut its_guard = match guard(directory) {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("nothing was started, because nobody would end it: {error}");
            return ExitCode::FAILURE;
        }
    };
    let (ask, asked) = oneshot::channel::<()>();
    let asking = Arc::clone(&hold);
    let runs = Arc::new(OnceLock::new());
    let its_runs = Arc::clone(&runs);
    let (place, agreed) = (directory.to_owned(), serves.to_owned());
    // Another folder can have the path by now. The scripted provider works in none.
    let is_the_same = move || agreed.is_empty() || Sessions::to_serve(&place, &agreed).is_ok();
    let its_directory = directory.to_owned();
    let all_runs = Arc::clone(&runs);
    may_leave_something(directory);
    // From now on, so that a stop during the start is not lost.
    std::thread::spawn(move || {
        let mut said = None;
        while !asking.is_asked_to_stop().unwrap_or(false) {
            if let Some(runs) = its_runs.get() {
                // What fails is tried again with the next look.
                let at = &its_directory;
                let _ = one_run_after_another(at, &asking, runs, &is_the_same, &mut said);
            }
            #[cfg(unix)]
            if !its_guard.stands()
                && let Ok(guard) = guard(&its_directory)
            {
                its_guard = guard;
            }
            sleep(LOOK);
        }
        let _ = ask.send(());
        // Until the process ends, which can still take a while.
        #[cfg(unix)]
        std::mem::forget(its_guard);
    });
    let served = host(asked, &mut |started| {
        let _ = runs.set(started.runs.clone());
        // One that a killed host left behind has a port that is somebody else's now.
        let _ = fs::remove_file(phone_file(directory));
        let told = started.phone.as_ref().is_some_and(|phone| {
            let line = serde_json::to_vec(phone).expect("it has only plain values");
            let told = tell_the_phone(directory, &line);
            if let Err(error) = &told {
                eprintln!("a phone cannot be told where the session is: {error}");
            }
            told.is_ok()
        });
        if let Err(error) = hold.is_ready(told) {
            eprintln!("nobody can be told that the host is ready: {error}");
        }
    });
    if !matches!(served, Err(Error::InUse)) {
        let _ = fs::remove_file(phone_file(directory));
    }
    // The stop has ended the run, and may have found that nothing of it is left.
    let last = all_runs.get().and_then(Runs::over);
    // For whoever has asked for the stop.
    let _ = hold.has_run(last.as_ref().map(in_words));
    if last.is_some_and(|over| !over.left) {
        nothing_is_left(directory);
    }
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            match error {
                Error::InUse => eprintln!(
                    "another program has this session open, such as an older zrig. End it first"
                ),
                error => eprintln!("{error}"),
            }
            ExitCode::FAILURE
        }
    }
}

/// Asks for the run that somebody has agreed to, and says whether the last one has ended.
/// `may` tells whether the yes still counts, and `said` is what was said before.
fn one_run_after_another(
    directory: &Path,
    hold: &Hold,
    runs: &Runs,
    may: &impl Fn() -> bool,
    said: &mut Option<Over>,
) -> io::Result<()> {
    // First what is over, so that its note has gone before the next run writes one.
    let over = runs.over();
    if over != *said {
        if over.as_ref().is_some_and(|over| !over.left) {
            nothing_is_left(directory);
        }
        hold.has_run(over.as_ref().map(in_words))?;
        *said = over;
    }
    if let Some(again) = hold.is_asked_for_a_run()?
        && may()
    {
        may_leave_something(directory);
        runs.start_after(again.run, again.program);
    }
    Ok(())
}

fn in_words(over: &Over) -> hold::Over {
    let how = match (&over.reason, over.exit_code) {
        (RunEnd::Exited, Some(code)) => format!("exited with code {code}"),
        (RunEnd::Exited, None) => "exited".into(),
        (RunEnd::Lost, _) => "was lost".into(),
        (RunEnd::NotStarted, _) => "could not be started".into(),
        _ => "ended".into(),
    };
    let program = over.program.as_ref().and_then(|path| path.to_str());
    hold::Over {
        run: over.run,
        how,
        said: over.said.as_deref().and_then(one_line),
        left: over.left,
        left_words: over.left_words.as_deref().and_then(one_line),
        program: program.map(Into::into),
    }
}

/// The words without line breaks, and not more than a few lines of a terminal.
fn one_line(text: &str) -> Option<String> {
    const MOST: usize = 400;
    let words: Vec<_> = text.split_whitespace().collect();
    let mut line = words.join(" ");
    if let Some((end, _)) = line.char_indices().nth(MOST) {
        line.truncate(end);
        line.push('…');
    }
    (!line.is_empty()).then_some(line)
}

/// How often somebody has said stop here, for [`Offer::since`].
pub fn stops(directory: &Path) -> io::Result<u64> {
    hold::stops(directory)
}

/// Asks the host of `directory` to stop, and waits until it has. False if none runs. Also
/// ends every start that has begun before.
pub fn stop(directory: &Path) -> io::Result<bool> {
    stop_within(directory, GOING)
}

fn stop_within(directory: &Path, patience: Duration) -> io::Result<bool> {
    let Some(id) = hold::stop(directory)? else {
        return Ok(false);
    };
    until_ended(directory, &id, patience)?;
    Ok(true)
}

/// Ends the host that runs now, if `may` still allows it, for a window that takes the
/// session elsewhere. It never ends a host that has come after `may` looked. Fails if
/// somebody has said stop since `since`.
pub fn make_way(
    directory: &Path,
    since: u64,
    may: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    let host = hold::current(directory)?;
    may()?;
    let Some(host) = host else {
        return Ok(());
    };
    if !hold::make_way(directory, &host.id, since)? {
        return Err(io::Error::other(STOPPED_SINCE));
    }
    until_ended(directory, &host.id, GOING)
}

/// If the host of `directory` has been asked to stop, waits until it has ended.
pub fn let_it_end(directory: &Path) -> io::Result<()> {
    match hold::current(directory)? {
        Some(host) if host.stop => until_ended(directory, &host.id, GOING),
        _ => Ok(()),
    }
}

/// Says once that a host is slow to go, so that nobody takes zrig for stuck.
struct Waiting(Option<Instant>);

impl Waiting {
    fn new(now: Instant) -> Self {
        Self(Some(now + SLOW))
    }

    fn say_if_slow(&mut self, now: Instant) -> bool {
        let is_slow = self.0.take_if(|at| now >= *at).is_some();
        if is_slow {
            eprintln!(
                "zrig: still waiting for the host to end. Its provider, and what that has \
                 started, get time to close."
            );
        }
        is_slow
    }
}

/// Only this one. Whoever starts another one after it wants that one to run.
fn until_ended(directory: &Path, id: &str, patience: Duration) -> io::Result<()> {
    let until = Instant::now() + patience;
    let mut waiting = Waiting::new(Instant::now());
    while hold::current(directory)?.is_some_and(|host| host.id == id) {
        waiting.say_if_slow(Instant::now());
        if Instant::now() > until {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the host was asked to stop and has not ended yet. `zrig list` shows whether \
                 it still runs",
            ));
        }
        sleep(LOOK);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hold::tests::{directory, take};

    #[test]
    fn a_host_that_is_slow_to_go_is_said_once() {
        let now = Instant::now();
        let mut waiting = Waiting::new(now);
        assert!(!waiting.say_if_slow(now + SLOW - LOOK));
        assert!(waiting.say_if_slow(now + SLOW));
        assert!(!waiting.say_if_slow(now + SLOW * 2));
    }

    /// RIG-LIFE-001: a later run can't tell what is left of an earlier one.
    #[cfg(unix)]
    #[test]
    fn a_note_about_an_earlier_run_stays() {
        let root = tempfile::tempdir().unwrap();
        let session = root.path().join("session");
        may_leave_something(&session);
        nothing_is_left(&session);
        // On macOS, nobody can tell.
        assert_eq!(may_be_left(&session), cfg!(target_os = "macos"));
        // This run is not seen to leave nothing, and the next one is.
        may_leave_something(&session);
        may_leave_something(&session);
        nothing_is_left(&session);
        assert!(may_be_left(&session));
    }

    #[test]
    fn a_note_is_one_line_of_limited_length() {
        assert_eq!(one_line(" a\r\n\tb \n").as_deref(), Some("a b"));
        assert_eq!(one_line(" \n"), None);
        let long = one_line(&"ä ".repeat(1000)).unwrap();
        assert_eq!(
            (long.chars().count(), long.chars().last()),
            (401, Some('…'))
        );
    }

    #[test]
    fn rig_ses_002_the_script_leaves_a_person_time_to_leave() {
        // Nothing sets the test's pace here.
        assert_eq!(pace(), Duration::from_secs(3));
    }

    /// What somebody wants who starts now.
    fn wanted(directory: &Path, phone: bool) -> Wanted {
        Wanted {
            serves: String::new(),
            phone,
            since: stops(directory).unwrap(),
        }
    }

    fn wait_until(what: &str, mut is_so: impl FnMut() -> bool) {
        let until = Instant::now() + PATIENCE;
        while !is_so() {
            assert!(Instant::now() < until, "{what}");
            sleep(Duration::from_millis(5));
        }
    }

    /// A process that ends like this, in the place of a host.
    fn ends_with(code: u8) -> io::Result<(Child, File)> {
        let code = format!("exit {code}");
        let child = if cfg!(windows) {
            Command::new("cmd").args(["/c", &code]).spawn()
        } else {
            Command::new("sh").args(["-c", &code]).spawn()
        };
        Ok((child?, tempfile::tempfile()?))
    }

    /// RIG-SES-003: another window starts a host between the end of this one and the look
    /// at what it said.
    #[test]
    fn why_a_host_did_not_start_survives_the_next_start() {
        let (_root, directory) = directory();
        let mut next = None;
        let wanted = wanted(&directory, false);
        let ended = start_with(&directory, &wanted, true, PATIENCE, || {
            let mut log = new_log(&directory)?;
            log.write_all(b"at first\nthis is why\n")?;
            let mut other = new_log(&directory)?;
            other.write_all(b"of the next one")?;
            next = Some(other);
            Ok((ends_with(1)?.0, log))
        });
        let why = ended.unwrap_err().to_string();
        assert_eq!(why, "the host did not start: this is why");
        let kept = fs::read_to_string(log_file(&directory)).unwrap();
        assert_eq!(kept, "of the next one");
        let names = fs::read_dir(directory.parent().unwrap()).unwrap();
        let logs = names.filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_string_lossy().contains(".log")
        });
        assert_eq!(logs.count(), 1);
    }

    /// RIG-SES-003.
    #[test]
    fn a_stop_is_not_lost_while_the_host_starts() {
        let (_root, directory) = directory();
        let host = take(&directory).unwrap();
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| stop(&directory));
            wait_until("it is asked", || host.is_asked_to_stop().unwrap());
            // It gets ready all the same, and is still ending.
            host.is_ready(false).unwrap();
            assert!(host.is_asked_to_stop().unwrap());
            sleep(LOOK * 4);
            assert!(!asked.is_finished());
            drop(host);
            assert!(asked.join().unwrap().unwrap());
        });
        assert!(!stop(&directory).unwrap());
    }

    #[test]
    fn a_host_that_goes_on_is_not_called_stopped() {
        let (_root, directory) = directory();
        let host = take(&directory).unwrap();
        host.is_ready(true).unwrap();
        let why = stop_within(&directory, LOOK * 4).unwrap_err();
        assert!(why.to_string().contains("has not ended yet"), "{why}");
        assert!(running(&directory).unwrap());
        drop(host);
        assert_eq!(phone(&directory).unwrap(), Err(NoPhone::NoHost));
    }

    /// RIG-SES-003: nobody is sent to a host that is about to go.
    #[test]
    fn a_host_that_is_stopping_does_not_go_on() {
        let (_root, directory) = directory();
        let host = take(&directory).unwrap();
        host.is_ready(true).unwrap();
        let words = || left(&directory, "goes on", "has ended");
        assert_eq!(words(), "goes on");
        assert_eq!(phone(&directory).unwrap(), Ok(phone_file(&directory)));
        assert!(hold::stop(&directory).unwrap().is_some());
        assert_eq!(words(), "has ended");
        assert_eq!(phone(&directory).unwrap(), Err(NoPhone::Stopping));
    }

    /// Another window has been faster, before this one compares or right after.
    #[test]
    fn a_stop_that_depends_on_the_session_spares_the_host_of_a_faster_window() {
        let (_root, directory) = directory();
        let host = take(&directory).unwrap();
        let refused = make_way(&directory, 0, || Err(io::Error::other("changed")));
        assert_eq!(refused.unwrap_err().to_string(), "changed");
        assert!(goes_on(&directory).unwrap());
        let mut faster = None;
        let stopped = make_way(&directory, 0, || {
            drop(host);
            faster = take(&directory);
            Ok(())
        });
        stopped.unwrap();
        assert!(faster.is_some() && goes_on(&directory).unwrap());
        // Somebody else has said stop since: that one means this window too.
        let faster = faster.unwrap();
        let why = make_way(&directory, 0, || hold::stop(&directory).map(drop));
        assert!(why.unwrap_err().to_string().contains("in the meantime"));
        drop(faster);
        make_way(&directory, 1, || Ok(())).unwrap();
    }

    /// Somebody starts another host as soon as the first one has ended.
    #[test]
    fn a_stop_never_reaches_the_next_host() {
        let (_root, directory) = directory();
        let first = take(&directory).unwrap();
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| stop(&directory));
            wait_until("it is asked", || first.is_asked_to_stop().unwrap());
            drop(first);
            let second = take(&directory).unwrap();
            assert!(asked.join().unwrap().unwrap());
            assert!(!second.is_asked_to_stop().unwrap());
        });
    }

    #[test]
    fn a_host_that_was_stopped_while_it_started_is_not_started_again() {
        let (_root, directory) = directory();
        let mut started = 0;
        let wanted = wanted(&directory, false);
        let ended = start_with(&directory, &wanted, true, PATIENCE, || {
            started += 1;
            ends_with(0)
        });
        let why = ended.unwrap_err().to_string();
        assert!(why.contains("asked to stop"), "{why}");
        assert_eq!(started, 1);
    }

    /// Clients can find a killed host's endpoint, and another window has just started a
    /// host that does not listen yet.
    #[test]
    fn started_means_that_this_host_is_ready() {
        let (_root, directory) = directory();
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("endpoint.json"), "{}").unwrap();
        let killed = take(&directory).unwrap();
        killed.is_ready(true).unwrap();
        drop(killed);
        let host = take(&directory).unwrap();
        let start = |phone, patience| {
            start_with(
                &directory,
                &wanted(&directory, phone),
                true,
                patience,
                || panic!("one runs already"),
            )
        };
        assert_eq!(phone(&directory).unwrap(), Err(NoPhone::Starting));
        let why = start(false, LOOK * 3).unwrap_err().to_string();
        assert!(why.contains("not finished starting"), "{why}");
        std::thread::scope(|scope| {
            let started = scope.spawn(|| start(false, PATIENCE));
            sleep(LOOK * 3);
            assert!(!started.is_finished());
            host.is_ready(false).unwrap();
            started.join().unwrap().unwrap();
        });
        assert_eq!(phone(&directory).unwrap(), Err(NoPhone::NotAllowed));
        let why = start(true, PATIENCE).unwrap_err().to_string();
        assert!(why.contains("no phone can connect"), "{why}");
    }

    /// RIG-AUTH-003: nobody was asked, because a host ran.
    #[test]
    fn a_host_that_has_ended_since_is_not_replaced_without_a_yes() {
        let (_root, directory) = directory();
        let start = || {
            let wanted = wanted(&directory, false);
            start_with(&directory, &wanted, false, PATIENCE, || {
                panic!("not agreed")
            })
            .unwrap()
        };
        assert_eq!(start(), Started::NeedsYes);
        let host = take(&directory).unwrap();
        std::thread::scope(|scope| {
            // It is still starting, so somebody else has agreed.
            let waits = scope.spawn(start);
            sleep(LOOK * 3);
            assert!(!waits.is_finished());
            host.is_ready(false).unwrap();
            assert_eq!(waits.join().unwrap(), Started::Ready);
        });
        assert!(hold::stop(&directory).unwrap().is_some());
        assert!(!goes_on(&directory).unwrap() && running(&directory).unwrap());
        assert_eq!(start(), Started::NeedsYes);
    }

    /// The new one starts only after it, and has as long as any other.
    #[test]
    fn a_start_waits_for_a_host_that_is_ending() {
        let (_root, directory) = directory();
        let host = take(&directory).unwrap();
        host.is_ready(false).unwrap();
        assert!(hold::stop(&directory).unwrap().is_some());
        let started = std::sync::atomic::AtomicUsize::new(0);
        let start = |patience| {
            start_with(
                &directory,
                &wanted(&directory, false),
                true,
                patience,
                || {
                    started.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    ends_with(1)
                },
            )
        };
        let why = start(LOOK * 3).unwrap_err().to_string();
        assert!(why.contains("has not ended yet"), "{why}");
        let count = || started.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(count(), 0);
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| start(PATIENCE));
            sleep(LOOK * 3);
            assert_eq!(count(), 0);
            drop(host);
            let why = waits.join().unwrap().unwrap_err().to_string();
            assert!(why.contains("did not start"), "{why}");
        });
        assert_eq!(count(), 1);
    }

    /// RIG-SES-003: two windows start at once, and a third one stops the host.
    #[test]
    fn a_stop_counts_for_everybody_who_waits_for_the_host() {
        let (_root, directory) = directory();
        // As it is now, and as an earlier stop has left it.
        for _ in 0..2 {
            let host = take(&directory).unwrap();
            std::thread::scope(|scope| {
                let start = |yes| {
                    start_with(
                        &directory,
                        &wanted(&directory, false),
                        yes,
                        PATIENCE,
                        || panic!("started again after a stop"),
                    )
                };
                let waits = [
                    scope.spawn(move || start(true)),
                    scope.spawn(move || start(false)),
                ];
                sleep(LOOK * 3);
                assert!(hold::stop(&directory).unwrap().is_some());
                // At once, so that hardly anybody sees it stopping.
                drop(host);
                for one in waits {
                    let why = one.join().unwrap().unwrap_err().to_string();
                    assert!(why.contains("asked to stop"), "{why}");
                }
            });
        }
    }

    /// The same if nobody has seen that other host: it was there only for a moment.
    #[test]
    fn a_stop_between_two_looks_counts_too() {
        let (_root, directory) = directory();
        let comes_and_is_stopped = || {
            let host = take(&directory).unwrap();
            assert!(hold::stop(&directory).unwrap().is_some());
            drop(host);
        };
        // One from before does not count.
        comes_and_is_stopped();
        let mut started = 0;
        let wanted = wanted(&directory, false);
        let ended = start_with(&directory, &wanted, true, PATIENCE, || {
            started += 1;
            comes_and_is_stopped();
            ends_with(IN_USE)
        });
        let why = ended.unwrap_err().to_string();
        assert!(why.contains("asked to stop"), "{why}");
        assert_eq!(started, 1);
    }

    /// Somebody says stop after the yes and before anything has begun, or another host has
    /// come and failed since, which leaves its own last words.
    #[test]
    fn a_stop_after_the_yes_counts_whatever_has_happened_since() {
        let (_root, directory) = directory();
        for another_has_come in [false, true] {
            let wanted = wanted(&directory, false);
            stop(&directory).unwrap();
            if another_has_come {
                drop(take(&directory).unwrap());
            }
            let start = start_with(&directory, &wanted, true, PATIENCE, || {
                panic!("started again after a stop")
            });
            let why = start.unwrap_err().to_string();
            assert!(why.contains("asked to stop"), "{why}");
        }
    }

    /// The host itself looks, however late it comes.
    #[test]
    fn a_host_that_is_on_its_way_ends_after_a_stop() {
        let (_root, directory) = directory();
        assert!(!stop(&directory).unwrap());
        let start = || until_stopped(&directory, 0, "", |_, _| panic!("it serves"));
        assert_eq!(start(), ExitCode::SUCCESS);
        let _host = take(&directory).unwrap();
        let ended = until_stopped(&directory, 1, "", |_, _| panic!("it serves"));
        assert_eq!(ended, ExitCode::from(IN_USE));
    }

    /// RIG-AUTH-003: the last moment at which an update can come.
    #[test]
    fn a_host_ends_if_another_zrig_has_asked_for_the_yes() {
        let (_root, directory) = directory();
        let path = directory.to_str().unwrap();
        for zrig in ["", "1 2 3 4 /another/zrig"] {
            let arguments = [SERVE, path, "", "0", "", zrig].map(OsString::from);
            assert_eq!(serve(&arguments), Some(ExitCode::FAILURE));
        }
        assert!(hold::last(&directory).unwrap().is_none());
    }

    /// RIG-SES-003: one with another program, or for the folder that has the path now.
    #[test]
    fn nobody_joins_a_host_that_serves_something_else() {
        let (_root, directory) = directory();
        let host = take(&directory).unwrap();
        host.is_ready(true).unwrap();
        let mut wanted = wanted(&directory, false);
        let start = |wanted: &Wanted, agreed| {
            start_with(&directory, wanted, agreed, PATIENCE, || panic!("one runs")).unwrap()
        };
        assert_eq!(start(&wanted, false), Started::Ready);
        wanted.serves = "another".into();
        assert_eq!(start(&wanted, false), Started::Another);
        assert_eq!(start(&wanted, true), Started::Another);
    }

    /// RIG-LIFE-001, RIG-AUTH-003: only with a yes, and only the host that it is for.
    #[test]
    fn a_host_is_asked_for_another_run_only_with_a_yes_for_it() {
        let (_root, directory) = directory();
        let folder = directory.parent().unwrap();
        let about =
            About::new(folder, providers::CODEX, None, crate::sessions::Mode::Edits).unwrap();
        let takes = || match Hold::take(&directory, 0, &about.digest()).unwrap() {
            Taken::Its(host) => host,
            other => panic!("{other:?}"),
        };
        let host = takes();
        host.is_ready(false).unwrap();
        assert!(ended(&directory).unwrap().is_none(), "its run is live");
        let over = hold::Over {
            run: 7,
            how: "exited".into(),
            said: None,
            left: false,
            left_words: None,
            program: None,
        };
        host.has_run(Some(over)).unwrap();
        let yes = |after| {
            Yes(Offer {
                about: about.clone(),
                phone: false,
                since: 0,
                program: Exactly::of(None),
                after,
            })
        };
        // Whoever starts none here does not get as far as starting one.
        let start = |yes: &Yes| {
            assert_eq!(start_session(&directory, yes).unwrap(), Started::Ready);
        };
        // Somebody was asked before the host was there, or nobody was.
        let Yes(none) = yes(None);
        start(&Yes(none.clone()));
        assert_eq!(host.is_asked_for_a_run().unwrap(), None);
        let after = ended(&directory).unwrap();
        let only_shown = join_session(&directory, &Offer { after, ..none });
        assert_eq!(only_shown.unwrap(), Started::Ready);
        assert_eq!(host.is_asked_for_a_run().unwrap(), None);
        let yes = yes(ended(&directory).unwrap());
        std::thread::scope(|scope| {
            let started = scope.spawn(|| start(&yes));
            let mut asked = None;
            wait_until("it is asked", || {
                asked = host.is_asked_for_a_run().unwrap();
                asked.is_some()
            });
            assert_eq!(asked.unwrap().run, 7);
            started.join().unwrap();
        });
        // One that never looks holds nobody up.
        let began = Instant::now();
        start(&yes);
        assert!(began.elapsed() >= NOTICE && began.elapsed() < PATIENCE);
        drop(host);
        let next = takes();
        next.is_ready(false).unwrap();
        start(&yes);
        assert_eq!(next.is_asked_for_a_run().unwrap(), None);
    }

    /// RIG-AUTH-003: another window was faster, and its host has ended before it was ready.
    /// Its start was another one than the one that this yes is for.
    #[test]
    fn a_yes_is_void_after_a_faster_start_has_failed() {
        let (_root, directory) = directory();
        let wanted = wanted(&directory, false);
        let mut started = 0;
        let mut start = |code| {
            start_with(&directory, &wanted, true, PATIENCE, || {
                started += 1;
                ends_with(code)
            })
        };
        assert_eq!(start(IN_USE).unwrap(), Started::NeedsYes);
        // After another yes.
        let why = start(1).unwrap_err().to_string();
        assert!(why.contains("did not start"), "{why}");
        assert_eq!(started, 2);

        let host = take(&directory).unwrap();
        std::thread::scope(|scope| {
            let waits = scope.spawn(|| {
                start_with(&directory, &wanted, true, PATIENCE, || {
                    panic!("the yes is void")
                })
            });
            sleep(LOOK * 3);
            assert!(!waits.is_finished());
            drop(host);
            assert_eq!(waits.join().unwrap().unwrap(), Started::NeedsYes);
        });
    }
}
