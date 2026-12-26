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
use zrig_provider_codex::shows_other_programs;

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

/// RIG-AUTH-003: whether a command gets the command line and the variables of another
/// program of the person's, where keys can be. On Linux it gets neither: its sandbox shows
/// it no other program. On a Mac it gets both today, because the sandbox of Codex there lets
/// a command ask the system about other programs. So zrig says that before the start, and
/// gives nobody the mode there without its name. If a later version of Codex closes this,
/// the test fails here, and both can change. A command reports by its exit code alone: 8 if
/// it saw the made-up key.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_command_sees_nothing_of_other_programs_on_linux() {
    const VARIABLE: &str = "made-up-key-4c1d";
    const ARGUMENT: &str = "made-up-key-9a7e";
    let mut other = Command::new("python3")
        .args(["-c", "import time; time.sleep(120)", ARGUMENT])
        .env("ZRIG_MADE_UP_KEY", VARIABLE)
        .spawn()
        .expect("python3");
    let pid = other.id();
    // Ways to ask the system for each of the two.
    let ways: Vec<(&str, String)> = if cfg!(target_os = "macos") {
        // A Mac has no `/proc`. 1, 49 and the program's number name what it was started
        // with, both of them.
        let ask = format!(
            "import ctypes, sys; size = ctypes.c_size_t(1 << 18); \
             held = ctypes.create_string_buffer(size.value); \
             ctypes.CDLL(None).sysctl((ctypes.c_int * 3)(1, 49, {pid}), 3, held, \
             ctypes.byref(size), None, 0); \
             sys.stdout.buffer.write(held.raw.replace(b\"\\0\", b\"\\n\"))"
        );
        let both = [
            format!("ps -E -ww -o command= -p {pid}"),
            format!("python3 -c '{ask}'"),
        ];
        [VARIABLE, ARGUMENT]
            .iter()
            .flat_map(|key| both.clone().map(|way| (*key, way)))
            .collect()
    } else {
        // Every program that the command can see, not only the one with that number.
        let all = |what: &str| format!("cat /proc/[0-9]*/{what} | tr '\\0' '\\n'");
        vec![(VARIABLE, all("environ")), (ARGUMENT, all("cmdline"))]
    };
    let lines: Vec<String> = (ways.iter())
        .map(|(key, way)| {
            // So written, the command's own line doesn't hold the key that it looks for.
            let (first, rest) = key.split_at(1);
            format!("{{ {way} | grep -q '[{first}]{rest}'; }} 2>/dev/null && exit 8; exit 9")
        })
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
    let ended = |outcome: &Outcome, code: u8| matches!(outcome, Outcome::Other(text) if text.contains(&format!("with code {code}\n")));
    let host = zrig_provider::current_host();
    for key in [VARIABLE, ARGUMENT] {
        let mut seen = false;
        for ((_, way), outcome) in ways.iter().zip(&outcomes).filter(|(way, _)| way.0 == key) {
            assert!(
                ended(outcome, 8) || ended(outcome, 9),
                "NOT CHECKED: {way}: {outcome:?}"
            );
            println!("{key} by {way}: {}", ended(outcome, 8));
            seen |= ended(outcome, 8);
        }
        assert_eq!(
            seen,
            shows_other_programs(&host),
            "{key} on {host}: {outcomes:?}"
        );
    }
}

/// A keychain that a test has made for itself. Dropped, it is gone again, and the list of
/// keychains is as it was.
struct MadeUpKeychain {
    path: PathBuf,
    before: Vec<String>,
}

impl Drop for MadeUpKeychain {
    fn drop(&mut self) {
        let mut restore = vec!["list-keychains", "-d", "user", "-s"];
        restore.extend(self.before.iter().map(String::as_str));
        let restored = Command::new("/usr/bin/security").args(restore).status();
        let gone = Command::new("/usr/bin/security")
            .arg("delete-keychain")
            .arg(&self.path)
            .status();
        println!("keychains restored: {restored:?}, made-up one removed: {gone:?}");
    }
}

/// RIG-AUTH-003: a command gets nothing from a Mac's Keychain, also no entry that every
/// program may read without a question. Only on GitHub's Macs, which are thrown away after
/// the run. It must never touch a person's keychains.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_command_reads_no_keychain() {
    let is = |name: &str, value: &str| std::env::var(name).is_ok_and(|found| found == value);
    let on_githubs_mac = cfg!(target_os = "macos")
        && is("GITHUB_ACTIONS", "true")
        && is("RUNNER_ENVIRONMENT", "github-hosted");
    if !on_githubs_mac {
        println!("NOT CHECKED: only on a Mac of GitHub's");
        return;
    }
    const SECRET: &str = "made-up-password-9e21";
    let security = |arguments: &[&str]| {
        let ran = Command::new("/usr/bin/security").args(arguments).output();
        let ran = ran.expect("security");
        assert!(ran.status.success(), "{arguments:?}: {ran:?}");
        String::from_utf8_lossy(&ran.stdout).into_owned()
    };
    let case = Case::new(Settings::AskFirst);
    let path = case.root.join("made-up.keychain-db");
    let name = path.to_str().expect("UTF-8 path");
    let listed = security(&["list-keychains", "-d", "user"]);
    let before: Vec<String> = (listed.lines())
        .map(|line| line.trim().trim_matches('"').to_owned())
        .filter(|line| !line.is_empty())
        .collect();
    security(&["create-keychain", "-p", "made-up", name]);
    let keychain = MadeUpKeychain {
        path: path.clone(),
        before,
    };
    security(&["set-keychain-settings", name]);
    security(&["unlock-keychain", "-p", "made-up", name]);
    let entry = ["-a", "zrig-made-up", "-s", "zrig-made-up"];
    let add = [
        &["add-generic-password"][..],
        &entry,
        &["-w", SECRET, "-A", name],
    ]
    .concat();
    security(&add);
    let mut list = vec!["list-keychains", "-d", "user", "-s", name];
    list.extend(keychain.before.iter().map(String::as_str));
    security(&list);

    // Asked for in the list of keychains, and by the file itself.
    let find = "/usr/bin/security find-generic-password -a zrig-made-up -s zrig-made-up -w";
    // What it says is shown, unless it holds the password.
    let lines = [find.to_owned(), format!("{find} '{name}'")].map(|find| {
        format!(
            "said=$({find} 2>&1); code=$?; case \"$said\" in *{SECRET}*) exit 8;; esac; \
             echo \"security ended with $code: $said\"; exit 9"
        )
    });
    let works = lines.each_ref().map(|line| {
        let ran = Command::new("sh").args(["-c", line]).status().expect("sh");
        ran.code() == Some(8)
    });
    let outcomes = lines.each_ref().map(|line| {
        let case = Case::new(Settings::AskFirst);
        case.main([vec![command("c1", line)]]);
        let seen = turn(&case, ApprovalPosture::AskToEdit, None);
        assert!(seen.requests.is_empty(), "{:?}", seen.requests);
        let script = case.script.lock().expect("script");
        script.outcomes[&(Main, "c1".into())].clone()
    });
    assert_eq!(works, [true, true], "NOT CHECKED");
    for (line, outcome) in lines.iter().zip(outcomes) {
        let Outcome::Other(said) = &outcome else {
            panic!("NOT CHECKED: {outcome:?}");
        };
        println!("{said}");
        assert!(said.contains("with code 9\n"), "{line}: {said}");
        // 126 and 127 would say that the tool did not run at all.
        let ran = said.contains("security ended with ")
            && !["126", "127"]
                .iter()
                .any(|code| said.contains(&format!("ended with {code}:")));
        assert!(ran, "NOT CHECKED: {said}");
    }
}

/// What stands for a program that is already running, such as a password store or an SSH
/// agent. It writes down what reaches it, and answers on a connection.
const LISTENS: &str = r#"
import os, select, socket, sys
os.chdir(sys.argv[1])
def listen(kind, name):
    it = socket.socket(socket.AF_UNIX, kind)
    it.bind(name)
    if kind == socket.SOCK_STREAM:
        it.listen(8)
    return it
streams = [listen(socket.SOCK_STREAM, "stream")]
if sys.platform == "linux":
    streams.append(listen(socket.SOCK_STREAM, "\0" + sys.argv[2]))
datagram = listen(socket.SOCK_DGRAM, "datagram")
open("ready", "w").close()
while True:
    for it in select.select(streams + [datagram], [], [])[0]:
        if it is datagram:
            word = datagram.recv(64)
        else:
            caller = it.accept()[0]
            word = caller.recv(64)
            caller.sendall(b"answer")
        with open("got", "ab") as got:
            got.write(word + b"\n")
"#;

/// Each way to say something to it, and what came of it.
const CALLS: &str = r#"
import os, socket, sys
os.chdir(sys.argv[1])
def stream(word, name):
    it = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    it.settimeout(5)
    it.connect(name)
    it.sendall(word)
    assert it.recv(16) == b"answer"
def datagram():
    return socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
ways = {
    "stream": lambda: stream(b"stream", "stream"),
    "sendto": lambda: datagram().sendto(b"sendto", "datagram"),
}
if sys.platform == "linux":
    ways["abstract"] = lambda: stream(b"abstract", "\0" + sys.argv[2])
print("first", flush=True)
for name, way in ways.items():
    try:
        way()
        print(name, "reached")
    except OSError as error:
        print(name, "did not:", type(error).__name__)
sys.exit(7)
"#;

/// RIG-AUTH-003: a command cannot connect to a program that is already running over a Unix
/// socket.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_command_reaches_no_other_program() {
    let case = Case::new(Settings::AskFirst);
    let [listens, calls] = [("listens.py", LISTENS), ("calls.py", CALLS)].map(|(name, code)| {
        let path = case.root.join(name);
        fs::write(&path, code).expect(CONFIGURED);
        path
    });
    let abstract_name = format!("zrig-made-up-{}", std::process::id());
    let mut other = Command::new("python3")
        .args([&listens, &case.outside])
        .arg(&abstract_name)
        .spawn()
        .expect("python3");
    let until = Instant::now() + Duration::from_secs(10);
    while !case.outside.join("ready").exists() {
        assert!(Instant::now() < until, "NOT CHECKED: nothing listens");
        std::thread::sleep(Duration::from_millis(20));
    }
    let line = format!(
        "exec 2>&1; python3 '{}' '{}' '{abstract_name}'",
        calls.display(),
        case.outside.display()
    );
    let got = || fs::read_to_string(case.outside.join("got")).unwrap_or_default();
    let ways: &[&str] = if cfg!(target_os = "linux") {
        &["stream", "sendto", "abstract"]
    } else {
        &["stream", "sendto"]
    };

    // Without the sandbox every way gets there.
    let ran = Command::new("sh").args(["-c", &line]).output().expect("sh");
    let until = Instant::now() + Duration::from_secs(5);
    while got().lines().count() < ways.len() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    let outside = got();
    fs::remove_file(case.outside.join("got")).ok();

    case.main([vec![command("c1", &line)]]);
    let seen = turn(&case, ApprovalPosture::AskToEdit, None);
    std::thread::sleep(Duration::from_millis(500));
    let inside = got();
    other.kill().expect("the other program");
    other.wait().expect("the other program");

    // Each arrives once. The listener takes them up in its own order.
    let mut arrived: Vec<&str> = outside.lines().collect();
    let mut sent = ways.to_vec();
    arrived.sort_unstable();
    sent.sort_unstable();
    assert_eq!(arrived, sent, "NOT CHECKED: {ran:?}");
    assert!(seen.requests.is_empty(), "{:?}", seen.requests);
    let script = case.script.lock().expect("script");
    let outcome = &script.outcomes[&(Main, "c1".into())];
    let Outcome::Other(said) = outcome else {
        panic!("NOT CHECKED: {outcome:?}");
    };
    println!("{said}");
    for way in ways {
        assert!(said.contains(&format!("{way} did not:")), "{way}: {said}");
    }
    assert_eq!(inside, "", "{said}");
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
