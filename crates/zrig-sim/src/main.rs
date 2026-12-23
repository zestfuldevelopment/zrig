//! Command line for the simulator. See `--help`.

use std::io::Write;
use std::process::ExitCode;

use zrig_sim::sweep::{self, BUGS, Bug, FIXED_SEEDS, Failure};

const HELP: &str = "\
Usage: zrig-sim [--seeds A..B | --seed N [--log]] [--plant NAME] [--list-plants]

  (no arguments)   run the fixed seed set
  --seeds A..B     run these seeds instead, for example 0..1000000
  --seed N         run one seed and print its digest
  --log            with --seed, print the whole run log
  --plant NAME     plant a bug, to see it caught
  --list-plants    list the bugs and the invariant that catches each

Exits 1 if any invariant is broken, 2 if the arguments are wrong.";

struct Args {
    seeds: std::ops::Range<u64>,
    single: bool,
    log: bool,
    plant: Option<Bug>,
}

fn parse() -> Result<Option<Args>, String> {
    let mut args = Args {
        seeds: FIXED_SEEDS,
        single: false,
        log: false,
        plant: None,
    };
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let mut value = || words.next().ok_or(format!("{word} needs a value"));
        let number = |s: &str| s.parse::<u64>().map_err(|_| format!("not a number: {s}"));
        match word.as_str() {
            "--seed" => {
                let seed = number(&value()?)?;
                let end = seed.checked_add(1).ok_or("seed too large")?;
                (args.seeds, args.single) = (seed..end, true);
            }
            "--seeds" => {
                let text = value()?;
                let (a, b) = text.split_once("..").ok_or("--seeds needs A..B")?;
                args.seeds = number(a)?..number(b)?;
                if args.seeds.is_empty() {
                    return Err("that seed range is empty".into());
                }
            }
            "--log" => args.log = true,
            "--plant" => {
                let name = value()?;
                args.plant = Some(Bug::from_name(&name).ok_or(format!("no plant {name}"))?);
            }
            "--list-plants" => {
                for (bug, invariant) in BUGS {
                    println!("{:24} {invariant:?}", bug.name());
                }
                return Ok(None);
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(None);
            }
            _ => return Err(format!("unknown argument {word}")),
        }
    }
    if args.log && !args.single {
        return Err("--log needs --seed".into());
    }
    Ok(Some(args))
}

fn show(failure: &Failure) {
    let v = &failure.violation;
    println!(
        "FAILED seed {}: {:?}: {}",
        failure.seed, v.invariant, v.detail
    );
    println!("  reproduce: {}", failure.reproduce());
}

fn single(args: &Args) -> ExitCode {
    let seed = args.seeds.start;
    let outcome = sweep::run(seed, args.plant, args.log);
    if std::io::stdout().write_all(outcome.log.as_bytes()).is_err() {
        return ExitCode::FAILURE;
    }
    println!(
        "seed {seed}: {} events, digest {:016x}",
        outcome.events, outcome.digest
    );
    match outcome.violation {
        Some(violation) => {
            show(&Failure {
                seed,
                bug: args.plant,
                violation,
            });
            ExitCode::FAILURE
        }
        None => ExitCode::SUCCESS,
    }
}

fn many(args: &Args) -> ExitCode {
    let report = sweep::sweep(args.seeds.clone(), args.plant, 5);
    println!("host under test: the stand-in in zrig-sim, not zrig-host");
    println!("seeds run: {}, events: {}", report.seeds, report.events);
    println!("faults hit:");
    for (fault, n) in &report.faults {
        println!("  {:24} {n}", format!("{fault:?}"));
    }
    println!("faults never hit: {:?}", report.never_hit());
    println!("cases that a requirement names:");
    for (case, n) in &report.cases {
        println!("  {:24} {n}", format!("{case:?}"));
    }
    println!("cases that never came up: {:?}", report.never_came_up());
    println!("faults not modelled: see docs/design/fault-model.md");
    report.failures.iter().for_each(show);
    println!("failures: {}", report.failures.len());
    if report.failures.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    match parse() {
        Ok(Some(args)) if args.single => single(&args),
        Ok(Some(args)) => many(&args),
        Ok(None) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}\n\n{HELP}");
            ExitCode::from(2)
        }
    }
}
