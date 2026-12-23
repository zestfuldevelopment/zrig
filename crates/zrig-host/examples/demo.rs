//! A session that a terminal and a phone can share. The host is the real one, with the
//! real session logic. The provider follows a script and runs nothing.
//!
//! `cargo run -p zrig-host --example demo -- <directory> [milliseconds]`
//! prints one line of JSON with what a phone needs, then serves until Ctrl-C. The
//! script waits that long before each step, 1000 if left out. A directory that was used
//! before goes on with its session.

#[path = "../tests/support/scripted.rs"]
mod scripted;

use std::error::Error;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use scripted::Scripted;
use zrig_bridge::Bridge;
use zrig_client::auth::Key;
use zrig_core::Session;
use zrig_host::host::{Host, Ids, Input, Limits};
use zrig_host::process::{Hosted, Setup};
use zrig_host::run;
use zrig_proto::{ActorId, CommandKind};
use zrig_provider::{ApprovalPosture, OpenSession};
use zrig_store::FsDisk;

const PROVIDER: &str = "--play-the-provider";

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
    let provider = arguments.first().is_some_and(|first| first == PROVIDER);
    if provider {
        arguments.remove(0);
    }
    const USAGE: &str = "usage: demo <directory> [milliseconds between steps]";
    let directory = PathBuf::from(arguments.first().ok_or(USAGE)?);
    let pace = match arguments.get(1) {
        Some(pace) => pace.to_str().and_then(|pace| pace.parse().ok()),
        None => Some(1000),
    };
    let pace = pace.ok_or(USAGE)?;
    if provider {
        let plan = scripted::plan(Duration::from_millis(pace));
        std::process::exit(scripted::play(plan, Some(directory))?);
    }
    if arguments.len() > 2 {
        return Err(USAGE.into());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(serve(directory, pace))
}

async fn serve(directory: PathBuf, pace: u64) -> Result<(), Box<dyn Error>> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let now = u64::try_from(now.as_millis())?;
    let ids = Ids::new(|| {
        let random = zrig_host::listen::random().expect("the system has random numbers");
        random.0[..16].try_into().expect("16 bytes")
    });
    let disk = FsDisk::open(&directory)?;
    let mut host: Host<Session, _> = Host::open(disk, ids, Limits::default(), now)?;
    let phone = ActorId::new("phone")?;
    let key = match host.keys().get(&phone) {
        Some(key) => *key,
        None => {
            let key = Key(zrig_host::listen::random()?);
            let admit = Input::Admit {
                actor: phone.clone(),
                label: "Phone".into(),
                can: vec![CommandKind::Submit, CommandKind::Decide],
                key: Some(key),
            };
            host.input(now, admit)?;
            host.commit()?;
            key
        }
    };
    let session = host.session().clone();
    let directory = std::path::absolute(directory)?;
    let record = directory.with_added_extension("provider.txt");
    let setup = Setup {
        provider: Scripted {
            program: std::env::current_exe()?,
            args: vec![
                PROVIDER.into(),
                record.clone().into(),
                pace.to_string().into(),
            ],
            env: vec![],
            confirms: true,
        },
        bridge: Bridge::new,
        open: OpenSession {
            cwd: std::env::current_dir()?,
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        },
        label: "Scripted provider".into(),
        limits: run::Limits::default(),
    };
    let mut hosted = Hosted::start(host, &directory, true, setup).await?;
    let line = serde_json::json!({
        "port": hosted.server().port(),
        "device_id": phone,
        "key": key,
        "session": session,
    });
    println!("{line}");
    eprintln!("The session is in {}.", directory.display());
    eprintln!("What the provider counts is in {}.", record.display());
    eprintln!("Press Ctrl-C to stop.");
    let failed = tokio::select! {
        failed = hosted.failed() => Some(failed),
        stopped = tokio::signal::ctrl_c() => { stopped?; None }
    };
    match failed {
        Some(failed) => Err(failed.into()),
        None => Ok(hosted.stop().await?),
    }
}
