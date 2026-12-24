//! The providers that a person can choose. Only this file knows their names.

use std::io;
use std::path::Path;

use zrig_bridge::Bridge;
use zrig_host::find::Folders;
use zrig_host::process::Setup;
use zrig_host::run::Limits;
use zrig_host::service::{Error, Started, serve_until};
use zrig_provider::{ApprovalPosture, OpenSession};
use zrig_provider_codex::Codex;

use crate::sessions::{Mode, Session};

pub const CODEX: &str = "codex";

/// As a person types them.
pub const NAMES: [&str; 1] = [CODEX];

/// Why the provider's program cannot be started in `folder`, if there is a reason.
pub fn missing(provider: &str, program: Option<&Path>, folder: &Path) -> Option<String> {
    let program = match (program, provider) {
        (Some(program), _) => program.as_os_str().to_owned(),
        (None, CODEX) => Codex::default().program,
        (None, _) => return None,
    };
    let found = Folders::from_env(folder).find(&program);
    let why = found.err()?;
    Some(format!("{why} Name the program with --program <path>."))
}

/// What a person has to know about what the provider may do.
pub fn rules(session: &Session) -> String {
    let provider = match session.about.provider.as_str() {
        CODEX => "Codex",
        other => other,
    };
    match session.about.mode {
        Mode::Edits => format!(
            "the mode is \"approve edits\". You approve each edit that {provider} asks for. If it \
             asks to run a command, zrig refuses. Your own rules and hooks in {provider} can \
             still let commands run"
        ),
    }
}

/// Runs the host of `session` in this process.
pub fn serve(
    session: &Session,
    phone: bool,
    stop: impl Future,
    ready: impl FnOnce(&Started),
) -> Result<(), Error> {
    let about = &session.about;
    if !about.folder.is_dir() {
        let words = format!("the folder {} is not there", about.folder.display());
        return Err(Error::Other(
            io::Error::new(io::ErrorKind::NotFound, words).into(),
        ));
    }
    let open = OpenSession {
        cwd: about.folder.clone(),
        resume: None,
        approvals: match about.mode {
            Mode::Edits => ApprovalPosture::AskFirst,
        },
        trusted_workspace: false,
    };
    match about.provider.as_str() {
        CODEX => {
            let mut provider = Codex::default();
            if let Some(program) = &about.program {
                provider.program = program.into();
            }
            let setup = Setup {
                provider,
                bridge: Bridge::new,
                open,
                label: "Codex".into(),
                limits: Limits::default(),
            };
            serve_until(&session.directory, phone, setup, stop, ready)
        }
        other => {
            let words = format!("this zrig has no provider called {other}");
            Err(Error::Other(words.into()))
        }
    }
}
