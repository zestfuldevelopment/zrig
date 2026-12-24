//! Drives Codex through `codex app-server` over standard input and output.
//!
//! The wire format is JSON-RPC without the `jsonrpc` field, one message per
//! line. Observed behavior and its limits are in `docs/providers/codex.md`.

mod capabilities;
mod connection;

pub use capabilities::{READING_HOSTS, TESTED_HOST, TESTED_HOSTS, TESTED_VERSION};
pub use connection::REVIEW_EVENTS;

use std::ffi::OsString;
use zrig_provider::{
    ApprovalPosture, Callback, CapabilityRecord, Connection, LaunchSpec, OpenSession, Provider,
    ProviderSessionId, RunId, current_host,
};

#[derive(Clone, Debug)]
pub struct Codex {
    /// The `codex` executable. Found on `PATH` when it is a bare name.
    pub program: OsString,
    /// Where it runs, as [`current_host`] writes it.
    pub host: String,
    /// Opens a session even if Codex runs commands without asking and nothing shows that
    /// its sandbox holds them. Only to find out what a version does, never for a person.
    pub examines: bool,
}

/// Codex can run these without asking and outside its sandbox, so what it has read could
/// leave with them. They are off for zrig's sessions, whatever the person's own settings
/// say, and those stay as they are. `connection` opens a session only if Codex says that
/// each of them is off.
const OFF: [&str; 5] = [
    "web_search=\"disabled\"",
    // Mail or files that the person has connected to ChatGPT.
    "features.apps=false",
    // They can bring apps and servers of their own.
    "features.plugins=false",
    "features.image_generation=false",
    // The older name for apps. In the person's settings it would win.
    "features.connectors=false",
];

impl Default for Codex {
    fn default() -> Self {
        Self {
            program: "codex".into(),
            host: current_host(),
            examines: false,
        }
    }
}

impl Provider for Codex {
    /// The version is the tested one until Codex has said its own.
    fn capabilities(&self) -> CapabilityRecord {
        CapabilityRecord {
            host: self.host.clone(),
            ..capabilities::record()
        }
    }

    /// It reads by itself only where the tests with the real Codex showed that its sandbox
    /// holds commands.
    fn can_run(&self, approvals: ApprovalPosture) -> bool {
        match approvals {
            ApprovalPosture::AskFirst => true,
            ApprovalPosture::AskToEdit => READING_HOSTS.contains(&self.host.as_str()),
            ApprovalPosture::ProviderDefault => false,
        }
    }

    // Codex applies its own trust list to a directory's hooks and settings, so
    // `trusted_workspace` needs nothing here.
    fn launch(&self, open: &OpenSession, _callback: Option<&Callback>) -> Option<LaunchSpec> {
        let mut args = ["app-server", "--listen", "stdio://"]
            .map(OsString::from)
            .to_vec();
        args.extend(OFF.into_iter().flat_map(|off| ["-c".into(), off.into()]));
        Some(LaunchSpec {
            program: self.program.clone(),
            args,
            cwd: open.cwd.clone(),
            // The last six are for Windows, which has not been probed.
            pass_env: [
                "PATH",
                "HOME",
                "USER",
                "SHELL",
                "LANG",
                "TMPDIR",
                "CODEX_HOME",
                "USERPROFILE",
                "APPDATA",
                "LOCALAPPDATA",
                "SystemRoot",
                "PATHEXT",
                "TEMP",
            ]
            .map(str::to_owned)
            .to_vec(),
            set_env: Vec::new(),
        })
    }

    /// `inherit` and `exclude` in the person's `shell_environment_policy` come before `set`.
    /// Only `include_only` comes after it. Observed with 0.179.0.
    fn hand_on(&self, name: &str, value: &str) -> Vec<OsString> {
        let set = format!("shell_environment_policy.set.{name}={value}");
        vec!["-c".into(), set.into()]
    }

    /// Codex adds it after all of its filters.
    fn sign(&self, session: &ProviderSessionId) -> Option<(String, String)> {
        Some(("CODEX_THREAD_ID".into(), session.to_string()))
    }

    fn connect(&self, run: RunId, open: &OpenSession) -> Box<dyn Connection> {
        Box::new(connection::CodexConnection::new(
            run,
            open.clone(),
            capabilities::record(),
            self.host.clone(),
            self.examines,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RIG-LIFE-001: the host finds by them what Codex has left behind.
    #[test]
    fn every_command_gets_the_name_of_the_run_and_the_sign_of_the_session() {
        let handed = Codex::default().hand_on("NAME", "run-1");
        assert_eq!(handed, ["-c", "shell_environment_policy.set.NAME=run-1"]);
        let sign = Codex::default().sign(&"thread".into());
        assert_eq!(sign, Some(("CODEX_THREAD_ID".into(), "thread".into())));
    }
}
