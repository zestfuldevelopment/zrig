use serde_json::Value;
use std::process::{Command, Stdio};

/// Every step that is written is met, and the rest say that they are not, so
/// the command cannot be taken for a whole M0 run.
#[test]
fn rig_ses_002_rig_cmd_001_002_003_005_006_rig_auth_002_each_written_step_is_met() {
    let ran = Command::new(env!("CARGO_BIN_EXE_zrig-demo"))
        .args(["run", "--json"])
        .stdin(Stdio::null())
        .output()
        .expect("the program runs");
    let out = String::from_utf8_lossy(&ran.stdout);
    let err = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(2), "{out}\n{err}");
    let results: Vec<Value> = out
        .lines()
        .skip(1)
        .map(|line| serde_json::from_str(line).expect("JSON"))
        .collect();
    let words: Vec<&str> = results
        .iter()
        .filter_map(|step| step["result"].as_str())
        .collect();
    let written = [1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
    let expected: Vec<&str> = (1..=12)
        .map(|step| {
            if written.contains(&step) {
                "met"
            } else {
                "blocked"
            }
        })
        .collect();
    assert_eq!(words, expected, "{out}\n{err}");
}
