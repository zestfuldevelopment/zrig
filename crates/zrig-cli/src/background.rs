//! The hosts that `zrig` starts by itself, so that a person needs no directory
//! and no second terminal: one for each session, and one for the demo.

use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use tokio::sync::oneshot;
use zrig_core::Session;
use zrig_core::proto::State;
use zrig_host::service::{Error, Phone};
use zrig_host::{demo, host};
use zrig_store::{FsDisk, StoreError};

use crate::providers;
use crate::sessions::{Sessions, private_directory};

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

/// The file whose presence asks the host of `directory` to stop.
fn stop_file(directory: &Path) -> PathBuf {
    directory.with_added_extension("stop")
}

fn log_file(directory: &Path) -> PathBuf {
    directory.with_added_extension("log")
}

/// What a phone needs to reach the running host. It holds the phone's key, so
/// it lies in the session directory, which only this user can open.
fn phone_file(directory: &Path) -> PathBuf {
    directory.join("phone.json")
}

/// Whether a host runs in `directory`. A killed one leaves its files behind,
/// but not its hold on the session.
pub fn running(directory: &Path) -> bool {
    // Asked only of a directory that a host has written to: opening makes one.
    directory.join("endpoint.json").exists()
        && matches!(FsDisk::open(directory), Err(StoreError::InUse(_)))
}

/// Whether a host still has `directory`, also one that is just ending: its provider may
/// be there until then.
pub fn taken(directory: &Path) -> bool {
    // Asked only if there is a lock: opening makes one.
    directory.join("lock").exists() && matches!(FsDisk::open(directory), Err(StoreError::InUse(_)))
}

/// What the session in `directory` has stored, if anything. It has no host, and nothing
/// is changed.
pub fn look(directory: &Path) -> Result<Option<State>, Box<dyn std::error::Error>> {
    // Without a lock no host has ever been here, and opening makes one.
    if !directory.join("lock").exists() {
        return Ok(None);
    }
    Ok(host::look::<Session, _>(&mut FsDisk::open(directory)?)?)
}

/// Waits until no host has `directory`. Whether that came about: one that was just
/// starting goes on.
pub fn ended(directory: &Path) -> bool {
    let until = Instant::now() + PATIENCE;
    while taken(directory) {
        if running(directory) || Instant::now() > until {
            return false;
        }
        sleep(LOOK);
    }
    true
}

/// Where a phone finds the host of `directory`, if one has said so.
pub fn phone(directory: &Path) -> Option<PathBuf> {
    let file = phone_file(directory);
    (file.exists() && running(directory)).then_some(file)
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
    start(directory, &[SERVE_DEMO.into(), directory.into()])
}

pub fn start_session(directory: &Path, phone: bool) -> io::Result<()> {
    let mut arguments = vec![SERVE.into(), directory.into()];
    arguments.extend(phone.then(|| WITH_PHONE.into()));
    start(directory, &arguments)
}

/// Starts a host in `directory` unless one runs there, and returns once clients
/// can find it. It goes on after this process has ended.
fn start(directory: &Path, arguments: &[OsString]) -> io::Result<()> {
    let parent = directory.parent().expect("it is below the state directory");
    private_directory(parent)?;
    let log = File::create(log_file(directory))?;
    let mut command = Command::new(env::current_exe()?);
    command
        .args(arguments)
        .current_dir(parent)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log);
    apart(&mut command);
    // Always started: a second one finds the directory in use and ends.
    let mut child: Child = command.spawn()?;
    let until = Instant::now() + PATIENCE;
    let endpoint = directory.join("endpoint.json");
    loop {
        let ended = child.try_wait()?;
        if endpoint.exists() {
            return Ok(());
        }
        if ended.is_some_and(|status| !status.success()) || Instant::now() > until {
            let said = fs::read_to_string(log_file(directory)).unwrap_or_default();
            let why = said.lines().last().unwrap_or("it did not say why");
            return Err(io::Error::other(format!("the host did not start: {why}")));
        }
        sleep(LOOK);
    }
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
    let (directory, phone) = match rest {
        [directory] => (Path::new(directory), false),
        [directory, word] if word == WITH_PHONE => (Path::new(directory), true),
        _ => return None,
    };
    if word == SERVE_DEMO {
        return Some(until_stopped(directory, |asked, ready| {
            demo::serve_until(directory, pace(), asked, |phone| ready(Some(phone)))
        }));
    }
    (word == SERVE).then(|| {
        until_stopped(directory, |asked, ready| {
            let found = Sessions::to_serve(directory);
            let (session, alone) = found.map_err(|error| Error::Other(error.into()))?;
            providers::serve(&session, phone, asked, |started| {
                // The directory is taken, and everybody can see that.
                drop(alone);
                ready(started.phone.as_ref());
            })
        })
    })
}

/// Runs `host` until somebody asks it to stop with [`stop`].
fn until_stopped(
    directory: &Path,
    host: impl FnOnce(oneshot::Receiver<()>, &mut dyn FnMut(Option<&Phone>)) -> Result<(), Error>,
) -> ExitCode {
    let stop = stop_file(directory);
    // Where an earlier build put the key, with less to protect it.
    let _ = fs::remove_file(directory.with_added_extension("phone.json"));
    let (ask, asked) = oneshot::channel::<()>();
    let mut ask = Some(ask);
    let served = host(asked, &mut |phone| {
        // One that a killed host left behind has a port that is somebody else's now.
        let _ = fs::remove_file(phone_file(directory));
        if let Some(phone) = phone {
            let line = serde_json::to_vec(phone).expect("it has only plain values");
            if let Err(error) = tell_the_phone(directory, &line) {
                eprintln!("a phone cannot be told where the session is: {error}");
            }
        }
        let (stop, ask) = (stop.clone(), ask.take().expect("a host is ready once"));
        // Left over from a time when no host was there to take it.
        let _ = fs::remove_file(&stop);
        std::thread::spawn(move || {
            while !stop.exists() {
                sleep(LOOK);
            }
            let _ = fs::remove_file(&stop);
            let _ = ask.send(());
        });
    });
    match served {
        Ok(()) => {
            let _ = fs::remove_file(phone_file(directory));
            ExitCode::SUCCESS
        }
        // Another host has the directory, and the file is its own.
        Err(Error::InUse) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// Asks the host of `directory` to stop, and waits until it has.
pub fn stop(directory: &Path) -> io::Result<bool> {
    if !running(directory) {
        return Ok(false);
    }
    let endpoint = directory.join("endpoint.json");
    let stop = stop_file(directory);
    File::create(&stop)?;
    let until = Instant::now() + PATIENCE;
    // The request is taken by removing it.
    while stop.exists() {
        if Instant::now() > until {
            // The host did not look, so do not leave the request lying.
            fs::remove_file(&stop)?;
            return Ok(false);
        }
        sleep(LOOK);
    }
    // The host removes this as it goes.
    while endpoint.exists() && Instant::now() < until {
        sleep(LOOK);
    }
    let _ = fs::remove_file(phone_file(directory));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rig_ses_002_the_script_leaves_a_person_time_to_leave() {
        // Nothing sets the test's pace here.
        assert_eq!(pace(), Duration::from_secs(3));
    }
}
