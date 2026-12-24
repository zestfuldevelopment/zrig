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
fn a_relative_place_is_refused_and_an_absolute_one_has_to_be_a_program() {
    let root = tempfile::tempdir().unwrap();
    let whole = tool(root.path());
    let folders = folders(&[root.path()]);
    let dotted = format!("./{NAME}");
    let ended = format!("{NAME}/");
    for place in ["", ".", "..", "bin/zrig-test-tool", &dotted, &ended] {
        let refused = NotFound::Relative(place.into());
        assert_eq!(folders.find(place.as_ref()), Err(refused), "{place:?}");
    }
    assert_eq!(folders.find(whole.as_os_str()), Ok(whole));
    let gone = root.path().join("somewhere else");
    let refused = NotFound::Gone(gone.clone());
    assert_eq!(folders.find(gone.as_os_str()), Err(refused));
    let folder = root.path().to_owned();
    let refused = NotFound::NoProgram(folder.clone());
    assert_eq!(folders.find(folder.as_os_str()), Err(refused));
    #[cfg(unix)]
    {
        std::fs::write(&gone, "").unwrap();
        let refused = NotFound::NoProgram(gone.clone());
        assert_eq!(folders.find(gone.as_os_str()), Err(refused));
    }
}

/// The script is outside the project, and what runs it would come from there. The first
/// folder has the script, the second one is in the project.
struct Script {
    root: tempfile::TempDir,
    script: PathBuf,
    planted: PathBuf,
    real: PathBuf,
}

const INNER: &str = "zrig-test-inner";

impl Script {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let ending = if cfg!(windows) { ".exe" } else { "" };
        let inner = |folder: &str| {
            let tool = tool(&root.path().join(folder));
            let inner = tool.with_file_name(format!("{INNER}{ending}"));
            std::fs::rename(&tool, &inner).unwrap();
            inner
        };
        let (planted, real) = (inner("project/bin"), inner("real"));
        let mut script = tool(&root.path().join("scripts"));
        if cfg!(windows) {
            std::fs::remove_file(&script).unwrap();
            script.set_extension("cmd");
        }
        Self {
            root,
            script,
            planted,
            real,
        }
    }

    /// Looks for the script by its name and by its path, with these folders after its own.
    fn find(&self, content: &str, after: &[&Path]) -> Result<PathBuf, NotFound> {
        std::fs::write(&self.script, content).unwrap();
        let mut path = vec![self.script.parent().unwrap()];
        path.extend(after);
        let project = self.root.path().join("project");
        let folders = Folders::new(&joined(&path), &project, Some(self.root.path()));
        let found = folders.find(NAME.as_ref());
        assert_eq!(folders.find(self.script.as_os_str()), found, "{content}");
        found
    }

    /// `content` runs the first `zrig-test-inner` in `PATH`.
    fn takes_the_first(&self, content: &str) {
        let [planted, real] = [&self.planted, &self.real].map(|it| it.parent().unwrap());
        for path in [&[planted, real][..], &[Path::new("bin"), planted]] {
            let why = self.find(content, path).unwrap_err();
            let NotFound::Interpreter {
                script,
                interpreter,
                project,
            } = &why
            else {
                panic!("{content}: {why}");
            };
            assert_eq!((script, interpreter), (&self.script, &self.planted));
            assert!(project.is_some());
            let words = why.to_string();
            let named = format!("{INNER}{}", if cfg!(windows) { ".exe" } else { "" });
            assert!(words.contains(&named), "{words}");
            assert!(words.contains("is in the project"), "{words}");
        }
        for path in [&[real, planted][..], &[real], &[]] {
            assert_eq!(self.find(content, path), Ok(self.script.clone()));
        }
    }
}

#[cfg(unix)]
#[test]
fn a_script_that_the_project_would_run_is_refused() {
    let it = Script::new();
    for line in [
        "#!/usr/bin/env zrig-test-inner",
        "#! /usr/bin/env\tzrig-test-inner\r\nmore",
        "#!/usr/bin/env -S zrig-test-inner --x",
        "#!/usr/bin/env -S A=1 zrig-test-inner",
        "#!/usr/bin/env -Szrig-test-inner --x",
        "#!/usr/bin/env --split-string=zrig-test-inner",
        "#!/usr/bin/env -S 'zrig-test-inner'",
        "#!/usr/bin/env -u A zrig-test-inner",
    ] {
        it.takes_the_first(line);
    }
    // By its path.
    let whole = |path: &Path| it.find(&format!("#!{} --x", path.display()), &[]);
    assert!(matches!(
        whole(&it.planted),
        Err(NotFound::Interpreter { .. })
    ));
    assert_eq!(whole(&it.real), Ok(it.script.clone()));
    // A link out of the project is the project's choice, and one into it leads there.
    let place = |name: &str| it.root.path().join(name);
    std::os::unix::fs::symlink(&it.real, place("project/out")).unwrap();
    std::os::unix::fs::symlink(&it.planted, place("in")).unwrap();
    let real = it.real.parent().unwrap();
    std::os::unix::fs::symlink(real, place("project/tools")).unwrap();
    let in_a_folder = format!("project/tools/{INNER}");
    for link in ["project/out", "in", &in_a_folder] {
        assert!(whole(&place(link)).is_err(), "{link}");
    }
    let by_name = it.find("#!/usr/bin/env zrig-test-inner", &[&place("project/tools")]);
    assert!(matches!(by_name, Err(NotFound::Interpreter { .. })));
}

/// It would start what the project has at that path.
#[cfg(unix)]
#[test]
fn a_script_with_a_relative_interpreter_is_refused() {
    let it = Script::new();
    for line in [
        "#!bin/node",
        "#! ./node --x\nmore",
        "#!node",
        "#!/usr/bin/env bin/node",
        "#!/usr/bin/env -S A=1 ./node",
    ] {
        let why = it.find(line, &[]).unwrap_err();
        assert!(why.to_string().contains("node\""), "{why}");
        assert!(why.to_string().contains("depends on the working"), "{why}");
    }
}

/// Only what decides the start counts.
#[cfg(unix)]
#[test]
fn the_rest_of_a_script_refuses_nothing() {
    let it = Script::new();
    let planted = it.planted.parent().unwrap();
    for content in [
        "#!/bin/sh\n#!/usr/bin/env zrig-test-inner",
        "#!/bin/sh zrig-test-inner",
        "#!/usr/bin/env zrig-test-other\n# zrig-test-inner",
        "#!/usr/bin/env",
        "#!",
        "# !zrig-test-inner",
        "",
    ] {
        let found = it.find(content, &[planted]);
        assert_eq!(found, Ok(it.script.clone()), "{content}");
    }
}

/// As npm writes it for `codex`.
#[cfg(windows)]
#[test]
fn a_command_script_of_npm_that_the_project_would_run_is_refused() {
    let it = Script::new();
    let npm = [
        "@ECHO off",
        "GOTO start",
        ":find_dp0",
        "SET dp0=%~dp0",
        "EXIT /b",
        ":start",
        "SETLOCAL",
        "CALL :find_dp0",
        "",
        "IF EXIST \"%dp0%\\zrig-test-inner.exe\" (",
        "  SET \"_prog=%dp0%\\zrig-test-inner.exe\"",
        ") ELSE (",
        "  SET \"_prog=zrig-test-inner\"",
        "  SET PATHEXT=%PATHEXT:;.JS;=;%",
        ")",
        "",
        "endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\a.js\" %*",
        "",
    ]
    .join("\r\n");
    it.takes_the_first(&npm);
    let planted = it.planted.parent().unwrap();
    // A word in a comment decides nothing.
    let other = "@rem SET \"_prog=zrig-test-inner\"\r\n@rem zrig-test-inner\r\n";
    assert_eq!(it.find(other, &[planted]), Ok(it.script.clone()));
    // The one beside the script comes before any in PATH.
    std::fs::copy(&it.real, it.script.with_file_name("zrig-test-inner.exe")).unwrap();
    assert_eq!(it.find(&npm, &[planted]), Ok(it.script.clone()));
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
    // The provider still gets it: it can have the project's tools.
    let both = Folders::new(&path, &deep, Some(root.path()));
    assert_eq!(both.path(), Some(path.clone()));
    // A program that somebody has chosen can be there.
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
    std::os::unix::fs::symlink(place("other"), place("project/tools")).unwrap();
    let search = |first: &str| {
        let path = joined(&[place(first), place("real")]);
        let folders = Folders::new(&path, &place("project"), Some(root.path()));
        folders.find(NAME.as_ref())
    };
    for link in ["project/bin", "project/tools", "project/tools/../other"] {
        assert_eq!(search(link), Ok(real.clone()), "{link}");
    }
    // This one only goes past the project, which has no say in it.
    let past = "project/../other";
    assert_eq!(search(past), Ok(place(past).join(NAME)));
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
