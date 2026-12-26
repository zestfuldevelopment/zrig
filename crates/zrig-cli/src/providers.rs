//! The providers that a person can choose. Only this file knows their names.

use std::env;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use zrig_bridge::Bridge;
use zrig_host::find::{Folders, NotFound};
use zrig_host::listen::is_inside;
use zrig_host::process::Setup;
use zrig_host::program::Exactly;
use zrig_host::run::Limits;
use zrig_host::service::{Error, Started, serve_agreed};
use zrig_provider::ProviderSessionId;
use zrig_provider::{
    ApprovalPosture, Callback, CapabilityRecord, Connection, Exit, LaunchSpec, OpenSession,
    Provider, RunId, SignIn, current_host,
};
use zrig_provider_codex::{Codex, TESTED_HOSTS, TESTED_VERSION, shows_other_programs};

use crate::background;
use crate::sessions::{Mode, Session, shown};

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
    let (tested, reading, pictures) = match provider {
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
             into your message.",
            Some("  Pictures: opened unasked, also outside the project. They go to OpenAI."),
        ),
        _ => (None, ".", None),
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
        // Offered only where all of this was checked, see `can_read`.
        Mode::ReadsAndEdits => {
            let mut rows = vec![
                "  Reading: unasked, also outside the project. Pictures and .env files too.".into(),
                "  All goes to OpenAI. Kept out: zrig's own files, common places for keys.".into(),
                "  MCP servers: off, on in edits.".into(),
                format!(
                    "  Edits: {provider} asks you before each. If it isn't {TESTED_VERSION}, the \
                 session ends."
                ),
                format!(
                    "  Commands: no writing, no network. Project's AGENTS.md: only if {provider} opens it."
                ),
                own,
            ];
            if shows_other_programs(&here) {
                // After what is kept out.
                rows.splice(2..2, OTHER_PROGRAMS.map(str::to_owned));
            }
            rows
        }
        Mode::Edits => {
            let mut rows = vec![
                format!("  Edits: {edits}"),
                format!("  Commands: zrig refuses them{reading}"),
            ];
            rows.extend(pictures.map(str::to_owned));
            // What the adapter switches off, and what it leaves to the person.
            if provider == name(CODEX) {
                rows.extend(
                    [
                        "  Codex's web search, apps, plugins and image generation are off.",
                        "  MCP servers you've set up in Codex can run without asking.",
                    ]
                    .map(str::to_owned),
                );
            }
            rows.push(own);
            rows
        }
    }
}

/// Said where a command that the provider runs by itself can see more than files.
const OTHER_PROGRAMS: [&str; 2] = [
    "  A command can read other programs' command lines and variables, where keys",
    "  can be. That goes to OpenAI too.",
];

/// Whether the provider can read by itself in `folder`: its adapter can keep what this
/// promises on this system, and there.
pub fn can_read(provider: &str, folder: &Path) -> bool {
    let can = provider == CODEX && Codex::default().can_run(ApprovalPosture::AskToEdit);
    can && !holds_keys(folder)
}

/// The mode of a new session: that in which the provider reads by itself, where it can.
/// Where a command then also sees what other programs were started with, only somebody who
/// names that mode gets it.
pub fn new_mode(provider: &str, folder: &Path) -> Mode {
    if can_read(provider, folder) && !shows_other_programs(&current_host()) {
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

/// The common places for a person's keys, whether they are there or not. They are only looked
/// for, and nothing here opens one.
struct Keys(Vec<PathBuf>);

impl Keys {
    const IN_HOME: [&str; 22] = [
        ".ssh",
        ".gnupg",
        ".aws",
        ".azure",
        ".config/gcloud",
        ".config/gh",
        ".config/git/credentials",
        ".git-credentials",
        ".netrc",
        ".npmrc",
        ".pypirc",
        ".cargo/credentials",
        ".cargo/credentials.toml",
        ".docker/config.json",
        ".kube/config",
        ".pgpass",
        ".vault-token",
        ".codex/auth.json",
        // These two can hold the keys of MCP servers.
        ".codex/config.toml",
        ".claude.json",
        ".claude/.credentials.json",
        // Its `env` block can hold API keys.
        ".claude/settings.json",
    ];

    /// Variables that name a folder in the place of one of those, and what is in it.
    const MOVED: [(&str, &str); 10] = [
        ("XDG_CONFIG_HOME", "gh"),
        ("XDG_CONFIG_HOME", "git/credentials"),
        ("CARGO_HOME", "credentials"),
        ("CARGO_HOME", "credentials.toml"),
        ("DOCKER_CONFIG", "config.json"),
        ("CODEX_HOME", "auth.json"),
        ("CODEX_HOME", "config.toml"),
        ("CLAUDE_CONFIG_DIR", ".claude.json"),
        ("CLAUDE_CONFIG_DIR", ".credentials.json"),
        ("CLAUDE_CONFIG_DIR", "settings.json"),
    ];

    /// Variables that name the place itself. npm reads both of its own.
    const ITSELF: [&str; 6] = [
        "GH_CONFIG_DIR",
        "CLOUDSDK_CONFIG",
        "AZURE_CONFIG_DIR",
        "NPM_CONFIG_USERCONFIG",
        "npm_config_userconfig",
        "PGPASSFILE",
    ];

    fn from_env(folder: &Path) -> Self {
        Self::of(folder, env::home_dir(), |name| env::var_os(name))
    }

    fn of(folder: &Path, home: Option<PathBuf>, set: impl Fn(&str) -> Option<OsString>) -> Self {
        // A program takes a path that is not whole as one in the folder that it starts in.
        let named = |name| {
            let path = set(name).filter(|path| !path.is_empty())?;
            Some(folder.join(path))
        };
        let mut all = Vec::new();
        if let Some(home) = home {
            all.extend(Self::IN_HOME.map(|name| home.join(name)));
        }
        let moved = Self::MOVED.iter();
        all.extend(moved.filter_map(|(name, file)| Some(named(name)?.join(file))));
        all.extend(Self::ITSELF.iter().filter_map(|name| named(name)));
        // This one can name several files.
        let several = set("KUBECONFIG").unwrap_or_default();
        let several = env::split_paths(&several).filter(|path| !path.as_os_str().is_empty());
        all.extend(several.map(|path| folder.join(path)));
        Self(all)
    }

    /// Those that there are now, by their real paths, and each of them once.
    fn places(&self) -> Vec<PathBuf> {
        let real = self.0.iter().filter_map(|place| place.canonicalize().ok());
        // A variable can name `/dev/null` to switch a file off. Closed to Codex, that would
        // break its commands.
        let real = real.filter(|place| place.is_file() || place.is_dir());
        let mut real: Vec<PathBuf> = real.collect();
        real.sort();
        real.dedup();
        real
    }
}

/// Codex, kept out of zrig's own files and the places for keys that there are. They are
/// looked up for each run, because a host can start Codex again days later. If one comes
/// between the two calls for a run, the adapter's check finds it open and closes the session.
/// One that comes after that is open until the next run.
struct KeptOut {
    codex: Codex,
    /// Where zrig keeps its files, by its real path.
    own: PathBuf,
    keys: Keys,
}

impl KeptOut {
    fn now(&self) -> Codex {
        let mut private = vec![self.own.clone()];
        private.extend(self.keys.places());
        Codex {
            private,
            ..self.codex.clone()
        }
    }
}

impl Provider for KeptOut {
    fn capabilities(&self) -> CapabilityRecord {
        self.codex.capabilities()
    }

    fn hand_on(&self, name: &str, value: &str) -> Vec<OsString> {
        self.codex.hand_on(name, value)
    }

    fn sign(&self, session: &ProviderSessionId) -> Option<(String, String)> {
        self.codex.sign(session)
    }

    fn can_run(&self, approvals: ApprovalPosture) -> bool {
        self.codex.can_run(approvals)
    }

    fn needs_callback(&self) -> bool {
        self.codex.needs_callback()
    }

    fn launch(&self, open: &OpenSession, callback: Option<&Callback>) -> Option<LaunchSpec> {
        self.now().launch(open, callback)
    }

    fn sign_in_check(&self) -> Option<LaunchSpec> {
        self.codex.sign_in_check()
    }

    fn sign_in_state(&self, exit: Exit, stdout: &[u8]) -> SignIn {
        self.codex.sign_in_state(exit, stdout)
    }

    fn connect(&self, run: RunId, open: &OpenSession) -> Box<dyn Connection> {
        self.now().connect(run, open)
    }
}

/// What somebody has to know before they let the provider read by itself in a session in
/// which it could not until now.
pub fn what_changes(provider: &str) -> Vec<String> {
    let provider = name(provider);
    let mut rows = vec![
        format!("zrig: {provider} can't read text files in this session. A newer way lets it."),
        format!(
            "  New: {provider} reads without asking, also outside the project, .env files too."
        ),
        "  What it reads goes to OpenAI. Your MCP servers are off then, and it can't".into(),
        "  open zrig's own files or common places for keys.".into(),
    ];
    if shows_other_programs(&current_host()) {
        rows.extend(OTHER_PROGRAMS.map(str::to_owned));
    }
    rows.push(format!(
        "  As before: {provider} asks you before each edit."
    ));
    rows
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
            let mut codex = Codex::default();
            if let Some(program) = &about.program {
                codex.program = program.into();
            }
            let setup = Setup {
                provider: KeptOut {
                    codex,
                    own: own.map_err(|error| Error::Other(error.into()))?,
                    keys: Keys::from_env(&about.folder),
                },
                bridge: Bridge::new,
                open,
                label: "Codex".into(),
                directory: Some(shown(&about.folder, env::home_dir().as_deref())),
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
        let keys = |codex: Option<PathBuf>| {
            Keys::of(&root, Some(home.clone()), |name| match name {
                "CODEX_HOME" => codex.clone().map(Into::into),
                "CLAUDE_CONFIG_DIR" => Some(home.join("other").into()),
                _ => None,
            })
        };
        assert_eq!(keys(None).places(), there);
        // The same one again, under another name.
        let codex = home.join("other").join("..").join(".codex");
        assert_eq!(keys(Some(codex)).places(), there);
        // An empty variable is as good as none, and not the folder itself.
        let nothing = Keys::of(&root, None, |_| Some("".into()));
        assert_eq!(nothing.places(), [""; 0].map(PathBuf::from));
    }

    /// RIG-AUTH-003: a key is in a file or a folder.
    #[cfg(unix)]
    #[test]
    fn what_is_no_file_and_no_folder_is_not_kept_out() {
        let null = |name: &str| (name == "KUBECONFIG").then(|| "/dev/null".into());
        let places = Keys::of(Path::new("/"), None, null).places();
        assert!(places.is_empty(), "{places:?}");
    }

    /// RIG-AUTH-003: also where a variable has moved it.
    #[test]
    fn every_place_for_keys_is_looked_for() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        // Each variable names a folder of its own name, as a path in the project.
        let there = [
            "home/.ssh",
            "home/.gnupg",
            "home/.aws",
            "home/.azure",
            "home/.config/gcloud",
            "home/.config/gh",
            "home/.config/git/credentials",
            "home/.git-credentials",
            "home/.netrc",
            "home/.npmrc",
            "home/.pypirc",
            "home/.cargo/credentials",
            "home/.cargo/credentials.toml",
            "home/.docker/config.json",
            "home/.kube/config",
            "home/.pgpass",
            "home/.vault-token",
            "home/.codex/auth.json",
            "home/.codex/config.toml",
            "home/.claude.json",
            "home/.claude/.credentials.json",
            "home/.claude/settings.json",
            "XDG_CONFIG_HOME/gh",
            "XDG_CONFIG_HOME/git/credentials",
            "GH_CONFIG_DIR",
            "CARGO_HOME/credentials",
            "CARGO_HOME/credentials.toml",
            "DOCKER_CONFIG/config.json",
            "CLOUDSDK_CONFIG",
            "AZURE_CONFIG_DIR",
            "NPM_CONFIG_USERCONFIG",
            "CODEX_HOME/auth.json",
            "CODEX_HOME/config.toml",
            "CLAUDE_CONFIG_DIR/.claude.json",
            "CLAUDE_CONFIG_DIR/.credentials.json",
            "CLAUDE_CONFIG_DIR/settings.json",
            "PGPASSFILE",
            "one",
            "two",
        ];
        let mut there = there.map(|place| root.join(place));
        for place in &there {
            fs::create_dir_all(place).unwrap();
        }
        there.sort();
        let keys = Keys::of(&root, Some(root.join("home")), |name| match name {
            "KUBECONFIG" => Some(env::join_paths(["one", "", "two"]).unwrap()),
            // The same variable on Windows.
            "npm_config_userconfig" => Some("NPM_CONFIG_USERCONFIG".into()),
            name => Some(name.into()),
        });
        assert_eq!(keys.places(), there);
        let small = Keys::of(&root, None, |name| {
            (name == "npm_config_userconfig").then(|| "one".into())
        });
        assert_eq!(small.places(), [root.join("one")]);
    }

    /// RIG-LIFE-001, RIG-AUTH-003: what the host finds left behind by. Both have an empty
    /// default, so a wrapper that leaves one out still builds.
    #[test]
    fn keeping_codex_out_hands_on_and_signs_as_codex_does() {
        let codex = Codex::default();
        let kept = KeptOut {
            codex: codex.clone(),
            own: PathBuf::new(),
            keys: Keys(Vec::new()),
        };
        let session = ProviderSessionId::from("made-up");
        assert_eq!(
            kept.hand_on("NAME", "value"),
            codex.hand_on("NAME", "value")
        );
        assert_eq!(kept.sign(&session), codex.sign(&session));
        assert!(kept.sign(&session).is_some() && !kept.hand_on("NAME", "value").is_empty());
    }
}
