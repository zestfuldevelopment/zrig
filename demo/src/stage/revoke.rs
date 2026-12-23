//! The phone is revoked while events are streaming (RIG-AUTH-002).

use super::{PHONE, Stage, TERMINAL, actor, command, conflict, decide, done, pending, running};
use crate::view::View;
use serde_json::Value;
use zrig_core::proto::{CloseReason, CommandBody, Interrupt};
use zrig_core::{Replica, Sync};
use zrig_host::host::Input;

/// Said next to the result, because the result does not hold beyond it.
const LIMIT: &str = "Not shown: if an older copy of the whole session folder were restored \
                     now, the phone could have its access back without the host noticing \
                     (the known limit of RIG-EVT-005)";

impl Stage {
    pub fn revoke(&mut self) -> Result<String, String> {
        self.ask_for_work()?;
        let mut phone = self.phone.take().ok_or("no phone")?;
        phone.until("a request while a command still runs", |replica| {
            let state = replica.state();
            *replica.sync() == Sync::Live && pending(state).is_some() && running(state)
        })?;
        let turn = phone.state().turns.last().ok_or("no turn")?.id.clone();
        let test = command(phone.state(), "make test").ok_or("no command")?;
        let test = test.id.clone();
        let request = pending(phone.state()).ok_or("no request")?;
        let allow = decide(request, conflict::allowed(request, true)?);
        // What a device does that has not heard yet: it may do both when it
        // makes the commands, and neither when they arrive.
        let answer = phone.prepare(allow)?;
        let interrupt = phone.prepare(CommandBody::Interrupt(Interrupt { turn }))?;
        let snapshots = phone.had.snapshots;
        let hosted = self.hosted.as_ref().ok_or("no host")?;
        let revoke = Input::Revoke {
            actor: actor(PHONE)?,
        };
        if !hosted.server().inputs().send(revoke) {
            return Err("the host has stopped".into());
        }
        let sent = phone.deliver(&answer).is_ok() && phone.deliver(&interrupt).is_ok();
        phone.until("word that it is revoked", revoked)?;

        // The other one carries on. A command ends, which the phone must not
        // hear of, and by then what it sent has long arrived.
        self.terminal.until("the command to end", |replica| {
            let mut items = replica.state().items.iter();
            items.any(|item| item.id == test && item.outcome.is_some())
        })?;
        let committed = |events: &[Value]| {
            events.iter().any(|event| {
                let event = event.to_string();
                event.contains(answer.id.as_str()) || event.contains(interrupt.id.as_str())
            })
        };
        if committed(&self.terminal.had.events) {
            return Err("what the revoked phone sent was committed".into());
        }
        let request = pending(self.terminal.state()).ok_or("no request")?;
        let allow = decide(request, conflict::allowed(request, true)?);
        self.terminal.send(allow)?;
        self.sent.answers += 1;
        self.sent.runs += 1;
        self.terminal
            .until("the end of the turn", |replica| done(replica.state()))?;
        self.installed(self.terminal.state(), TERMINAL)?;

        let events = &self.terminal.had.events;
        let revocation = events
            .iter()
            .find(|event| event["kind"] == "actor.revoked" && event["body"]["actor"] == PHONE);
        let revoked_at = revocation
            .and_then(sequence)
            .ok_or("the terminal was not told of a revocation")?;
        // What the host had handed over before it revoked may still arrive, so
        // the order in the log counts and not the time at which it came.
        let last = phone.had.events.iter().filter_map(sequence).max();
        if last.is_some_and(|last| last >= revoked_at) || phone.had.snapshots != snapshots {
            return Err(format!(
                "revoked at event {revoked_at}, the phone got events up to {last:?} and {} \
                 snapshots more",
                phone.had.snapshots - snapshots
            ));
        }
        let after = self.terminal.cursor().saturating_sub(revoked_at);
        if after == 0 {
            return Err("nothing was written after the revocation".into());
        }
        let turn = self.terminal.state().turns.last().ok_or("no turn")?;
        if committed(events) || !turn.interrupts.is_empty() {
            return Err("what the revoked phone sent was committed".into());
        }

        // A device that does not heed what it was told, and connects again.
        let mut again = View::attach(
            self.phone_target.clone(),
            actor(PHONE)?,
            self.session.clone(),
        )?;
        again.until("the refusal", revoked)?;
        if !again.had.events.is_empty() || again.had.snapshots != 0 {
            return Err("a new connection of the revoked phone was sent the session".into());
        }
        self.counted()?;

        let late = if sent {
            "the allow and the interrupt that it sent on the old connection right after were not \
             recorded and did not reach the provider"
        } else {
            "its connection was already closed when it tried to answer"
        };
        Ok(format!(
            "revoked with a request open and `make test` running: the phone was told `revoked` and \
             got no event from the revocation on (event {revoked_at}), though {after} more \
             followed; {late}; a new connection with its key was told the same and got no event; \
             the terminal approved and the turn completed. {LIMIT}"
        ))
    }
}

fn revoked(replica: &Replica) -> bool {
    *replica.sync()
        == Sync::Closed {
            reason: CloseReason::Revoked,
        }
}

fn sequence(event: &Value) -> Option<u64> {
    event["cursor"]["sequence"].as_u64()
}
