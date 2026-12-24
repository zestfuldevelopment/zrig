//! The hosts that `zrig` starts by itself, so that a person needs no directory
//! and no second terminal: one for each session, and one for the demo.

use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::oneshot;
use zrig_host::demo;
use zrig_host::service::{Error, Phone};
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

/// Whether a host has `directory`: from the moment it takes it until it has ended. A
/// killed one leaves its files behind, but not its hold.
pub fn running(directory: &Path) -> bool {
    // Asked only of a directory that a host has had: opening makes one.
    directory.join("lock").exists() && matches!(FsDisk::open(directory), Err(StoreError::InUse(_)))
}

/// Where a phone finds the host of `directory`, if one has said so.
pub fn phone(directory: &Path) -> Option<PathBuf> {
    let file = phone_file(directory);
    // An older one than the endpoint is left over from a host that was killed.
    let is_its_own = made(&file)? >= made(&endpoint(directory))?;
    (is_its_own && running(directory)).then_some(file)
}

/// What a host makes when clients can find it.
fn endpoint(directory: &Path) -> PathBuf {
    directory.join("endpoint.json")
}

fn made(file: &Path) -> Option<SystemTime> {
    fs::metadata(file).and_then(|it| it.modified()).ok()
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
    start(directory, &[SERVE_DEMO.into(), directory.into()], false)
}

pub fn start_session(directory: &Path, phone: bool) -> io::Result<()> {
    let mut arguments = vec![SERVE.into(), directory.into()];
    arguments.extend(phone.then(|| WITH_PHONE.into()));
    start(directory, &arguments, phone)
}

/// Starts a host in `directory` unless one runs there, and returns once clients
/// can find it, and a phone if one may. It goes on after this process has ended.
fn start(directory: &Path, arguments: &[OsString], phone: bool) -> io::Result<()> {
    let parent = directory.parent().expect("it is below the state directory");
    private_directory(parent)?;
    // A killed host leaves its endpoint behind. This one is not told from a new one by
    // its content, but by its time. Looked at before the question whether a host runs:
    // one that comes in between counts either way.
    let old = made(&endpoint(directory));
    let old = old.filter(|_| !running(directory));
    let ready = || {
        let now = made(&endpoint(directory));
        now.is_some() && now != old && (!phone || self::phone(directory).is_some())
    };
    let mut child = spawn(directory, parent, arguments)?;
    let until = Instant::now() + PATIENCE;
    loop {
        let ended = child.try_wait()?;
        if ready() {
            return Ok(());
        }
        let failed = ended.is_some_and(|status| !status.success());
        if failed || Instant::now() > until {
            let said = fs::read_to_string(log_file(directory)).unwrap_or_default();
            let why = match said.lines().last() {
                Some(why) => why,
                None if phone && running(directory) => {
                    "another one runs, and no phone may connect to it"
                }
                None => "it did not say why",
            };
            return Err(io::Error::other(format!("the host did not start: {why}")));
        }
        // It ended because the directory was in use. If that was by a host about to end,
        // or by somebody who only looked, nobody has it now.
        if ended.is_some() && !running(directory) {
            child = spawn(directory, parent, arguments)?;
        }
        sleep(LOOK);
    }
}

/// Always starts one: a second one finds the directory in use and ends.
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

/// Asks the host of `directory` to stop, and waits until it has. False if none runs.
pub fn stop(directory: &Path) -> io::Result<bool> {
    stop_within(directory, PATIENCE)
}

fn stop_within(directory: &Path, patience: Duration) -> io::Result<bool> {
    if !running(directory) {
        return Ok(false);
    }
    let stop = stop_file(directory);
    let until = Instant::now() + patience;
    // The host takes the request by removing it. One that is just starting removes it
    // unread, so it is made again until the host has ended.
    while running(directory) {
        if Instant::now() > until {
            // Do not leave the request lying.
            let _ = fs::remove_file(&stop);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "the host was asked to stop and has not ended yet. `zrig list` shows whether \
                 it still runs",
            ));
        }
        if !stop.exists() {
            File::create(&stop)?;
        }
        sleep(LOOK);
    }
    let _ = fs::remove_file(&stop);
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

    /// A host's directory in a folder of its own.
    fn directory() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("s");
        (root, directory)
    }

    fn wait_for(file: &Path) {
        let until = Instant::now() + PATIENCE;
        while !file.exists() {
            assert!(Instant::now() < until, "{} never came", file.display());
            sleep(Duration::from_millis(5));
        }
    }

    /// RIG-SES-003. A starting host clears what an earlier stop left behind. That can be
    /// the stop that somebody has just asked for.
    #[test]
    fn a_stop_is_not_lost_while_the_host_starts() {
        let (_root, directory) = directory();
        let host = FsDisk::open(&directory).unwrap();
        // It has no endpoint yet.
        assert!(running(&directory));
        let asked = {
            let directory = directory.clone();
            std::thread::spawn(move || stop(&directory))
        };
        let request = stop_file(&directory);
        wait_for(&request);
        fs::remove_file(&request).unwrap();
        wait_for(&request);
        fs::remove_file(&request).unwrap();
        // It has taken the request and is still ending.
        sleep(LOOK * 4);
        assert!(!asked.is_finished());
        drop(host);
        assert!(asked.join().unwrap().unwrap());
        assert!(!request.exists());
        assert!(!stop(&directory).unwrap());
    }

    #[test]
    fn a_host_that_goes_on_is_not_called_stopped() {
        let (_root, directory) = directory();
        let host = FsDisk::open(&directory).unwrap();
        fs::write(endpoint(&directory), "").unwrap();
        fs::write(phone_file(&directory), "").unwrap();
        let why = stop_within(&directory, LOOK * 4).unwrap_err();
        assert!(why.to_string().contains("has not ended yet"), "{why}");
        assert!(phone(&directory).is_some());
        assert!(!stop_file(&directory).exists());
        drop(host);
        assert!(phone(&directory).is_none());
    }

    /// The host that is started here is this test program, which does not know the
    /// arguments and fails.
    #[test]
    fn what_a_killed_host_left_behind_is_not_taken_for_a_new_one() {
        let (_root, directory) = directory();
        drop(FsDisk::open(&directory).unwrap());
        fs::write(phone_file(&directory), "").unwrap();
        fs::write(endpoint(&directory), "").unwrap();
        let old = File::options().write(true).open(phone_file(&directory));
        let earlier = SystemTime::now() - Duration::from_secs(60);
        old.unwrap().set_modified(earlier).unwrap();
        assert!(!running(&directory));
        let why = start_session(&directory, false).unwrap_err();
        assert!(why.to_string().contains("did not start"), "{why}");

        // The next host has its endpoint, and has not yet said where a phone finds it.
        let _host = FsDisk::open(&directory).unwrap();
        assert!(phone(&directory).is_none());
        tell_the_phone(&directory, b"{}").unwrap();
        assert!(phone(&directory).is_some());
    }
}
