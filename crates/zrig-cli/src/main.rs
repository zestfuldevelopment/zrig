//! The `zrig` command.

mod attach;
mod background;
mod hold;
mod projects;
mod providers;
mod sessions;

use std::ffi::OsString;
use std::io::{self, BufReader, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use background::NoPhone;
use zrig_core::proto::{CommandId, SessionId};
use zrig_terminal::{Here, Session};

const USAGE: &str = "usage: zrig --provider <name> [<option>...] [--plain]
       zrig [<option>...] [--plain]
       zrig new --provider <name> [<option>...] [--plain]
       zrig stop [--yes] [<folder>]
       zrig phone [<folder>]
       zrig list
       zrig move <old folder>
       zrig demo [--plain]
       zrig demo stop
       zrig demo phone
       zrig attach <session directory> [--plain]

  zrig --provider codex
           work with Codex in this folder. The folder keeps its session, so
           from then on `zrig` alone returns to it. Ctrl-Q leaves the view,
           and the session goes on
  new      start over in this folder, also with another provider. The older
           session stays on this computer
  stop     end the host of this folder's session, or of another folder's. The
           session is kept
  list     show every session: whether it runs, its provider, its folder and
           its number there
  move     after a folder was renamed: go on with its session here. Asks first
           if another folder has the old name now
  phone    say which file tells a phone how to reach this folder's session
  demo     see a scripted session. No AI takes part, and nothing is run
  attach   follow and answer the session of another host on this computer

options:
  --mode     what the provider may do. The session keeps it
             reads_and_edits: it reads files by itself, also outside the project,
             and asks before each edit. An older session gets this only after a
             yes at a terminal, and a new one with --yes only by its name.
             On a Mac only by its name: a command can then see other
             programs' command lines and variables
             edits: it asks before each edit, and zrig refuses all its commands
  --program  the whole path of the provider's program, if it is not on PATH
             or is inside the project. The session keeps it
  --phone    let a phone on this computer connect, until the host stops
  --yes      start the provider without the question that waits for Enter, for a
             script. It answers no other question
             After `stop`: end the host also if another folder has replaced the
             session's own. It ends that host and does nothing else
  --plain    append-only output, answered with typed commands; used by itself
             when input or output is not a terminal";

#[derive(Debug, Default, PartialEq, Eq)]
struct Go {
    provider: Option<String>,
    mode: Option<String>,
    program: Option<PathBuf>,
    phone: bool,
    /// Start the provider without waiting for Enter.
    yes: bool,
}

impl Go {
    /// The mode that somebody has named, if there is one of this name.
    fn mode(&self) -> Option<sessions::Mode> {
        sessions::Mode::named(self.mode.as_deref()?)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Go(Go),
    New(Go),
    /// Whether also if another folder has replaced that one.
    Stop(Option<PathBuf>, bool),
    Phone(Option<PathBuf>),
    List,
    Move(PathBuf),
    Demo,
    StopDemo,
    DemoPhone,
    Attach(PathBuf),
    Help,
}

/// The command, and whether plain output is asked for.
fn parse(mut args: Vec<OsString>) -> Option<(Command, bool)> {
    let plain = args.last().is_some_and(|last| last == "--plain");
    if plain {
        args.pop();
    }
    let words: Vec<&str> = args.iter().map(|it| it.to_str().unwrap_or("")).collect();
    let shows = match *words.as_slice() {
        ["demo"] => Some(Command::Demo),
        ["attach", _] => Some(Command::Attach((&args[1]).into())),
        [] => Some(Command::Go(Go::default())),
        [first, ..] if first.starts_with("--") && first != "--help" => go(&args).map(Command::Go),
        ["new", ..] => go(&args[1..]).map(Command::New),
        _ => None,
    };
    if let Some(command) = shows {
        return Some((command, plain));
    }
    if let ["stop", "--yes", rest @ ..] = words.as_slice()
        && !plain
        && rest.len() < 2
        && !rest.iter().any(|word| word.starts_with("--"))
    {
        let folder = args.get(2).map(PathBuf::from);
        return Some((Command::Stop(folder, true), false));
    }
    // An option is never the name of a folder. `./--name` is one.
    if words.get(1).is_some_and(|word| word.starts_with("--")) {
        return None;
    }
    let folder = |at: usize| args.get(at).map(PathBuf::from);
    let command = match *words.as_slice() {
        ["stop"] | ["stop", _] => Command::Stop(folder(1), false),
        ["phone"] | ["phone", _] => Command::Phone(folder(1)),
        ["list"] => Command::List,
        ["move", _] => Command::Move((&args[1]).into()),
        ["demo", "stop"] => Command::StopDemo,
        ["demo", "phone"] => Command::DemoPhone,
        ["--help" | "-h" | "help"] => Command::Help,
        _ => return None,
    };
    (!plain).then_some((command, false))
}

/// Each option once, in any order.
fn go(args: &[OsString]) -> Option<Go> {
    let mut go = Go::default();
    let mut args = args.iter();
    while let Some(option) = args.next() {
        match option.to_str()? {
            "--phone" if !go.phone => go.phone = true,
            "--yes" if !go.yes => go.yes = true,
            "--provider" if go.provider.is_none() => {
                go.provider = Some(args.next()?.to_str()?.to_owned());
            }
            "--mode" if go.mode.is_none() => go.mode = Some(args.next()?.to_str()?.to_owned()),
            "--program" if go.program.is_none() => go.program = Some(args.next()?.into()),
            _ => return None,
        }
    }
    Some(go)
}

fn main() -> ExitCode {
    // Before anything else, so that an update from now on counts.
    hold::this_zrig();
    // First: a process started as the scripted provider plays and ends here.
    zrig_host::demo::play_if_asked();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(ended) = background::serve(&args) {
        return ended;
    }
    let Some((command, plain)) = parse(args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let done = match command {
        Command::Go(go) => projects::go(go, plain),
        Command::New(go) => projects::new(go, plain),
        Command::Stop(folder, yes) => projects::stop(folder.as_deref(), yes),
        Command::Phone(folder) => projects::phone(folder.as_deref()),
        Command::List => projects::list(),
        Command::Move(old) => projects::move_here(&old),
        Command::Demo => demo(plain),
        Command::StopDemo => stop_demo(),
        Command::DemoPhone => demo_phone(),
        // Who started that host is not known, so no command is named.
        Command::Attach(directory) => attach(&directory, plain, Here::default(), attached_left),
        Command::Help => writeln!(io::stdout(), "{USAGE}"),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        // The reader of a pipe went away, for example `| head`.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("zrig: {e}");
            ExitCode::FAILURE
        }
    }
}

fn demo(plain: bool) -> io::Result<()> {
    let directory = background::demo_directory()?;
    background::start_demo(&directory)?;
    // Said in words, because what the script shows looks like real work.
    eprintln!("zrig: the provider is scripted. No AI takes part, and nothing is run.");
    let here = Here {
        start_over: Some(("zrig demo stop".into(), "zrig demo".into())),
        ..Here::default()
    };
    attach(&directory, plain, here, demo_left)?;
    // To standard error, so that redirected output holds only the session.
    projects::tell(&demo_left(&directory));
    Ok(())
}

fn demo_left(directory: &Path) -> String {
    background::left(
        directory,
        "zrig: the session goes on. `zrig demo` returns to it; `zrig demo stop` ends its host.",
        || "zrig: the host of this session has ended. `zrig demo` starts it again.",
    )
}

fn attached_left(directory: &Path) -> String {
    background::left(
        directory,
        "zrig: the session goes on.",
        || "zrig: the host of this session has ended.",
    )
}

fn stop_demo() -> io::Result<()> {
    say_stopped(background::stop(&background::demo_directory()?)?)
}

fn say_stopped(was_running: bool) -> io::Result<()> {
    let words = if was_running {
        "stopped"
    } else {
        "no host is running"
    };
    writeln!(io::stdout(), "zrig: {words}")
}

fn demo_phone() -> io::Result<()> {
    let file = match background::phone(&background::demo_directory()?)? {
        Ok(file) => file,
        Err(NoPhone::NoHost | NoPhone::Stopping) => {
            return Err(io::Error::other(
                "no host is running; `zrig demo` starts one",
            ));
        }
        Err(NoPhone::Starting | NoPhone::NotAllowed) => {
            return Err(io::Error::other(
                "the host has not said where a phone finds it. Try again in a moment",
            ));
        }
    };
    writeln!(io::stdout(), "{}", file.display())
}

/// `left` says what became of the session in this directory, once a view of it has ended.
/// It is also asked if the view is ended from outside.
fn attach(
    directory: &Path,
    force_plain: bool,
    here: Here,
    left: impl FnOnce(&Path) -> String + Send + 'static,
) -> io::Result<()> {
    let (mut session, id) = attach::Attached::find(directory)?;
    let directory = directory.to_owned();
    run(&mut session, id, force_plain, here, move || {
        left(&directory)
    })
}

fn command_id() -> CommandId {
    let id = uuid::Uuid::new_v4().to_string();
    id.parse().expect("a hyphenated UUID is a valid ID")
}

fn run(
    session: &mut dyn Session,
    id: SessionId,
    force_plain: bool,
    here: Here,
    left: impl FnOnce() -> String + Send + 'static,
) -> io::Result<()> {
    if !force_plain && zrig_terminal::can_be_interactive() {
        return zrig_terminal::interactive(session, id, here, command_id);
    }
    say_on_interrupt(left)?;
    let width = width(io::stdout().is_terminal(), crossterm::terminal::size);
    zrig_terminal::plain(
        session,
        id,
        here,
        BufReader::new(io::stdin()),
        &mut io::stdout().lock(),
        width,
        // A session goes on by itself, so it is followed until detached.
        None,
        command_id,
    )
}

/// Plain mode leaves the terminal as it is, so `Ctrl-C` reaches the process and
/// would end it without a word. From now on it says `words` first, and ends as an
/// interrupted program does.
fn say_on_interrupt(words: impl FnOnce() -> String + Send + 'static) -> io::Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    // Listening before this returns, so that no interrupt falls between.
    let mut interrupted = {
        let _inside = runtime.enter();
        #[cfg(unix)]
        let listener = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
        #[cfg(windows)]
        let listener = tokio::signal::windows::ctrl_c()?;
        listener
    };
    std::thread::spawn(move || {
        if runtime.block_on(interrupted.recv()).is_some() {
            // Nothing to do if nobody reads it.
            let _ = writeln!(io::stderr(), "\n{}", words());
            std::process::exit(130);
        }
    });
    Ok(())
}

/// The width that redirected output wraps to: the window's if there is one, and
/// a fixed one for a file. The window is asked only when there is one: with no
/// terminal at all, asking runs `tput`.
fn width(terminal: bool, size: impl FnOnce() -> io::Result<(u16, u16)>) -> u16 {
    match terminal.then(size) {
        Some(Ok((columns, _))) => columns,
        _ => 80,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Option<(Command, bool)> {
        parse(line.split_whitespace().map(OsString::from).collect())
    }

    #[test]
    fn rig_ses_003_every_command_is_read_as_the_help_says() {
        let go = |provider: Option<&str>, program: Option<&str>, phone| {
            Command::Go(Go {
                provider: provider.map(str::to_owned),
                program: program.map(PathBuf::from),
                phone,
                yes: false,
                mode: None,
            })
        };
        let yes = Command::Go(Go {
            yes: true,
            ..Go::default()
        });
        let in_mode = |mode: &str| {
            Command::Go(Go {
                mode: Some(mode.to_owned()),
                yes: true,
                ..Go::default()
            })
        };
        let a = || PathBuf::from("a");
        let new = |provider: Option<&str>| {
            Command::New(Go {
                provider: provider.map(str::to_owned),
                ..Go::default()
            })
        };
        for (line, command, plain) in [
            ("", go(None, None, false), false),
            ("--plain", go(None, None, false), true),
            ("--phone", go(None, None, true), false),
            ("--yes", yes, false),
            ("--yes --mode edits", in_mode("edits"), false),
            // Whether there is such a mode is not for the reader of the line.
            ("--mode other --yes", in_mode("other"), false),
            ("--provider codex", go(Some("codex"), None, false), false),
            (
                "--phone --program /p --provider codex --plain",
                go(Some("codex"), Some("/p"), true),
                true,
            ),
            ("new --provider codex --plain", new(Some("codex")), true),
            ("new", new(None), false),
            ("stop", Command::Stop(None, false), false),
            ("stop a", Command::Stop(Some(a()), false), false),
            ("stop --yes", Command::Stop(None, true), false),
            ("stop --yes a", Command::Stop(Some(a()), true), false),
            ("phone", Command::Phone(None), false),
            ("phone a", Command::Phone(Some(a())), false),
            ("list", Command::List, false),
            ("move a", Command::Move(a()), false),
            ("demo", Command::Demo, false),
            ("demo --plain", Command::Demo, true),
            ("demo stop", Command::StopDemo, false),
            ("demo phone", Command::DemoPhone, false),
            ("attach a --plain", Command::Attach(a()), true),
            ("--help", Command::Help, false),
        ] {
            assert_eq!(parsed(line), Some((command, plain)), "{line}");
        }
        for line in [
            "codex",
            "--provider",
            "--provider codex --provider codex",
            "--program",
            "--mode",
            "--mode edits --mode edits",
            "--phone --phone",
            "--yes --yes",
            "stop a --yes",
            "stop --yes --yes",
            "phone --yes",
            "--provider codex stop",
            "--provider codex new",
            "new codex",
            "new --provider",
            "stop --plain",
            "stop a b",
            "move",
            "demo a",
            "demo --provider codex",
            "attach",
            "list a",
        ] {
            assert_eq!(parsed(line), None, "{line}");
        }
    }

    #[test]
    fn rig_plat_001_no_window_is_asked_for_its_size_without_a_terminal() {
        assert_eq!(width(false, || panic!("asked")), 80);
        assert_eq!(width(true, || Ok((120, 40))), 120);
        assert_eq!(width(true, || Err(io::ErrorKind::Other.into())), 80);
    }
}
