//! RIG-REN-001 and RIG-AUTH-003: a path is shown from the session's folder on only where
//! that leaves no doubt which file it is.

#![cfg(unix)]

mod common;

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Instant;

use common::*;
use zrig_terminal::zrig_core::proto::*;
use zrig_terminal::{App, Here, Key, Plain};

/// A folder of its own with `src/`, a link in it that leads out, and one to a file.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("zrig-paths-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("in/src")).unwrap();
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(dir.join("in/src/main.rs"), "").unwrap();
        symlink(dir.join("out"), dir.join("in/away")).unwrap();
        symlink(dir.join("out/x"), dir.join("in/src/alias.rs")).unwrap();
        symlink(dir.join("in"), dir.join("by-link")).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    fn inside(&self) -> PathBuf {
        self.0.join("in")
    }

    fn path(&self, rest: &str) -> String {
        format!("{}/{rest}", self.inside().display())
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn change(path: &str, moved_to: Option<&str>) -> Operation {
    Operation::FileChange {
        changes: vec![FileChange {
            path: path.into(),
            moved_to: moved_to.map(Into::into),
            change: "update".into(),
            diff: "-a\n+b".into(),
        }],
    }
}

fn opened(folder: Option<&Path>, operation: Operation) -> App {
    let mut state = waiting();
    state.requests[0].ask = approval_of(operation);
    let here = Here {
        folder: folder.map(Path::to_path_buf),
        ..started()
    };
    let mut app = App::new(client(), (200, 40)).here(here);
    for frame in join(state) {
        app.receive(frame);
    }
    app
}

/// What the card says of `operation` in a view of `folder`.
fn card(folder: Option<&Path>, operation: Operation) -> String {
    screen_text(&opened(folder, operation).frame())
}

#[test]
fn rig_ren_001_a_file_inside_the_folder_is_named_from_there() {
    let folder = Folder::new("inside");
    let inside = folder.inside();
    // One that is there, one that is not yet, and where one is moved to.
    for rest in ["src/main.rs", "src/new.rs", "new/deep/er.rs"] {
        let said = card(Some(&inside), change(&folder.path(rest), None));
        assert!(said.contains(&format!("│ ./{rest}")), "{said}");
        assert!(!said.contains(&folder.path(rest)), "{said}");
    }
    let moved = change(
        &folder.path("src/main.rs"),
        Some(&folder.path("src/lib.rs")),
    );
    let said = card(Some(&inside), moved);
    assert!(said.contains("│ ./src/lib.rs"), "{said}");
    // The details of the card that waits are whole.
    let mut app = opened(Some(&inside), change(&folder.path("src/main.rs"), None));
    app.key(Key::Details, Instant::now());
    let said = screen_text(&app.frame());
    assert!(said.contains(&folder.path("src/main.rs")), "{said}");
    assert!(!said.contains("│ ./"), "{said}");
}

#[test]
fn rig_auth_003_a_path_that_could_lead_elsewhere_is_shown_whole() {
    let folder = Folder::new("whole");
    let inside = folder.inside();
    let whole = [
        // Links, to a directory and to a file, and what would be behind one.
        folder.path("away/new.rs"),
        folder.path("away"),
        folder.path("src/alias.rs"),
        // Back out, or written in a way that is not one file's name.
        folder.path("src/../../out/x"),
        folder.path("./src/main.rs"),
        folder.path("src//main.rs"),
        // A file taken for a directory.
        folder.path("src/main.rs/x"),
        // Outside, also where the name only starts the same.
        folder.path("../out/x"),
        format!("{}-other/x", inside.display()),
        "/etc/hosts".to_string(),
        // The folder by another way.
        format!("{}/by-link/src/main.rs", folder.0.display()),
    ];
    for path in whole {
        let said = card(Some(&inside), change(&path, None));
        assert!(said.contains(&format!("│ {path}")), "{path}: {said}");
        assert!(!said.contains("│ ./"), "{path}: {said}");
    }
    // A view that does not know the folder, or knows it by a link.
    let file = folder.path("src/main.rs");
    let said = card(None, change(&file, None));
    assert!(said.contains(&format!("│ {file}")), "{said}");
    let by_link = folder.0.join("by-link");
    let file = format!("{}/src/main.rs", by_link.display());
    let said = card(Some(&by_link), change(&file, None));
    assert!(said.contains(&format!("│ {file}")), "{said}");
}

#[test]
fn rig_ren_001_a_command_in_the_folder_says_so() {
    let folder = Folder::new("command");
    let inside = folder.inside();
    let run = |directory: String| Operation::Command {
        command: "make".into(),
        directory: Some(directory),
    };
    let said = card(Some(&inside), run(inside.display().to_string()));
    assert!(said.contains("in the session's folder."), "{said}");
    assert!(!said.contains("in directory:"), "{said}");
    let said = card(Some(&inside), run(folder.path("src")));
    assert!(said.contains("in directory:"), "{said}");
    assert!(said.contains("│ ./src"), "{said}");
    let said = card(Some(&inside), run(folder.path("away")));
    assert!(said.contains(&folder.path("away")), "{said}");
}

#[test]
fn rig_ren_001_a_finished_tool_is_short_too_and_details_are_whole() {
    let folder = Folder::new("tool");
    let inside = folder.inside();
    let file = folder.path("src/main.rs");
    let mut state = ready();
    let mut tool = item("t1", 6, ItemKind::Tool, "");
    tool.operation = Some(change(&file, None));
    tool.outcome = Some(ItemOutcome::Completed);
    state.items = vec![tool];
    let here = Here {
        folder: Some(inside),
        ..started()
    };
    let mut app = App::new(client(), (200, 40)).here(here.clone());
    for frame in join(state.clone()) {
        app.receive(frame);
    }
    let said = screen_text(&app.frame());
    assert!(said.contains("│ ./src/main.rs"), "{said}");
    app.key(Key::Details, Instant::now());
    let said = screen_text(&app.frame());
    assert!(said.contains(&file) && !said.contains("│ ./"), "{said}");

    let mut printer = Plain::new(client(), 200).here(here);
    let mut rows = Vec::new();
    for frame in join(state) {
        rows.extend(print(&mut printer, frame, Instant::now()).0);
    }
    let said = rows.join("\n");
    assert!(said.contains("│ ./src/main.rs"), "{said}");
    assert!(!said.contains(&file), "{said}");
}
