//! The `zrig` command.

mod attach;
mod background;

use std::io::{self, BufReader, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use zrig_core::proto::{CommandId, SessionId};
use zrig_terminal::Session;

const USAGE: &str = "usage: zrig [--plain]
       zrig stop
       zrig phone
       zrig attach <session directory> [--plain]

  zrig     go to your session, starting its host if none runs. For now the
           provider is scripted: it shows a turn and asks for an approval,
           and runs nothing. Ctrl-Q leaves; zrig again continues
  stop     end the host that zrig started. The session is kept
  phone    say which file tells a phone how to reach that host
  attach   follow and answer the session of another host on this computer
  --plain  append-only output, answered with typed commands; used by itself
           when input or output is not a terminal";

enum Command {
    Go,
    Stop,
    Phone,
    Attach(PathBuf),
}

fn main() -> ExitCode {
    // First: a process started as the scripted provider plays and ends here.
    zrig_host::demo::play_if_asked();
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let [word, directory] = args.as_slice()
        && word == background::SERVE
    {
        return background::serve(Path::new(directory));
    }
    let force_plain = args.last().is_some_and(|a| a == "--plain");
    if force_plain {
        args.pop();
    }
    let command = match args.as_slice() {
        [] => Command::Go,
        [word] if word == "stop" && !force_plain => Command::Stop,
        [word] if word == "phone" && !force_plain => Command::Phone,
        [word, directory] if word == "attach" => Command::Attach(directory.into()),
        [word] if word == "--help" || word == "-h" || word == "help" => {
            let _ = writeln!(io::stdout(), "{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let done = match command {
        Command::Go => go(force_plain),
        Command::Stop => stop(),
        Command::Phone => phone(),
        Command::Attach(directory) => attach(&directory, force_plain, "zrig: the session goes on."),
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

const GOES_ON: &str = "zrig: the session goes on. `zrig` returns to it; `zrig stop` ends its host.";

fn go(force_plain: bool) -> io::Result<()> {
    let directory = background::directory()?;
    background::start(&directory)?;
    // Said in words, because what the script shows looks like real work.
    eprintln!("zrig: the provider is scripted. No AI takes part, and nothing is run.");
    attach(&directory, force_plain, GOES_ON)?;
    // To standard error, so that redirected output holds only the session.
    eprintln!("{GOES_ON}");
    Ok(())
}

fn stop() -> io::Result<()> {
    let words = match background::stop(&background::directory()?)? {
        true => "stopped",
        false => "no host is running",
    };
    writeln!(io::stdout(), "zrig: {words}")
}

fn phone() -> io::Result<()> {
    let found = background::phone(&background::directory()?);
    let Some(file) = found else {
        return Err(io::Error::other("no host is running; `zrig` starts one"));
    };
    writeln!(io::stdout(), "{}", file.display())
}

/// `goes_on` is what is said if the view is ended from outside.
fn attach(directory: &Path, force_plain: bool, goes_on: &'static str) -> io::Result<()> {
    let (mut session, id) = attach::Attached::find(directory)?;
    run(&mut session, id, force_plain, goes_on)
}

fn command_id() -> CommandId {
    let id = uuid::Uuid::new_v4().to_string();
    id.parse().expect("a hyphenated UUID is a valid ID")
}

fn run(
    session: &mut dyn Session,
    id: SessionId,
    force_plain: bool,
    goes_on: &'static str,
) -> io::Result<()> {
    if !force_plain && zrig_terminal::can_be_interactive() {
        return zrig_terminal::interactive(session, id, command_id);
    }
    say_on_interrupt(goes_on)?;
    let width = width(io::stdout().is_terminal(), crossterm::terminal::size);
    zrig_terminal::plain(
        session,
        id,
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
fn say_on_interrupt(words: &'static str) -> io::Result<()> {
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
            let _ = writeln!(io::stderr(), "\n{words}");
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

    #[test]
    fn rig_plat_001_no_window_is_asked_for_its_size_without_a_terminal() {
        assert_eq!(width(false, || panic!("asked")), 80);
        assert_eq!(width(true, || Ok((120, 40))), 120);
        assert_eq!(width(true, || Err(io::ErrorKind::Other.into())), 80);
    }
}
