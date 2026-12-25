//! RIG-AUTH-003, ZRIG-56: `--program` starts exactly that file. This test is the program,
//! so it has no test harness, which would not take a provider's arguments.

#[path = "../../zrig-host/tests/support/programs.rs"]
mod programs;

use std::env;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn main() {
    let program = env::current_exe().unwrap();
    // Whatever its arguments are. Otherwise it would start zrig, and that this again.
    if program.file_stem().is_some_and(|name| name == "codex") {
        // The folder is the only thing that is certain to reach it.
        fs::write("started", program.to_str().unwrap()).unwrap();
        return;
    }
    let base = if cfg!(unix) {
        PathBuf::from("/tmp")
    } else {
        env::temp_dir()
    };
    let root = base.join(format!("zn-{}", std::process::id()));
    // In the project, where nothing is started unless somebody names it.
    let project = root.join("the person's größtes projekt");
    let bin = project.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let program = bin.join(if cfg!(windows) { "codex.exe" } else { "codex" });
    programs::copy(env::current_exe().unwrap(), &program);
    let zrig = |arguments: &[&str]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_zrig"))
            .args(arguments)
            .current_dir(&project)
            .env("HOME", &root)
            .env("USERPROFILE", &root)
            // zrig looks for a person's keys there too. Never in a real one.
            .env("XDG_CONFIG_HOME", root.join(".config"))
            .env("GH_CONFIG_DIR", root.join(".config/gh"))
            .env("CODEX_HOME", root.join(".codex"))
            .env("CLAUDE_CONFIG_DIR", root.join(".claude"))
            .env("XDG_STATE_HOME", root.join("s"))
            .env("LOCALAPPDATA", root.join("s"))
            .env("PATH", &bin)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(b"detach\n");
        child.wait().unwrap().success()
    };
    let started = project.join("started");
    let left_out = !zrig(&["--yes", "--provider", "codex"]) && !started.exists();
    let went = zrig(&[
        "--yes",
        "--provider",
        "codex",
        "--program",
        program.to_str().unwrap(),
    ]);
    let until = Instant::now() + Duration::from_secs(10);
    while !started.exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    // A file appears before its content.
    std::thread::sleep(Duration::from_millis(200));
    let real = |path: PathBuf| path.canonicalize().ok();
    let named = fs::read_to_string(&started)
        .ok()
        .and_then(|it| real(it.into()));
    let expected = real(program);
    let stopped = zrig(&["stop"]);
    let _ = fs::remove_dir_all(&root);
    assert!(
        left_out,
        "a program in the project was taken without being named"
    );
    assert!(went && stopped);
    assert_eq!(named, expected);
    println!("test named_program ... ok");
}
