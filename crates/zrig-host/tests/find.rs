//! The search for a program, without starting any. `launch.rs` has it in a host.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use zrig_host::find::{Folders, NotFound};

const NAME: &str = "zrig-test-tool";

/// Creates an empty file that counts as a program.
fn tool(folder: &Path) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let path = folder.join(if cfg!(windows) {
        "zrig-test-tool.exe"
    } else {
        NAME
    });
    std::fs::write(&path, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, PermissionsExt::from_mode(0o755)).unwrap();
    }
    path
}

fn joined<P: AsRef<Path>>(path: &[P]) -> OsString {
    let path = path.iter().map(|it| it.as_ref().as_os_str());
    std::env::join_paths(path).unwrap()
}

/// What Git needs to see a repository.
fn repository_in(folder: &Path) {
    std::fs::create_dir(folder.join(".git")).unwrap();
    std::fs::write(folder.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
}

/// For a project that has none of the folders. Every test has a home folder around its
/// project, so that nothing above it on this computer counts.
fn folders<P: AsRef<Path>>(path: &[P]) -> Folders {
    let project = tempfile::tempdir().unwrap();
    Folders::new(&joined(path), project.path(), project.path().parent())
}

#[test]
fn the_first_folder_that_has_it_wins() {
    let root = tempfile::tempdir().unwrap();
    let [none, one, two] = ["none", "one", "two"].map(|name| root.path().join(name));
    let (first, second) = (tool(&one), tool(&two));
    let find = |path: &[&PathBuf]| folders(path).find(NAME.as_ref());
    assert_eq!(find(&[&none, &one, &two]), Ok(first));
    assert_eq!(find(&[&two, &one]), Ok(second));
}

/// Something else with that name is passed over, as the system does it.
#[test]
fn only_a_file_that_can_be_started_counts() {
    let root = tempfile::tempdir().unwrap();
    let [folder, text, real] = ["folder", "text", "real"].map(|name| root.path().join(name));
    let real_tool = tool(&real);
    std::fs::create_dir_all(folder.join(real_tool.file_name().unwrap())).unwrap();
    std::fs::create_dir(&text).unwrap();
    std::fs::write(text.join(NAME), "").unwrap();
    let found = folders(&[&folder, &text, &real]).find(NAME.as_ref());
    assert_eq!(found, Ok(real_tool));
}

#[test]
fn a_relative_place_is_refused_and_an_absolute_one_is_taken_as_it_is() {
    let root = tempfile::tempdir().unwrap();
    tool(root.path());
    let folders = folders(&[root.path()]);
    let dotted = format!("./{NAME}");
    let ended = format!("{NAME}/");
    for place in ["", ".", "..", "bin/zrig-test-tool", &dotted, &ended] {
        let refused = NotFound::Relative(place.into());
        assert_eq!(folders.find(place.as_ref()), Err(refused), "{place:?}");
    }
    let whole = root.path().join("somewhere else");
    assert_eq!(folders.find(whole.as_os_str()), Ok(whole.clone()));
}

/// The provider looks for programs too.
#[test]
fn the_path_that_is_passed_on_has_only_absolute_folders() {
    let root = tempfile::tempdir().unwrap();
    let [one, two] = ["one", "two"].map(|name| root.path().join(name));
    let all = folders(&[
        Path::new(""),
        &one,
        Path::new("."),
        Path::new("bin"),
        &two,
        Path::new(""),
    ]);
    let left = std::env::join_paths([&one, &two]).unwrap();
    assert_eq!(all.path(), Some(left));
    // An empty one would mean the working directory.
    for nothing in ["", ".", "bin"] {
        assert_eq!(folders(&[nothing]).path(), None::<OsString>);
    }
}

#[test]
fn the_reason_names_every_folder() {
    let root = tempfile::tempdir().unwrap();
    let one = root.path().join("one");
    let missing = folders(&[Path::new(""), &one, Path::new("bin")]).find(NAME.as_ref());
    let expected = format!(
        "{NAME} was not found. Searched: \"{}\". Left out, because not absolute: \"\", \"bin\".",
        one.display()
    );
    assert_eq!(missing.unwrap_err().to_string(), expected);
    let missing = folders(&["bin"]).find(NAME.as_ref());
    let expected = format!(
        "{NAME} was not found. PATH has no folder to search. Left out, because not absolute: \"bin\"."
    );
    assert_eq!(missing.unwrap_err().to_string(), expected);
}

/// `codex` can be `codex.cmd`. An ending that only the shell can open does not count.
#[cfg(windows)]
#[test]
fn a_program_is_found_with_its_ending() {
    let root = tempfile::tempdir().unwrap();
    let place = |name: &str| root.path().join(name);
    let find = |name: &str| folders(&[root.path()]).find(name.as_ref());
    std::fs::write(place("zrig-test-tool.js"), "").unwrap();
    assert!(find(NAME).is_err());
    std::fs::write(place("zrig-test-tool.cmd"), "").unwrap();
    assert_eq!(find(NAME), Ok(place("zrig-test-tool.cmd")));
    std::fs::write(place("zrig-test-tool.exe"), "").unwrap();
    assert_eq!(find(NAME), Ok(place("zrig-test-tool.exe")));
    assert_eq!(find("zrig-test-tool.CMD"), Ok(place("zrig-test-tool.CMD")));
}

/// `C:bin` and `\bin` depend on the current folder or drive.
#[cfg(windows)]
#[test]
fn a_folder_without_its_drive_or_root_is_left_out() {
    assert_eq!(folders(&["C:bin", r"\bin"]).path(), None);
}

/// The project is the whole repository, also from a folder in it or from a submodule.
/// In a worktree or a submodule, `.git` is a file.
#[test]
fn a_folder_in_the_project_is_left_out() {
    let root = tempfile::tempdir().unwrap();
    let [repository, outside] = ["repository", "outside"].map(|name| root.path().join(name));
    let [bin, module] = ["bin", "module"].map(|name| repository.join(name));
    let deep = module.join("src/deep");
    std::fs::create_dir_all(&deep).unwrap();
    tool(&bin);
    let real = tool(&outside);
    let path = joined(&[&bin, &outside]);
    let find =
        |directory: &Path| Folders::new(&path, directory, Some(root.path())).find(NAME.as_ref());

    // Without a repository, only the directory itself is the project.
    assert_eq!(find(&repository), Ok(real.clone()));
    assert_eq!(find(&deep), find(&module));
    assert_ne!(find(&deep), Ok(real.clone()));

    std::fs::write(module.join(".git"), "gitdir: elsewhere").unwrap();
    repository_in(&repository);
    for directory in [&repository, &module, &deep] {
        assert_eq!(find(directory), Ok(real.clone()), "{directory:?}");
    }
    // A worktree has only the file.
    std::fs::remove_dir_all(repository.join(".git")).unwrap();
    std::fs::write(repository.join(".git"), "gitdir: elsewhere").unwrap();
    assert_eq!(find(&deep), Ok(real));

    let inside = Folders::new(&joined(&[&bin]), &deep, Some(root.path()));
    let reason = inside.find(NAME.as_ref()).unwrap_err().to_string();
    let project = repository.canonicalize().unwrap();
    let expected = format!(
        "{NAME} was not found. PATH has no folder to search. Left out, because it leads into the \
         project \"{}\": \"{}\".",
        project.display(),
        bin.display()
    );
    assert_eq!(reason, expected);
    // The provider's tools can be there, and so can a program that somebody has chosen.
    assert_eq!(inside.path(), Some(joined(&[&bin])));
    let chosen = tool(&bin);
    assert_eq!(inside.find(chosen.as_os_str()), Ok(chosen));
}

/// Something empty with that name does not make everything around it the project.
#[test]
fn an_empty_git_folder_or_file_is_not_a_repository() {
    let root = tempfile::tempdir().unwrap();
    let around = root.path().join("around");
    let real = tool(&around.join("bin"));
    let project = around.join("project");
    std::fs::create_dir(&project).unwrap();
    let path = joined(&[real.parent().unwrap()]);
    let find = || Folders::new(&path, &project, Some(root.path())).find(NAME.as_ref());
    let git = around.join(".git");
    std::fs::create_dir(&git).unwrap();
    assert_eq!(find(), Ok(real.clone()));
    std::fs::remove_dir(&git).unwrap();
    std::fs::write(&git, "").unwrap();
    assert_eq!(find(), Ok(real));
    std::fs::remove_file(&git).unwrap();
    repository_in(&around);
    assert!(find().is_err());
}

/// The user's own programs are often in a folder in the home folder.
#[test]
fn a_home_folder_is_not_a_project() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("home");
    let own = tool(&home.join(".local/bin"));
    let project = home.join("work/project");
    let planted = tool(&project.join("bin"));
    let path = joined(&[planted.parent().unwrap(), own.parent().unwrap()]);
    let find = |directory: &Path| Folders::new(&path, directory, Some(&home)).find(NAME.as_ref());
    for git in [false, true] {
        if git {
            repository_in(&home);
        }
        // In the home folder or above it, everything is the user's own.
        for directory in [&home, root.path()] {
            assert_eq!(find(directory), Ok(planted.clone()), "{directory:?}");
        }
        // The rest of the home folder is not part of a project in it.
        assert_eq!(find(&project), Ok(own.clone()), "{git}");
    }
    // A repository in a home folder that is one too is still the project.
    repository_in(&project);
    let deep = project.join("packages/one");
    std::fs::create_dir_all(&deep).unwrap();
    assert_eq!(find(&deep), Ok(own));
}

/// Neither a link to a folder nor one to the program hides where it leads.
#[cfg(unix)]
#[test]
fn a_link_into_the_project_is_followed() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let place = |name: &str| root.path().join(name);
    let planted = tool(&place("project/bin"));
    let real = tool(&place("real"));
    symlink(place("project/bin"), place("folder")).unwrap();
    std::fs::create_dir(place("links")).unwrap();
    symlink(&planted, place("links").join(NAME)).unwrap();
    // The project is reached through a link as well.
    symlink(place("project"), place("open")).unwrap();
    let path = joined(&[place("folder"), place("links"), place("real")]);
    for project in ["project", "open"] {
        let folders = Folders::new(&path, &place(project), Some(root.path()));
        assert_eq!(folders.find(NAME.as_ref()), Ok(real.clone()), "{project}");
    }
    let path = joined(&[place("links")]);
    let missing = Folders::new(&path, &place("project"), Some(root.path())).find(NAME.as_ref());
    let reason = missing.unwrap_err().to_string();
    assert!(reason.contains("leads into the project"), "{reason}");
}

/// The project would choose what runs, although the program itself is outside.
#[cfg(unix)]
#[test]
fn a_link_out_of_the_project_is_not_taken() {
    let root = tempfile::tempdir().unwrap();
    let place = |name: &str| root.path().join(name);
    let real = tool(&place("real"));
    let other = tool(&place("other"));
    std::fs::create_dir_all(place("project/bin")).unwrap();
    std::os::unix::fs::symlink(&other, place("project/bin").join(NAME)).unwrap();
    let path = joined(&[place("project/bin"), place("real")]);
    let folders = Folders::new(&path, &place("project"), Some(root.path()));
    assert_eq!(folders.find(NAME.as_ref()), Ok(real));
}

/// The same folder in other letters, where the file system takes them as the same.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_folder_in_the_project_is_left_out_in_any_case() {
    let root = tempfile::tempdir().unwrap();
    tool(&root.path().join("project/bin"));
    let path = root.path().join("PROJECT/BIN");
    assert!(path.is_dir(), "this file system tells the two apart");
    let project = root.path().join("Project");
    let folders = Folders::new(path.as_os_str(), &project, Some(root.path()));
    assert!(folders.find(NAME.as_ref()).is_err());
}
