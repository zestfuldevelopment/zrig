use serde_json::Value;
use std::path::PathBuf;
use zrig_demo::redeliver::Log;

fn shared(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../fixtures/protocol/v0")
        .join(name);
    let text = std::fs::read_to_string(path).expect("a shared fixture");
    serde_json::from_str(&text).expect("JSON")
}

fn events(fixture: &Value) -> Vec<Value> {
    fixture["events"].as_array().expect("events").clone()
}

fn expects(fixture: &Value) -> Vec<Value> {
    let steps = fixture["steps"].as_array().expect("steps");
    let found = steps.iter().filter_map(|step| step.get("expect"));
    found.cloned().collect()
}

/// The matrix row's own events, against the values written for them by hand.
#[test]
fn rig_evt_002_the_row_gives_the_cursors_and_states_the_shared_fixture_gives() {
    let written = shared("reorder-and-duplicate.json");
    let log = Log::new(events(&written), "act_phone").expect("a log");
    assert_eq!(log.redeliver().expect("met").row, Some([1, 1, 1, 3]));
    let made = log.fixture().expect("a fixture");
    assert_eq!(made["events"], written["events"]);
    assert_eq!(expects(&made), expects(&written));
}

/// Every shared log that is one session from its first event.
#[test]
fn rig_evt_002_shared_logs_end_the_same_in_any_order() {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fixtures/protocol/v0");
    let (mut with_row, mut without) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(directory).expect("fixtures") {
        let name = entry.expect("an entry").file_name();
        let name = name.to_string_lossy().into_owned();
        if !name.ends_with(".json") {
            continue;
        }
        let fixture = shared(&name);
        // Some hold two sessions, or two events with one sequence, on purpose.
        let Ok(log) = Log::new(events(&fixture), "act_phone") else {
            continue;
        };
        match log.redeliver() {
            Ok(shown) if shown.row.is_some() => with_row.push(name),
            Ok(_) => without.push(name),
            Err(why) => panic!("{name}: {why}"),
        }
    }
    assert!(
        with_row.len() + without.len() >= 5,
        "{with_row:?} {without:?}"
    );
    assert!(!with_row.is_empty() && !without.is_empty());
}

/// A log whose first commit is two events cannot show the row. A later three
/// are tried and named as such, and the fixture does not claim to be the row.
#[test]
fn rig_evt_002_a_later_three_are_not_reported_as_the_row() {
    let fixture = shared("run-ended.json");
    let log = Log::new(events(&fixture), "act_terminal").expect("a log");
    assert!(fixture["events"][0]["ends_commit"] != serde_json::json!(true));
    let shown = log.redeliver().expect("met");
    assert_eq!(shown.row, None);
    let (first, cursors) = shown.later.expect("a later three");
    assert!(first > 1);
    assert_eq!(cursors, [first, first, first, first + 2]);
    let made = log.fixture().expect("a fixture");
    let about = made["about"].as_str().expect("about");
    assert!(about.starts_with("Not the matrix row"), "{about}");
}

#[test]
fn rig_evt_002_a_log_with_a_hole_is_not_taken() {
    let mut events = events(&shared("reorder-and-duplicate.json"));
    events.remove(1);
    assert!(Log::new(events, "act_phone").is_err());
}
