//! What a session has used, in one sentence (RIG-COST-001). The phone says the same words:
//! `fixtures/text/usage.json` has the cases that both views are tested against.

use zrig_core::proto::State;
use zrig_core::{Sum, Sync, TotalUsage, total_usage};

use crate::client::Client;
use crate::layout::{NAME_WIDTH, Page, Row, Style};
use crate::text;

/// Under this many millionths of a dollar, cents would show a sum as nothing.
const CENT: u64 = 10_000;

/// A provider's label as it is drawn in a sentence, or nothing if there is none to read.
/// A longer one is cut, counted in characters and not in columns, so that the phone cuts
/// at the same place.
pub(crate) fn drawn_name(label: Option<&str>) -> Option<String> {
    let drawn = label.map(text::inline).unwrap_or_default();
    if drawn.trim().is_empty() {
        None
    } else if drawn.chars().count() > NAME_WIDTH {
        let kept: String = drawn.chars().take(NAME_WIDTH - 1).collect();
        Some(format!("{kept}…"))
    } else {
        Some(drawn)
    }
}

fn name(label: Option<&str>) -> String {
    drawn_name(label).unwrap_or_else(|| "the provider".to_string())
}

/// The line for this session. `current` says that the view has all that the host has said:
/// otherwise more may have been used since, and each number is only the least.
pub(crate) fn line(state: &State, current: bool) -> String {
    let label = state.run.as_ref().map(|run| run.label.as_str());
    words(total_usage(state).as_ref(), &name(label), current)
}

/// The line as a person leaves the view. Nothing if nobody has been heard, or no turn
/// ever began.
pub(crate) fn at_the_end(page: Page, client: &Client, out: &mut Vec<Row>) {
    let state = client.state();
    if !client.connecting() && !state.turns.is_empty() {
        let current = *client.sync() == Sync::Live;
        page.say(out, Style::Chrome, &line(state, current));
    }
}

fn words(total: Option<&TotalUsage>, provider: &str, current: bool) -> String {
    let Some(total) = total else {
        return "Used so far: not known yet.".to_string();
    };
    let least = |sum: Sum| {
        if sum.whole && current {
            ""
        } else {
            "at least "
        }
    };
    let number = |sum: Sum| format!("{}{}", least(sum), grouped(sum.value));
    let input = total.input_tokens;
    let cached = total.cached_input_tokens;
    let output = total.output_tokens;
    let tokens = if (input, cached, output) == (None, None, None) {
        "tokens not reported".to_string()
    } else {
        let mut words = match input {
            Some(sum) => {
                let unit = if sum.value == 1 { "token" } else { "tokens" };
                format!("{} {unit} in", number(sum))
            }
            None => "tokens in not reported".to_string(),
        };
        match cached {
            Some(sum) => {
                let of = if input.is_some() { " of them" } else { "" };
                words.push_str(&format!(" ({}{of} from the cache)", number(sum)));
            }
            None if input.is_some() => words.push_str(" (from the cache: not reported)"),
            None => {}
        }
        match output {
            Some(sum) => words.push_str(&format!(", {} out", number(sum))),
            None => words.push_str(", tokens out not reported"),
        }
        words
    };
    let cost = match total.estimated_cost_usd_micros {
        Some(sum) => {
            let whole = sum.whole && current;
            let how = if whole { "about " } else { "at least " };
            let amount = dollars(sum.value, whole);
            format!("{how}{amount}, estimated by {provider}, not a bill")
        }
        None => "not reported".to_string(),
    };
    format!("Used so far: {tokens}. Cost: {cost}.")
}

/// The nearest cent, or the cent below for a sum that is only the least. Below one cent,
/// the sum as it is.
fn dollars(micros: u64, whole: bool) -> String {
    if (1..CENT).contains(&micros) {
        let exact = format!("$0.{micros:06}");
        return exact.trim_end_matches('0').to_string();
    }
    let half = if whole { CENT / 2 } else { 0 };
    let cents = micros.saturating_add(half) / CENT;
    format!("${}.{:02}", grouped(cents / 100), cents % 100)
}

/// With a comma after each three digits from the right.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn rig_cost_001_the_line_says_what_the_shared_table_says() {
        let table: Value =
            serde_json::from_str(include_str!("../../../fixtures/text/usage.json")).unwrap();
        let cases = table["cases"].as_array().unwrap();
        assert!(!cases.is_empty());
        for case in cases {
            let sum = |total: &Value, name: &str| {
                total.get(name).map(|sum| Sum {
                    value: sum["value"].as_u64().unwrap(),
                    whole: sum["whole"].as_bool().unwrap(),
                })
            };
            let total = &case["total"];
            let total = (!total.is_null()).then(|| TotalUsage {
                input_tokens: sum(total, "input_tokens"),
                cached_input_tokens: sum(total, "cached_input_tokens"),
                output_tokens: sum(total, "output_tokens"),
                estimated_cost_usd_micros: sum(total, "estimated_cost_usd_micros"),
            });
            let current = case["current"].as_bool().unwrap_or(true);
            let provider = name(case["provider"].as_str());
            assert_eq!(
                words(total.as_ref(), &provider, current),
                case["words"].as_str().unwrap(),
                "{}",
                case["name"]
            );
        }
    }
}
