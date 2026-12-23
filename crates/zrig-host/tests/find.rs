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

fn folders<P: AsRef<Path>>(path: &[P]) -> Folders {
    let path = path.iter().map(|it| it.as_ref().as_os_str());
    Folders::new(&std::env::join_paths(path).unwrap())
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

/// The provider looks for programs too, so it must not get what was left out.
#[test]
fn the_path_that_is_passed_on_has_only_what_was_searched() {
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
        assert_eq!(Folders::new(nothing.as_ref()).path(), None::<OsString>);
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
    let missing = Folders::new("bin".as_ref()).find(NAME.as_ref());
    let expected = format!(
        "{NAME} was not found. PATH has no absolute folder. Left out, because not absolute: \"bin\"."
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
    assert_eq!(Folders::new(r"C:bin;\bin".as_ref()).path(), None);
}
