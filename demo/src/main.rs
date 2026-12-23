use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;
use zrig_demo::redeliver::{Log, Shown};
use zrig_demo::stage::{Stage, is_provider, play_the_provider};
use zrig_demo::steps::{FIRST, How, Outcome, RUN, Step, exit_code};

const USAGE: &str = "usage: zrig-demo first [--json] [--slow]
       zrig-demo run [--json] [--slow]
       zrig-demo linked [--json]
       zrig-demo revoke [--json]
       zrig-demo redeliver <log.json> <viewer> [<directory for a fixture>]";

/// Said first by every command that runs a step, so that its output is never
/// taken for a real provider's or a real view's.
const NOTICE: &str = "The provider is scripted and runs nothing: no AI takes part. \
                      The terminal and the phone are simulated clients, with no screen.";
/// How long a person gets to read what the next step shows.
const PAUSE: Duration = Duration::from_secs(3);
/// How long the scripted provider waits before each thing it does.
const PACE: Duration = Duration::from_millis(150);
/// The same, for somebody watching.
const SLOW_PACE: Duration = Duration::from_millis(1500);
/// The same, for somebody at a terminal and a phone, as `zrig` has it.
const HAND_PACE: Duration = Duration::from_secs(3);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [which @ ("first" | "run"), flags @ ..]
            if flags.iter().all(|f| ["--json", "--slow"].contains(f)) =>
        {
            let steps = if *which == "first" { FIRST } else { RUN };
            run(steps, flags.contains(&"--json"), flags.contains(&"--slow"))
        }
        ["revoke"] => by_hand(false),
        ["revoke", "--json"] => by_hand(true),
        ["linked"] => linked(false),
        ["linked", "--json"] => linked(true),
        ["redeliver", log, viewer] => redeliver(log, viewer, None),
        ["redeliver", log, viewer, to] => redeliver(log, viewer, Some(to)),
        // The host starts this program again as its provider.
        [word, record, pace, late] if is_provider(word) => provider(word, record, pace, late),
        // What the adapter adds when it resumes a session.
        [word, record, pace, late, "--resume", _] if is_provider(word) => {
            provider(word, record, pace, late)
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(64)
        }
    }
}

fn provider(word: &str, record: &str, pace: &str, late: &str) -> ExitCode {
    let millis = |text: &str| {
        text.parse::<u64>()
            .map_err(|_| "not a number of milliseconds".to_owned())
    };
    let played = millis(late).and_then(|late| {
        std::thread::sleep(Duration::from_millis(late));
        play_the_provider(word, PathBuf::from(record), millis(pace)?)
    });
    match played {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(why) => {
            eprintln!("{why}");
            ExitCode::from(1)
        }
    }
}

fn run(steps: &[Step], as_json: bool, slow: bool) -> ExitCode {
    let pace = if slow { SLOW_PACE } else { PACE };
    // Opened by the first step that runs, and kept for the rest.
    let mut stage = None;
    let mut failed = false;
    let mut outcomes = Vec::new();
    if steps.iter().any(|step| matches!(step.how, How::Runs(_))) {
        if as_json {
            println!("{}", json!({"notice": NOTICE}));
        } else {
            println!("{NOTICE}");
        }
    }
    for (number, step) in steps.iter().enumerate() {
        let number = number + 1;
        if !as_json {
            println!("{number:2}. {}", step.shows);
        }
        if slow {
            std::thread::sleep(PAUSE);
        }
        let outcome = match step.how {
            How::Waits(what) => Outcome::Blocked(what.into()),
            How::Runs(_) if failed => Outcome::Blocked("an earlier step was not met".into()),
            How::Runs(act) => match on_stage(&mut stage, pace, act) {
                Ok(observed) => Outcome::Met(observed),
                Err(why) => {
                    failed = true;
                    Outcome::NotMet(why)
                }
            },
        };
        report(number, step, &outcome, as_json);
        outcomes.push(outcome);
    }
    // A host that does not stop cleanly is a failure too.
    if let Some(Err(why)) = stage.as_mut().map(Stage::close) {
        eprintln!("{why}");
        outcomes.push(Outcome::NotMet(why));
    }
    let count = |word: &str| outcomes.iter().filter(|o| o.word() == word).count();
    if !as_json {
        let (met, not, blocked) = (count("met"), count("not met"), count("blocked"));
        println!("{met} met, {not} not met, {blocked} blocked");
    }
    ExitCode::from(exit_code(&outcomes))
}

fn on_stage(
    stage: &mut Option<Stage>,
    pace: Duration,
    act: fn(&mut Stage) -> Result<String, String>,
) -> Result<String, String> {
    if stage.is_none() {
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        *stage = Some(Stage::open(&program, pace)?);
    }
    act(stage.as_mut().ok_or("no stage")?)
}

fn report(number: usize, step: &Step, outcome: &Outcome, as_json: bool) {
    if as_json {
        let record = json!({"step": number, "rows": step.rows, "shows": step.shows,
            "result": outcome.word(), "observed": outcome.observed()});
        println!("{record}");
    } else {
        println!("    {}: {}", outcome.word(), outcome.observed());
    }
}

/// A session to try revocation on by hand.
fn by_hand(as_json: bool) -> ExitCode {
    let done = std::env::current_exe()
        .map_err(|error| error.to_string())
        .and_then(|program| Stage::open_by_hand(&program, HAND_PACE))
        .and_then(|mut stage| {
            let input = &mut std::io::stdin().lock();
            stage.hand_over(as_json, input, &mut std::io::stdout())
        });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::from(1)
        }
    }
}

/// M0's linked run, which a person drives and judges. It exits 2 when the host
/// ran to its end, as for a step that is not judged, and 1 on a failure.
fn linked(as_json: bool) -> ExitCode {
    let done = std::env::current_exe()
        .map_err(|error| error.to_string())
        .and_then(|program| Stage::open_linked(&program, HAND_PACE))
        .and_then(|mut stage| {
            let input = &mut std::io::stdin().lock();
            stage.linked(as_json, input, &mut std::io::stdout())
        });
    match done {
        Ok(()) => ExitCode::from(2),
        Err(why) => {
            eprintln!("{why}");
            ExitCode::from(1)
        }
    }
}

/// `log` holds a JSON object whose `events` are one session's, from the first.
fn redeliver(log: &str, viewer: &str, fixtures: Option<&str>) -> ExitCode {
    let outcome = check(log, viewer, fixtures).unwrap_or_else(Outcome::NotMet);
    println!("{}: {}", outcome.word(), outcome.observed());
    ExitCode::from(exit_code(&[outcome]))
}

fn check(path: &str, viewer: &str, fixtures: Option<&str>) -> Result<Outcome, String> {
    let said = |error: std::io::Error| error.to_string();
    let text = std::fs::read_to_string(path).map_err(said)?;
    let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let events = value["events"].as_array().ok_or("no events")?.clone();
    let log = Log::new(events, viewer)?;
    let shown = log.redeliver()?;
    if let Some(directory) = fixtures {
        let file = std::path::Path::new(directory).join("recorded-redelivery.json");
        std::fs::write(file, log.fixture()?.to_string()).map_err(said)?;
    }
    Ok(observed(&shown))
}

/// Blocked when the log cannot show the row, whatever else was met.
fn observed(shown: &Shown) -> Outcome {
    let later = shown.later.map_or_else(String::new, |(first, cursors)| {
        format!("; the same order from event {first}, which is not the row: cursors {cursors:?}")
    });
    let rest = format!(
        "{later}; {} events; the same state in {} shuffled orders",
        shown.events, shown.shuffles
    );
    match shown.row {
        Some(row) => Outcome::Met(format!("events 1, 3, 3, 2: cursors {row:?}{rest}")),
        None => Outcome::Blocked(format!(
            "the row, events 1, 3, 3, 2, is unavailable for this log, whose first three events \
             are not each a whole commit{rest}"
        )),
    }
}
