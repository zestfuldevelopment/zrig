//! Which program a host starts as the provider. A host runs in a process of its own,
//! with a `PATH` that the test chooses, for a project that has programs in it.

#[path = "support/plain.rs"]
mod plain;
mod support;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use plain::{Silent, Words};
use support::running::{Remote, random_ids};
use tokio::time::timeout;
use zrig_client::connect::Target;
use zrig_core::Session;
use zrig_host::host::{Host, Limits};
use zrig_host::process::{Hosted, Setup};
use zrig_host::run;
use zrig_proto::*;
use zrig_provider::{
    ApprovalPosture, Callback, CapabilityRecord, Connection, LaunchSpec, OpenSession, Provider,
    RunId,
};
use zrig_store::FsDisk;

const PROVIDER: &str = "zrig-test-provider";
/// The provider starts this one by its name, as a script does with its interpreter.
const INNER: &str = "zrig-test-inner";

/// Puts a program there that notes `text`, and then starts `next` by its name.
fn program(folder: &Path, name: &str, text: &str, next: Option<&str>) {
    std::fs::create_dir_all(folder).unwrap();
    let next = next.unwrap_or_default();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = folder.join(name);
        let script = format!("#!/bin/sh\necho {text} >> \"$ZRIG_TEST_HEARD\"\n{next}\n");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
    }
    #[cfg(windows)]
    {
        let script = format!("@echo {text}>>\"%ZRIG_TEST_HEARD%\"\r\n@{next}\r\n");
        std::fs::write(folder.join(format!("{name}.cmd")), script).unwrap();
    }
}

struct Named {
    program: String,
    heard: PathBuf,
}

impl Provider for Named {
    fn capabilities(&self) -> CapabilityRecord {
        Silent::default().record
    }
    fn needs_callback(&self) -> bool {
        false
    }
    fn launch(&self, open: &OpenSession, _: Option<&Callback>) -> Option<LaunchSpec> {
        let heard = self.heard.to_str().unwrap().to_owned();
        Some(LaunchSpec {
            program: self.program.clone().into(),
            // For the planted program on Windows, which is a copy of this one.
            args: ["--ignored", "--exact", "a_planted_program"]
                .map(Into::into)
                .to_vec(),
            cwd: open.cwd.clone(),
            pass_env: ["PATH", "SystemRoot"].map(Into::into).to_vec(),
            set_env: vec![("ZRIG_TEST_HEARD".into(), heard)],
        })
    }
    fn connect(&self, _: RunId, _: &OpenSession) -> Box<dyn Connection> {
        Box::new(Silent::default())
    }
}

#[test]
#[ignore = "helper process"]
fn a_planted_program() {
    let heard = std::env::var_os("ZRIG_TEST_HEARD").unwrap();
    std::fs::write(heard, "planted\n").unwrap();
}

/// Runs the provider once and writes down how that went.
#[tokio::test]
#[ignore = "helper process"]
async fn a_host() {
    let root = PathBuf::from(std::env::var_os("ZRIG_TEST_ROOT").unwrap());
    let directory = root.join("s");
    let disk = FsDisk::open(&directory).unwrap();
    let host: Host<Session, _> = Host::open(disk, random_ids(), Limits::default(), 1000).unwrap();
    let session = host.session().clone();
    let setup = Setup {
        provider: Named {
            program: std::env::var("ZRIG_TEST_PROGRAM").unwrap(),
            heard: root.join("heard"),
        },
        bridge: |_, _: &_| Words,
        open: OpenSession {
            cwd: std::env::current_dir().unwrap(),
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
    let run = view.replica.as_ref().unwrap().state().run.clone().unwrap();
    let detail = run.detail.unwrap_or_default();
    let ended = format!("{:?}\n{detail}", run.reason.unwrap());
    std::fs::write(root.join("ended"), ended).unwrap();
    let stopped = timeout(Duration::from_secs(20), hosted.stop()).await;
    stopped.unwrap().unwrap();
}

struct Went {
    /// What the programs noted that were started.
    heard: Vec<String>,
    ended: String,
}

/// Runs a host in `project` with these folders in its `PATH`. The folder around the
/// project is the home folder, so that nothing above it on this computer counts.
fn host(project: &Path, program: &str, path: &[&str]) -> Went {
    let root = tempfile::tempdir().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "a_host"])
        .current_dir(project)
        .env("PATH", std::env::join_paths(path).unwrap())
        .env("HOME", project.parent().unwrap())
        .env("USERPROFILE", project.parent().unwrap())
        .env("ZRIG_TEST_ROOT", root.path())
        .env("ZRIG_TEST_PROGRAM", program)
        .stdout(Stdio::null())
        .status();
    assert!(status.unwrap().success(), "{path:?}");
    let read = |name: &str| std::fs::read_to_string(root.path().join(name)).unwrap_or_default();
    Went {
        heard: read("heard").lines().map(|l| l.trim().to_owned()).collect(),
        ended: read("ended"),
    }
}

/// One test, because a program that was just written cannot be started while another
/// thread starts a process. That one has a copy of the open file for a moment.
/// RIG-AUTH-003, RIG-PLAT-002.
#[test]
fn a_program_in_the_project_is_never_the_provider() {
    let root = tempfile::tempdir().unwrap();
    let folder = |name: &str| root.path().join(name).to_str().unwrap().to_owned();
    let (project, real, tools, other) = (
        root.path().join("project"),
        folder("real"),
        folder("tools"),
        folder("other"),
    );
    std::fs::create_dir(&other).unwrap();
    for folder in [project.clone(), project.join("bin")] {
        for name in [PROVIDER, INNER] {
            program(&folder, name, "planted", None);
            #[cfg(windows)]
            std::fs::copy(
                std::env::current_exe().unwrap(),
                folder.join(format!("{name}.exe")),
            )
            .unwrap();
        }
    }
    program(Path::new(&real), PROVIDER, "provider", Some(INNER));
    program(Path::new(&tools), INNER, "inner", None);
    let (real, tools, other) = (real.as_str(), tools.as_str(), other.as_str());
    let inside = project.join("bin");
    let inside = inside.to_str().unwrap();

    // The search goes on after what it skips, and so does the provider's own.
    let found: [&[&str]; 7] = [
        &["", real, tools],
        &[other, "", real, tools],
        &[real, "", tools],
        &[real, tools, ""],
        &[".", real, tools],
        &["bin", "./bin", real, tools],
        &[tools, inside, real],
    ];
    for path in found {
        let went = host(&project, PROVIDER, path);
        assert_eq!(
            went.heard,
            ["provider", "inner"],
            "{path:?}: {}",
            went.ended
        );
    }

    let nowhere: [&[&str]; 5] = [
        &[""],
        &[other, ""],
        &[".", other],
        &[other, "bin"],
        &[inside, other],
    ];
    for path in nowhere {
        let went = host(&project, PROVIDER, path);
        assert_eq!(went.heard, [""; 0], "{path:?}");
        assert!(went.ended.starts_with("NotStarted"), "{}", went.ended);
        assert!(went.ended.contains(PROVIDER), "{}", went.ended);
        // Where it looked, so that a person can put it right.
        let looked = path.contains(&other);
        assert_eq!(went.ended.contains(other), looked, "{}", went.ended);
    }

    // A place is only taken if it does not depend on a folder.
    for program in [format!("./{PROVIDER}"), format!("bin/{PROVIDER}")] {
        let went = host(&project, &program, &[real, tools]);
        assert_eq!(went.heard, [""; 0], "{program}");
        assert!(went.ended.starts_with("NotStarted"), "{}", went.ended);
        assert!(went.ended.contains(&program), "{}", went.ended);
    }
    #[cfg(unix)]
    let whole = format!("{real}/{PROVIDER}");
    #[cfg(windows)]
    let whole = format!("{real}\\{PROVIDER}.cmd");
    let went = host(&project, &whole, &["", tools]);
    assert_eq!(went.heard, ["provider", "inner"], "{}", went.ended);

    // Codex from npm is such a script. The provider gets the project's folders, so the
    // project's program would run it.
    #[cfg(unix)]
    let script = format!("#!/usr/bin/env {INNER}\n");
    #[cfg(windows)]
    let script = format!("@ECHO off\r\nSET \"_prog={INNER}\"\r\n\"%_prog%\"\r\n");
    std::fs::write(&whole, script).unwrap();
    #[cfg(unix)]
    let system = ["/usr/bin", "/bin"];
    #[cfg(windows)]
    let system = [other; 2];
    for program in [PROVIDER, &whole] {
        let went = host(
            &project,
            program,
            &[inside, real, tools, system[0], system[1]],
        );
        assert_eq!(went.heard, [""; 0], "{}", went.ended);
        assert!(went.ended.starts_with("NotStarted"), "{}", went.ended);
        assert!(went.ended.contains("is in the project"), "{}", went.ended);
        let went = host(
            &project,
            program,
            &[real, tools, inside, system[0], system[1]],
        );
        assert_eq!(went.heard, ["inner"], "{}", went.ended);
    }
}
