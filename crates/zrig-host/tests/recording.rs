//! RIG-PLAT-002: what a provider receives. It is this program again, and it writes down
//! its arguments, its folder and its variables.

#[path = "support/plain.rs"]
mod plain;
mod support;

use std::collections::BTreeMap;
use std::path::PathBuf;

use plain::{Silent, Words};
use serde::{Deserialize, Serialize};
use support::running::{Remote, random_ids};
use zrig_client::connect::Target;
use zrig_core::Session;
use zrig_host::host::{Host, Limits};
use zrig_host::process::{Hosted, Setup};
use zrig_host::run;
use zrig_proto::RunStatus;
use zrig_provider::{
    ApprovalPosture, Callback, CapabilityRecord, Connection, LaunchSpec, OpenSession, Provider,
    RunId,
};
use zrig_store::FsDisk;

const ARGUMENTS: [&str; 16] = [
    "",
    " ",
    "two words",
    "",
    "\"quoted\"",
    "it's",
    "größer 日本 🎄",
    "ends with \\",
    "\\\\\"\\",
    "$HOME `id` $(id) %PATH% ^& | > < ;",
    "*",
    "~",
    "-x",
    "--",
    "a\nb\tc",
    "",
];

#[derive(Debug, Serialize, Deserialize, PartialEq)]
struct Received {
    program: PathBuf,
    /// What the host has put in front of the adapter's arguments.
    handed_on: Vec<String>,
    arguments: Vec<String>,
    folder: PathBuf,
    variables: BTreeMap<String, String>,
}

struct Recording {
    to: PathBuf,
}

impl Provider for Recording {
    fn capabilities(&self) -> CapabilityRecord {
        Silent::default().record
    }
    fn needs_callback(&self) -> bool {
        false
    }
    fn launch(&self, open: &OpenSession, _: Option<&Callback>) -> Option<LaunchSpec> {
        let to = self.to.to_str().unwrap().to_owned();
        // After `--`, a test program takes every argument as the name of a test.
        let first = ["--ignored", "--exact", "--", "a_recorder"];
        let all = first.iter().chain(&ARGUMENTS);
        Some(LaunchSpec {
            program: std::env::current_exe().unwrap().into(),
            args: all.map(Into::into).collect(),
            cwd: open.cwd.clone(),
            pass_env: ["CARGO_PKG_NAME", "ZRIG_TEST_UNSET", "SystemRoot"]
                .map(Into::into)
                .to_vec(),
            set_env: vec![
                ("ZRIG_TEST_TO".into(), to),
                ("ZRIG_TEST_ODD".into(), "a \"b\" größer".into()),
            ],
        })
    }
    /// A test program takes this too, but only before the `--`.
    fn hand_on(&self, name: &str, value: &str) -> Vec<std::ffi::OsString> {
        vec!["--skip".into(), format!("{name}={value}").into()]
    }
    fn connect(&self, _: RunId, _: &OpenSession) -> Box<dyn Connection> {
        Box::new(Silent::default())
    }
}

#[test]
#[ignore = "helper process"]
fn a_recorder() {
    let mut handed_on: Vec<_> = std::env::args().skip(1).collect();
    let first = handed_on.iter().position(|one| one == "--ignored").unwrap();
    let arguments = handed_on.split_off(first).split_off(4);
    let received = Received {
        program: std::env::current_exe().unwrap(),
        handed_on,
        arguments,
        folder: std::env::current_dir().unwrap(),
        variables: std::env::vars().collect(),
    };
    let to = std::env::var_os("ZRIG_TEST_TO").unwrap();
    std::fs::write(to, serde_json::to_vec(&received).unwrap()).unwrap();
}

#[tokio::test]
async fn rig_plat_002_a_provider_receives_exactly_what_its_adapter_said() {
    // Cargo sets these two for this process. Only the first one is named above.
    for name in ["CARGO_PKG_NAME", "CARGO_MANIFEST_DIR"] {
        assert!(std::env::var_os(name).is_some(), "run this with cargo");
    }
    let root = tempfile::tempdir().unwrap();
    let names = ["two words", "größer 日本", "it's $HOME & (1)"];
    for (at, name) in names.into_iter().enumerate() {
        let project = root.path().join(name);
        std::fs::create_dir(&project).unwrap();
        let (directory, to) = (root.path().join(at.to_string()), root.path().join("heard"));
        let disk = FsDisk::open(&directory).unwrap();
        let host = Host::<Session, _>::open(disk, random_ids(), Limits::default(), 1000).unwrap();
        let session = host.session().clone();
        let setup = Setup {
            provider: Recording { to: to.clone() },
            bridge: |_, _: &_| Words,
            open: OpenSession {
                cwd: project.clone(),
                resume: None,
                approvals: ApprovalPosture::AskFirst,
                trusted_workspace: false,
            },
            label: "Test provider".into(),
            directory: None,
            limits: run::Limits::default(),
        };
        let hosted = Hosted::start(host, &directory, false, setup).await.unwrap();
        let mut view = Remote::attach(Target::local(&directory).unwrap(), session);
        view.until("the end", |replica, _| {
            let run = replica.state().run.as_ref();
            run.is_some_and(|run| run.status == RunStatus::Ended)
        })
        .await;
        hosted.stop().await.unwrap();

        let received: Received = serde_json::from_slice(&std::fs::read(&to).unwrap()).unwrap();
        let real = |path: PathBuf| path.canonicalize().unwrap();
        assert_eq!(
            real(received.program),
            real(std::env::current_exe().unwrap())
        );
        assert_eq!(received.arguments, ARGUMENTS);
        assert_eq!(real(received.folder), real(project));
        let mut variables = received.variables;
        // Windows needs the first, and the host sets the second there.
        for name in ["SystemRoot", "NoDefaultCurrentDirectoryInExePath"] {
            assert!(variables.remove(name).is_none() || cfg!(windows), "{name}");
        }
        // The host finds by it what the provider has started. Windows has a job for that.
        let run = variables.remove("ZRIG_RUN");
        assert_eq!(run.is_some(), cfg!(unix));
        // The adapter can hand it on in arguments, which come before all others.
        let handed_on = run.map(|run| ["--skip".to_owned(), format!("ZRIG_RUN={run}")]);
        assert_eq!(received.handed_on, handed_on.map_or(vec![], Vec::from));
        // The loader of macOS adds this one.
        variables.remove("__CF_USER_TEXT_ENCODING");
        let expected = [
            ("CARGO_PKG_NAME", env!("CARGO_PKG_NAME")),
            ("ZRIG_TEST_ODD", "a \"b\" größer"),
            ("ZRIG_TEST_TO", to.to_str().unwrap()),
        ];
        let expected = expected.map(|(name, value)| (name.to_owned(), value.to_owned()));
        assert_eq!(variables, BTreeMap::from(expected));
        std::fs::remove_file(to).unwrap();
    }
}
