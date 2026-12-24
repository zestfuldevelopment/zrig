use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;
use zrig_demo::stage::Stage;

/// The program as it is run: the real host, session logic and bridge, the
/// scripted provider in a process of its own, and two clients.
#[test]
fn rig_ses_001_rig_evt_002_the_first_demonstration_is_met() {
    let ran = Command::new(env!("CARGO_BIN_EXE_zrig-demo"))
        .args(["first", "--json"])
        .stdin(Stdio::null())
        .output()
        .expect("the program runs");
    let out = String::from_utf8_lossy(&ran.stdout);
    let err = String::from_utf8_lossy(&ran.stderr);
    assert_eq!(ran.status.code(), Some(0), "{out}\n{err}");
    let mut lines = out.lines();
    let notice = lines.next().unwrap_or_default();
    assert!(notice.starts_with(r#"{"notice":""#), "{out}");
    assert!(
        notice.contains("scripted") && notice.contains("simulated"),
        "{out}"
    );
    let steps: Vec<&str> = lines.collect();
    assert_eq!(steps.len(), 3, "{out}");
    assert!(
        steps.iter().all(|step| step.contains(r#""result":"met""#)),
        "{out}"
    );
}

/// The host and both clients are there before the provider has counted its own start.
#[test]
fn rig_ses_001_a_provider_that_starts_late_is_still_counted_once() {
    let program = Path::new(env!("CARGO_BIN_EXE_zrig-demo"));
    let pace = Duration::from_millis(50);
    let mut stage = Stage::open_late(program, pace, Duration::from_secs(1)).expect("it opens");
    let attached = stage.attach();
    stage.close().expect("it closes");
    attached.expect("one start, counted when it comes");
}
