//! Two commands are committed and their replies are lost: a message from the
//! phone and an approval from the terminal. Each is sent again, to the same host
//! or to one that was started again (RIG-CMD-001, RIG-CMD-005).

use super::{Stage, conflict, decide, ending::Provider, expect_record, message, pending};
use serde_json::Value;
use std::time::Duration;
use zrig_core::Sync;
use zrig_core::proto::{Command, Outcome, RequestStatus};

/// The time between the things that the provider does in these cases.
const PACE: Duration = Duration::from_millis(400);

impl Stage {
    pub fn lost_reply(&mut self) -> Result<String, String> {
        self.lose_and_send_again(false)?;
        Ok(
            "a message from the phone and an approval from the terminal were committed and their \
             replies lost; each client reconnected and sent its command again, the host answered \
             with the first result and the place it was recorded, and the provider got the message \
             once and the approval once"
                .into(),
        )
    }

    pub fn restarted(&mut self) -> Result<String, String> {
        self.lose_and_send_again(true)?;
        Ok(
            "the same, with the host and its provider stopped and started again before either \
             client returned: the new host answered each command with its first result and the \
             place it was recorded before the restart, and neither reached a provider again"
                .into(),
        )
    }

    fn lose_and_send_again(&mut self, restart: bool) -> Result<(), String> {
        let mut stage = Stage::open_ending(&self.launch.program, PACE, Provider::Waits)?;
        stage.attach()?;
        let phone = stage.phone.as_mut().ok_or("no phone")?;
        phone.until("a session that takes a message", |replica| {
            *replica.sync() == Sync::Live
        })?;
        let said = phone.prepare(message())?;
        phone.deliver(&said)?;
        stage.sent.messages += 1;

        // The terminal is asked only once the message has been committed.
        stage.terminal.until("a request", |replica| {
            *replica.sync() == Sync::Live && pending(replica.state()).is_some()
        })?;
        // The phone has read nothing since it sent, so its reply is lost.
        stage.phone.as_mut().ok_or("no phone")?.disconnect();
        let request = pending(stage.terminal.state()).ok_or("no request")?;
        let request = request.clone();
        let allow = decide(&request, conflict::allowed(&request, true)?);
        let allow = stage.terminal.prepare(allow)?;
        stage.terminal.deliver(&allow)?;
        stage.sent.answers += 1;
        stage.sent.runs += 1;
        // The provider has the answer, and the terminal has read nothing.
        expect_record(&stage.record, "ran make install", 1, super::PATIENCE)?;
        stage.terminal.disconnect();

        if restart {
            stage.restart()?;
        }
        let target = stage.phone_target.clone();
        stage.phone.as_mut().ok_or("no phone")?.reconnect(target)?;
        let target = stage.terminal_target.clone();
        stage.terminal.reconnect(target)?;

        for (who, command) in [("phone", &said), ("terminal", &allow)] {
            stage
                .first_result(who, command)
                .map_err(|why| format!("the {who}'s command: {why}"))?;
        }
        let phone = stage.phone.as_mut().ok_or("no phone")?;
        let head = stage.terminal.cursor().max(phone.cursor());
        for view in [&mut stage.terminal, phone] {
            view.until("the same place", |replica| {
                replica.cursor().is_some_and(|c| c.sequence >= head)
            })?;
        }
        let state = stage.terminal.state();
        if state != stage.phone.as_ref().ok_or("no phone")?.state() {
            return Err("the two hold different state".into());
        }
        let now = state.requests.iter().find(|r| r.id == request.id);
        if state.requests.len() != 1 || now.map(|r| r.status) != Some(RequestStatus::Decided) {
            return Err(format!("the requests are {:?}", state.requests));
        }
        stage.counted()?;
        // It counts the provider's record again once nothing can be added.
        stage.close()
    }

    /// The client sends the command again, and is told what was first decided.
    fn first_result(&mut self, who: &str, command: &Command) -> Result<(), String> {
        let view = match who {
            "phone" => self.phone.as_mut().ok_or("no phone")?,
            _ => &mut self.terminal,
        };
        let reply = view.reply(command)?;
        if view.had.resent != [command.id.clone()] {
            return Err(format!("it sent again {:?}", view.had.resent));
        }
        let answered = view.answered(command)?;
        if reply.outcome != Outcome::Accepted || answered != Some(Outcome::Accepted) {
            return Err(format!(
                "answered {:?}, settled as {answered:?}",
                reply.outcome
            ));
        }
        let id = serde_json::to_value(&command.id).map_err(|e| e.to_string())?;
        let recorded = |view: &crate::view::View| -> Vec<u64> {
            let events = view.had.events.iter();
            events
                .filter(|e| e["kind"] == "command.recorded" && e["body"]["command"] == id)
                .filter_map(|e| e["cursor"]["sequence"].as_u64())
                .collect()
        };
        let receipts = recorded(view);
        if receipts.len() != 1 || reply.sequence != Some(receipts[0]) {
            return Err(format!(
                "recorded at {receipts:?}, the reply names {:?}",
                reply.sequence
            ));
        }
        let dispatched =
            view.had.events.iter().filter(|e: &&Value| {
                e["kind"] == "dispatch.intended" && e["body"]["command"] == id
            });
        match dispatched.count() {
            1 => Ok(()),
            n => Err(format!("the log holds {n} dispatches of it")),
        }
    }
}
