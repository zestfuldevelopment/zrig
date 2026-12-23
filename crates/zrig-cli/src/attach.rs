//! The view attached to a session host on this computer, over `zrig-client`.

use std::io;
use std::path::Path;

use zrig_client::connect::{Connection, Incoming as Received, Target};
use zrig_core::proto::{ClientFrame, SessionId};
use zrig_terminal::{Deliver, Incoming, Session};

/// The session of one host, and the connection to it once asked for.
pub struct Attached {
    target: Target,
    connection: Option<Connection>,
}

impl Attached {
    /// The session of the host running in `directory`, and its ID.
    pub fn find(directory: &Path) -> io::Result<(Self, SessionId)> {
        let target = Target::local(directory).map_err(|error| {
            let why = match error.kind() {
                io::ErrorKind::NotFound => "no session host is running there".to_string(),
                _ => error.to_string(),
            };
            io::Error::new(error.kind(), format!("{}: {why}", directory.display()))
        })?;
        let Target::Directory { session, .. } = &target else {
            unreachable!("a directory names a directory target");
        };
        let session = session.clone();
        let attached = Self {
            target,
            connection: None,
        };
        Ok((attached, session))
    }
}

impl Session for Attached {
    fn connect(&mut self, deliver: Deliver) -> io::Result<()> {
        let connection = Connection::start(self.target.clone(), move |received| {
            deliver.send(match received {
                Received::Frame(frame) => Incoming::Frame(frame),
                Received::Unreadable => Incoming::Unreadable,
                Received::Disconnected => Incoming::Disconnected,
            })
        })?;
        self.connection = Some(connection);
        Ok(())
    }

    fn send(&mut self, frame: &ClientFrame) -> io::Result<()> {
        match &self.connection {
            Some(connection) => connection.send(frame),
            None => Err(io::ErrorKind::NotConnected.into()),
        }
    }
}
