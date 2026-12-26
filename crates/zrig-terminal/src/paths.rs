//! A path is shown from the session's folder on only where that leaves no doubt which
//! file it is. Everything else is shown whole.

use std::borrow::Cow;
use std::io::ErrorKind;
use std::path::Path;

/// `path` as a view shows it: `./…` if it is inside `folder` as it is written and no part
/// of it below the folder is a link.
pub(crate) fn shown<'a>(folder: Option<&Path>, path: &'a str) -> Cow<'a, str> {
    match folder.and_then(|folder| below(folder, path)) {
        Some(rest) => format!("./{rest}").into(),
        None => path.into(),
    }
}

/// Whether `directory` is the folder itself.
pub(crate) fn is_folder(folder: Option<&Path>, directory: &str) -> bool {
    folder.is_some_and(|folder| folder.to_str() == Some(directory) && is_real(folder))
}

/// A directory, and not a link to one.
fn is_real(folder: &Path) -> bool {
    folder.symlink_metadata().is_ok_and(|found| found.is_dir())
}

/// What `path` holds below `folder`. `None` where the two do not match as they are
/// written, where the rest could lead elsewhere (`..`, a link) and where that cannot be
/// found out.
fn below<'a>(folder: &Path, path: &'a str) -> Option<&'a str> {
    let rest = path.strip_prefix(folder.to_str()?)?.strip_prefix('/')?;
    if !is_real(folder) {
        return None;
    }
    let mut at = folder.to_path_buf();
    // Nothing below a part that is not there can be a link.
    let mut exists = true;
    for part in rest.split('/') {
        if matches!(part, "" | "." | "..") {
            return None;
        }
        at.push(part);
        if exists {
            match at.symlink_metadata() {
                Ok(found) if found.is_symlink() => return None,
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => exists = false,
                Err(_) => return None,
            }
        }
    }
    Some(rest)
}
