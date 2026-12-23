//! Sessions for a person to use: a real terminal and the iPhone app join one
//! host. `revoke` revokes the phone when the person says (RIG-AUTH-002).
//! `linked` does the same for M0's linked run, and then tells from the log who
//! did what (RIG-SES-001, RIG-REN-001).

use super::{PHONE, Stage, TERMINAL, actor};
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use zrig_client::connect::Target;
use zrig_core::proto::{Answer, Ask, RequestStatus, RunStatus};
use zrig_host::demo::Phone;
use zrig_host::host::Input;

/// How long the host has to send nothing before the log counts as read.
const QUIET: Duration = Duration::from_millis(500);

/// How a client joins: the folder of the session, and the file with the
/// phone's line.
struct Place {
    directory: PathBuf,
    phone: PathBuf,
}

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
        let place = self.invite(as_json, out)?;
        instructions(
            &place,
            "Type a message in the terminal. When both show it, press Enter here to revoke the \
             phone.",
            out,
        )?;
        if let Err(why) = entered(input) {
            self.stop()?;
            return Err(why);
        }
        self.revoke_phone(out)?;
        // Stopping is right whether or not anyone is there to ask for it.
        let _ = entered(input);
        self.stop()?;
        self.provider_counts(out)
    }

    /// The host of M0's linked run. A person works the terminal and the app, and
    /// judges what they show. This prints what the log and the provider's
    /// record hold, and judges nothing.
    pub fn linked(
        &mut self,
        as_json: bool,
        input: &mut dyn BufRead,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let place = self.invite(as_json, out)?;
        writeln!(out, "Session {}.", self.session.as_str()).map_err(said)?;
        // Nothing else is connected while the people work: only theirs.
        self.terminal.disconnect();
        instructions(
            &place,
            "Turns alternate: the first message gets a command that takes a while and then an \
             approval, the second a question, and so on. Press Enter here to revoke the phone.",
            out,
        )?;
        if let Err(why) = entered(input) {
            self.stop()?;
            return Err(why);
        }
        let target = self.terminal_target.clone();
        self.terminal.reconnect(target)?;
        self.revoke_phone(out)?;
        let _ = entered(input);
        // All that was committed while the people worked.
        self.terminal.drain(QUIET)?;
        for line in self.summary() {
            writeln!(out, "{line}").map_err(said)?;
        }
        self.stop()?;
        self.provider_counts(out)
    }

    fn invite(&mut self, as_json: bool, out: &mut dyn Write) -> Result<Place, String> {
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
        let phone = self.root.path().join("phone.json");
        write_private(&phone, &serde_json::to_vec(&line).map_err(said)?).map_err(said)?;
        let directory = self.root.path().join("s");
        if as_json {
            let place = json!({"session_folder": directory, "phone_line": phone});
            writeln!(out, "{place}").map_err(said)?;
        }
        Ok(Place { directory, phone })
    }

    fn revoke_phone(&mut self, out: &mut dyn Write) -> Result<(), String> {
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
        .map_err(said)
    }

    /// What the log says was asked, answered, interrupted and turned down.
    fn summary(&self) -> Vec<String> {
        let who = |id: &str| match id {
            PHONE => "the phone",
            TERMINAL => "the terminal",
            _ => "another",
        };
        let state = self.terminal.state();
        let mut lines = vec!["\nFrom the session's log:".to_owned()];
        for request in &state.requests {
            let asked = match &request.ask {
                Ask::Approval { .. } => "approval",
                Ask::Question { .. } => "question",
            };
            let came = match (&request.decision, request.status) {
                (Some(decision), _) => {
                    let answer = match &decision.answer {
                        // As the two screens name it.
                        Answer::Option { option } => {
                            let options = match &request.ask {
                                Ask::Approval { options, .. } => options.as_slice(),
                                Ask::Question { .. } => &[],
                            };
                            let chosen = options.iter().find(|known| known.id == *option);
                            chosen.map_or_else(
                                || option.as_str().to_owned(),
                                |known| known.label.clone(),
                            )
                        }
                        Answer::Answers { answers } => {
                            let all: Vec<&str> = answers
                                .iter()
                                .flat_map(|answer| answer.values.iter().map(String::as_str))
                                .collect();
                            all.join(", ")
                        }
                    };
                    format!("answered {answer:?} by {}", who(decision.by.as_str()))
                }
                (None, RequestStatus::Pending) => "not answered".to_owned(),
                (None, _) => format!("withdrawn, {:?}", request.reason),
            };
            lines.push(format!("  {asked} {}: {came}", request.id.as_str()));
        }
        for (number, turn) in state.turns.iter().enumerate() {
            let ended = turn
                .outcome
                .map_or_else(|| "still running".to_owned(), |o| format!("{o:?}"));
            let interrupts: Vec<String> = turn
                .interrupts
                .iter()
                .map(|interrupt| {
                    let status = interrupt.dispatch.as_ref().map(|d| d.status);
                    format!(
                        ", interrupted by {} ({status:?})",
                        who(interrupt.by.as_str())
                    )
                })
                .collect();
            lines.push(format!(
                "  turn {}: {ended}{}",
                number + 1,
                interrupts.concat()
            ));
        }
        let text = |value: &Value| value.as_str().unwrap_or("?").to_owned();
        for event in &self.terminal.had.events {
            let body = &event["body"];
            let at = &event["cursor"]["sequence"];
            if event["kind"] == "command.recorded" && body["outcome"]["status"] != "accepted" {
                lines.push(format!(
                    "  event {at}: a command of {} turned down, {}",
                    who(&text(&body["actor"])),
                    text(&body["outcome"]["reason"])
                ));
            }
            if event["kind"] == "actor.revoked" {
                lines.push(format!(
                    "  event {at}: {} revoked",
                    who(&text(&body["actor"]))
                ));
            }
        }
        lines
    }

    fn provider_counts(&self, out: &mut dyn Write) -> Result<(), String> {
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

fn instructions(place: &Place, then: &str, out: &mut dyn Write) -> Result<(), String> {
    writeln!(
        out,
        "The provider is scripted and runs nothing: no AI takes part.\n\
         In a second window, in the zrig folder, join with a terminal:\n\n    \
         cargo run --locked -p zrig-cli -- attach {}\n\n\
         In a third, join with the iPhone app (on a Mac):\n\n    \
         ZRIG_LINE={} ios/scripts/demo.sh\n\n\
         {then}",
        quoted(&place.directory),
        quoted(&place.phone),
    )
    .map_err(said)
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
