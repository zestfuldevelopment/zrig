//! Revocation for a person to try (RIG-AUTH-002): a real terminal and the
//! iPhone app join one session, and the phone is revoked when the person says.

use super::{PHONE, Stage, actor};
use serde_json::json;
use std::fs::OpenOptions;
use std::io::{BufRead, Write};
use std::path::Path;
use zrig_client::connect::Target;
use zrig_core::proto::RunStatus;
use zrig_host::demo::Phone;
use zrig_host::host::Input;

impl Stage {
    /// Says how to join, revokes the phone at the first line of `input` and
    /// stops the host at the second. The end of the input stops it too. With
    /// `as_json` the first line says for a program where to join.
    pub fn hand_over(
        &mut self,
        as_json: bool,
        input: &mut dyn BufRead,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        self.terminal.until("a provider that is ready", |replica| {
            let run = replica.state().run.as_ref();
            run.is_some_and(|run| run.status == RunStatus::Ready)
        })?;
        // The simulated phone leaves; the app takes its place, as the same device.
        self.phone = None;
        let Target::Loopback { port, device, key } = &self.phone_target else {
            return Err("the phone does not use the loopback listener".into());
        };
        let line = Phone {
            port: Some(*port),
            device_id: device.clone(),
            key: *key,
            session: self.session.clone(),
        };
        let file = self.root.path().join("phone.json");
        write_private(&file, &serde_json::to_vec(&line).map_err(said)?).map_err(said)?;
        let directory = self.root.path().join("s");

        if as_json {
            let place = json!({"session_folder": directory, "phone_line": file});
            writeln!(out, "{place}").map_err(said)?;
        }
        writeln!(
            out,
            "The provider is scripted and runs nothing: no AI takes part.\n\
             In a second window, in the zrig folder, join with a terminal:\n\n    \
             cargo run --locked -p zrig-cli -- attach {}\n\n\
             In a third, join with the iPhone app (on a Mac):\n\n    \
             ZRIG_LINE={} ios/scripts/demo.sh\n\n\
             Type a message in the terminal. When both show it, press Enter here to revoke the \
             phone.",
            quoted(&directory),
            quoted(&file),
        )
        .map_err(said)?;
        if let Err(why) = entered(input) {
            self.stop()?;
            return Err(why);
        }

        let hosted = self.hosted.as_ref().ok_or("no host")?;
        let revoke = Input::Revoke {
            actor: actor(PHONE)?,
        };
        if !hosted.server().inputs().send(revoke) {
            return Err("the host has stopped".into());
        }
        self.terminal.until("the revocation", |replica| {
            let mut actors = replica.state().actors.iter();
            actors.any(|actor| actor.id.as_str() == PHONE && actor.revoked)
        })?;
        writeln!(
            out,
            "\nThe phone is revoked. It should say \"Access revoked\" and offer no controls; the \
             terminal carries on.\nIf an older copy of the whole session folder were restored, the \
             phone could have its access back without the host noticing.\nPress Enter here to stop \
             the host."
        )
        .map_err(said)?;
        // Stopping is right whether or not anyone is there to ask for it.
        let _ = entered(input);
        self.stop()?;
        let record = std::fs::read_to_string(&self.record).map_err(said)?;
        let count = |what: &str| record.lines().filter(|l| l.starts_with(what)).count();
        writeln!(
            out,
            "The scripted provider counts {} start(s) and {} message(s), answer(s) or \
             interrupt(s).",
            count("started"),
            count("received ")
        )
        .map_err(said)
    }
}

fn said(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// A line was entered. The end of the input is not one.
fn entered(input: &mut dyn BufRead) -> Result<(), String> {
    match input.read_line(&mut String::new()).map_err(said)? {
        0 => Err("the input ended, and the phone was not revoked".into()),
        _ => Ok(()),
    }
}

/// For this user only: the line holds the phone's key.
fn write_private(file: &Path, line: &[u8]) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(file)?;
    file.write_all(line)?;
    file.write_all(b"\n")
}

/// As one word of a shell command.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}
