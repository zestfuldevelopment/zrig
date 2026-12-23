//! The digest that ties a decision to exactly what was asked.

use zrig_proto::Ask;

/// `sha256:` and the hash of the canonical JSON of `ask`. It covers everything a
/// decision agrees to: the operation, what it does to access, and the options.
///
/// Canonical JSON here is RFC 8785. These values hold only objects, arrays,
/// strings and booleans.
pub fn digest(ask: &Ask) -> String {
    let value =
        serde_json::to_value(ask).expect("this type has string keys and no failing serializers");
    let mut text = String::new();
    canonical(&value, &mut text);
    format!("sha256:{}", sha256(&text))
}

/// The hash in 64 hex digits.
pub(crate) fn sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;

    let mut hex = String::new();
    for byte in Sha256::digest(text.as_bytes()) {
        write!(hex, "{byte:02x}").expect("writing to a string cannot fail");
    }
    hex
}

/// Sorts members itself. A `serde_json` feature chosen elsewhere in the
/// workspace can change the order in which its own map iterates.
fn canonical(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Object(members) => {
            let mut members: Vec<_> = members.iter().collect();
            members.sort_unstable_by_key(|(name, _)| name.encode_utf16().collect::<Vec<u16>>());
            out.push('{');
            for (index, (name, value)) in members.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(name.as_str()).to_string());
                out.push(':');
                canonical(value, out);
            }
            out.push('}');
        }
        Value::Array(values) => {
            out.push('[');
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                canonical(value, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}
