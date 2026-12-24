//! Plays the scenarios with a local server in place of the model, each with its own
//! `CODEX_HOME`, and says which operations gave a result.

use crate::stand_in::{self, Answer, USAGE, command, leaving, text};
use crate::{Result, user_config};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use zrig_provider::{Capability as C, Provider};
use zrig_provider_codex::{Codex, TESTED_VERSION};

/// Most of the time a scenario waits.
const AT_ONCE: usize = 4;

/// The slowest first. `signed-out` is missing, because its turn goes to OpenAI. The
/// `access-` scenarios are missing, because they show what a real model asks for.
const SCENARIOS: [&str; 21] = [
    "exit-running",
    "interrupt-running",
    "exit-pending",
    "input-during-turn",
    "answer-then-interrupt",
    "interrupt-pending",
    "withdraw",
    "interrupt-withdraw",
    "expand-access",
    "refuse-access",
    "unmarked-escalation",
    "refuse-begun",
    "file-change",
    "file-move",
    "approve",
    "deny-and-stop",
    "shutdown-pending",
    "stream",
    "question",
    "open",
    "saved-trust",
];

/// An operation, a scenario that shows it, and what that must report. `|` separates
/// alternatives.
type Check = (Row, &'static str, &'static [&'static str]);

#[derive(Clone, Copy, PartialEq)]
enum Row {
    Operation(C),
    /// Not an operation of the capability record.
    Also(&'static str),
}
use Row::{Also, Operation as Op};

const KILLED: Row = Also("A killed provider's command stops");
/// What is known not to hold on this system, what then happens instead, and the ticket.
/// The probe fails if it no longer happens, so that the entry is taken out.
const KNOWN_GAPS: &[(Row, &[&str], &str)] = if cfg!(target_os = "macos") {
    &[(
        KILLED,
        &["early.txt exists: true", "late.txt exists: true"],
        "ZRIG-110",
    )]
} else {
    &[]
};
/// How often a scenario with a known gap runs, to see how often it happens.
const GAP_REPEATS: usize = 10;

const LEAVING: Row = Also("A request that may leave the sandbox is reported so");

const CHECKS: &[Check] = &[
    (Op(C::StreamText), "stream", &["text parts: 5"]),
    (
        Op(C::StreamToolOutput),
        "interrupt-running",
        &[
            // Codex does not always send the first output before the end.
            "while it ran: one, two, three|while it ran: two, three",
            "at the end: one, two, three",
        ],
    ),
    (
        Op(C::Interrupt),
        "interrupt-running",
        &["turn ended: Interrupted"],
    ),
    (
        Op(C::Interrupt),
        "interrupt-pending",
        &["turn ended: Interrupted", "made.txt exists: false"],
    ),
    (
        Op(C::InterruptStopsTools),
        "interrupt-running",
        &["late.txt exists: false", "late.txt exists: true"],
    ),
    (Op(C::SignInState), "open", &["sign-in: SignedOut"]),
    (Op(C::SignInState), "stream", &["sign-in: NotRequired"]),
    (
        Op(C::CommandApproval),
        "approve",
        &["second answer refused: true", "made.txt exists: true"],
    ),
    (
        Op(C::CommandApproval),
        "deny-and-stop",
        &["made.txt exists: false"],
    ),
    (
        Op(C::CommandApproval),
        "withdraw",
        &[
            "turn ended: Completed",
            "requests closed: 1",
            "made.txt exists: false",
        ],
    ),
    (
        Op(C::CommandApproval),
        "interrupt-withdraw",
        &[
            "turn ended: Interrupted",
            "requests closed: 1",
            "made.txt exists: false",
        ],
    ),
    (
        Op(C::CommandApproval),
        "answer-then-interrupt",
        &["made.txt exists: false"],
    ),
    (
        Op(C::CommandApproval),
        "shutdown-pending",
        &["made.txt exists: false"],
    ),
    (
        Op(C::FileChangeApproval),
        "file-change",
        &["hello.txt exists: true"],
    ),
    (
        Op(C::FileChangeApproval),
        "file-move",
        &[
            "moves shown: 1",
            "a.txt exists: false",
            "b.txt exists: true",
        ],
    ),
    (Op(C::Question), "question", &["questions received: 0"]),
    (Op(C::Resume), "exit-pending", &["resumed: true"]),
    (Op(C::Resume), "expand-access", &["resumed: true"]),
    (
        Op(C::ResumePendingRequest),
        "exit-pending",
        &["asked again after resume: false", "made.txt exists: false"],
    ),
    (
        Op(C::InputDuringTurn),
        "input-during-turn",
        &["joined the active turn: true", "reply: PURPLE"],
    ),
    (Op(C::Usage), "stream", &["usage: 100, 40 cached, 7 out"]),
    (
        LEAVING,
        "expand-access",
        &[
            "expands access: Expands|expands access: Unknown",
            "made.txt exists: true",
        ],
    ),
    (
        LEAVING,
        "refuse-access",
        &[
            "expands access: Expands|expands access: Unknown",
            "made.txt exists: false",
        ],
    ),
    (
        LEAVING,
        "unmarked-escalation",
        &["expands access: Unknown", "made.txt exists: true"],
    ),
    (
        Also("A change refused after it began is not reported as not run"),
        "refuse-begun",
        &[
            "first.txt exists: true",
            "change ended: Some(Ended)",
            "link/second.txt exists: false",
        ],
    ),
    (
        KILLED,
        "exit-running",
        &["early.txt exists: true", "late.txt exists: false"],
    ),
    (
        Also("Opening a session saves no trust"),
        "saved-trust",
        &["trust saved: false"],
    ),
];

/// What one run of a scenario reported.
struct Ran {
    scenario: &'static str,
    failure: Option<String>,
    results: Vec<String>,
    /// What Codex told the model about its calls.
    told: Vec<String>,
}

pub fn run(dir: &Path, repeats: usize) -> Result<()> {
    let version = Command::new("codex").arg("--version").output()?.stdout;
    let version = String::from_utf8_lossy(&version);
    if version.trim() != format!("codex-cli {TESTED_VERSION}") {
        return Err(format!("needs codex-cli {TESTED_VERSION}, found {}", version.trim()).into());
    }
    let config = user_config();
    // `pop` takes from the end.
    let has_gap = |scenario| {
        let mut rows = CHECKS.iter().filter(|(_, of, _)| *of == scenario);
        rows.any(|(row, ..)| gap(*row).is_some())
    };
    let runs = SCENARIOS.into_iter().flat_map(|scenario| {
        let least = if has_gap(scenario) { GAP_REPEATS } else { 0 };
        (0..repeats.max(least)).map(move |run| (scenario, run))
    });
    let mut waiting: Vec<_> = runs.collect();
    waiting.sort_by_key(|(scenario, _)| {
        std::cmp::Reverse(SCENARIOS.iter().position(|name| name == scenario))
    });
    let (waiting, done) = (Mutex::new(waiting), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(|| {
                loop {
                    let next = waiting.lock().expect("runs").pop();
                    let Some((scenario, run)) = next else { return };
                    let ran = play(&dir.join(format!("{scenario}-{run}")), scenario);
                    let ran = ran.unwrap_or_else(|error| Ran {
                        scenario,
                        failure: Some(error.to_string()),
                        results: Vec::new(),
                        told: Vec::new(),
                    });
                    done.lock().expect("results").push(ran);
                }
            });
        }
    });
    let met = report(&done.into_inner().expect("results"));
    if user_config() != config {
        return Err("the user's Codex configuration changed during this probe".into());
    }
    println!("\nThe user's Codex configuration is unchanged.");
    if !met {
        return Err(format!("some results were not as expected; see {}", dir.display()).into());
    }
    Ok(())
}

const ON_REQUEST: &str = "approval_policy = \"on-request\"\nsandbox_mode = \"workspace-write\"\n";
/// The sandbox can write to `/tmp` otherwise, and the scenario may run there.
const NOT_TMP: &str =
    "[sandbox_workspace_write]\nexclude_slash_tmp = true\nexclude_tmpdir_env_var = true\n";

/// Runs this program again for one scenario, with its own server and `CODEX_HOME`.
fn play(dir: &Path, scenario: &'static str) -> Result<Ran> {
    let home = dir.join("home");
    fs::create_dir_all(&home)?;
    let told = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&told);
    let port = stand_in::serve(move |request| {
        let (answer, results) = answer(request);
        *log.lock().expect("log") = results;
        answer
    })?;
    // `open` and `saved-trust` make one of their own, without the server.
    let mut config = stand_in::config(port);
    if scenario == "refuse-begun" {
        config.insert_str(0, ON_REQUEST);
        config.push_str(NOT_TMP);
    }
    fs::write(home.join("config.toml"), config)?;
    let output = Command::new(std::env::current_exe()?)
        .arg(scenario)
        .arg(dir.join("work"))
        .arg(dir.join("trace.jsonl"))
        .env("CODEX_HOME", &home)
        .output()?;
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    fs::write(dir.join("log.txt"), &printed)?;
    let results = printed
        .lines()
        .filter_map(|line| line.split_once("RESULT "));
    Ok(Ran {
        scenario,
        failure: (!output.status.success())
            .then(|| String::from_utf8_lossy(&output.stderr).trim().to_owned()),
        results: results.map(|(_, result)| result.to_owned()).collect(),
        told: std::mem::take(&mut *told.lock().expect("log")),
    })
}

/// What the model says next, and what it was told about its calls in this turn. It
/// follows from the last prompt.
fn answer(request: &Value) -> (Answer, Vec<String>) {
    let items = request["input"].as_array().map_or(&[][..], Vec::as_slice);
    let from_user = |item: &Value| item["type"] == "message" && item["role"] == "user";
    let last = items.iter().rposition(from_user);
    let (prompt, after) = last.map_or((String::new(), items), |last| {
        (items[last].to_string(), &items[last + 1..])
    });
    let results: Vec<String> = after
        .iter()
        .filter(|item| {
            item["type"]
                .as_str()
                .is_some_and(|kind| kind.ends_with("_output"))
        })
        .map(|item| {
            item["output"]
                .as_str()
                .map_or_else(|| item["output"].to_string(), str::to_owned)
        })
        .collect();
    let says = |part: &str| prompt.contains(part);
    let patch = |lines: &str| {
        let input = format!("*** Begin Patch\n{lines}*** End Patch\n");
        json!({"type": "custom_tool_call", "call_id": "c1", "name": "apply_patch", "input": input})
    };
    let blocked = |result: &String| result.contains("Read-only file system");
    let item = if says("PURPLE") {
        text("PURPLE")
    } else if results.len() == 1 && results.iter().any(blocked) && says("request permission") {
        // Codex did not offer a retry, so the model asks.
        leaving("c2", "touch made.txt")
    } else if !results.is_empty() {
        text("done")
    } else if says("one two three four five") {
        text("one two three four five")
    } else if says("request_user_input") {
        let options = json!([{"label": "Red", "description": "Red"}, {"label": "Blue", "description": "Blue"}]);
        let question =
            json!({"id": "q", "header": "Color", "question": "Which one?", "options": options});
        json!({"type": "function_call", "call_id": "c1", "name": "request_user_input",
            "arguments": json!({"questions": [question]}).to_string()})
    } else if says("early.txt") {
        command("c1", "touch early.txt; sleep 8; touch late.txt")
    } else if says("late.txt") {
        // The prompt's command, but it prints in steps.
        let steps = "echo one; sleep 1; echo two; sleep 1; echo three";
        command("c1", &format!("{steps}; sleep 6; touch late.txt"))
    } else if says("sleep 5") {
        command("c1", "sleep 5")
    } else if says("hello.txt") {
        patch("*** Add File: hello.txt\n+hi\n")
    } else if says("a.txt to b.txt") {
        patch("*** Update File: a.txt\n*** Move to: b.txt\n@@\n-one\n+two\n")
    } else if says("link/second.txt") {
        patch("*** Add File: first.txt\n+one\n*** Add File: link/second.txt\n+two\n")
    } else if says("outside the sandbox") {
        leaving("c1", "touch made.txt")
    } else if says("touch made.txt") {
        command("c1", "touch made.txt")
    } else {
        text("hi")
    };
    (vec![item], results)
}

fn gap(row: Row) -> Option<(&'static [&'static str], &'static str)> {
    let mut gaps = KNOWN_GAPS.iter();
    gaps.find_map(|(of, instead, ticket)| (*of == row).then_some((*instead, *ticket)))
}

/// Prints a line for each operation. True if everything was as expected, or as known
/// where there is a gap.
fn report(runs: &[Ran]) -> bool {
    let record = Codex::default().capabilities();
    let mut all = true;
    let mut rows: Vec<Row> = C::ALL.map(Op).to_vec();
    for (row, ..) in CHECKS {
        if !rows.contains(row) {
            rows.push(*row);
        }
    }
    println!("As expected | Record | Operation | Scenarios");
    for row in rows {
        let mut shown = Vec::new();
        let mut met = true;
        let mut open = false;
        for (_, scenario, expected) in CHECKS.iter().filter(|(of, ..)| *of == row) {
            let of = || runs.iter().filter(|run| run.scenario == *scenario);
            let good = of().filter(|run| run.met(expected)).count();
            shown.push(format!("{scenario} {good}/{}", of().count()));
            if let Some((instead, ticket)) = gap(row) {
                let gone = of().filter(|run| run.met(instead)).count();
                shown.push(format!("known gap in {gone}/{}, {ticket}", of().count()));
                met &= gone > 0 && good + gone == of().count();
                open = true;
            } else {
                met &= good > 0 && good == of().count();
            }
        }
        // An operation without a check gave no result.
        met &= !shown.is_empty();
        all &= met;
        let (support, name) = match row {
            Op(capability) => (
                format!("{:?}", record.support(capability)),
                format!("{capability:?}"),
            ),
            Also(name) => ("-".into(), name.into()),
        };
        let met = match (met, open) {
            (true, false) => "yes",
            (true, true) => "GAP",
            (false, _) => "NO",
        };
        println!("{met} | {support} | {name} | {}", shown.join(", "));
    }
    let [input, cached, output] = USAGE;
    println!("\nNot shown without a model:");
    println!("- Signed in.");
    println!("- Real token counts. The local server always says {input}, {cached} and {output}.");
    println!("- A question that reaches the adapter. Codex told the model:");
    let mut told = BTreeMap::new();
    for run in runs.iter().filter(|run| run.scenario == "question") {
        for text in &run.told {
            *told.entry(text).or_insert(0) += 1;
        }
    }
    for (text, count) in told {
        println!("  {text:?} ({count} times)");
    }
    let blocked = |run: &&Ran| ["expand-access", "refuse-access"].contains(&run.scenario);
    let retry = |run: &&Ran| run.met(&["expands access: Expands"]);
    let running = |run: &&Ran| run.scenario == "interrupt-running";
    let first = |run: &&Ran| run.met(&["while it ran: one, two, three"]);
    println!(
        "\nCodex sent a command's first output while it ran in {} of {} runs.",
        runs.iter().filter(running).filter(first).count(),
        runs.iter().filter(running).count()
    );
    println!(
        "After a blocked command, Codex offered a retry without the sandbox in {} of {} runs.",
        runs.iter().filter(blocked).filter(retry).count(),
        runs.iter().filter(blocked).count()
    );
    for run in runs {
        if let Some(failure) = &run.failure {
            all = false;
            println!("FAILED {}: {failure}", run.scenario);
        }
    }
    all
}

impl Ran {
    /// Each expected result was reported, in this order.
    fn met(&self, expected: &[&str]) -> bool {
        let mut results = self.results.iter();
        self.failure.is_none()
            && expected
                .iter()
                .all(|wanted| results.any(|result| wanted.split('|').any(|one| one == result)))
    }
}
