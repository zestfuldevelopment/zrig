//! What the provider sent and zrig could not take in. The host writes a notice for each,
//! in words for those who make zrig; a view says it once, and keeps them in the details.

use zrig_core::proto::*;

use crate::text;

/// How the host's notices about it start. `fixtures/text/unknown.json` has them for the
/// phone too, and a test holds them to the words of the host.
const STARTS: [&str; 2] = [
    "The provider sent something that zrig does not know: ",
    "The provider sent something that zrig cannot read: ",
];

pub(crate) fn is_notice(item: &Item) -> bool {
    item.kind == ItemKind::Notice && STARTS.iter().any(|start| item.text.starts_with(start))
}

/// The line that stands for all of them.
pub(crate) fn words(state: &State) -> String {
    let provider = state.run.as_ref().map_or_else(
        || "The provider".to_string(),
        |run| text::inline(&run.label),
    );
    format!("{provider} sent something that zrig doesn't know.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn rig_ren_001_the_words_are_those_of_the_shared_table_and_of_the_host() {
        let table: Value =
            serde_json::from_str(include_str!("../../../fixtures/text/unknown.json")).unwrap();
        let starts: Vec<&str> = table["starts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|start| start.as_str().unwrap())
            .collect();
        assert_eq!(starts, STARTS);
        // The host's words are in its source. A change there is to be made here too.
        let host = include_str!("../../zrig-bridge/src/lib.rs");
        for start in STARTS {
            assert!(host.contains(&format!("\"{start}{{")), "{start}");
        }
        let said = table["words"].as_str().unwrap();
        let before_a_run = said.replace("{provider}", "The provider");
        assert_eq!(words(&State::default()), before_a_run);
    }
}
