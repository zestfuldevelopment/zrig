//! The providers that a person can choose. Only this file knows their names.

use std::io;
use std::path::{Path, PathBuf};

use zrig_bridge::Bridge;
use zrig_host::find::{Folders, NotFound};
use zrig_host::process::Setup;
use zrig_host::program::Exactly;
use zrig_host::run::Limits;
use zrig_host::service::{Error, Started, serve_agreed};
use zrig_provider::{ApprovalPosture, OpenSession, current_host};
use zrig_provider_codex::{Codex, TESTED_HOSTS, TESTED_VERSION};

use crate::sessions::{Mode, Session};

pub const CODEX: &str = "codex";

/// As a person types them.
pub const NAMES: [&str; 1] = [CODEX];

/// As a person reads them.
pub fn name(provider: &str) -> &str {
    match provider {
        CODEX => "Codex",
        other => other,
    }
}

/// The program that would be started in `folder`. `None` if no provider has this name.
fn find(
    provider: &str,
    program: Option<&Path>,
    folder: &Path,
) -> Option<Result<PathBuf, NotFound>> {
    let program = match (program, provider) {
        (Some(program), _) => program.as_os_str().to_owned(),
        (None, CODEX) => Codex::default().program,
        (None, _) => return None,
    };
    Some(Folders::from_env(folder).find(&program))
}

pub fn program(provider: &str, program: Option<&Path>, folder: &Path) -> Option<PathBuf> {
    find(provider, program, folder)?.ok()
}

/// Why the provider's program cannot be started in `folder`, if there is a reason.
pub fn missing(provider: &str, program: Option<&Path>, folder: &Path) -> Option<String> {
    let why = find(provider, program, folder)?.err()?;
    Some(format!("{why} Name the program with --program <path>."))
}

/// What a person has to know about what the provider may do.
pub fn rules(provider: &str, mode: Mode) -> String {
    let here = current_host();
    // Only the provider itself can say which version it is, and it has not started yet.
    // What is true only of this provider comes with its name.
    let (tested, reading, network) = match provider {
        CODEX => (
            TESTED_HOSTS
                .contains(&here.as_str())
                .then_some(TESTED_VERSION),
            // It has no other tool for text, and a refusal reaches the model without a reason.
            // For pictures it has one, and Codex runs that by itself.
            // It leaves AGENTS.md out because zrig opens every project as untrusted. Whether
            // there is one depends on the person's settings, so this is always said.
            " Codex can't read text files here, because it needs commands for that, and it \
             doesn't get the project's AGENTS.md. Put what it needs to see into your message. \
             It can open pictures without asking, also outside this folder.",
            // What zrig does, not what comes of it: that was checked with one version.
            ". zrig tells Codex to give commands in its sandbox no network access, for now. It \
             also turns off Codex's web search, apps, plugins and image generation. MCP servers \
             that you've set up in Codex can run without asking you",
        ),
        _ => (None, "", ""),
    };
    let provider = name(provider);
    let edits = match tested {
        Some(version) => format!(
            "You approve each edit that {provider} asks for, if zrig has checked your version \
             of {provider}: that is {version}. With another one, zrig refuses"
        ),
        None => format!(
            "zrig refuses each edit that {provider} asks for, because its approvals have not \
             been checked on {here}"
        ),
    };
    match mode {
        Mode::Edits => format!(
            "the mode is \"approve edits\". {edits}. If it asks to run a command, zrig refuses.\
             {reading} Your own rules and hooks in {provider} can still let commands run{network}"
        ),
    }
}

/// Runs the host of `session` in this process. Its first run starts only with the program
/// that was `agreed` to.
pub fn serve(
    session: &Session,
    phone: bool,
    agreed: Exactly,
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
            let agreed = Some(agreed);
            serve_agreed(&session.directory, phone, setup, agreed, stop, ready)
        }
        other => {
            let words = format!("this zrig has no provider called {other}");
            Err(Error::Other(words.into()))
        }
    }
}
