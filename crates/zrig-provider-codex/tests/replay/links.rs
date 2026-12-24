//! Requests to change files that exist, some of them behind links or other names.

use super::*;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use zrig_provider::{ItemKind, Request};

/// A workspace with a file `a`, a folder `sub` and a place outside it.
struct Place(PathBuf);

impl Place {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("links-{}-{next}", std::process::id());
        let place = Self(resolved_tmp().join(name));
        fs::create_dir_all(place.at("work/sub")).expect("folder");
        fs::create_dir(place.at("outside")).expect("folder");
        fs::write(place.at("work/a"), "a").expect("file");
        fs::write(place.at("outside/o"), "o").expect("file");
        place
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    /// Links `work/<name>` to `target`.
    #[cfg(unix)]
    fn link(&self, target: &str, name: &str) {
        symlink(self.at(target), self.at("work").join(name)).expect("link");
    }

    /// A session in the folder `cwd` that asks to change these files.
    fn asks(&self, cwd: &str, paths: &[&str]) -> (Box<dyn Connection>, Request) {
        let changes = (paths.iter())
            .map(|path| json!({"path": self.at(path), "kind": {"type": "update"}, "diff": "x"}));
        self.asks_for(cwd, changes.collect(), None)
    }

    /// A session in the workspace that asks to change `from` and move it.
    #[cfg(unix)]
    fn asks_to_move(&self, from: &str, to: &str) -> (Box<dyn Connection>, Request) {
        let kind = json!({"type": "update", "move_path": self.at(to)});
        let change = json!([{"path": self.at(from), "kind": kind, "diff": "x"}]);
        self.asks_for("work", change, None)
    }

    fn asks_for(
        &self,
        cwd: &str,
        changes: Value,
        reason: Option<&str>,
    ) -> (Box<dyn Connection>, Request) {
        self.asks_in(ApprovalPosture::AskFirst, cwd, None, changes, reason)
    }

    fn asks_in(
        &self,
        approvals: ApprovalPosture,
        cwd: &str,
        resume: Option<&str>,
        changes: Value,
        reason: Option<&str>,
    ) -> (Box<dyn Connection>, Request) {
        let (policy, sandbox) = agreed(approvals);
        let open = OpenSession {
            cwd: self.at(cwd),
            resume: resume.map(Into::into),
            approvals,
            trusted_workspace: false,
        };
        let mut connection = codex().connect(RunId(1), &open);
        connection.start(&mut Vec::new());
        let messages = [
            json!({"id": 1, "result": {"userAgent": format!("zrig/{TESTED_VERSION}")}}),
            opened(policy, sandbox),
            json!({"method": "turn/started",
                "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}}),
            json!({"method": "item/started", "params": {"threadId": "thread-1",
                "turnId": "turn-1",
                "item": {"id": "file-1", "type": "fileChange", "changes": changes}}}),
            json!({"id": 0, "method": "item/fileChange/requestApproval",
                "params": {"threadId": "thread-1", "turnId": "turn-1", "itemId": "file-1",
                    "reason": reason}}),
        ];
        let (events, _) = feed(&mut *connection, &messages);
        let Some(Body::RequestOpened(request)) = events.last() else {
            panic!("{events:?}")
        };
        (connection, request.clone())
    }

    #[track_caller]
    fn says(&self, paths: &[&str], access: &Access) {
        let (_, request) = self.asks("work", paths);
        assert_eq!(
            &request.approval().expect("approval").access,
            access,
            "{paths:?}"
        );
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn rig_auth_003_ordinary_files_and_new_ones_are_within() {
    let place = Place::new();
    for path in ["work/n", "work/sub/n", "work/new/folder/n"] {
        place.says(&[path], &within());
    }
    // Only Unix says whether a file has other names.
    if cfg!(unix) {
        place.says(&["work/a"], &within());
        place.says(&["work/a", "work/sub/n"], &within());
    } else {
        place.says(&["work/a"], &Access::Unknown);
        place.says(&["work/sub/n", "work/a"], &Access::Unknown);
    }
}

/// Deleting or replacing it would change the folder around it.
#[test]
fn rig_auth_003_the_workspace_folder_itself_is_unknown() {
    let place = Place::new();
    for path in ["work", "work/", "work/."] {
        let (_, request) = place.asks("work", &[path]);
        let access = &request.approval().expect("approval").access;
        assert_eq!(*access, Access::Unknown, "{path}");
    }
}

/// Where names in another case find the same file, as on most Macs, the file that
/// changes is not the one shown.
#[test]
fn rig_auth_003_a_file_found_under_another_spelling_is_unknown() {
    let place = Place::new();
    let ignores_case = place.at("work/A").exists();
    // Past the capture of the tests' output, because a pass alone does not say which case
    // it was.
    let _ = writeln!(
        std::io::stderr(),
        "this file system ignores case: {ignores_case}"
    );
    let access = if ignores_case {
        Access::Unknown
    } else {
        within()
    };
    for name in ["A", "SUB/n"] {
        place.says(&[&format!("work/{name}")], &access);
    }
}

/// On Windows a resolved path has another form than the one that people use.
#[test]
fn rig_auth_003_a_workspace_may_be_given_in_the_resolved_form() {
    let place = Place::new();
    let work = place.at("work");
    for cwd in [work.canonicalize().expect("folder"), work] {
        let path = cwd.join("new");
        let (_, request) = place.asks(
            cwd.to_str().expect("UTF-8 path"),
            &[path.to_str().expect("UTF-8 path")],
        );
        assert_eq!(request.approval().expect("approval").access, within());
    }
}

/// Nothing says where a new file would end up.
#[test]
fn rig_auth_003_a_workspace_that_does_not_exist_is_unknown() {
    let place = Place::new();
    let (_, request) = place.asks("missing", &["missing/a"]);
    let access = &request.approval().expect("approval").access;
    assert_eq!(*access, Access::Unknown);
}

#[cfg(unix)]
#[test]
fn rig_auth_003_a_workspace_behind_a_link_to_nothing_is_unknown() {
    let place = Place::new();
    symlink(place.at("outside/later"), place.at("link")).expect("link");
    let (_, request) = place.asks("link", &["link/a"]);
    let access = &request.approval().expect("approval").access;
    assert_eq!(*access, Access::Unknown);
    // The link itself, when it does lead to the workspace.
    symlink(place.at("work"), place.at("good")).expect("link");
    for path in ["good", "work"] {
        let (_, request) = place.asks("good", &[path]);
        let access = &request.approval().expect("approval").access;
        assert_eq!(*access, Access::Unknown, "{path}");
    }
}

#[cfg(unix)]
#[test]
fn rig_auth_003_both_paths_of_a_move_are_checked() {
    let place = Place::new();
    place.link("outside", "folder");
    fs::write(place.at("work/b"), "b").expect("file");
    fs::hard_link(place.at("outside/o"), place.at("work/hard")).expect("link");
    for (from, to, expected) in [
        ("work/a", "work/n", within()),
        ("work/a", "work/b", within()),
        ("work/a", "work/folder/n", Access::Unknown),
        ("work/a", "work/hard", Access::Unknown),
        ("work/folder/o", "work/n", Access::Unknown),
        ("work/hard", "work/n", Access::Unknown),
    ] {
        let (_, request) = place.asks_to_move(from, to);
        let access = &request.approval().expect("approval").access;
        assert_eq!(*access, expected, "{from} to {to}");
    }
}

/// The views show it as the provider's words, so nothing of zrig's is in it.
#[cfg(unix)]
#[test]
fn rig_auth_003_the_reason_is_only_what_codex_said() {
    let place = Place::new();
    place.link("outside", "folder");
    let path = place.at("work/folder/x");
    let changes = json!([{"path": path, "kind": {"type": "update"}, "diff": "x"}]);
    for said in [None, Some("synthetic reason")] {
        let (_, request) = place.asks_for("work", changes.clone(), said);
        let access = &request.approval().expect("approval").access;
        assert_eq!(*access, Access::Unknown);
        assert_eq!(request.reason.as_deref(), said);
    }
}

#[cfg(unix)]
#[test]
fn rig_auth_003_a_path_through_a_link_is_unknown() {
    let place = Place::new();
    place.link("outside/o", "file");
    place.link("outside", "folder");
    place.link("outside/missing", "nowhere");
    place.link("work/a", "other");
    fs::hard_link(place.at("outside/o"), place.at("work/hard")).expect("link");
    for name in [
        "file",
        "folder/o",
        "folder/n",
        "folder/new/n",
        "nowhere",
        "other",
    ] {
        let path = format!("work/{name}");
        place.says(&[&path], &Access::Unknown);
        // One such file is enough.
        place.says(&["work/a", &path], &Access::Unknown);
    }
    place.says(&["work/hard"], &Access::Unknown);
}

#[cfg(unix)]
#[test]
fn rig_auth_003_a_path_that_cannot_be_checked_is_unknown() {
    let place = Place::new();
    // A file is no folder.
    place.says(&["work/a/n"], &Access::Unknown);
    let closed = |mode| fs::set_permissions(place.at("work/sub"), fs::Permissions::from_mode(mode));
    closed(0o000).expect("permissions");
    // Permissions do not stop root.
    if fs::read_dir(place.at("work/sub")).is_err() {
        place.says(&["work/sub/n"], &Access::Unknown);
    }
    closed(0o755).expect("permissions");
}

#[cfg(unix)]
#[test]
fn rig_auth_003_a_workspace_given_as_a_link_is_unknown() {
    let place = Place::new();
    symlink(place.at("work"), place.at("link")).expect("link");
    symlink(&place.0, place.at("above")).expect("link");
    for cwd in ["link", "above/work", "work/../work"] {
        // Codex shows the path that the session was opened with.
        for path in [&format!("{cwd}/a"), "work/a", "work/new"] {
            let (_, request) = place.asks(cwd, &[path]);
            let access = &request.approval().expect("approval").access;
            assert_eq!(*access, Access::Unknown, "{path} in {cwd}");
        }
    }
    let (_, request) = place.asks("work", &["work/a"]);
    assert_eq!(request.approval().expect("approval").access, within());
}

/// The run before could have put it there, and this one cannot know.
#[cfg(unix)]
#[test]
fn rig_auth_003_a_workspace_replaced_by_a_link_before_a_resume_is_unknown() {
    let place = Place::new();
    fs::write(place.at("outside/a"), "a").expect("file");
    let resumes = || {
        let change = json!([{"path": place.at("work/a"), "kind": {"type": "update"},
            "diff": "x"}]);
        let (_, request) = place.asks_in(
            ApprovalPosture::AskFirst,
            "work",
            Some("thread-1"),
            change,
            None,
        );
        request.approval().expect("approval").access.clone()
    };
    assert_eq!(resumes(), within());
    fs::rename(place.at("work"), place.at("before")).expect("folder");
    symlink(place.at("outside"), place.at("work")).expect("link");
    assert_eq!(resumes(), Access::Unknown);
    // The same files, and still not the folder that the session was given.
    fs::remove_file(place.at("work")).expect("link");
    symlink(place.at("before"), place.at("work")).expect("link");
    assert_eq!(resumes(), Access::Unknown);
}

/// The check is made again before the approval goes out.
#[cfg(unix)]
#[test]
fn rig_auth_003_an_approval_is_not_sent_once_the_path_leads_elsewhere() {
    type Change = fn(&Place);
    let cases: [(Change, bool); 5] = [
        (|_| {}, true),
        // The same file with other content.
        (
            |place| fs::write(place.at("work/a"), "b").expect("file"),
            true,
        ),
        (
            |place| {
                fs::remove_file(place.at("work/a")).expect("file");
                place.link("outside/o", "a");
            },
            false,
        ),
        (
            |place| fs::hard_link(place.at("work/a"), place.at("outside/a")).expect("link"),
            false,
        ),
        // The workspace is now a link to another folder.
        (
            |place| {
                fs::rename(place.at("work"), place.at("before")).expect("folder");
                symlink(place.at("outside"), place.at("work")).expect("link");
            },
            false,
        ),
    ];
    let expected = [
        "",
        "",
        "A path goes through a link, so another file could be changed.",
        "A file also has another name, so a file somewhere else could be changed.",
        "The path of the workspace folder is not its real path.",
    ];
    for (index, (change, sent)) in cases.into_iter().enumerate() {
        let place = Place::new();
        let (mut connection, request) = place.asks("work", &["work/a"]);
        assert_eq!(request.approval().expect("approval").access, within());
        change(&place);
        let allow = &request.approval().expect("approval").choices[0];
        assert!(allow.allows);
        let choose = |choice: &ChoiceId| Operation::Answer {
            request: request.id.clone(),
            answer: Answer::Choice(choice.clone()),
        };
        let (events, written) = operate(&mut *connection, "allow", choose(&allow.id));
        if sent {
            assert_eq!(
                written,
                [json!({"id": 0, "result": {"decision": "accept"}})]
            );
            continue;
        }
        assert_eq!(written, [] as [Value; 0], "{index}");
        let [Body::OpRejected { message, .. }] = &events[..] else {
            panic!("{index}: {events:?}")
        };
        // Fixed words. The path is Codex's text.
        let why = message.strip_prefix("The approval was not sent. Since you were asked: ");
        assert_eq!(why, Some(expected[index]), "{index}");
        // The host then withdraws the request, which must still work.
        let withdraw = Operation::Withdraw {
            request: request.id.clone(),
        };
        let (_, written) = operate(&mut *connection, "withdraw", withdraw);
        assert_eq!(
            written,
            [json!({"id": 0, "result": {"decision": "decline"}})]
        );
    }
}

#[cfg(unix)]
#[test]
fn rig_auth_003_an_approval_is_not_sent_once_the_target_of_a_move_leads_elsewhere() {
    let place = Place::new();
    let (mut connection, request) = place.asks_to_move("work/a", "work/sub/n");
    assert_eq!(request.approval().expect("approval").access, within());
    fs::remove_dir(place.at("work/sub")).expect("folder");
    place.link("outside", "sub");
    let allow = &request.approval().expect("approval").choices[0];
    assert!(allow.allows);
    let answer = Operation::Answer {
        request: request.id.clone(),
        answer: Answer::Choice(allow.id.clone()),
    };
    let (events, written) = operate(&mut *connection, "allow", answer);
    assert_eq!(written, [] as [Value; 0]);
    assert!(
        matches!(&events[..], [Body::OpRejected { .. }]),
        "{events:?}"
    );
}

/// An edit that Codex made without a request (RIG-AUTH-003). The path alone would look
/// as if it stayed in the project.
#[cfg(unix)]
#[test]
fn rig_auth_003_an_edit_without_a_request_says_that_a_path_is_a_link() {
    let place = Place::new();
    place.link("outside/o", "away");
    let open = OpenSession {
        cwd: place.at("work"),
        resume: None,
        approvals: ApprovalPosture::AskFirst,
        trusted_workspace: false,
    };
    for (name, link) in [("away", true), ("a", false)] {
        let mut connection = codex().connect(RunId(1), &open);
        connection.start(&mut Vec::new());
        let path = place.at("work").join(name);
        let started = file_item(json!([{"path": path, "kind": {"type": "update"},
            "diff": "x"}]));
        let mut completed = started.clone();
        completed["method"] = json!("item/completed");
        completed["params"]["item"]["status"] = json!("completed");
        let mut opened = opened("untrusted", "workspaceWrite");
        opened["result"]["cwd"] = json!(place.at("work"));
        let agent = format!("zrig/{TESTED_VERSION} (test)");
        let messages = [
            json!({"id": 1, "result": {"userAgent": agent}}),
            opened,
            json!({"method": "turn/started",
                "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}}),
            started,
            completed,
        ];
        let (events, _) = feed(&mut *connection, &messages);
        let said = notices(&events);
        let last = said.last().expect("a notice");
        assert!(last.contains("without asking you"), "{said:?}");
        assert_eq!(last.contains("goes through a link"), link, "{said:?}");
    }
}

/// Something can put a link in the way after the answer was checked. zrig looks again when
/// the edit has ended, also one that an interrupt cut off (RIG-AUTH-003).
#[cfg(unix)]
#[test]
fn rig_auth_003_an_allowed_edit_is_looked_at_again() {
    for approvals in [ApprovalPosture::AskFirst, ApprovalPosture::AskToEdit] {
        for (status, allow, swap, warns) in [
            ("completed", true, true, true),
            ("failed", true, true, true),
            ("interrupted", true, true, true),
            ("completed", true, false, false),
            ("declined", false, true, false),
        ] {
            let label = format!("{approvals:?} {status} {allow} {swap}");
            let place = Place::new();
            let path = place.at("work/sub/n");
            let change = json!([{"path": path, "kind": {"type": "add"}, "diff": "x"}]);
            let (mut connection, request) =
                place.asks_in(approvals, "work", None, change.clone(), None);
            let approval = request.approval().expect("approval");
            assert_eq!(approval.access, within(), "{label}");
            let mut choices = approval.choices.iter();
            let choice = choices.find(|choice| choice.allows == allow && !choice.ends_turn);
            let answer = Operation::Answer {
                request: request.id.clone(),
                answer: Answer::Choice(choice.expect("a choice").id.clone()),
            };
            let (events, written) = operate(&mut *connection, "answer", answer);
            assert_eq!((events.len(), written.len()), (0, 1), "{label}");
            if swap {
                fs::remove_dir(place.at("work/sub")).expect("folder");
                place.link("outside", "sub");
            }
            let end = if status == "interrupted" {
                json!({"method": "turn/completed", "params": {"threadId": "thread-1",
                    "turn": {"id": "turn-1", "status": status}}})
            } else {
                json!({"method": "item/completed", "params": {"threadId": "thread-1",
                    "turnId": "turn-1", "item": {"id": "file-1", "type": "fileChange",
                        "changes": change, "status": status}}})
            };
            let (events, _) = feed(&mut *connection, &[end]);
            let said = notices(&events);
            assert_eq!(said.len(), usize::from(warns), "{label}: {events:?}");
            for message in said {
                let words = ["looked again", "work/sub/n", "goes through a link"];
                let all = words.iter().all(|word| message.contains(word));
                assert!(all, "{label}: {message}");
            }
        }
    }
}

/// Codex asks for no picture, so the person has to see which one it was, and where.
#[test]
fn rig_auth_003_a_picture_from_elsewhere_is_named() {
    let place = Place::new();
    let opens = |approvals, path: &Path| {
        let (policy, sandbox) = agreed(approvals);
        let open = OpenSession {
            cwd: place.at("work"),
            resume: None,
            approvals,
            trusted_workspace: false,
        };
        let mut connection = codex().connect(RunId(1), &open);
        connection.start(&mut Vec::new());
        let mut reply = opened(policy, sandbox);
        reply["result"]["cwd"] = json!(place.at("work"));
        let agent = json!({"id": 1, "result": {"userAgent": "zrig/0.179.0"}});
        feed(&mut *connection, &[agent, reply]);
        let turn = json!({"method": "turn/started",
            "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}});
        let item = json!({"method": "item/started", "params": {"threadId": "thread-1",
            "turnId": "turn-1", "item": {"type": "imageView", "id": "item-1", "path": path}}});
        let (events, _) = feed(&mut *connection, &[turn, item]);
        let shown = events.iter().any(|body| {
            matches!(body, Body::ItemStarted { kind: ItemKind::OtherTool { name, input }, .. }
                if name == "imageView" && Path::new(input) == path)
        });
        assert!(shown, "{events:?}");
        let mut notices = events.into_iter().filter_map(|body| match body {
            Body::Notice { message, .. } => Some(message),
            _ => None,
        });
        let notice = notices.next();
        assert_eq!(notices.next(), None);
        notice
    };
    let outside = "This picture is outside the project, and Codex opens it without asking: ";
    let unknown = "zrig can't tell whether this picture is in the project, and Codex opens it \
                   without asking: ";
    let mut cases = vec![
        ("work/a", None),
        ("work/sub/../a", None),
        ("outside/o", Some(outside)),
        ("work/../outside/o", Some(outside)),
        ("work/gone", Some(unknown)),
    ];
    #[cfg(unix)]
    {
        place.link("outside", "away");
        cases.push(("work/away/o", Some(outside)));
    }
    for (path, expected) in cases.drain(..) {
        let path = place.at(path);
        let expected = expected.map(|words| format!("{words}{}", path.display()));
        for approvals in [ApprovalPosture::AskFirst, ApprovalPosture::AskToEdit] {
            assert_eq!(opens(approvals, &path), expected, "{approvals:?}");
        }
    }
}
