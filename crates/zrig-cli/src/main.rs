//! The `zrig` command.

mod demo;

use std::io::{self, BufReader, IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;

use zrig_core::proto::CommandId;

const USAGE: &str = "usage: zrig demo [--plain]

  demo     drive a simulated session: no provider, no network, nothing run
  --plain  append-only output, answered with typed commands; used by itself
           when input or output is not a terminal

Attaching to a session host is not available yet.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let force_plain = match args.as_slice() {
        ["demo"] => false,
        ["demo", "--plain"] => true,
        ["--help" | "-h" | "help"] => {
            let _ = writeln!(io::stdout(), "{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match run(force_plain) {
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

fn run(force_plain: bool) -> io::Result<()> {
    let mut session = demo::Demo::new();
    let id = session.id();
    if !force_plain && zrig_terminal::can_be_interactive() {
        return zrig_terminal::interactive(&mut session, id, command_id);
    }
    // Wrap to the window if there is one; a file gets a fixed width.
    let width = match crossterm::terminal::size() {
        Ok((columns, _)) if io::stdout().is_terminal() => columns,
        _ => 80,
    };
    zrig_terminal::plain(
        &mut session,
        id,
        BufReader::new(io::stdin()),
        &mut io::stdout().lock(),
        width,
        // The demo only moves when answered, so end of input ends it.
        Some(Duration::from_millis(100)),
        command_id,
    )
}
