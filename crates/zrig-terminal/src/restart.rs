//! What is said once a provider was started anew (RIG-SES-003, RIG-REN-001). The phone says
//! the same words: `fixtures/text/restart.json` has the cases that both views are tested
//! against.

use zrig_core::proto::{State, Turn};

use crate::usage::drawn_name;

/// The provider by its own label, marked as words from outside.
fn who(label: Option<&str>) -> String {
    match drawn_name(label) {
        Some(name) => format!("‹{name}›"),
        None => "The provider".to_string(),
    }
}

fn label(state: &State) -> Option<&str> {
    state.run.as_ref().map(|run| run.label.as_str())
}

/// Stands in the conversation where the provider began without what is above it.
pub(crate) fn started_again(state: &State) -> String {
    began(label(state))
}

fn began(label: Option<&str>) -> String {
    format!(
        "{} was started again here. It doesn't know anything above this line.",
        who(label)
    )
}

/// Whether a later run, with a provider that starts anew, has taken the place of the one
/// that this turn was lost in.
pub(crate) fn forgotten(state: &State, turn: &Turn) -> bool {
    let run = state.run.as_ref();
    run.is_some_and(|run| run.id != turn.run && run.continues.is_none())
}

/// For a lost turn that the provider has forgotten. `send` says that a message would be
/// taken now: otherwise none is asked for.
pub(crate) fn lost_turn(state: &State, send: bool) -> String {
    lost(label(state), send)
}

fn lost(label: Option<&str>, send: bool) -> String {
    let again = if send {
        ", so say again what you need"
    } else {
        ""
    };
    format!(
        "This turn was lost, and zrig doesn't know what it did last. Check your files. {} \
         doesn't remember this conversation{again}.",
        who(label)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn rig_ses_003_the_sentences_are_those_of_the_shared_table() {
        let table: Value =
            serde_json::from_str(include_str!("../../../fixtures/text/restart.json")).unwrap();
        for (kind, cases) in [("started_again", 0), ("lost_turn", 1)] {
            let rows = table[kind].as_array().unwrap();
            assert!(!rows.is_empty(), "{kind}");
            for case in rows {
                let label = case["provider"].as_str();
                let said = if cases == 0 {
                    began(label)
                } else {
                    lost(label, case["send"].as_bool().unwrap())
                };
                assert_eq!(said, case["words"].as_str().unwrap(), "{}", case["name"]);
            }
        }
    }
}
