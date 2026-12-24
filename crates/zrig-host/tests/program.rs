//! RIG-AUTH-003: whether the file of a running program is still the same.

use std::fs::{self, File, FileTimes};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use zrig_host::program::{Exactly, Program};

fn written(directory: &Path, name: &str, text: &str) -> PathBuf {
    let path = directory.join(name);
    fs::write(&path, text).unwrap();
    path
}

fn set_times(path: &Path, times: FileTimes) {
    let file = File::options().write(true).open(path).unwrap();
    file.set_times(times).unwrap();
}

/// Puts a new file in the place of `old`, as an update does. An hour lies between them.
fn replace(old: &Path, text: &str) {
    let new = written(old.parent().unwrap(), "new", text);
    let before = old.metadata().unwrap().modified().unwrap();
    let later = before + Duration::from_secs(3600);
    set_times(&new, FileTimes::new().set_modified(later));
    fs::rename(new, old).unwrap();
}

#[test]
fn reading_and_starting_a_program_does_not_change_it() {
    let root = tempfile::tempdir().unwrap();
    let path = written(root.path(), "program", "one");
    let program = Program::note(&path);
    assert!(!program.has_changed());
    let later = SystemTime::now() + Duration::from_secs(3600);
    set_times(&path, FileTimes::new().set_accessed(later));
    assert_eq!(fs::read(&path).unwrap(), b"one");
    // Another name for it, and other files next to it.
    fs::hard_link(&path, root.path().join("other name")).unwrap();
    written(root.path(), "other", "two");
    assert!(!program.has_changed());
}

/// A yes from before the program was there is for no program, also not for the first one
/// that turns up.
#[test]
fn a_yes_names_only_a_program_that_was_there() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("program");
    let without = [Exactly::of(None), Exactly::of(Some(&path))];
    let missing = Program::note(&path);
    written(root.path(), "program", "one");
    let there = Program::note(&path);
    assert!(there.is(&Exactly::of(Some(&path))));
    for yes in &without {
        assert!(!there.is(yes) && !missing.is(yes), "{yes:?}");
    }
}

#[test]
fn every_way_to_replace_a_program_is_noticed() {
    type Way = fn(&Path);
    let ways: [(&str, Way); 6] = [
        ("a new version", |path| replace(path, "two, and longer")),
        // Like the script that npm installs, which may say the same in both versions.
        ("a new file with the same text", |path| replace(path, "one")),
        // The same file as before, so only one thing gives each of these away.
        ("written over, and only the time differs", |path| {
            let before = path.metadata().unwrap().modified().unwrap();
            fs::write(path, "two").unwrap();
            let later = before + Duration::from_secs(3600);
            set_times(path, FileTimes::new().set_modified(later));
        }),
        ("written over, and only the size differs", |path| {
            let before = path.metadata().unwrap().modified().unwrap();
            fs::write(path, "two, and longer").unwrap();
            set_times(path, FileTimes::new().set_modified(before));
        }),
        ("removed", |path| fs::remove_file(path).unwrap()),
        ("moved away", |path| {
            fs::rename(path, path.with_extension("old")).unwrap();
        }),
    ];
    for (name, way) in ways {
        let root = tempfile::tempdir().unwrap();
        let path = written(root.path(), "program", "one");
        let program = Program::note(&path);
        way(&path);
        assert!(program.has_changed(), "{name}");
        // It is the file that is there now that counts for the next start.
        if path.exists() {
            assert!(!Program::note(&path).has_changed(), "{name}");
        }
    }
}

/// npm puts a new folder in the place of the old one. The script that is started can say
/// the same in both, while the program that it starts is another one.
#[test]
fn a_package_that_is_replaced_is_noticed_though_its_script_says_the_same() {
    let root = tempfile::tempdir().unwrap();
    let package = root.path().join("package");
    let install = |folder: &Path, program: &str| {
        fs::create_dir(folder).unwrap();
        written(folder, "script", "start the program");
        written(folder, "program", program);
    };
    install(&package, "one");
    let script = package.join("script");
    #[cfg(unix)]
    let script = {
        let link = root.path().join("name");
        std::os::unix::fs::symlink(script, &link).unwrap();
        link
    };
    let text = fs::read(&script).unwrap();
    let program = Program::note(&script);

    let new = root.path().join("new");
    // An update comes later. On Windows only the times tell the two files apart.
    std::thread::sleep(Duration::from_millis(50));
    install(&new, "two");
    fs::rename(&package, root.path().join("old")).unwrap();
    fs::rename(&new, &package).unwrap();
    fs::remove_dir_all(root.path().join("old")).unwrap();
    assert_eq!(fs::read(&script).unwrap(), text);
    assert!(program.has_changed());
}

/// Copying tools can keep the time of the old file.
#[cfg(unix)]
#[test]
fn a_new_file_with_the_same_size_and_time_is_noticed() {
    let root = tempfile::tempdir().unwrap();
    let path = written(root.path(), "program", "one");
    let program = Program::note(&path);
    let modified = path.metadata().unwrap().modified().unwrap();
    let new = written(root.path(), "new", "two");
    set_times(&new, FileTimes::new().set_modified(modified));
    fs::rename(new, &path).unwrap();
    assert!(program.has_changed());
}

/// Some installers keep each version in a folder of its own. The old one goes on as it
/// was until its own file is touched.
#[cfg(unix)]
#[test]
fn behind_a_link_the_file_that_was_started_counts() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let one = written(root.path(), "1.0", "one");
    let two = written(root.path(), "2.0", "two");
    let link = root.path().join("program");
    symlink(&one, &link).unwrap();
    let program = Program::note(&link);
    fs::remove_file(&link).unwrap();
    symlink(&two, &link).unwrap();
    assert!(!program.has_changed());
    replace(&two, "three");
    assert!(!program.has_changed());
    replace(&one, "four");
    assert!(program.has_changed());
}

#[test]
fn a_program_that_cannot_be_read_counts_as_changed() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("program");
    let program = Program::note(&path);
    assert!(program.has_changed());
    // Nobody knows whether this is what was started.
    written(root.path(), "program", "one");
    assert!(program.has_changed());
}
