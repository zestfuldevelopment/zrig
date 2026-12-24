//! The program Claude Code starts for the side channel: the probe itself, run
//! again. It copies its standard streams to and from the probe's host. It stands
//! in for zrig's own, over loopback so that it is built on every system, and
//! guards nothing.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::{process, thread};

/// The first argument that makes the probe this program.
pub const ARGUMENT: &str = "__side";

pub fn run(address: &str) -> ! {
    let mut from_host = TcpStream::connect(address).expect("the probe's host");
    let mut to_host = from_host.try_clone().expect("a second handle");
    thread::spawn(move || {
        let _ = io::copy(&mut io::stdin().lock(), &mut to_host);
        process::exit(0);
    });
    let mut out = io::stdout().lock();
    let mut bytes = [0; 4096];
    while let Ok(read @ 1..) = from_host.read(&mut bytes) {
        if out.write_all(&bytes[..read]).and(out.flush()).is_err() {
            break;
        }
    }
    // Claude Code would start this again if it ended.
    loop {
        thread::park();
    }
}
