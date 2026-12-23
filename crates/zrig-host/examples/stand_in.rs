//! A host for trying a client: real log, sockets and authentication, with
//! stand-in session logic and a provider that plays a script. It runs nothing.
//!
//! `cargo run -p zrig-host --example stand_in -- <new directory> [milliseconds]`
//! prints one line of JSON with what a loopback client needs, then serves until
//! stopped. The script waits that long before each step, 300 if left out.

#[path = "../tests/support/mod.rs"]
mod support;

use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

use support::running::random_ids;
use support::stand_in::StandIn;
use support::{actor, script};
use zrig_client::auth::Key;
use zrig_host::host::{Host, Input, Limits};
use zrig_host::serve::Server;
use zrig_proto::CommandKind;
use zrig_store::FsDisk;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    const USAGE: &str = "usage: stand_in <new directory> [milliseconds between steps]";
    let mut arguments = std::env::args_os().skip(1);
    let directory = PathBuf::from(arguments.next().ok_or(USAGE)?);
    let pace = match arguments.next() {
        Some(pace) => pace.to_str().and_then(|pace| pace.parse().ok()),
        None => Some(300),
    };
    let pace = Duration::from_millis(pace.ok_or(USAGE)?);
    if arguments.next().is_some() {
        return Err(USAGE.into());
    }
    if directory.exists() {
        return Err("the directory exists already; every run needs a new one".into());
    }
    let key = Key(zrig_host::listen::random()?);
    let mut host: Host<StandIn, _> = Host::open(
        FsDisk::open(&directory)?,
        random_ids(),
        Limits::default(),
        1000,
    )?;
    let admit = Input::Admit {
        actor: actor("phone"),
        label: "Phone".into(),
        can: vec![CommandKind::Submit, CommandKind::Decide],
        key: Some(key),
    };
    host.input(1000, admit)?;
    host.commit()?;
    let session = host.session().clone();
    let (tell, effects) = std::sync::mpsc::channel();
    let on_effect = move |effect| {
        let _ = tell.send(effect);
    };
    let mut server = Server::start(host, &directory, true, on_effect).await?;
    script::play(effects, server.inputs(), pace);
    let line = serde_json::json!({
        "port": server.port(),
        "device_id": "phone",
        "key": key,
        "session": session,
    });
    println!("{line}");
    Err(server.failed().await.into())
}
