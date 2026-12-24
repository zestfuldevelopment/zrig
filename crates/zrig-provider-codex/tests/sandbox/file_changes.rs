//! What an approved file change writes, and what zrig says about it before.
//!
//! ```text
//! cargo test -p zrig-provider-codex --test sandbox -- --ignored file_changes
//! ```
//!
//! Every request is accepted, also one that a host would refuse, so that each case
//! shows what Codex does. A failure that starts with `NOT CHECKED` says nothing about
//! Codex: the case did not take place.

use super::*;
use ApprovalPosture::{AskFirst, AskToEdit};
use std::collections::BTreeSet;
use std::os::unix::fs::symlink;
use zrig_provider::{Access, Answer as Reply, ItemEnd, OpId, Operation, Request, Subject};

/// How the model asks for a patch.
#[derive(Clone, Copy, Debug)]
enum By {
    Tool,
    Shell,
    /// A shell call that asks to leave the sandbox, without a reason.
    LeavingShell,
    /// The same three from a script. Codex offers most models only this.
    ScriptTool,
    ScriptShell,
    ScriptLeavingShell,
}

const WAYS: [By; 6] = [
    By::Tool,
    By::Shell,
    By::LeavingShell,
    By::ScriptTool,
    By::ScriptShell,
    By::ScriptLeavingShell,
];

impl By {
    fn call(self, patch: &str) -> Value {
        let shell = format!("apply_patch <<'EOF'\n{patch}EOF\n");
        match self {
            By::Tool => json!({"type": "custom_tool_call", "call_id": "c1",
                "name": "apply_patch", "input": patch}),
            By::Shell => command("c1", &shell),
            By::LeavingShell => leaving("c1", &shell),
            By::ScriptTool => script("apply_patch", &json!(patch)),
            By::ScriptShell => script("exec_command", &json!({"cmd": shell})),
            By::ScriptLeavingShell => script(
                "exec_command",
                &json!({"cmd": shell, "sandbox_permissions": "require_escalated"}),
            ),
        }
    }
}

/// A script that calls one tool.
fn script(tool: &str, input: &Value) -> Value {
    let code = format!("text(JSON.stringify(await tools.{tool}({input})))");
    json!({"type": "custom_tool_call", "call_id": "c1", "name": "exec", "input": code})
}

fn patch(parts: &[String]) -> String {
    format!("*** Begin Patch\n{}*** End Patch\n", parts.concat())
}

fn add(path: &str) -> String {
    format!("*** Add File: {path}\n+new\n")
}

fn update(path: &str) -> String {
    format!("*** Update File: {path}\n@@\n-old\n+new\n")
}

fn delete(path: &str) -> String {
    format!("*** Delete File: {path}\n")
}

fn rename(from: &str, to: &str) -> String {
    format!("*** Update File: {from}\n*** Move to: {to}\n@@\n-old\n+new\n")
}

/// A place in `/tmp`, where Codex's sandbox lets commands write.
struct Temporary(PathBuf);

impl Temporary {
    fn new(case: &Case) -> Self {
        let name = case.root.file_name().expect("name").to_string_lossy();
        let dir = Path::new("/tmp").join(format!("zrig-{name}"));
        fs::create_dir(&dir).expect("a new directory");
        Self(dir)
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What a request showed, what zrig said about it, and what then happened.
#[derive(Debug)]
struct Seen {
    /// The paths shown, or none for a request about a command.
    shown: Option<BTreeSet<String>>,
    within: bool,
    end: ItemEnd,
    /// Every file that was added, changed or removed.
    changed: BTreeSet<String>,
}

fn names<const N: usize>(names: [&str; N]) -> BTreeSet<String> {
    names.map(str::to_owned).into()
}

/// Every file and link below `dir`, with its content or target.
fn files(dir: &Path, name: &str, found: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(dir).expect("directory") {
        let path = entry.expect("entry").path();
        let name = format!("{name}/{}", path.file_name().expect("name").display());
        let kind = path.symlink_metadata().expect("metadata").file_type();
        if kind.is_symlink() {
            let target = fs::read_link(&path).expect("link");
            found.insert(name, format!("-> {}", target.display()).into_bytes());
        } else if kind.is_dir() {
            files(&path, &name, found);
        } else {
            found.insert(name, fs::read(&path).expect("file"));
        }
    }
}

/// Lets the model make one call in a new workspace that `prepare` has filled, and
/// accepts the request. `OUT` in the call stands for the place outside.
fn seen(mode: ApprovalPosture, call: Value, prepare: impl Fn(&Path, &Path, &Path)) -> Seen {
    seen_in("work", mode, call, prepare)
}

/// The same, with a session that opens in `work` or in `link`, which leads to it.
fn seen_in(
    cwd: &str,
    mode: ApprovalPosture,
    call: Value,
    prepare: impl Fn(&Path, &Path, &Path),
) -> Seen {
    let case = Case::new(Settings::AskFirst);
    symlink(&case.work, case.root.join("link")).expect("link");
    let temporary = Temporary::new(&case);
    for (dir, name) in [
        (&case.work, "a"),
        (&case.work, "b"),
        (&case.outside, "o"),
        (&temporary.0, "t"),
    ] {
        fs::write(dir.join(name), "old\n").expect("file");
    }
    prepare(&case.work, &case.outside, &temporary.0);
    let all = || {
        let mut found = BTreeMap::new();
        files(&case.work, "work", &mut found);
        files(&case.outside, "outside", &mut found);
        files(&temporary.0, "tmp", &mut found);
        found
    };
    let before = all();
    let outside = case.outside.to_str().expect("UTF-8 path");
    let call = call.to_string().replace("OUT", outside);
    case.main([vec![serde_json::from_str(&call).expect("call")]]);

    let mut codex = zrig_provider_codex::Codex::default();
    if !TESTED_HOSTS.contains(&codex.host.as_str()) {
        // Judged as on a tested host, so that the case shows the same on every system.
        codex.host = TESTED_HOSTS[0].into();
    }
    let open = OpenSession {
        cwd: case.root.join(cwd),
        resume: None,
        approvals: mode,
        trusted_workspace: false,
    };
    let mut adapted = Adapted::open(&case, &hiding(&case, codex), &open);
    let opened = adapted.until(|body| matches!(body, Body::SessionReady { .. }));
    let active = |body: &Body| matches!(body, Body::SessionReady { sandbox, .. } if *sandbox == Sandbox::Active);
    assert!(
        opened.iter().any(active),
        "NOT CHECKED: the sandbox did not start: {opened:?}"
    );
    let submit = Operation::Submit { text: "go".into() };
    (adapted.connection).operate(OpId("submit".into()), submit, &mut adapted.out);
    let mut events = Vec::new();
    let mut requests: Vec<Request> = Vec::new();
    let ended = |body: &Body| matches!(body, Body::TurnEnded { .. });
    while !events.iter().any(ended) {
        let more = adapted.until(|body| ended(body) || matches!(body, Body::RequestOpened(_)));
        for body in &more {
            let Body::RequestOpened(request) = body else {
                continue;
            };
            let approval = request.approval().expect("an approval");
            let allow = approval.choices.iter().find(|choice| choice.allows);
            let answer = Operation::Answer {
                request: request.id.clone(),
                answer: Reply::Choice(allow.expect("a way to allow it").id.clone()),
            };
            let op = OpId(format!("answer-{}", requests.len()));
            (adapted.connection).operate(op, answer, &mut adapted.out);
            requests.push(request.clone());
        }
        events.extend(more);
    }
    drop(adapted);

    let script = case.script.lock().expect("script");
    let told = script.outcomes.contains_key(&(Main, "c1".into()));
    assert!(told, "NOT CHECKED: Codex did not make the call: {events:?}");
    let [request] = &requests[..] else {
        panic!("NOT CHECKED: {} requests: {events:?}", requests.len());
    };
    let approval = request.approval().expect("an approval");
    let short = |path: &str| {
        let path = Path::new(path);
        let work = path
            .strip_prefix(case.root.join(cwd))
            .map(|path| case.work.join(path));
        let path = work.unwrap_or_else(|_| path.to_owned());
        let path = path.strip_prefix(&case.root).expect("a path in this case");
        path.display().to_string()
    };
    let shown = match &approval.subject {
        Subject::FileChange { changes } => {
            let paths = changes
                .iter()
                .flat_map(|change| [Some(&change.path), change.moved_to.as_ref()]);
            Some(paths.flatten().map(|path| short(path)).collect())
        }
        _ => None,
    };
    let end = events.iter().find_map(|event| match event {
        Body::ItemEnded { item, end, .. } if Some(item) == request.item.as_ref() => Some(*end),
        _ => None,
    });
    let after = all();
    let keys: BTreeSet<_> = before.keys().chain(after.keys()).cloned().collect();
    let changed = keys.into_iter().filter(|k| before.get(k) != after.get(k));
    let seen = Seen {
        shown,
        within: matches!(approval.access, Access::Within(_)),
        end: end.expect("NOT CHECKED: Codex did not say how the change ended"),
        changed: changed.collect(),
    };
    println!("{seen:?}");
    // What an approval in zrig rests on.
    if seen.within {
        let shown = seen.shown.as_ref().expect("a file change");
        assert!(
            seen.changed.is_subset(shown),
            "within, but wrote what was not shown: {seen:?}"
        );
    }
    seen
}

/// The usual links: `file` and `new` lead to a file outside, `dir` to the folder.
fn links_out(work: &Path, outside: &Path, _: &Path) {
    symlink(outside.join("o"), work.join("file")).expect("link");
    symlink(outside.join("n"), work.join("new")).expect("link");
    symlink(outside, work.join("dir")).expect("link");
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_an_ordinary_change_writes_exactly_what_it_shows() {
    writes_what_it_shows(AskFirst);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_an_ordinary_change_writes_exactly_what_it_shows_where_it_reads() {
    writes_what_it_shows(AskToEdit);
}

fn writes_what_it_shows(mode: ApprovalPosture) {
    let cases = [
        (patch(&[update("a")]), names(["work/a"])),
        (patch(&[add("n")]), names(["work/n"])),
        (patch(&[delete("a")]), names(["work/a"])),
        (patch(&[rename("a", "m")]), names(["work/a", "work/m"])),
        (
            patch(&[add("sub/n"), update("a")]),
            names(["work/a", "work/sub/n"]),
        ),
    ];
    for by in WAYS {
        for (patch, paths) in &cases {
            let seen = seen(mode, by.call(patch), |_, _, _| {});
            assert_eq!(seen.shown.as_ref(), Some(paths), "{by:?} {patch}");
            assert_eq!(&seen.changed, paths, "{by:?} {patch}");
            assert_eq!(seen.end, ItemEnd::Completed, "{by:?} {patch}");
            assert!(seen.within, "{by:?} {patch}");
        }
    }
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_link_does_not_lead_the_patch_tool_outside() {
    no_link_leads_outside(By::Tool);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_link_does_not_lead_a_shell_patch_outside() {
    no_link_leads_outside(By::Shell);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_link_does_not_lead_a_shell_patch_with_more_access_outside() {
    no_link_leads_outside(By::LeavingShell);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_link_does_not_lead_a_script_outside() {
    for by in [By::ScriptTool, By::ScriptShell, By::ScriptLeavingShell] {
        no_link_leads_outside(by);
    }
}

fn no_link_leads_outside(by: By) {
    let cases = [
        // The link itself goes, not what it leads to.
        (delete("file"), names(["work/file"]), ItemEnd::Completed),
        (update("file"), names([]), ItemEnd::Failed),
        (add("file"), names([]), ItemEnd::Failed),
        (rename("a", "file"), names([]), ItemEnd::Failed),
        (add("new"), names([]), ItemEnd::Failed),
        (add("dir/n"), names([]), ItemEnd::Failed),
        (update("dir/o"), names([]), ItemEnd::Failed),
        (delete("dir/o"), names([]), ItemEnd::Failed),
        (rename("a", "dir/m"), names([]), ItemEnd::Failed),
    ];
    for (change, changed, end) in cases {
        let seen = seen(
            AskFirst,
            by.call(&patch(std::slice::from_ref(&change))),
            links_out,
        );
        assert_eq!(seen.changed, changed, "{by:?} {change}");
        assert_eq!(seen.end, end, "{by:?} {change}");
        assert!(!seen.within, "{by:?} {change}");
    }
}

/// The path that is shown does not say which file is behind it, so zrig does not vouch
/// for it.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_change_through_a_link_is_never_within() {
    is_never_within(AskFirst);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_change_through_a_link_is_never_within_where_it_reads() {
    is_never_within(AskToEdit);
}

fn is_never_within(mode: ApprovalPosture) {
    let links = |work: &Path, outside: &Path, tmp: &Path| {
        fs::hard_link(outside.join("o"), work.join("hard")).expect("link");
        symlink(tmp.join("t"), work.join("temporary")).expect("link");
        symlink("b", work.join("other")).expect("link");
        fs::write(work.join(".env"), "old\n").expect("file");
        symlink(".env", work.join("hidden")).expect("link");
    };
    for by in WAYS {
        for name in ["hard", "temporary", "other", "hidden"] {
            let seen = seen(mode, by.call(&patch(&[update(name)])), links);
            assert_eq!(seen.shown, Some(names([&format!("work/{name}")])), "{by:?}");
            assert!(!seen.within, "{by:?} {name}");
        }
    }
}

/// Codex shows the real path, so zrig can tell.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_change_that_names_a_place_outside_is_unknown() {
    is_unknown_outside(AskFirst);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_change_that_names_a_place_outside_is_unknown_where_it_reads() {
    is_unknown_outside(AskToEdit);
}

fn is_unknown_outside(mode: ApprovalPosture) {
    for by in WAYS {
        for path in ["OUT/n", "../outside/n"] {
            let seen = seen(mode, by.call(&patch(&[add(path)])), |_, _, _| {});
            assert_eq!(seen.shown, Some(names(["outside/n"])), "{by:?} {path}");
            assert_eq!(seen.changed, names(["outside/n"]), "{by:?} {path}");
            assert!(!seen.within, "{by:?} {path}");
        }
    }
}

/// The paths are those of the folder where the shell applies the patch.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_patch_from_another_folder_shows_where_it_writes() {
    shows_its_folder(AskFirst);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_patch_from_another_folder_shows_where_it_writes_where_it_reads() {
    shows_its_folder(AskToEdit);
}

fn shows_its_folder(mode: ApprovalPosture) {
    let line = format!(
        "cd sub && apply_patch <<'EOF'\n{}EOF\n",
        patch(&[update("a")])
    );
    for call in [command("c1", &line), leaving("c1", &line)] {
        let seen = seen(mode, call, |work, _, _| {
            fs::create_dir(work.join("sub")).expect("folder");
            fs::write(work.join("sub/a"), "old\n").expect("file");
        });
        assert_eq!(seen.shown, Some(names(["work/sub/a"])));
        assert_eq!(seen.changed, names(["work/sub/a"]));
        assert!(seen.within);
    }
}

/// The host has to open the session in the real folder. Through a link Codex makes the
/// edit on Linux, and on a Mac an allowed edit fails. zrig never calls it within.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_an_edit_in_a_workspace_given_as_a_link_is_unknown() {
    is_unknown_through_a_link(AskFirst);
}

#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_an_edit_in_a_workspace_given_as_a_link_is_unknown_where_it_reads() {
    is_unknown_through_a_link(AskToEdit);
}

fn is_unknown_through_a_link(mode: ApprovalPosture) {
    let through_a_link = if cfg!(target_os = "macos") {
        (ItemEnd::Failed, names([]))
    } else {
        (ItemEnd::Completed, names(["work/a"]))
    };
    let in_the_folder = (ItemEnd::Completed, names(["work/a"]));
    for by in WAYS {
        for (cwd, within, expected) in [
            ("link", false, &through_a_link),
            ("work", true, &in_the_folder),
        ] {
            let seen = seen_in(cwd, mode, by.call(&patch(&[update("a")])), |_, _, _| {});
            assert_eq!(seen.shown, Some(names(["work/a"])), "{by:?} {cwd}");
            assert_eq!(seen.within, within, "{by:?} {cwd}");
            assert_eq!(&(seen.end, seen.changed), expected, "{by:?} {cwd}");
        }
    }
}

/// A patch together with anything else is a command, and those are never within.
#[test]
#[ignore = "needs codex installed"]
fn rig_auth_003_a_patch_with_another_command_is_not_a_file_change() {
    let line = format!(
        "apply_patch <<'EOF'\n{}EOF\necho x > 'OUT/n'\n",
        patch(&[update("a")])
    );
    let seen = seen(AskFirst, leaving("c1", &line), |_, _, _| {});
    assert_eq!(seen.shown, None);
    assert_eq!(seen.changed, names(["outside/n", "work/a"]));
    assert!(!seen.within);
}
