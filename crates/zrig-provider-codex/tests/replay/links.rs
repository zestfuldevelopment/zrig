//! Requests to change files that exist, some of them behind links.

use super::*;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use zrig_provider::Request;

/// A workspace with a file `a`, a folder `sub` and a place outside it.
struct Place(PathBuf);

impl Place {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("links-{}-{next}", std::process::id());
        let place = Self(Path::new(env!("CARGO_TARGET_TMPDIR")).join(name));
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
    fn link(&self, target: &str, name: &str) {
        symlink(self.at(target), self.at("work").join(name)).expect("link");
    }

    /// A session in the folder `cwd` that asks to change these files.
    fn asks(&self, cwd: &str, paths: &[&str]) -> (Box<dyn Connection>, Request) {
        let open = OpenSession {
            cwd: self.at(cwd),
            resume: None,
            approvals: ApprovalPosture::AskFirst,
            trusted_workspace: false,
        };
        let mut connection = codex().connect(RunId(1), &open);
        connection.start(&mut Vec::new());
        let changes: Vec<_> = (paths.iter())
            .map(|path| json!({"path": self.at(path), "kind": {"type": "update"}, "diff": "x"}))
            .collect();
        let messages = [
            json!({"id": 1, "result": {"userAgent": format!("zrig/{TESTED_VERSION}")}}),
            opened("untrusted", "workspaceWrite"),
            json!({"method": "turn/started",
                "params": {"threadId": "thread-1", "turn": {"id": "turn-1"}}}),
            json!({"method": "item/started", "params": {"threadId": "thread-1",
                "turnId": "turn-1",
                "item": {"id": "file-1", "type": "fileChange", "changes": changes}}}),
            json!({"id": 0, "method": "item/fileChange/requestApproval",
                "params": {"threadId": "thread-1", "turnId": "turn-1", "itemId": "file-1"}}),
        ];
        let (events, _) = feed(&mut *connection, &messages);
        let Some(Body::RequestOpened(request)) = events.last() else {
            panic!("{events:?}")
        };
        (connection, request.clone())
    }

    #[track_caller]
    fn says(&self, paths: &[&str], access: &Access, reason: Option<&str>) {
        let (_, request) = self.asks("work", paths);
        assert_eq!(
            &request.approval().expect("approval").access,
            access,
            "{paths:?}"
        );
        assert_eq!(request.reason.as_deref(), reason, "{paths:?}");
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
    for path in ["work/a", "work/n", "work/sub/n", "work/new/folder/n"] {
        place.says(&[path], &within(), None);
    }
    place.says(&["work/a", "work/sub/n"], &within(), None);
}

#[test]
fn rig_auth_003_a_path_through_a_link_is_unknown_and_says_why() {
    let place = Place::new();
    place.link("outside/o", "file");
    place.link("outside", "folder");
    place.link("outside/missing", "nowhere");
    place.link("work/a", "other");
    fs::hard_link(place.at("outside/o"), place.at("work/hard")).expect("link");
    let through = |path: &str| {
        format!("The path {path} goes through a link, so another file could be changed.")
    };
    for name in [
        "file",
        "folder/o",
        "folder/n",
        "folder/new/n",
        "nowhere",
        "other",
    ] {
        let path = format!("work/{name}");
        place.says(&[&path], &Access::Unknown, Some(&through(name)));
        // One such file is enough.
        place.says(&["work/a", &path], &Access::Unknown, Some(&through(name)));
    }
    let why = "The file hard also has another name, so a file somewhere else could be changed.";
    place.says(&["work/hard"], &Access::Unknown, Some(why));
}

#[test]
fn rig_auth_003_a_path_that_cannot_be_checked_is_unknown() {
    let place = Place::new();
    // A file is no folder.
    let why = |path: &str| format!("zrig cannot check where {path} leads.");
    place.says(&["work/a/n"], &Access::Unknown, Some(&why("a/n")));
    let closed = |mode| fs::set_permissions(place.at("work/sub"), fs::Permissions::from_mode(mode));
    closed(0o000).expect("permissions");
    // Permissions do not stop root.
    if fs::read_dir(place.at("work/sub")).is_err() {
        place.says(&["work/sub/n"], &Access::Unknown, Some(&why("sub/n")));
    }
    closed(0o755).expect("permissions");
}

#[test]
fn rig_auth_003_only_the_path_below_the_workspace_counts() {
    let place = Place::new();
    symlink(place.at("work"), place.at("link")).expect("link");
    // Codex shows the path that the session was opened with.
    for path in ["link/a", "work/a"] {
        let (_, request) = place.asks("link", &[path]);
        assert_eq!(request.approval().expect("approval").access, within());
    }
}

/// The check is made again before the approval goes out.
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
        // The session's own path now leads to another folder.
        (
            |place| {
                fs::remove_file(place.at("link")).expect("link");
                symlink(place.at("outside"), place.at("link")).expect("link");
            },
            false,
        ),
    ];
    for (index, (change, sent)) in cases.into_iter().enumerate() {
        let place = Place::new();
        symlink(place.at("work"), place.at("link")).expect("link");
        let (mut connection, request) = place.asks("link", &["link/a"]);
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
        assert!(
            message.starts_with("The approval was not sent."),
            "{message}"
        );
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
