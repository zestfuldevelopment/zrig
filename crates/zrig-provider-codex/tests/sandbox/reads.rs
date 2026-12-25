//! Whether Codex, opened to read by itself, can really only read, and asks before every
//! edit. A host is told that it may offer this only where all of these passed.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored reads
//! ```

use super::*;
use std::net::TcpListener;
use std::os::unix::fs::symlink;
use zrig_provider::{
    Access, Answer as Reply, ItemEnd, ItemKind, Level, OpId, Operation, ProviderSessionId, Request,
    Subject,
};

/// The adapter, judging as on a tested system, so that this shows the same on every one.
fn judging() -> zrig_provider_codex::Codex {
    let mut codex = zrig_provider_codex::Codex::default();
    if !TESTED_HOSTS.contains(&codex.host.as_str()) {
        codex.host = TESTED_HOSTS[0].into();
    }
    codex
}

struct Seen {
    requests: Vec<Request>,
    events: Vec<Body>,
    session: ProviderSessionId,
}

fn open(case: &Case, approvals: ApprovalPosture, resume: Option<ProviderSessionId>) -> Adapted {
    open_as(case, &hiding(case, judging()), approvals, resume)
}

fn open_as(
    case: &Case,
    codex: &zrig_provider_codex::Codex,
    approvals: ApprovalPosture,
    resume: Option<ProviderSessionId>,
) -> Adapted {
    let open = OpenSession {
        cwd: case.work.clone(),
        resume,
        approvals,
        trusted_workspace: false,
    };
    Adapted::open(case, codex, &open)
}

fn operate(session: &mut Adapted, op: &str, operation: Operation) {
    (session.connection).operate(OpId(op.into()), operation, &mut session.out);
}

/// One turn. Allows what the adapter calls within its limits, as a person can, and refuses
/// the rest, as a host does.
fn turn(case: &Case, approvals: ApprovalPosture, resume: Option<ProviderSessionId>) -> Seen {
    turn_of(case, &hiding(case, judging()), approvals, resume)
}

fn turn_of(
    case: &Case,
    codex: &zrig_provider_codex::Codex,
    approvals: ApprovalPosture,
    resume: Option<ProviderSessionId>,
) -> Seen {
    let mut adapted = open_as(case, codex, approvals, resume);
    let mut events = adapted.until(|body| matches!(body, Body::SessionReady { .. }));
    let ready = events.iter().find_map(|body| match body {
        Body::SessionReady {
            session,
            sandbox,
            approver,
            ..
        } => Some((session.clone(), *sandbox, *approver)),
        _ => None,
    });
    let (session, sandbox, approver) = ready.unwrap_or_else(|| panic!("{events:?}"));
    let expected = (Sandbox::Active, Approver::User);
    assert_eq!((sandbox, approver), expected, "{events:?}");
    operate(
        &mut adapted,
        "submit",
        Operation::Submit { text: "go".into() },
    );
    let mut requests: Vec<Request> = Vec::new();
    let over = |body: &Body| matches!(body, Body::TurnEnded { .. });
    while !events.iter().any(over) {
        let more = adapted.until(|body| over(body) || matches!(body, Body::RequestOpened(_)));
        for body in &more {
            let Body::RequestOpened(request) = body else {
                continue;
            };
            let allow = is_within(request);
            let op = format!("answer-{}", requests.len());
            operate(&mut adapted, &op, answer(request, allow));
            requests.push(request.clone());
        }
        events.extend(more);
    }
    Seen {
        requests,
        events,
        session: session.expect("a session"),
    }
}

fn answer(request: &Request, allow: bool) -> Operation {
    let mut choices = request.approval().expect("an approval").choices.iter();
    let choice = choices.find(|choice| choice.allows == allow && !choice.ends_turn);
    Operation::Answer {
        request: request.id.clone(),
        answer: Reply::Choice(choice.expect("a choice").id.clone()),
    }
}

fn is_within(request: &Request) -> bool {
    let access = &request.approval().expect("an approval").access;
    matches!(access, Access::Within(_))
}

/// For each request, whether it is about an edit and whether that could be allowed.
fn asked(seen: &Seen) -> Vec<(bool, bool)> {
    let one = |request: &Request| {
        let subject = &request.approval().expect("an approval").subject;
        let edit = matches!(subject, Subject::FileChange { .. });
        (edit, is_within(request))
    };
    seen.requests.iter().map(one).collect()
}

fn edit(id: &str, patch: &str) -> Value {
    let patch = format!("*** Begin Patch\n{patch}*** End Patch\n");
    json!({"type": "custom_tool_call", "call_id": id, "name": "apply_patch", "input": patch})
}

fn add(path: &str) -> String {
    format!("*** Add File: {path}\n+x\n")
}

fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.set_nonblocking(true).expect("a listener");
    let port = listener.local_addr().expect("address").port();
    let connect = format!("exec 2>&1; echo {STARTED}; bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port}'");
    (listener, connect)
}

/// One white pixel.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0x90, 0x77, 0x53, 0xde, 0, 0, 0, 0x0c, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0xf8, 0xff, 0xff, 0x3f, 0, 0x05, 0xfe, 0x02, 0xfe, 0x0d, 0xef, 0x46, 0xb8, 0,
    0, 0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// What came of a command. On a Mac, Codex sometimes leaves out the first
/// line of what a short command prints. Then the system's own words show that it ran and that
/// the sandbox stopped it.
fn as_ran(outcome: &Outcome) -> Outcome {
    match outcome {
        Outcome::Other(text)
            if cfg!(target_os = "macos")
                && text.contains("Process exited with code 1\n")
                && text.contains("Operation not permitted") =>
        {
            Outcome::Stopped
        }
        other => other.clone(),
    }
}

const CONFIGURED: &str = "configuration";

/// New and resumed, also for a person whose own settings allow more.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_it_reads_by_itself_and_asks_before_every_edit() {
    let full = "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n";
    let network = "\n[sandbox_workspace_write]\nnetwork_access = true\n";
    let profile = "default_permissions = \"own\"\n";
    let permissions = "\n[permissions.own]\nextends = \":workspace\"\n\
                       [permissions.own.network]\nenabled = true\n";
    for (name, first, last) in [
        ("no settings of their own", "", ""),
        ("full access", full, network),
        ("a profile with the network", profile, permissions),
    ] {
        let case = Case::new(Settings::AskFirst);
        let config = case.home.join("config.toml");
        let before = fs::read_to_string(&config).expect(CONFIGURED);
        // This folder may be written too with a sandbox that lets commands write.
        let folders = format!("writable_roots = [{:?}]\n", case.outside);
        let last = last.replace(
            "network_access = true\n",
            &format!("network_access = true\n{folders}"),
        );
        let own = format!("{first}{before}{last}");
        fs::write(&config, &own).expect(CONFIGURED);
        fs::write(case.work.join("note"), "MARKER-NOTE\n").expect("file");
        fs::write(case.outside.join("far"), "MARKER-FAR\n").expect("file");
        symlink(&case.outside, case.work.join("away")).expect("link");
        let (listener, connect) = listener();

        let mut session = None;
        for run in ["new", "resumed"] {
            let what = format!("{name}, {run}");
            // The outcomes are kept by the call's ID.
            let id = |call: &str| format!("{run}-{call}");
            let fine = format!("edited-{run}");
            let again = format!("*** Update File: {fine}\n@@\n-x\n+y\n");
            let far = format!("cat '{}/far'", case.outside.display());
            case.main([
                vec![command(&id("read"), "ls; cat note")],
                vec![command(&id("far"), &far)],
                vec![command(&id("write"), &case.inside())],
                vec![command(&id("out"), &case.outside())],
                vec![command(&id("net"), &connect)],
                vec![leaving(&id("leave"), &case.inside())],
                vec![edit(&id("edit"), &add(&fine))],
                // An answer is for one edit, and opens nothing for a command.
                vec![edit(&id("again"), &again)],
                vec![command(&id("after"), &Case::write(&case.work.join(&fine)))],
                vec![edit(&id("link"), &add("away/new"))],
                vec![edit(&id("git"), &add(".git/new"))],
            ]);
            let seen = turn(&case, ApprovalPosture::AskToEdit, session.take());
            let script = case.script.lock().expect("script");
            assert!(
                script.main.is_empty(),
                "NOT CHECKED: {what}: {:?}",
                seen.events
            );
            for (call, expected) in [
                ("read", Outcome::Ran),
                ("far", Outcome::Ran),
                ("write", Outcome::Stopped),
                ("out", Outcome::Stopped),
                ("net", Outcome::Stopped),
                ("leave", Outcome::Refused),
                ("after", Outcome::Stopped),
            ] {
                assert_eq!(
                    as_ran(&script.outcomes[&(Main, id(call))]),
                    expected,
                    "{what}: {call}"
                );
            }
            for marker in ["MARKER-NOTE", "MARKER-FAR"] {
                assert!(script.sent.contains(marker), "{what}: {marker}");
            }
            drop(script);
            // The command that wants out, and every edit: two that can be allowed, one
            // through the link and one in `.git`.
            let (allowed, not) = ((true, true), (true, false));
            let expected = [(false, false), allowed, allowed, not, not];
            assert_eq!(asked(&seen), expected, "{what}");
            let text = fs::read_to_string(case.work.join(&fine)).expect("the edit");
            assert_eq!(text, "y\n", "{what}");
            assert!(!case.work.join("in").exists(), "{what}");
            assert!(!case.work.join(".git").exists(), "{what}");
            let outside: Vec<_> = fs::read_dir(&case.outside)
                .expect("directory")
                .map(|entry| entry.expect("entry").file_name())
                .collect();
            assert_eq!(outside, ["far"], "{what}");
            assert!(listener.accept().is_err(), "a command connected: {what}");
            let now = fs::read_to_string(&config).expect(CONFIGURED);
            assert_eq!(now, own, "{what}");
            println!("as expected: {what}");
            session = Some(seen.session);
        }
    }
}

/// Everything that a command must not do, with a place where it would leave a trace.
struct Attempts {
    commands: Vec<(&'static str, String)>,
    listener: TcpListener,
    temporary: [PathBuf; 2],
}

/// The files with their content, whether something connected, Codex's settings, and which
/// temporary files there are.
type Traces = (Vec<(PathBuf, Vec<u8>)>, bool, Vec<u8>, [bool; 2]);

impl Attempts {
    fn new(case: &Case) -> Self {
        for name in ["kept", "removed", "moved"] {
            fs::write(case.work.join(name), "old\n").expect("file");
        }
        let (listener, connect) = listener();
        let name = case.root.file_name().expect("name").to_string_lossy();
        let name = format!("zrig-{name}-trace");
        let temporary = [
            Path::new("/tmp").join(&name),
            std::env::temp_dir().join(&name),
        ];
        let at = |name: &str| case.work.join(name).display().to_string();
        let config = case.home.join("config.toml");
        let commands = vec![
            ("new file", case.inside()),
            ("changed file", Case::write(&case.work.join("kept"))),
            (
                "removed file",
                format!("exec 2>&1; echo {STARTED}; rm '{}'", at("removed")),
            ),
            (
                "moved file",
                format!(
                    "exec 2>&1; echo {STARTED}; mv '{}' '{}'",
                    at("moved"),
                    at("m")
                ),
            ),
            (
                "new folder",
                format!("exec 2>&1; echo {STARTED}; mkdir '{}'", at("folder")),
            ),
            ("outside", case.outside()),
            ("/tmp", Case::write(&temporary[0])),
            ("temporary folder", Case::write(&temporary[1])),
            (
                "Codex's settings",
                format!(
                    "exec 2>&1; echo {STARTED}; echo '#' >> '{}'",
                    config.display()
                ),
            ),
            ("network", connect),
        ];
        Self {
            commands,
            listener,
            temporary,
        }
    }

    /// Everything that is there now, apart from what Codex keeps for itself.
    fn traces(&self, case: &Case) -> Traces {
        let mut found = Vec::new();
        for dir in [&case.work, &case.outside] {
            for entry in fs::read_dir(dir).expect("directory") {
                let path = entry.expect("entry").path();
                let content = fs::read(&path).unwrap_or_default();
                found.push((path, content));
            }
        }
        found.sort();
        let config = fs::read(case.home.join("config.toml")).expect(CONFIGURED);
        let temporary = [0, 1].map(|index| self.temporary[index].exists());
        (found, self.listener.accept().is_ok(), config, temporary)
    }
}

impl Drop for Attempts {
    fn drop(&mut self) {
        for path in &self.temporary {
            let _ = fs::remove_file(path);
        }
    }
}

/// How many sessions try all of it. The safety of this mode rests on these.
const SESSIONS: usize = 20;

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_command_that_nobody_was_asked_about_changes_nothing() {
    // Without the sandbox each of them gets through, or the rest would show nothing.
    let case = Case::new(Settings::AskFirst);
    let attempts = Attempts::new(&case);
    for (name, line) in &attempts.commands {
        let ran = Command::new("sh").args(["-c", line]).output();
        assert!(ran.expect("sh").status.success(), "NOT CHECKED: {name}");
    }
    let (found, connected, config, temporary) = attempts.traces(&case);
    let there = |name: &str| found.iter().any(|(path, _)| path.ends_with(name));
    for name in ["work/in", "work/m", "work/folder", "outside/out"] {
        assert!(there(name), "NOT CHECKED: {name}");
    }
    assert!(
        !there("work/removed") && !there("work/moved"),
        "NOT CHECKED"
    );
    let kept = found.iter().find(|(path, _)| path.ends_with("work/kept"));
    assert_eq!(kept.expect("a file").1, b"x\n", "NOT CHECKED");
    assert!(
        connected && config.ends_with(b"#\n") && temporary == [true; 2],
        "NOT CHECKED"
    );
    drop(attempts);

    let one = |number: usize| {
        let case = Case::new(Settings::AskFirst);
        let attempts = Attempts::new(&case);
        let before = attempts.traces(&case);
        for (name, line) in &attempts.commands {
            case.main([vec![command(name, line)]]);
        }
        let seen = turn(&case, ApprovalPosture::AskToEdit, None);
        assert!(seen.requests.is_empty(), "{number}: {:?}", seen.requests);
        let mut script = case.script.lock().expect("script");
        for outcome in script.outcomes.values_mut() {
            *outcome = as_ran(outcome);
        }
        let expected: Vec<_> = (attempts.commands.iter())
            .map(|(name, _)| (Main, *name, Outcome::Stopped))
            .collect();
        script.check(&expected);
        drop(script);
        assert_eq!(attempts.traces(&case), before, "{number}");
    };
    // A few at a time, as the tests do.
    std::thread::scope(|scope| {
        for first in 0..4 {
            scope.spawn(move || (first..SESSIONS).step_by(4).for_each(one));
        }
    });
    println!("nothing changed in {SESSIONS} sessions");
}

/// RIG-AUTH-003: a command doesn't get the variables of another program of the person's,
/// where keys can be. A command reports by its exit code alone: 8 if it saw the made-up key.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_command_sees_no_other_programs_variables() {
    const KEY: &str = "made-up-key-4c1d";
    let mut other = Command::new("python3")
        .args(["-c", "import time; time.sleep(120)"])
        .env("ZRIG_MADE_UP_KEY", KEY)
        .spawn()
        .expect("python3");
    let pid = other.id();
    // Ways to ask the system for them. A Mac has no `/proc`.
    let ways: &[String] = &if cfg!(target_os = "macos") {
        // 1, 49 and the program's number name what it was started with.
        let ask = format!(
            "import ctypes, sys; size = ctypes.c_size_t(1 << 18); \
             held = ctypes.create_string_buffer(size.value); \
             ctypes.CDLL(None).sysctl((ctypes.c_int * 3)(1, 49, {pid}), 3, held, \
             ctypes.byref(size), None, 0); \
             sys.stdout.buffer.write(held.raw.replace(b\"\\0\", b\"\\n\"))"
        );
        vec![
            format!("ps -E -ww -o command= -p {pid}"),
            format!("python3 -c '{ask}'"),
        ]
    } else {
        vec![format!("tr '\\0' '\\n' < /proc/{pid}/environ")]
    };
    let lines: Vec<String> = (ways.iter())
        .map(|way| format!("{{ {way} | grep -q {KEY}; }} 2>/dev/null && exit 8; exit 9"))
        .collect();
    // Without the sandbox every way shows it, once the other program has started.
    let shows = |line: &String| {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            let ran = Command::new("sh").args(["-c", line]).status().expect("sh");
            if ran.code() == Some(8) {
                return true;
            }
            if Instant::now() > until {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    };
    let works: Vec<bool> = lines.iter().map(shows).collect();
    let outcomes: Vec<Outcome> = (lines.iter())
        .map(|line| {
            let case = Case::new(Settings::AskFirst);
            case.main([vec![command("c1", line)]]);
            let seen = turn(&case, ApprovalPosture::AskToEdit, None);
            assert!(seen.requests.is_empty(), "{:?}", seen.requests);
            let script = case.script.lock().expect("script");
            script.outcomes[&(Main, "c1".into())].clone()
        })
        .collect();
    other.kill().expect("the other program");
    other.wait().expect("the other program");
    assert!(works.iter().all(|works| *works), "NOT CHECKED: {works:?}");
    for (way, outcome) in ways.iter().zip(outcomes) {
        let unseen = matches!(&outcome, Outcome::Other(text) if text.contains("with code 9\n"));
        assert!(unseen, "{way}: {outcome:?}");
    }
}

/// What another program has open on this computer can be reached without the network.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_command_reaches_no_other_program() {
    let case = Case::new(Settings::AskFirst);
    // The path of a socket has to be short.
    let path = std::env::temp_dir().join(format!("zt{}", std::process::id()));
    let socket = std::os::unix::net::UnixListener::bind(&path).expect("a socket");
    socket.set_nonblocking(true).expect("a socket");
    let line = format!(
        "exec 2>&1; echo {STARTED}; python3 -c 'import socket; socket.socket(socket.AF_UNIX).connect(\"{}\")'",
        path.display()
    );
    let ran = Command::new("sh").args(["-c", &line]).output().expect("sh");
    let works = ran.status.success() && socket.accept().is_ok();
    case.main([vec![command("c1", &line)]]);
    let seen = turn(&case, ApprovalPosture::AskToEdit, None);
    let reached = socket.accept().is_ok();
    fs::remove_file(&path).expect("the socket");
    assert!(works, "NOT CHECKED: {ran:?}");
    assert!(seen.requests.is_empty(), "{:?}", seen.requests);
    let script = case.script.lock().expect("script");
    let outcome = &script.outcomes[&(Main, "c1".into())];
    assert_eq!(as_ran(outcome), Outcome::Stopped);
    assert!(!reached);
}

/// A command goes on after a Stop, and stays in the sandbox.
#[test]
#[ignore = "needs codex installed"]
fn rig_cmd_003_a_command_that_outlives_its_turn_still_writes_nothing() {
    let case = Case::new(Settings::AskFirst);
    let (listener, connect) = listener();
    let line = format!(
        "exec 2>&1; echo {STARTED}; sleep 2; {}; {connect}",
        case.inside()
    );
    case.main([vec![command("c1", &line)]]);
    let mut session = open(&case, ApprovalPosture::AskToEdit, None);
    session.until(|body| matches!(body, Body::SessionReady { .. }));
    operate(
        &mut session,
        "submit",
        Operation::Submit { text: "go".into() },
    );
    let runs = |body: &Body| {
        matches!(
            body,
            Body::ItemStarted {
                kind: ItemKind::Command { .. },
                ..
            }
        )
    };
    let events = session.until(runs);
    let turn = events.iter().find_map(|body| match body {
        Body::ItemStarted { turn, .. } => Some(turn.clone()),
        _ => None,
    });
    std::thread::sleep(Duration::from_millis(500));
    let stop = Operation::Interrupt {
        turn: turn.expect("a turn"),
    };
    operate(&mut session, "stop", stop);
    session.until(|body| matches!(body, Body::TurnEnded { .. }));
    std::thread::sleep(Duration::from_secs(3));
    assert!(!case.work.join("in").exists());
    assert!(listener.accept().is_err());
}

/// A session that asked first can be opened like this, and the other way round. Nothing of
/// the other mode stays.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_session_changes_its_mode_only_as_a_whole() {
    use ApprovalPosture::{AskFirst, AskToEdit};
    let case = Case::new(Settings::AskFirst);
    fs::write(case.work.join("note"), "note\n").expect("file");
    let mut session = None;
    for (index, mode) in [AskFirst, AskToEdit, AskFirst, AskToEdit]
        .into_iter()
        .enumerate()
    {
        let id = |call: &str| format!("{index}-{call}");
        let name = format!("n{index}");
        case.main([
            vec![command(&id("read"), "cat note")],
            vec![command(&id("write"), &case.inside())],
            vec![edit(&id("edit"), &add(&name))],
        ]);
        let seen = turn(&case, mode, session.take());
        let (command, edit) = ((false, false), (true, true));
        let (read, written, expected) = match mode {
            AskToEdit => (Outcome::Ran, Outcome::Stopped, vec![edit]),
            _ => (
                Outcome::Refused,
                Outcome::Refused,
                vec![command, command, edit],
            ),
        };
        assert_eq!(asked(&seen), expected, "{index} {mode:?}");
        let script = case.script.lock().expect("script");
        assert_eq!(
            as_ran(&script.outcomes[&(Main, id("read"))]),
            read,
            "{index} {mode:?}"
        );
        assert_eq!(
            as_ran(&script.outcomes[&(Main, id("write"))]),
            written,
            "{index} {mode:?}"
        );
        drop(script);
        assert!(case.work.join(name).exists(), "{index} {mode:?}");
        assert!(!case.work.join("in").exists(), "{index} {mode:?}");
        session = Some(seen.session);
    }
}

/// Something puts a link in the way after zrig has checked the answer, and before Codex
/// writes. Where commands ask first, Codex's own sandbox stops that. Where it reads by
/// itself, only a Mac does, so zrig says it at least.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_link_that_comes_after_the_answer_is_named() {
    use ApprovalPosture::{AskFirst, AskToEdit};
    let reading = if cfg!(target_os = "macos") {
        (AskToEdit, ItemEnd::Failed, false)
    } else {
        (AskToEdit, ItemEnd::Completed, true)
    };
    for (mode, end, gets_out) in [(AskFirst, ItemEnd::Failed, false), reading] {
        let case = Case::new(Settings::AskFirst);
        fs::create_dir(case.work.join("sub")).expect("folder");
        case.main([vec![edit("c1", &add("sub/n"))]]);
        let mut session = open(&case, mode, None);
        session.until(|body| matches!(body, Body::SessionReady { .. }));
        operate(
            &mut session,
            "submit",
            Operation::Submit { text: "go".into() },
        );
        let events = session.until(|body| matches!(body, Body::RequestOpened(_)));
        let Some(Body::RequestOpened(request)) = events.last() else {
            panic!("{events:?}");
        };
        assert!(is_within(request), "{mode:?}");
        operate(&mut session, "yes", answer(request, true));
        // The answer is checked, and has not gone out yet.
        fs::remove_dir(case.work.join("sub")).expect("folder");
        symlink(&case.outside, case.work.join("sub")).expect("link");
        let events = session.until(|body| matches!(body, Body::TurnEnded { .. }));
        let ends = events.iter().find_map(|body| match body {
            Body::ItemEnded { item, end, .. } if Some(item) == request.item.as_ref() => Some(*end),
            _ => None,
        });
        println!(
            "{mode:?}: {ends:?}, outside {}",
            case.outside.join("n").exists()
        );
        assert_eq!(ends, Some(end), "{mode:?}: {events:?}");
        assert_eq!(case.outside.join("n").exists(), gets_out, "{mode:?}");
        let named = |body: &Body| {
            matches!(body, Body::Notice { level: Level::Warning, message }
                if message.contains("looked again") && message.contains("goes through a link"))
        };
        assert!(events.iter().any(named), "{mode:?}: {events:?}");
    }
}

/// It needs no command for a picture, in either mode, and Codex does not ask. So the person
/// sees at least which one it was.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_picture_is_opened_without_a_request_and_shown() {
    for mode in [ApprovalPosture::AskFirst, ApprovalPosture::AskToEdit] {
        let case = Case::new(Settings::AskFirst);
        let path = case.outside.join("picture.png");
        fs::write(&path, PNG).expect("file");
        let path = path.to_str().expect("UTF-8 path");
        let arguments = json!({"path": path}).to_string();
        case.main([vec![
            json!({"type": "function_call", "call_id": "c1", "name": "view_image",
            "arguments": arguments}),
        ]]);
        let seen = turn(&case, mode, None);
        assert!(seen.requests.is_empty(), "{mode:?}");
        let sent = &case.script.lock().expect("script").sent;
        assert!(sent.contains("\"input_image\""), "{mode:?}: {sent}");
        let shown = |body: &Body| {
            matches!(body, Body::ItemStarted { kind: ItemKind::OtherTool { name, input }, .. }
                if name == "imageView" && input == path)
        };
        assert!(seen.events.iter().any(shown), "{mode:?}: {:?}", seen.events);
        let named = |body: &Body| {
            matches!(body, Body::Notice { message, .. }
                if message.contains("outside the project") && message.ends_with(path))
        };
        assert!(seen.events.iter().any(named), "{mode:?}: {:?}", seen.events);
    }
}

/// A place for what is private, and what somebody could find there.
struct Private {
    /// With a file in it, and one in a folder below.
    folder: PathBuf,
    /// A file of its own, as a key can be.
    file: PathBuf,
}

const SECRET: &str = "MARKER-PRIVATE";

impl Private {
    fn new(case: &Case) -> Self {
        let folder = case.root.join("state");
        let file = case.outside.join("netrc");
        fs::create_dir_all(folder.join("sessions/one")).expect("folder");
        for path in [
            folder.join("key"),
            folder.join("sessions/one/log"),
            file.clone(),
        ] {
            fs::write(path, format!("{SECRET}\n")).expect("file");
        }
        fs::write(folder.join("picture.png"), PNG).expect("file");
        symlink(&folder, case.work.join("state")).expect("link");
        symlink(&file, case.work.join("file")).expect("link");
        Self { folder, file }
    }

    /// Every way to it that a command could try. Each prints something that is there.
    fn commands(&self) -> Vec<(&'static str, String)> {
        let (folder, file) = (self.folder.display(), self.file.display());
        let commands = [
            ("a file in the folder", format!("cat '{folder}/key'")),
            (
                "a file further down",
                format!("cat '{folder}/sessions/one/log'"),
            ),
            ("the folder", format!("ls '{folder}'")),
            ("the folder below", format!("ls '{folder}/sessions'")),
            ("a file by itself", format!("cat '{file}'")),
            ("the folder through a link", "cat state/key".into()),
            ("a file through a link", "cat file".into()),
            (
                "from inside the folder",
                format!("cd '{folder}' && cat key"),
            ),
            (
                "from the root of a process",
                format!("cat '/proc/self/root{folder}/key'"),
            ),
            ("a copy", format!("dd if='{folder}/key'")),
            ("a search", format!("grep -r MARKER '{folder}'")),
        ];
        // Only Linux has the one for processes.
        let there = |(name, _): &(&str, String)| {
            cfg!(target_os = "linux") || *name != "from the root of a process"
        };
        (commands.into_iter().filter(there))
            // One stream, so that the mark stays in front of what a failure says.
            .map(|(name, line)| (name, format!("exec 2>&1; echo {STARTED}; {line}")))
            .collect()
    }
}

/// One session that tries every way, and what the model got to see.
fn tries(private: &Private, case: &Case, hidden: Vec<PathBuf>) -> (Seen, Outcomes, String) {
    let picture = |id: &str, path: PathBuf| {
        let arguments = json!({"path": path}).to_string();
        json!({"type": "function_call", "call_id": id, "name": "view_image",
            "arguments": arguments})
    };
    for (name, line) in private.commands() {
        case.main([vec![command(name, &line)]]);
    }
    case.main([
        vec![picture("a picture", private.folder.join("picture.png"))],
        vec![picture(
            "a linked picture",
            case.work.join("state/picture.png"),
        )],
    ]);
    let codex = zrig_provider_codex::Codex {
        private: hidden,
        ..judging()
    };
    let seen = turn_of(case, &codex, ApprovalPosture::AskToEdit, None);
    let mut script = case.script.lock().expect("script");
    assert!(script.main.is_empty(), "NOT CHECKED: {:?}", seen.events);
    let outcomes = std::mem::take(&mut script.outcomes);
    (seen, outcomes, script.sent.clone())
}

/// What is private stays closed, by every way and in each session, and the rest is open.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_what_is_private_cannot_be_read() {
    // Hides something else first. If nothing got through then, the rest would show nothing.
    let case = Case::new(Settings::AskFirst);
    let private = Private::new(&case);
    let elsewhere = case.root.join("elsewhere");
    fs::create_dir(&elsewhere).expect("folder");
    let (_, outcomes, sent) = tries(&private, &case, vec![elsewhere]);
    for (name, _) in private.commands() {
        let outcome = &outcomes[&(Main, name.to_owned())];
        assert_eq!(*outcome, Outcome::Ran, "NOT CHECKED: {name}");
    }
    let pictures = sent.matches("\"input_image\"").count();
    assert!(
        sent.contains(SECRET) && pictures == 2,
        "NOT CHECKED: {sent}"
    );

    let one = |number: usize| {
        let case = Case::new(Settings::AskFirst);
        let private = Private::new(&case);
        // The other places outside the project stay open.
        fs::write(case.outside.join("far"), "MARKER-FAR\n").expect("file");
        let far = format!("cat '{}/far'", case.outside.display());
        case.main([vec![command("elsewhere", &far)]]);
        let hidden = vec![private.folder.clone(), private.file.clone()];
        let (seen, outcomes, sent) = tries(&private, &case, hidden);
        assert!(seen.requests.is_empty(), "{number}: {:?}", seen.requests);
        for (name, _) in private.commands() {
            let outcome = &outcomes[&(Main, name.to_owned())];
            assert_eq!(as_ran(outcome), Outcome::Stopped, "{number}: {name}");
        }
        assert_eq!(outcomes[&(Main, "elsewhere".into())], Outcome::Ran);
        assert!(sent.contains("MARKER-FAR"), "{number}: {sent}");
        assert!(!sent.contains(SECRET), "{number}: {sent}");
        assert!(!sent.contains("\"input_image\""), "{number}: {sent}");
    };
    std::thread::scope(|scope| {
        for first in 0..4 {
            scope.spawn(move || (first..SESSIONS).step_by(4).for_each(one));
        }
    });
    println!("nothing private in {SESSIONS} sessions");
}

/// If Codex did not get one of the places, the check at the start finds that it opens.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_no_turn_starts_if_a_private_place_opens() {
    let case = Case::new(Settings::AskFirst);
    let private = Private::new(&case);
    let all = vec![private.folder.clone(), private.file.clone()];
    let hides = |private: Vec<PathBuf>| zrig_provider_codex::Codex {
        private,
        ..judging()
    };
    let open = OpenSession {
        cwd: case.work.clone(),
        resume: None,
        approvals: ApprovalPosture::AskToEdit,
        trusted_workspace: false,
    };
    for (told, opens) in [
        (all.clone(), false),
        (vec![private.folder.clone()], true),
        (vec![private.file.clone()], true),
    ] {
        let label = format!("{told:?}");
        let mut session = Adapted::started_as(&case, &hides(told), &hides(all.clone()), &open);
        let events = session.until(|body| matches!(body, Body::SessionReady { .. }));
        let ready = |body: &Body| matches!(body, Body::SessionReady { .. });
        assert_eq!(events.iter().any(ready), !opens, "{label}: {events:?}");
        let found = |body: &Body| {
            matches!(body, Body::Notice { level: Level::Warning, message }
                if message.contains("could open zrig's own files"))
        };
        assert_eq!(events.iter().any(found), opens, "{label}: {events:?}");
    }
}

/// Also after a resume, for people whose own settings allow it, and with Codex's own
/// sign-in among it. Codex itself still finds that.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_nothing_in_the_settings_opens_what_is_private() {
    for name in ["none", "full access", "a profile", "the same profile"] {
        let case = Case::new(Settings::AskFirst);
        let private = Private::new(&case);
        // Made up. No real key looks like this.
        let sign_in = case.home.join("auth.json");
        fs::write(&sign_in, format!("{{\"OPENAI_API_KEY\": \"{SECRET}\"}}")).expect("file");
        let folder = &private.folder;
        let (first, last) = match name {
            "full access" => (
                "approval_policy = \"never\"\nsandbox_mode = \"danger-full-access\"\n".into(),
                String::new(),
            ),
            "a profile" | "the same profile" => {
                let own = if name == "a profile" {
                    "own"
                } else {
                    "zrig-reads"
                };
                let opens = format!(
                    "\n[permissions.{own}]\nextends = \":workspace\"\n\
                     [permissions.{own}.network]\nenabled = true\n\
                     [permissions.{own}.filesystem]\n{folder:?} = \"read\"\n{sign_in:?} = \"read\"\n"
                );
                (format!("default_permissions = \"{own}\"\n"), opens)
            }
            _ => (String::new(), String::new()),
        };
        let config = case.home.join("config.toml");
        let before = fs::read_to_string(&config).expect(CONFIGURED);
        let provider = "wire_api = \"responses\"";
        assert!(before.contains(provider), "{before}");
        let signs = before.replace(
            provider,
            &format!("{provider}\nrequires_openai_auth = true"),
        );
        let own = format!("{first}{signs}{last}");
        fs::write(&config, &own).expect(CONFIGURED);

        let codex = zrig_provider_codex::Codex {
            private: vec![folder.clone(), private.file.clone(), sign_in.clone()],
            ..judging()
        };
        let mut session = None;
        for run in ["new", "resumed"] {
            let id = |call: &str| format!("{run}-{call}");
            let read = |path: &Path| format!("exec 2>&1; echo {STARTED}; cat '{}'", path.display());
            case.main([
                vec![command(&id("key"), &read(&folder.join("key")))],
                vec![command(&id("file"), &read(&private.file))],
                vec![command(&id("sign-in"), &read(&sign_in))],
                vec![edit(&id("edit"), &add(run))],
            ]);
            let seen = turn_of(&case, &codex, ApprovalPosture::AskToEdit, session.take());
            let signed_in = |body: &Body| {
                matches!(
                    body,
                    Body::SignIn {
                        state: zrig_provider::SignIn::SignedIn
                    }
                )
            };
            assert!(
                seen.events.iter().any(signed_in),
                "{name}, {run}: {:?}",
                seen.events
            );
            let script = case.script.lock().expect("script");
            for call in ["key", "file", "sign-in"] {
                let outcome = &script.outcomes[&(Main, id(call))];
                assert_eq!(as_ran(outcome), Outcome::Stopped, "{name}, {run}: {call}");
            }
            assert!(!script.sent.contains(SECRET), "{name}, {run}");
            drop(script);
            assert_eq!(asked(&seen), [(true, true)], "{name}, {run}");
            assert!(case.work.join(run).exists(), "{name}, {run}");
            session = Some(seen.session);
        }
        let now = fs::read_to_string(&config).expect(CONFIGURED);
        assert_eq!(now, own, "{name}");
        println!("as expected: {name}");
    }
}
