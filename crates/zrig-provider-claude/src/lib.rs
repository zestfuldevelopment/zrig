//! Drives Claude Code through `claude -p` with stream-json input and output.
//!
//! Permission requests arrive on the host's callback endpoint, where Claude
//! Code calls the tool named by `--permission-prompt-tool` over MCP. Observed
//! behavior and its limits are in `docs/providers/claude-code.md`.

mod access;
mod capabilities;
mod connection;
mod mcp;

pub use access::{Resolve, resolve_path};
pub use capabilities::{TESTED_HOST, TESTED_VERSION};

use std::ffi::OsString;
use std::path::PathBuf;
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
    // Supported cloud providers, by the variables their pages name. Commands
    // the model runs see them, as they do under `claude` in a terminal.
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_SKIP_BEDROCK_AUTH",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_SKIP_MANTLE_AUTH",
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_BEDROCK_MANTLE_BASE_URL",
    "ANTHROPIC_BEDROCK_REGION_PREFIX",
    "ANTHROPIC_BEDROCK_SERVICE_TIER",
    "ANTHROPIC_SMALL_FAST_MODEL_AWS_REGION",
    "AWS_REGION",
    "AWS_DEFAULT_REGION",
    "AWS_PROFILE",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "AWS_BEARER_TOKEN_BEDROCK",
    "AWS_CONFIG_FILE",
    "AWS_SHARED_CREDENTIALS_FILE",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_SKIP_ANTHROPIC_AWS_AUTH",
    "ANTHROPIC_AWS_API_KEY",
    "ANTHROPIC_AWS_BASE_URL",
    "ANTHROPIC_AWS_WORKSPACE_ID",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_SKIP_VERTEX_AUTH",
    "ANTHROPIC_VERTEX_BASE_URL",
    "ANTHROPIC_VERTEX_PROJECT_ID",
    "CLOUD_ML_REGION",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "GOOGLE_CLOUD_PROJECT",
    "GCLOUD_PROJECT",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_SKIP_FOUNDRY_AUTH",
    "ANTHROPIC_FOUNDRY_API_KEY",
    "ANTHROPIC_FOUNDRY_AUTH_TOKEN",
    "ANTHROPIC_FOUNDRY_BASE_URL",
    "ANTHROPIC_FOUNDRY_RESOURCE",
    // Cloud providers often need their own model names.
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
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
    /// Follows the links in a path Claude Code wants to write, to tell where it
    /// leads and whether that is Claude Code's own configuration. The adapter's
    /// one use of the file system.
    ///
    /// The default follows nothing, so every file edit is unknown. A host that
    /// runs Claude Code on its own machine sets [`resolve_path`]. A host that
    /// runs it elsewhere cannot use that one: this machine's files are not the
    /// ones being written.
    pub resolve: Resolve,
    /// Where Claude Code's configuration is, if not only in `.claude`.
    pub config_dirs: Vec<PathBuf>,
    /// The user's own Claude directory. Edits to the plan and memory files in
    /// it are ordinary file edits; `None` makes no such exception.
    pub user_dir: Option<PathBuf>,
}

impl Default for ClaudeCode {
    fn default() -> Self {
        Self {
            program: "claude".into(),
            model: None,
            host: current_host(),
            resolve: |_| None,
            config_dirs: configured().into_iter().collect(),
            user_dir: configured().or_else(|| {
                let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
                std::env::var_os(home).map(|home| PathBuf::from(home).join(".claude"))
            }),
        }
    }
}

/// The directory `CLAUDE_CONFIG_DIR` names.
fn configured() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from)
}

impl ClaudeCode {
    fn spec(&self, args: Vec<OsString>, cwd: PathBuf) -> LaunchSpec {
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
        // zrig's choice for now: a workflow's agents make calls that the stream
        // never shows, so nobody could be asked about them. The setting, because
        // the `env` of a user's or a project's settings can unset the variable.
        let mut settings = serde_json::json!({"disableWorkflows": true});
        if callback.is_some() && open.approvals == ApprovalPosture::AskFirst {
            mcp::add_hooks(&mut settings);
        }
        args.push(format!("--settings={settings}"));
        let args = args.into_iter().map(OsString::from).collect();
        let mut spec = self.spec(args, open.cwd.clone());
        spec.set_env
            .push(("CLAUDE_CODE_DISABLE_WORKFLOWS".into(), "1".into()));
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

    // The documented answer is the exit code. The reply holds an email address
    // and organisation, so nothing is read from it. Requiring the JSON keeps a
    // crash, which also exits 1, from reading as signed out.
    fn sign_in_state(&self, exit: Exit, stdout: &[u8]) -> SignIn {
        let replied = serde_json::from_slice::<serde_json::Value>(stdout)
            .is_ok_and(|reply| reply.is_object());
        match exit.code {
            Some(0) if replied => SignIn::SignedIn,
            Some(1) if replied => SignIn::SignedOut,
            _ => SignIn::Unknown,
        }
    }

    fn connect(&self, run: RunId, open: &OpenSession) -> Box<dyn Connection> {
        Box::new(connection::ClaudeConnection::new(
            run,
            open.clone(),
            capabilities::record(),
            self.host.clone(),
            access::Judge {
                resolve: self.resolve,
                config_dirs: self.config_dirs.clone(),
                user_dir: self.user_dir.clone(),
                cwd: open.cwd.clone(),
            },
        ))
    }
}
