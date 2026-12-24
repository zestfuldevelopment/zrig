//! The hosts that `zrig` starts by itself, so that a person needs no directory
//! and no second terminal: one for each session, and one for the demo.

use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use tokio::sync::oneshot;
use zrig_host::demo;
use zrig_host::service::{Error, Phone};

use crate::hold::{self, Hold, Taken};
use crate::providers;
use crate::sessions::{About, Sessions, private_directory};

/// The arguments that make `zrig` the host itself.
pub const SERVE_DEMO: &str = "--serve-scripted";
pub const SERVE: &str = "--serve";
/// After [`SERVE`] and the directory: a phone may connect.
const WITH_PHONE: &str = "--phone";

/// How long the scripted provider waits before each step: long enough for a
/// person to put a phone away in the middle of a turn.
const PACE: Duration = Duration::from_millis(3000);
/// How long a host may take to appear or to go.
const PATIENCE: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_millis(50);
const STOPPED: &str = "the host was asked to stop while it started, so none was started again";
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

pub fn demo_directory() -> io::Result<PathBuf> {
    Ok(state()?.join("scripted"))
}

pub fn sessions() -> io::Result<Sessions> {
    Ok(Sessions::new(state()?.join("sessions")))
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

/// What somebody is asked to agree to: everything that decides what starts, and where.
#[derive(Clone, Debug)]
pub struct Offer {
    pub about: About,
    /// A phone may connect.
    pub phone: bool,
    /// How often somebody had said stop when this was agreed to, or when a host ran and
    /// nobody was asked. Any stop after that means this start too.
    pub since: u64,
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
    start(directory, &wanted, Some(&arguments))?;
    Ok(())
}

/// Starts a host for exactly what somebody has agreed to, or finds the one that serves it.
pub fn start_session(directory: &Path, Yes(offer): &Yes) -> io::Result<Started> {
    let wanted = Wanted::of(offer);
    let mut arguments = vec![
        SERVE.into(),
        directory.into(),
        wanted.serves.clone().into(),
        wanted.since.to_string().into(),
    ];
    arguments.extend(wanted.phone.then(|| WITH_PHONE.into()));
    start(directory, &wanted, Some(&arguments))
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
    /// None runs, and nobody has agreed to start one.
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
    mut spawn: impl FnMut() -> io::Result<Child>,
) -> io::Result<Started> {
    let mut until = Instant::now() + patience;
    let mut is_ending = false;
    let mut child: Option<Child> = None;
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
        if !agreed && (host.is_none() || is_ending) {
            return Ok(Started::NeedsYes);
        }
        let ended = child.as_mut().map(Child::try_wait).transpose()?.flatten();
        if let Some(status) = ended {
            if status.success() {
                return Err(io::Error::other(STOPPED));
            }
            if status.code() != Some(IN_USE.into()) {
                let said = fs::read_to_string(log_file(directory)).unwrap_or_default();
                let why = said.lines().last().unwrap_or("it did not say why");
                return Err(io::Error::other(format!("the host did not start: {why}")));
            }
            child = None;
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

/// If another one is faster, this one ends with [`IN_USE`].
fn spawn(directory: &Path, parent: &Path, arguments: &[OsString]) -> io::Result<Child> {
    let log = File::create(log_file(directory))?;
    let mut command = Command::new(env::current_exe()?);
    command
        .args(arguments)
        .current_dir(parent)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    apart(&mut command);
    command.spawn()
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

/// The host itself, in the process that [`start`] made. `None` if the arguments are not
/// for that.
pub fn serve(arguments: &[OsString]) -> Option<ExitCode> {
    let (word, rest) = arguments.split_first()?;
    let number = |since: &OsString| since.to_str()?.parse::<u64>().ok();
    if let [directory, since] = rest
        && word == SERVE_DEMO
    {
        let directory = Path::new(directory);
        return Some(until_stopped(
            directory,
            number(since)?,
            "",
            |asked, ready| demo::serve_until(directory, pace(), asked, |phone| ready(Some(phone))),
        ));
    }
    let (directory, agreed, since, phone) = match rest {
        [directory, agreed, since] => (directory, agreed, since, false),
        [directory, agreed, since, word] if word == WITH_PHONE => (directory, agreed, since, true),
        _ => return None,
    };
    let (directory, agreed) = (Path::new(directory), agreed.to_str()?);
    let since = number(since)?;
    (word == SERVE).then(|| {
        until_stopped(directory, since, agreed, |asked, ready| {
            let session = Sessions::to_serve(directory, agreed);
            let session = session.map_err(|error| Error::Other(error.into()))?;
            providers::serve(&session, phone, asked, |started| {
                ready(started.phone.as_ref());
            })
        })
    })
}

/// Runs `host` until somebody asks it to stop with [`stop`].
fn until_stopped(
    directory: &Path,
    since: u64,
    serves: &str,
    host: impl FnOnce(oneshot::Receiver<()>, &mut dyn FnMut(Option<&Phone>)) -> Result<(), Error>,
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
    let (ask, asked) = oneshot::channel::<()>();
    let asking = Arc::clone(&hold);
    // From now on, so that a stop during the start is not lost.
    std::thread::spawn(move || {
        while !asking.is_asked_to_stop().unwrap_or(false) {
            sleep(LOOK);
        }
        let _ = ask.send(());
    });
    let served = host(asked, &mut |phone| {
        // One that a killed host left behind has a port that is somebody else's now.
        let _ = fs::remove_file(phone_file(directory));
        let told = phone.is_some_and(|phone| {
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

/// How often somebody has said stop here, for [`Offer::since`].
pub fn stops(directory: &Path) -> io::Result<u64> {
    hold::stops(directory)
}

/// Asks the host of `directory` to stop, and waits until it has. False if none runs. Also
/// ends every start that has begun before.
pub fn stop(directory: &Path) -> io::Result<bool> {
    stop_within(directory, PATIENCE)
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
        let words = "somebody has stopped this session in the meantime, so nothing was \
                     started or changed. Try again";
        return Err(io::Error::other(words));
    }
    until_ended(directory, &host.id, PATIENCE)
}

/// If the host of `directory` has been asked to stop, waits until it has ended.
pub fn let_it_end(directory: &Path) -> io::Result<()> {
    match hold::current(directory)? {
        Some(host) if host.stop => until_ended(directory, &host.id, PATIENCE),
        _ => Ok(()),
    }
}

/// Only this one. Whoever starts another one after it wants that one to run.
fn until_ended(directory: &Path, id: &str, patience: Duration) -> io::Result<()> {
    let until = Instant::now() + patience;
    while hold::current(directory)?.is_some_and(|host| host.id == id) {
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
    fn ends_with(code: u8) -> io::Result<Child> {
        let code = format!("exit {code}");
        if cfg!(windows) {
            Command::new("cmd").args(["/c", &code]).spawn()
        } else {
            Command::new("sh").args(["-c", &code]).spawn()
        }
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

    /// The faster one ends before it is ready, so somebody has to start one again.
    #[test]
    fn a_start_goes_on_after_a_faster_one_has_failed() {
        let (_root, directory) = directory();
        let mut started = 0;
        let wanted = wanted(&directory, false);
        let ended = start_with(&directory, &wanted, true, PATIENCE, || {
            started += 1;
            ends_with(if started < 3 { IN_USE } else { 1 })
        });
        let why = ended.unwrap_err().to_string();
        assert!(why.contains("did not start"), "{why}");
        assert_eq!(started, 3);
    }
}
