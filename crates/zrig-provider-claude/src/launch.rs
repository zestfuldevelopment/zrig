//! How the CLI is launched: exact arguments and an explicit environment.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use crate::approval::PROMPT_TOOL;

/// The complete environment of the child. Nothing else is inherited.
pub type Environment = BTreeMap<OsString, OsString>;

/// Variables passed on by [`base_environment`].
const PASSED_ON: &[&str] = &[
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
    "NODE_EXTRA_CA_CERTS",
    // The user's own choice of sign-in. The host passes these through and
    // never reads or stores their values.
    "CLAUDE_CONFIG_DIR",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
];

/// Picks the variables a session needs from `vars`, usually
/// [`std::env::vars_os`]. Variables that describe an enclosing agent session
/// are left behind.
pub fn base_environment(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Environment {
    vars.into_iter()
        .filter(|(name, _)| {
            name.to_str().is_some_and(|name| {
                PASSED_ON.iter().any(|allowed| {
                    // Windows variable names are case-insensitive.
                    if cfg!(windows) {
                        name.eq_ignore_ascii_case(allowed)
                    } else {
                        name == *allowed || name == allowed.to_ascii_lowercase()
                    }
                })
            })
        })
        .collect()
}

/// Which of the user's settings files the CLI loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settings {
    /// None of them. For probes and tests.
    Isolated,
    /// The user's own, but nothing from the working directory. `claude -p`
    /// shows no trust prompt and would otherwise run a repository's hooks.
    User,
    /// The working directory's too. Only for a workspace the user trusts.
    UserAndWorkspace,
}

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    /// Path or name of the unmodified `claude` binary.
    pub program: PathBuf,
    pub cwd: PathBuf,
    pub env: Environment,
    pub model: Option<String>,
    /// Provider session ID to resume.
    pub resume: Option<String>,
    pub settings: Settings,
    /// How long a permission request may wait for an answer.
    pub approval_timeout: Duration,
}

impl LaunchOptions {
    pub fn new(program: impl Into<PathBuf>, cwd: impl Into<PathBuf>, env: Environment) -> Self {
        Self {
            program: program.into(),
            cwd: cwd.into(),
            env,
            model: None,
            resume: None,
            settings: Settings::User,
            approval_timeout: Duration::from_secs(24 * 60 * 60),
        }
    }

    /// Arguments for a session whose permission server is described by
    /// `mcp_config`. Never `--bare` (it cannot use a subscription sign-in) and
    /// never a mode that skips prompts.
    pub fn arguments(&self, mcp_config: &std::path::Path) -> Result<Vec<OsString>, &'static str> {
        let mut args: Vec<OsString> = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--replay-user-messages",
            "--permission-mode",
            "manual",
            "--permission-prompt-tool",
            PROMPT_TOOL,
            "--mcp-config",
        ]
        .map(OsString::from)
        .to_vec();
        args.push(mcp_config.into());
        let sources = match self.settings {
            Settings::Isolated => "",
            Settings::User => "user",
            Settings::UserAndWorkspace => "user,project,local",
        };
        args.extend(["--setting-sources".into(), sources.into()]);
        if self.settings != Settings::UserAndWorkspace {
            args.push("--strict-mcp-config".into());
        }
        for (flag, value) in [("--model", &self.model), ("--resume", &self.resume)] {
            if let Some(value) = value {
                // A leading dash would be read as another flag.
                let safe = !value.starts_with('-')
                    && !value.is_empty()
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.:[]".contains(&b));
                if !safe {
                    return Err("model and session ID must be plain identifiers");
                }
                args.extend([flag.into(), value.into()]);
            }
        }
        Ok(args)
    }
}
