//! A session that a terminal and a phone can share. The host is the real one. The
//! provider follows a script and runs nothing.
//!
//! `cargo run -p zrig-host --example demo -- <directory> [milliseconds]`
//! prints one line of JSON with what a phone needs, then serves until Ctrl-C. The
//! script waits that long before each step, 1000 if left out. A directory that was used
//! before goes on with its session.

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use zrig_host::demo;

fn main() -> Result<(), Box<dyn Error>> {
    demo::play_if_asked();
    const USAGE: &str = "usage: demo <directory> [milliseconds between steps]";
    let mut arguments = std::env::args_os().skip(1);
    let directory = PathBuf::from(arguments.next().ok_or(USAGE)?);
    let pace = match arguments.next() {
        Some(pace) => pace.to_str().and_then(|pace| pace.parse().ok()),
        None => Some(1000),
    };
    let pace = Duration::from_millis(pace.ok_or(USAGE)?);
    if arguments.next().is_some() {
        return Err(USAGE.into());
    }
    demo::serve(&directory, pace, |phone| {
        let line = serde_json::to_string(phone).expect("it has only plain values");
        println!("{line}");
        eprintln!(
            "The session is in {}. Press Ctrl-C to stop.",
            directory.display()
        );
    })?;
    Ok(())
}
