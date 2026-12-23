//! The `zrig` command.

mod attach;
mod demo;

use std::io::{self, BufReader, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use zrig_core::proto::{CommandId, SessionId};
use zrig_terminal::Session;

const USAGE: &str = "usage: zrig attach <session directory> [--plain]
       zrig demo [--plain]

  attach   follow and answer the session of a host running on this computer;
           Ctrl-Q leaves it running, and attaching again continues it
  demo     drive a simulated session: no provider, no network, nothing run
  --plain  append-only output, answered with typed commands; used by itself
           when input or output is not a terminal";

enum Command {
    Attach(PathBuf),
    Demo,
}

fn main() -> ExitCode {
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let force_plain = args.len() > 1 && args.last().is_some_and(|a| a == "--plain");
    if force_plain {
        args.pop();
    }
    let command = match args.as_slice() {
        [word] if word == "demo" => Command::Demo,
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
        Command::Demo => {
            let mut session = demo::Demo::new();
            let id = session.id();
            // The demo only moves when answered, so end of input ends it.
            let idle_exit = Some(Duration::from_millis(100));
            run(&mut session, id, force_plain, idle_exit)
        }
        Command::Attach(directory) => attach::Attached::find(&directory)
            // A session goes on by itself, so it is followed until detached.
            .and_then(|(mut session, id)| run(&mut session, id, force_plain, None)),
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

fn command_id() -> CommandId {
    let id = uuid::Uuid::new_v4().to_string();
    id.parse().expect("a hyphenated UUID is a valid ID")
}

fn run(
    session: &mut dyn Session,
    id: SessionId,
    force_plain: bool,
    idle_exit: Option<Duration>,
) -> io::Result<()> {
    if !force_plain && zrig_terminal::can_be_interactive() {
        return zrig_terminal::interactive(session, id, command_id);
    }
    // Wrap to the window if there is one; a file gets a fixed width.
    let width = match crossterm::terminal::size() {
        Ok((columns, _)) if io::stdout().is_terminal() => columns,
        _ => 80,
    };
    zrig_terminal::plain(
        session,
        id,
        BufReader::new(io::stdin()),
        &mut io::stdout().lock(),
        width,
        idle_exit,
        command_id,
    )
}
