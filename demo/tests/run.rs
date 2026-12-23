use serde_json::Value;
use std::process::{Command, Stdio};

/// Every step is run and met. That is what this program can show with a
/// scripted provider and simulated clients, and not M0's evidence by itself.
#[test]
fn rig_ses_001_002_rig_cmd_001_002_003_005_006_rig_auth_002_rig_ren_002_each_step_is_met() {
    let ran = Command::new(env!("CARGO_BIN_EXE_zrig-demo"))
        .args(["run", "--json"])
        .stdin(Stdio::null())
        .output()
        .expect("the program runs");
    let out = String::from_utf8_lossy(&ran.stdout);
    let err = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(0), "{out}\n{err}");
    let results: Vec<Value> = out
        .lines()
        .skip(1)
        .map(|line| serde_json::from_str(line).expect("JSON"))
        .collect();
    let words: Vec<&str> = results
        .iter()
        .filter_map(|step| step["result"].as_str())
        .collect();
    assert_eq!(words, ["met"; 12], "{out}\n{err}");
}
