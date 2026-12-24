//! What a person answered, in one sentence. The phone says the same words:
//! `fixtures/text/answered.json` has the cases that both views are tested against.

use zrig_core::proto::*;

/// The item that an answered approval was about, and the sentence that can stand for its
/// card. Only once the tool's own line says how it ended: that line says whether it ran,
/// and the sentence does not. `None` also where the card shows something that must not be
/// lost: an answer that the provider may not have, a tool that did what was denied, or
/// other than what was asked.
pub(crate) fn settled<'a>(state: &State, request: &'a Request) -> Option<(&'a ItemId, Said)> {
    let (RequestStatus::Decided, Some(decision)) = (request.status, &request.decision) else {
        return None;
    };
    // Each status that is left out is worth reading.
    let status = decision.dispatch.as_ref().map(|d| d.status);
    matches!(
        status,
        Some(DispatchStatus::Sent | DispatchStatus::Closed | DispatchStatus::Acknowledged)
    )
    .then_some(())?;
    let (
        Ask::Approval {
            operation, options, ..
        },
        Answer::Option { option },
    ) = (&request.ask, &decision.answer)
    else {
        return None;
    };
    let chosen = options.iter().find(|known| known.id == *option)?;
    let id = request.item.as_ref()?;
    let item = state.items.iter().find(|item| item.id == *id)?;
    let tool_says = item.kind == ItemKind::Tool && item.operation.as_ref() == Some(operation);
    let fits = match item.outcome.as_ref()? {
        ItemOutcome::NotRun => true,
        ItemOutcome::Completed | ItemOutcome::Failed | ItemOutcome::Cancelled => {
            chosen.effect == Effect::Allow
        }
        ItemOutcome::Ended | ItemOutcome::Unresolved | ItemOutcome::Other(_) => false,
    };
    (tool_says && fits).then_some((
        id,
        Said {
            effect: chosen.effect,
            scope: chosen.scope,
            ends_turn: chosen.ends_turn,
        },
    ))
}

/// What was chosen, by what it does and not by the provider's label.
pub(crate) struct Said {
    effect: Effect,
    scope: Scope,
    ends_turn: bool,
}

impl Said {
    /// `who` is "You", or another actor's quoted label.
    pub(crate) fn words(&self, who: &str) -> String {
        let what = match (self.effect, self.scope) {
            (Effect::Allow, Scope::Once) => "allowed this once",
            (Effect::Allow, Scope::Session) => "allowed this for the session",
            (Effect::Allow, Scope::Persistent) => "allowed this, and had it remembered",
            (Effect::Deny, Scope::Once) => "denied this",
            (Effect::Deny, Scope::Session) => "denied this for the session",
            (Effect::Deny, Scope::Persistent) => "denied this, and had it remembered",
        };
        let end = if self.ends_turn {
            " and ended the turn"
        } else {
            ""
        };
        format!("{who} {what}{end}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn rig_auth_003_the_sentence_is_that_of_the_shared_table() {
        let table: Value =
            serde_json::from_str(include_str!("../../../fixtures/text/answered.json")).unwrap();
        let cases = table["cases"].as_array().unwrap();
        // Every effect and scope, with and without the end of the turn.
        assert!(cases.len() >= 12);
        for case in cases {
            let said = Said {
                effect: serde_json::from_value(case["effect"].clone()).unwrap(),
                scope: serde_json::from_value(case["scope"].clone()).unwrap(),
                ends_turn: case["ends_turn"].as_bool().unwrap(),
            };
            let who = case["who"].as_str().unwrap();
            assert_eq!(said.words(who), case["words"].as_str().unwrap(), "{case}");
        }
    }
}
