//! The providers that a person can choose. Only this file knows their names.

use std::env;
use std::io;
use std::path::{Path, PathBuf};

use zrig_bridge::Bridge;
use zrig_host::find::{Folders, NotFound};
use zrig_host::listen::is_inside;
use zrig_host::process::Setup;
use zrig_host::program::Exactly;
use zrig_host::run::Limits;
use zrig_host::service::{Error, Started, serve_agreed};
use zrig_provider::{ApprovalPosture, OpenSession, Provider, current_host};
use zrig_provider_codex::{Codex, TESTED_HOSTS, TESTED_VERSION};

use crate::background;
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

/// What a person has to know about what the provider may do, one thing in each row. Short,
/// because it is there to be read before every start. The rest is in the documentation.
pub fn rules(provider: &str, mode: Mode) -> Vec<String> {
    let here = current_host();
    // What is true only of this provider comes with its name.
    let (tested, reading) = match provider {
        CODEX => (
            TESTED_HOSTS
                .contains(&here.as_str())
                .then_some(TESTED_VERSION),
            // It has no other tool for text, and a refusal reaches the model without a reason.
            // For pictures it has one, and Codex runs that by itself.
            // It leaves the project's AGENTS.md out because zrig opens every project as
            // untrusted, and gets the person's own. Whether there is one depends on the
            // person's settings, so this is always said.
            ", so Codex can't read text files or the project's AGENTS.md: put what it needs \
             into your message. It can open any picture unasked.",
        ),
        _ => (None, "."),
    };
    let provider = name(provider);
    let edits = match tested {
        // Only the provider itself can say which version it is, and it has not started yet.
        Some(version) => {
            format!("{provider} asks you before each. zrig refuses them if it isn't {version}.")
        }
        None => format!("zrig refuses them all. They haven't been checked on {here}."),
    };
    let own = format!(
        "  Your own {provider} rules and hooks can let edits and commands through unasked."
    );
    match mode {
        // Offered only where all of this was checked, see `new_mode`.
        Mode::ReadsAndEdits => vec![
            "  Reading, pictures too: unasked, also outside the project. All goes to OpenAI."
                .into(),
            "  Kept out of zrig's own files and common places for keys. MCP servers aren't.".into(),
            format!(
                "  Edits: {provider} asks you before each. If it isn't {TESTED_VERSION}, the \
                 session ends."
            ),
            format!(
                "  Commands: no writing, no network. {provider} knows AGENTS.md only if it opens it."
            ),
            own,
        ],
        Mode::Edits => vec![
            format!("  Edits: {edits}"),
            format!("  Commands: zrig refuses them{reading}"),
            own,
        ],
    }
}

/// The mode of a new session: that in which the provider reads by itself, if its adapter
/// can keep what this promises on this system, and in `folder`.
pub fn new_mode(provider: &str, folder: &Path) -> Mode {
    let can = provider == CODEX && Codex::default().can_run(ApprovalPosture::AskToEdit);
    if can && !holds_keys(folder) {
        Mode::ReadsAndEdits
    } else {
        Mode::Edits
    }
}

/// Whether `folder` is, or lies in, one of the common places for keys. A provider that reads
/// by itself is kept out of those, so it could not work there.
pub fn holds_keys(folder: &Path) -> bool {
    let places = Keys::from_env(folder).places();
    places.iter().any(|place| is_inside(folder, place))
}

/// Where the common places for a person's keys are named. They are only looked for, and
/// nothing here opens one.
#[derive(Default)]
struct Keys {
    home: Option<PathBuf>,
    codex: Option<PathBuf>,
    claude: Option<PathBuf>,
}

impl Keys {
    fn from_env(folder: &Path) -> Self {
        // A program takes a path that is not whole as one in the folder that it starts in.
        let set = |name| {
            let path = env::var_os(name).filter(|path| !path.is_empty())?;
            Some(folder.join(path))
        };
        Self {
            home: env::home_dir(),
            codex: set("CODEX_HOME"),
            claude: set("CLAUDE_CONFIG_DIR"),
        }
    }

    /// Those that there are, by their real paths, and each of them once.
    fn places(&self) -> Vec<PathBuf> {
        let in_home = [
            ".ssh",
            ".gnupg",
            ".aws",
            ".config/gh",
            ".netrc",
            ".codex/auth.json",
            ".claude/.credentials.json",
        ];
        let in_home = in_home
            .iter()
            .filter_map(|name| Some(self.home.as_ref()?.join(name)));
        let codex = self.codex.iter().map(|folder| folder.join("auth.json"));
        let claude = self.claude.iter();
        let claude = claude.map(|folder| folder.join(".credentials.json"));
        let all = in_home.chain(codex).chain(claude);
        let mut real: Vec<PathBuf> = all.filter_map(|place| place.canonicalize().ok()).collect();
        real.sort();
        real.dedup();
        real
    }
}

/// What somebody has to know before they let the provider read by itself in a session in
/// which it could not until now.
pub fn what_changes(provider: &str) -> Vec<String> {
    let provider = name(provider);
    vec![
        format!("zrig: {provider} can't read text files in this session. A newer way lets it."),
        format!("  New: {provider} reads without asking, also outside the project."),
        "  What it reads goes to OpenAI. zrig keeps it, but not MCP servers, out of".into(),
        "  zrig's own files and common places for keys.".into(),
        format!("  As before: {provider} asks you before each edit."),
    ]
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
            Mode::ReadsAndEdits => ApprovalPosture::AskToEdit,
        },
        trusted_workspace: false,
    };
    match about.provider.as_str() {
        CODEX => {
            let own = background::state_of(&session.directory);
            let mut private = vec![own.map_err(|error| Error::Other(error.into()))?];
            private.extend(Keys::from_env(&about.folder).places());
            let mut provider = Codex {
                private,
                ..Codex::default()
            };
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// RIG-AUTH-003: only what is there, by its real path and once. Otherwise no command of
    /// the provider would start.
    #[test]
    fn places_for_keys_are_named_as_they_are_on_the_disk() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let home = root.join("home");
        for folder in [".ssh", ".codex", ".config/gh", "other"] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        fs::write(home.join(".codex/auth.json"), "made up").unwrap();
        fs::write(root.join("credentials"), "made up").unwrap();
        let mut there = vec![
            home.join(".ssh"),
            home.join(".codex/auth.json"),
            home.join(".config/gh"),
        ];
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            symlink(root.join("credentials"), home.join(".netrc")).unwrap();
            symlink(root.join("nothing"), home.join(".aws")).unwrap();
            there.push(root.join("credentials"));
        }
        there.sort();
        let keys = |codex: Option<PathBuf>| Keys {
            home: Some(home.clone()),
            codex,
            claude: Some(home.join("other")),
        };
        assert_eq!(keys(None).places(), there);
        // The same one again, under another name.
        let codex = home.join("other").join("..").join(".codex");
        assert_eq!(keys(Some(codex)).places(), there);
        assert_eq!(Keys::default().places(), [""; 0].map(PathBuf::from));
    }
}
