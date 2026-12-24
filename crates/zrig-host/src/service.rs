//! A host for one session with one provider, from its start until it is asked to stop.
//! It knows nothing about any provider.

use std::fmt;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;
use zrig_client::auth::Key;
use zrig_core::Session;
use zrig_proto::{ActorId, CommandKind, SessionId};
use zrig_provider::{CapabilityRecord, Provider, RunId};
use zrig_store::{FsDisk, StoreError};

use crate::host::{self, Host, HostError, Ids};
use crate::listen;
use crate::process::{Hosted, Runs, Setup};
use crate::program::Exactly;
use crate::run::Bridge;

/// What the phone may do.
pub const PHONE_CAN: [CommandKind; 3] = [
    CommandKind::Submit,
    CommandKind::Decide,
    CommandKind::Interrupt,
];

/// What a phone needs to connect to `127.0.0.1`. It has the key, so only the user may
/// read it.
#[derive(Debug, Serialize)]
pub struct Phone {
    pub port: Option<u16>,
    pub device_id: ActorId,
    pub key: Key,
    pub session: SessionId,
}

/// A host that clients can find.
#[derive(Debug)]
pub struct Started {
    pub session: SessionId,
    /// If it was asked for.
    pub phone: Option<Phone>,
    /// Starts another run after the last one has ended.
    pub runs: Runs,
}

#[derive(Debug)]
pub enum Error {
    /// A host runs in this directory already.
    InUse,
    Other(Box<dyn std::error::Error + Send + Sync>),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InUse => f.write_str("a host runs in this directory already"),
            Self::Other(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

impl<E: Into<Box<dyn std::error::Error + Send + Sync>>> From<E> for Failure {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

/// Anything that can go wrong. [`Error`] is an error itself, so `?` cannot make one from
/// every other error.
struct Failure(Box<dyn std::error::Error + Send + Sync>);

/// Serves the session in `directory` until Ctrl-C, SIGTERM or the end of `stop`, and
/// starts one if there is none. `ready` runs once clients can attach.
///
/// Only with `phone` does it open a port on 127.0.0.1, and only then can a phone be
/// admitted that sends messages and answers requests.
pub fn serve_until<P, B, F>(
    directory: &Path,
    phone: bool,
    setup: Setup<P, F>,
    stop: impl Future,
    ready: impl FnOnce(&Started),
) -> Result<(), Error>
where
    P: Provider + Send + 'static,
    B: Bridge,
    F: FnMut(RunId, &CapabilityRecord) -> B + Send + 'static,
{
    serve_agreed(directory, phone, setup, None, stop, ready)
}

/// Like [`serve_until`]. The first run starts only with the program that was `agreed` to,
/// if one is named.
pub fn serve_agreed<P, B, F>(
    directory: &Path,
    phone: bool,
    setup: Setup<P, F>,
    agreed: Option<Exactly>,
    stop: impl Future,
    ready: impl FnOnce(&Started),
) -> Result<(), Error>
where
    P: Provider + Send + 'static,
    B: Bridge,
    F: FnMut(RunId, &CapabilityRecord) -> B + Send + 'static,
{
    let disk = match FsDisk::open(directory) {
        Ok(disk) => disk,
        Err(StoreError::InUse(_)) => return Err(Error::InUse),
        Err(error) => return Err(Error::Other(error.into())),
    };
    // A killed host leaves its own behind, and nobody shall take it for this one's.
    let _ = std::fs::remove_file(directory.join(listen::ENDPOINT_FILE));
    let served = serve_from(disk, directory, phone, setup, agreed, stop, ready);
    served.map_err(|Failure(error)| Error::Other(error))
}

fn serve_from<P, B, F>(
    disk: FsDisk,
    directory: &Path,
    phone: bool,
    setup: Setup<P, F>,
    agreed: Option<Exactly>,
    stop: impl Future,
    ready: impl FnOnce(&Started),
) -> Result<(), Failure>
where
    P: Provider + Send + 'static,
    B: Bridge,
    F: FnMut(RunId, &CapabilityRecord) -> B + Send + 'static,
{
    let now = u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    let ids = Ids::new(|| {
        let random = listen::random().expect("the system has random numbers");
        random.0[..16].try_into().expect("16 bytes")
    });
    let mut host: Host<Session, _> = Host::open(disk, ids, host::Limits::default(), now)?;
    let key = phone.then(|| admit_the_phone(&mut host, now)).transpose()?;
    let session = host.session().clone();
    let directory = std::path::absolute(directory)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let failed: Option<HostError> = runtime.block_on(async {
        // Before anyone can know of this host, so that a stop is never missed.
        let signal = asked_to_stop()?;
        let mut hosted = Hosted::start_agreed(host, &directory, phone, setup, agreed).await?;
        let phone = key.map(|(device_id, key)| Phone {
            port: hosted.server().port(),
            device_id,
            key,
            session: session.clone(),
        });
        let runs = hosted.runs();
        ready(&Started {
            session,
            phone,
            runs,
        });
        tokio::select! {
            failed = hosted.failed() => return Ok::<_, Failure>(Some(failed)),
            () = signal => {}
            _ = stop => {}
        }
        hosted.stop().await?;
        Ok(None)
    })?;
    match failed {
        Some(failed) => Err(failed.into()),
        None => Ok(()),
    }
}

/// Unless the log says that it is. Its key stays the same.
fn admit_the_phone(host: &mut Host<Session, FsDisk>, now: u64) -> Result<(ActorId, Key), Failure> {
    let phone = ActorId::new("phone")?;
    if let Some(key) = host.keys().get(&phone).copied() {
        return Ok((phone, key));
    }
    let key = Key(listen::random()?);
    let admit = host::Input::Admit {
        actor: phone.clone(),
        label: "Phone".into(),
        can: PHONE_CAN.to_vec(),
        key: Some(key),
    };
    host.input(now, admit)?;
    host.commit()?;
    Ok((phone, key))
}

/// Listens from now on.
#[cfg(unix)]
fn asked_to_stop() -> io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

#[cfg(windows)]
fn asked_to_stop() -> io::Result<impl Future<Output = ()>> {
    let mut interrupt = tokio::signal::windows::ctrl_c()?;
    Ok(async move {
        interrupt.recv().await;
    })
}
