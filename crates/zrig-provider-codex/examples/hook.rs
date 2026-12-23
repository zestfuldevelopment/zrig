//! Prototype for ZRIG-30, option D. Not for `main`. Blocks every request that has
//! any field besides the command.

use serde_json::{Value, json};

fn main() {
    if std::env::args().nth(1).as_deref() == Some("fail") {
        std::process::exit(1);
    }
    let input: Value = serde_json::from_reader(std::io::stdin()).expect("JSON input");
    let fields = input["tool_input"].as_object().expect("tool input");
    if fields.keys().any(|name| name != "command") {
        let decision = json!({"behavior": "deny", "message": "zrig keeps commands in the sandbox"});
        println!(
            "{}",
            json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": decision}})
        );
    }
}
