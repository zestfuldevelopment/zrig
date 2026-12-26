//! What a person answered, or that zrig refused, in one sentence. The phone says the same
//! words: `fixtures/text/answered.json` and `refused.json` have the cases that both views
//! are tested against.

use zrig_core::proto::*;

use crate::layout::{asking_run, is_tested, may_be_reordered};
use crate::text;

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

/// The command that zrig refused to have run, and why, where one sentence under the tool's
/// line can stand for the card. Only once that line says that it did not run. `None` for the
/// reasons that are not known well enough to be put in one sentence, and where the card
/// shows the command a second way, in the order in which it runs.
pub(crate) fn refused<'a>(state: &State, request: &'a Request) -> Option<(&'a ItemId, Refusal)> {
    let (RequestStatus::Withdrawn, Some(WithdrawReason::ExpandsAccess)) =
        (request.status, &request.reason)
    else {
        return None;
    };
    let Ask::Approval {
        operation, access, ..
    } = &request.ask
    else {
        return None;
    };
    let why = match access {
        Some(Access::Expands) => Refusal::MoreAccess,
        None => match asking_run(state, request).and_then(|run| run.provider.as_ref()) {
            Some(RunProvider { version: None, .. }) => Refusal::NoVersion,
            Some(
                provider @ RunProvider {
                    version: Some(version),
                    ..
                },
            ) if !is_tested(provider) => Refusal::Unchecked {
                version: version.clone(),
                host: provider.host.clone(),
            },
            _ => Refusal::Unknown,
        },
        Some(_) => return None,
    };
    let id = request.item.as_ref()?;
    let item = state.items.iter().find(|item| item.id == *id)?;
    let tool_says = item.kind == ItemKind::Tool
        && item.operation.as_ref() == Some(operation)
        && item.outcome == Some(ItemOutcome::NotRun);
    let command = matches!(operation, Operation::Command { .. });
    (tool_says && command && !may_be_reordered(operation)).then_some((id, why))
}

/// Why zrig refused.
pub(crate) enum Refusal {
    MoreAccess,
    Unknown,
    NoVersion,
    Unchecked { version: String, host: String },
}

impl Refusal {
    pub(crate) fn words(&self) -> String {
        let why = match self {
            Self::MoreAccess => "this would give the provider more access than it has now".into(),
            Self::Unknown => "zrig cannot tell whether this widens access".into(),
            Self::NoVersion => "zrig does not know the provider's version, and cannot tell \
                                whether this widens access"
                .into(),
            Self::Unchecked { version, host } => format!(
                "zrig has not checked version {} on {}, and cannot tell whether this widens \
                 access",
                text::quoted(version, 24),
                text::quoted(host, 24)
            ),
        };
        format!("Refused: {why}.")
    }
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
    fn rig_auth_003_a_refusal_is_said_as_in_the_shared_table() {
        let table: Value =
            serde_json::from_str(include_str!("../../../fixtures/text/refused.json")).unwrap();
        let cases = table["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 4);
        for case in cases {
            let refusal = match case["why"].as_str().unwrap() {
                "more_access" => Refusal::MoreAccess,
                "unknown" => Refusal::Unknown,
                "no_version" => Refusal::NoVersion,
                "unchecked" => Refusal::Unchecked {
                    version: case["version"].as_str().unwrap().into(),
                    host: case["host"].as_str().unwrap().into(),
                },
                other => panic!("no such reason: {other}"),
            };
            assert_eq!(refusal.words(), case["words"].as_str().unwrap(), "{case}");
        }
    }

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
