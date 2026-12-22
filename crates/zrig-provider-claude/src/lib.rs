//! Drives Claude Code through `claude -p` with stream-json input and output.
//!
//! Permission requests arrive on the host's callback endpoint, where Claude
//! Code calls the tool named by `--permission-prompt-tool` over MCP. Observed
//! behavior and its limits are in `docs/providers/claude-code.md`.

mod capabilities;
mod connection;
mod mcp;

pub use capabilities::{TESTED_HOST, TESTED_VERSION};

use std::ffi::OsString;
use zrig_provider::{
    ApprovalPosture, Callback, CapabilityRecord, Connection, Exit, LaunchSpec, OpenSession,
    Provider, RunId, SignIn, current_host,
};

/// Holds [`Callback::token`] in the child's environment.
pub const TOKEN_VARIABLE: &str = "ZRIG_CALLBACK_TOKEN";

/// How long Claude Code waits for one permission call. Without this it gives up
/// after about a minute.
const PROMPT_TIMEOUT_MS: u64 = 24 * 60 * 60 * 1000;

/// Copied from the host environment. Variables that describe an enclosing agent
/// session are left behind.
const PASS_ENV: &[&str] = &[
    // Process basics.
    "HOME",
    "PATH",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "TERM",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "SystemRoot",
    "SystemDrive",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "TEMP",
    "TMP",
    "PATHEXT",
    "ComSpec",
    // Network.
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    // The user's own choice of sign-in. The host passes these through and never
    // reads or stores their values.
    "CLAUDE_CONFIG_DIR",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

#[derive(Clone, Debug)]
pub struct ClaudeCode {
    /// The unmodified `claude` executable. Found on `PATH` when it is a bare
    /// name.
    pub program: OsString,
    /// Passed as `--model`. `None` leaves the user's choice.
    pub model: Option<String>,
    /// Where it runs, as [`current_host`] writes it.
    pub host: String,
}

impl Default for ClaudeCode {
    fn default() -> Self {
        Self {
            program: "claude".into(),
            model: None,
            host: current_host(),
        }
    }
}

impl ClaudeCode {
    fn spec(&self, args: Vec<OsString>, cwd: std::path::PathBuf) -> LaunchSpec {
        LaunchSpec {
            program: self.program.clone(),
            args,
            cwd,
            pass_env: PASS_ENV.iter().map(|name| (*name).to_owned()).collect(),
            set_env: Vec::new(),
        }
    }
}

impl Provider for ClaudeCode {
    fn capabilities(&self) -> CapabilityRecord {
        capabilities::record()
    }

    fn needs_callback(&self) -> bool {
        true
    }

    // Never `--bare`, which cannot use a subscription sign-in, and never a mode
    // that skips prompts.
    fn launch(&self, open: &OpenSession, callback: Option<&Callback>) -> Option<LaunchSpec> {
        let mut args: Vec<String> = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--replay-user-messages",
        ]
        .map(str::to_owned)
        .to_vec();
        if open.approvals == ApprovalPosture::AskFirst {
            args.extend(["--permission-mode".into(), "manual".into()]);
        }
        // `claude -p` shows no trust prompt and would otherwise run a
        // directory's hooks.
        args.push("--setting-sources".into());
        if open.trusted_workspace {
            args.push("user,project,local".into());
        } else {
            args.extend(["user".into(), "--strict-mcp-config".into()]);
        }
        // The `=` form keeps a value that starts with a dash from being read as
        // another flag.
        if let Some(model) = &self.model {
            args.push(format!("--model={model}"));
        }
        if let Some(session) = &open.resume {
            args.push(format!("--resume={session}"));
        }
        // Without a callback, Claude Code refuses whatever needs permission.
        if let Some(callback) = callback {
            args.extend([
                "--permission-prompt-tool".into(),
                mcp::PROMPT_TOOL.into(),
                "--mcp-config".into(),
                mcp::config(&callback.url, TOKEN_VARIABLE, PROMPT_TIMEOUT_MS),
            ]);
        }
        let args = args.into_iter().map(OsString::from).collect();
        let mut spec = self.spec(args, open.cwd.clone());
        if let Some(callback) = callback {
            spec.set_env
                .push((TOKEN_VARIABLE.into(), callback.token.clone()));
        }
        Some(spec)
    }

    fn sign_in_check(&self) -> Option<LaunchSpec> {
        let args = ["auth", "status", "--json"].map(OsString::from).to_vec();
        // Away from any project, whose settings could change the answer.
        Some(self.spec(args, std::env::temp_dir()))
    }

    // The reply also holds an email address and organisation. Take only the
    // state. The command exits 1 when signed out.
    fn sign_in_state(&self, _exit: Exit, stdout: &[u8]) -> SignIn {
        let Ok(status) = serde_json::from_slice::<serde_json::Value>(stdout) else {
            return SignIn::Unknown;
        };
        match status["loggedIn"].as_bool() {
            Some(true) => SignIn::SignedIn,
            Some(false) => SignIn::SignedOut,
            None => SignIn::Unknown,
        }
    }

    fn connect(&self, run: RunId, open: &OpenSession) -> Box<dyn Connection> {
        Box::new(connection::ClaudeConnection::new(
            run,
            open.clone(),
            capabilities::record(),
            self.host.clone(),
        ))
    }
}
