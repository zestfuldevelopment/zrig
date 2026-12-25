//! Puts programs in place for tests that start them at once.
//!
//! Linux starts no file that is open for writing. A program that another test starts while
//! this process writes one gets the handle too, and has it until it runs. So on Unix a
//! process of its own writes the file, and the test process never has it open.

use std::path::Path;

/// A copy of the program at `from`, as the file `to`.
#[allow(dead_code)]
pub fn copy(from: impl AsRef<Path>, to: impl AsRef<Path>) {
    #[cfg(unix)]
    {
        let copied = std::process::Command::new("cp")
            .arg(from.as_ref())
            .arg(to.as_ref())
            .status();
        assert!(copied.unwrap().success());
    }
    #[cfg(not(unix))]
    std::fs::copy(from, to).unwrap();
}

/// A script with the access rights `mode`, as the file `to`.
#[cfg(unix)]
#[allow(dead_code)]
pub fn script(to: impl AsRef<Path>, text: &str, mode: u32) {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    let mut shell = Command::new("sh")
        .args(["-c", "cat > \"$1\"", "sh"])
        .arg(to.as_ref())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut words = shell.stdin.take().unwrap();
    words.write_all(text.as_bytes()).unwrap();
    drop(words);
    assert!(shell.wait().unwrap().success());
    std::fs::set_permissions(to, std::fs::Permissions::from_mode(mode)).unwrap();
}
