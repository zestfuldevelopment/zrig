use serde_json::{Value, json};
use std::process::ExitCode;
use std::time::Duration;
use zrig_demo::redeliver::{Log, Shown};
use zrig_demo::steps::{LINKED, Outcome, STEPS, Step, exit_code};

const USAGE: &str = "usage: zrig-demo run [--json] [--slow]
       zrig-demo linked [--json] [--slow]
       zrig-demo redeliver <log.json> <viewer> [<directory for a fixture>]";

/// How long a person gets to read what the next step shows.
const PAUSE: Duration = Duration::from_secs(3);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [which @ ("run" | "linked"), flags @ ..]
            if flags.iter().all(|f| ["--json", "--slow"].contains(f)) =>
        {
            let linked = [LINKED];
            let steps = if *which == "run" { STEPS } else { &linked };
            run(steps, flags.contains(&"--json"), flags.contains(&"--slow"))
        }
        ["redeliver", log, viewer] => redeliver(log, viewer, None),
        ["redeliver", log, viewer, to] => redeliver(log, viewer, Some(to)),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(64)
        }
    }
}

fn run(steps: &[Step], as_json: bool, slow: bool) -> ExitCode {
    let mut outcomes = Vec::new();
    for (number, step) in steps.iter().enumerate() {
        let number = number + 1;
        if !as_json {
            println!("{number:2}. {}", step.shows);
        }
        if slow {
            std::thread::sleep(PAUSE);
        }
        let outcome = (step.run)();
        if as_json {
            let record = json!({"step": number, "rows": step.rows, "shows": step.shows,
                "result": outcome.word(), "observed": outcome.observed()});
            println!("{record}");
        } else {
            println!("    {}: {}", outcome.word(), outcome.observed());
        }
        outcomes.push(outcome);
    }
    let count = |word: &str| outcomes.iter().filter(|o| o.word() == word).count();
    if !as_json {
        let (met, not, blocked) = (count("met"), count("not met"), count("blocked"));
        println!("{met} met, {not} not met, {blocked} blocked");
    }
    ExitCode::from(exit_code(&outcomes))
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
