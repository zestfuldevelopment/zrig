//! Sign-in state from `claude auth status --json`.
//!
//! The command also reports the account's email and organisation. Only the
//! fields below are kept, and its output is never logged or returned.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::launch::Environment;

const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    pub logged_in: bool,
    /// `none`, `claude.ai`, `oauth_token`, `api_key`, `api_key_helper` or
    /// `third_party`.
    pub method: String,
    pub api_provider: Option<String>,
}

pub fn parse(json: &[u8]) -> Option<SignIn> {
    let value: Value = serde_json::from_slice(json).ok()?;
    Some(SignIn {
        logged_in: value.get("loggedIn")?.as_bool()?,
        method: value.get("authMethod")?.as_str()?.to_owned(),
        api_provider: value
            .get("apiProvider")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

/// Runs the status command. It exits 1 when signed out, which is not an error
/// here.
pub fn status(program: &Path, cwd: &Path, env: &Environment) -> io::Result<SignIn> {
    let mut child = Command::new(program)
        .args(["auth", "status", "--json"])
        .current_dir(cwd)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let reader = thread::spawn(move || {
        let mut output = Vec::new();
        stdout.read_to_end(&mut output).map(|_| output)
    });
    let deadline = Instant::now() + TIMEOUT;
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::new(io::ErrorKind::TimedOut, "auth status hung"));
        }
        thread::sleep(Duration::from_millis(20));
    }
    let output = reader
        .join()
        .map_err(|_| io::Error::other("reading auth status failed"))??;
    parse(&output)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "auth status was not understood"))
}
