//! Whether allowing a tool call would give it more than the sandbox already
//! does.
//!
//! Claude Code does not say whether its sandbox is on, so each request is
//! judged by itself. Only one kind of call is taken to give no more access: an
//! edit by a file tool, which the sandbox never limits. A shell command is
//! never one. It is documented and was probed that the model leaves by setting a
//! field, but no document says that this is the only way a request can.
//! An edit to Claude Code's own
//! configuration always gives more: it changes what later calls may do, and an
//! approved one let an unmarked command out of a running sandbox. Its plan and
//! memory files are the exception.

use serde_json::Value;
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

/// Follows every symbolic link in a path to a file that may not exist yet.
/// `None` when that cannot be done with certainty: a relative path, a link that
/// leads nowhere, or a file system other than the one Claude Code writes to.
pub type Resolve = fn(&Path) -> Option<PathBuf>;

/// Tools that change a file, and the input field naming it.
const EDITS: &[(&str, &str)] = &[
    ("Write", "file_path"),
    ("Edit", "file_path"),
    ("MultiEdit", "file_path"),
    ("NotebookEdit", "notebook_path"),
];

/// What one request gives, judged without regard to earlier ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// It leaves the sandbox or changes what the sandbox allows.
    More,
    /// Something that could change what the sandbox allows, or not.
    Unclear,
    /// A probed shell command with no sign of either. That is not known to mean
    /// that it stays inside, but running it ends nothing that was known.
    Unmarked,
    /// A probed call to a tool that never runs in the sandbox.
    Outside,
    /// Not a call this can judge.
    Unjudged,
}

impl Reach {
    /// Whether, once the call has run, earlier judgements may no longer hold.
    pub(crate) fn may_change_the_policy(self) -> bool {
        matches!(self, Self::More | Self::Unclear)
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Judge {
    pub resolve: Resolve,
    /// Directories holding Claude Code's configuration under another name than
    /// `.claude`.
    pub config_dirs: Vec<PathBuf>,
    /// The user's own Claude directory.
    pub user_dir: Option<PathBuf>,
    /// The session's directory, given by its real path.
    pub cwd: PathBuf,
}

impl Judge {
    pub(crate) fn writes_files(&self, tool: &str) -> bool {
        EDITS.iter().any(|(name, _)| *name == tool)
    }

    /// The path a file tool was given.
    pub(crate) fn path<'a>(&self, tool: &str, input: &'a Value) -> Option<&'a str> {
        let (_, field) = EDITS.iter().find(|(name, _)| *name == tool)?;
        input[*field].as_str()
    }

    /// Whether a write to `path` only adds to Claude Code's own notes or
    /// plans, which it does without asking.
    pub(crate) fn is_note(&self, path: &Path) -> bool {
        let named = names_configuration(path, &self.config_dirs);
        self.destinations(path)
            .is_some_and(|real| self.is_note_edit(path, named, &real))
    }

    /// What to tell the user about where a file tool writes, when that is not
    /// plainly the path it was given. `None` for any other tool.
    pub(crate) fn destination(&self, tool: &str, input: &Value) -> Option<String> {
        let (_, field) = EDITS.iter().find(|(name, _)| *name == tool)?;
        let sent = Path::new(input[*field].as_str()?);
        let Some(mut real) = self.destinations(sent) else {
            return Some("Where this writes could not be determined.".into());
        };
        real.dedup();
        let elsewhere: Vec<String> = real
            .iter()
            .filter(|real| *real != sent)
            .map(|real| quoted(&real.to_string_lossy()))
            .collect();
        let writes =
            (!elsewhere.is_empty()).then(|| format!("Writes to {}", elsewhere.join(" or ")));
        // Why no edit in this session stays within.
        let folder = match (self.resolve)(&self.cwd) {
            Some(real) if real == self.cwd => None,
            Some(_) => Some(
                "The project folder was not given by its real path, as when it goes \
                 through a link.",
            ),
            None => Some("Where the project folder leads could not be determined."),
        };
        let said: Vec<String> = writes
            .into_iter()
            .chain(folder.map(str::to_owned))
            .collect();
        (!said.is_empty()).then(|| said.join("\n"))
    }

    /// Where a write to `path` may land, as a tool may apply `..` before
    /// following links, or after. `None` when that cannot be told.
    fn destinations(&self, path: &Path) -> Option<Vec<PathBuf>> {
        // A tool that trims the path would write somewhere else.
        if !matches!(path.to_str(), Some(text) if text == text.trim()) {
            return None;
        }
        if cfg!(windows) && path.components().any(rewritten_by_windows) {
            return None;
        }
        Some(vec![
            (self.resolve)(path)?,
            (self.resolve)(&collapsed(path))?,
        ])
    }

    pub(crate) fn reach(&self, tool: &str, input: &Value) -> Reach {
        match tool {
            "Bash" => return command(input),
            // Also run in the sandbox, so also able to leave it. Not probed.
            "PowerShell" | "Monitor" => {
                return match command(input) {
                    Reach::Unmarked => Reach::Unjudged,
                    reach => reach,
                };
            }
            _ => {}
        }
        let Some((_, field)) = EDITS.iter().find(|(name, _)| *name == tool) else {
            return Reach::Unjudged;
        };
        let Some(path) = input[*field].as_str() else {
            return Reach::Unclear;
        };
        match self.is_configuration(Path::new(path)) {
            Some(true) => Reach::More,
            None => Reach::Unclear,
            Some(false) if plain_edit(tool, input) && self.lands_as_shown(Path::new(path)) => {
                Reach::Outside
            }
            Some(false) => Reach::Unjudged,
        }
    }

    /// Whether a write lands at the path the user is shown, spelled as shown,
    /// in a session whose directory is still the one its path names. A link
    /// there may have been moved since the session began, unseen.
    fn lands_as_shown(&self, sent: &Path) -> bool {
        (self.resolve)(&self.cwd).as_ref() == Some(&self.cwd)
            && self
                .destinations(sent)
                .is_some_and(|real| real.iter().all(|real| real == sent))
    }

    /// Whether writing to `path` changes Claude Code's configuration. Both the
    /// path as written and where it leads are looked at.
    fn is_configuration(&self, path: &Path) -> Option<bool> {
        let named = names_configuration(path, &self.config_dirs);
        let Some(real) = self.destinations(path) else {
            return named.then_some(true);
        };
        if self.is_note_edit(path, named, &real) {
            return Some(false);
        }
        // Compared as resolved, so that both are spelled the system's way.
        let dirs = self.config_dirs.iter();
        let dirs: Vec<PathBuf> = dirs.filter_map(|dir| (self.resolve)(dir)).collect();
        Some(named || real.iter().any(|real| names_configuration(real, &dirs)))
    }

    /// The one exception: a plan or a memory file of the user's own. Claude
    /// Code writes these as it works, and a header in one was probed to allow
    /// nothing. Every place the write may land has to be one. So does the path
    /// as sent, if it names configuration: a link from some other part of the
    /// configuration reads as whatever is written to its target.
    fn is_note_edit(&self, sent: &Path, named: bool, real: &[PathBuf]) -> bool {
        let Some(own) = &self.user_dir else {
            return false;
        };
        let Some(resolved) = (self.resolve)(own) else {
            return false;
        };
        let sent = collapsed(sent);
        (!named || is_note(&sent, own) || is_note(&sent, &resolved))
            && real.iter().all(|real| is_note(real, &resolved))
    }
}

/// `text` with whatever could start a line or reorder what follows replaced, for
/// words shown beside the adapter's own.
pub(crate) fn one_line(text: &str) -> String {
    let moves = |c: char| {
        c.is_control()
            || matches!(
                c,
                '\u{2028}' | '\u{2029}' | '\u{200e}' | '\u{200f}' | '\u{061c}'
            )
            || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    text.replace(moves, "\u{fffd}")
}

/// A path among the adapter's own words. A file's name can be any sentence, so
/// it is set apart, and cannot close the quotes itself.
fn quoted(path: &str) -> String {
    format!("\"{}\"", one_line(path).replace('"', "\u{fffd}"))
}

/// Windows reads `name:stream` as `name`, and drops trailing dots and spaces.
/// What it then opens is not left to guesswork.
fn rewritten_by_windows(part: Component) -> bool {
    let Component::Normal(name) = part else {
        return false;
    };
    let name = name.to_string_lossy();
    name.contains(':') || name.ends_with(['.', ' '])
}

/// `plans/<name>.md` or `projects/<project>/memory/<name>.md` in `dir`,
/// spelled exactly so. The names below `dir` are compared as they are, so a
/// link in place of one of these folders is not covered.
fn is_note(path: &Path, dir: &Path) -> bool {
    let Ok(rest) = path.strip_prefix(dir) else {
        return false;
    };
    let names: Option<Vec<&str>> = rest
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    let file = match names.as_deref() {
        Some(["plans", file] | ["projects", _, "memory", file]) => file,
        _ => return false,
    };
    // `name:stream` is a second set of contents on Windows.
    file.len() > ".md".len() && file.ends_with(".md") && !file.contains(':')
}

/// `..` applied to the names as written, the way a path library does it.
fn collapsed(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            part => out.push(part),
        }
    }
    out
}

fn names_configuration(path: &Path, config_dirs: &[PathBuf]) -> bool {
    let names: Vec<String> = path
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(folded(&name.to_string_lossy())),
            _ => None,
        })
        .collect();
    let managed = names.windows(2).any(|pair| {
        matches!(
            (pair[0].as_str(), pair[1].as_str()),
            ("etc", "claude-code") | ("application support" | "program files", "claudecode")
        )
    });
    let file = names.last().map(String::as_str);
    let under = |dir: &PathBuf| {
        let lower = |p: &Path| PathBuf::from(folded_path(p));
        lower(path).starts_with(lower(dir))
    };
    managed
        || names.iter().any(|name| name == ".claude")
        || matches!(
            file,
            Some(".mcp.json" | ".claude.json" | "managed-settings.json")
        )
        || config_dirs.iter().any(under)
}

/// A name as a case-insensitive file system may read it. Folding everywhere
/// errs toward calling a file configuration. Windows also drops trailing dots
/// and spaces, and reads `name:stream` as `name`.
fn folded(name: &str) -> String {
    let name = name.split(':').next().unwrap_or_default();
    // By way of upper case, which also folds letters such as the long s.
    name.trim_end_matches(['.', ' '])
        .to_uppercase()
        .to_lowercase()
}

fn folded_path(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// A shell command. `dangerouslyDisableSandbox` is the one sign of leaving that
/// reaches the permission tool.
fn command(input: &Value) -> Reach {
    let Some(fields) = input.as_object() else {
        return Reach::Unjudged;
    };
    match fields.get("dangerouslyDisableSandbox") {
        Some(Value::Bool(true)) => return Reach::More,
        Some(Value::Bool(false)) | None => {}
        Some(_) => return Reach::Unclear,
    }
    let Some(text) = fields.get("command").and_then(Value::as_str) else {
        return Reach::Unjudged;
    };
    let known = fields.iter().all(|(key, value)| match key.as_str() {
        "command" | "dangerouslyDisableSandbox" => true,
        "description" => value.is_string(),
        "timeout" => value.is_u64(),
        "run_in_background" => value.is_boolean(),
        _ => false,
    });
    // A sandboxed command cannot write these, but an excluded one can. This
    // catches only a command that says so.
    let text = text.to_lowercase();
    if text.contains(".claude") || text.contains(".mcp.json") {
        return Reach::Unclear;
    }
    if !known {
        return Reach::Unjudged;
    }
    Reach::Unmarked
}

/// Only the edits that were probed, with only the fields they were seen with.
fn plain_edit(tool: &str, input: &Value) -> bool {
    let known: &[&str] = match tool {
        "Write" => &["file_path", "content"],
        "Edit" => &["file_path", "old_string", "new_string", "replace_all"],
        _ => return false,
    };
    input
        .as_object()
        .is_some_and(|map| map.keys().all(|key| known.contains(&key.as_str())))
}

/// The default [`Resolve`]. It reads the file system and nothing else.
pub fn resolve_path(path: &Path) -> Option<PathBuf> {
    // A relative path depends on a directory Claude Code does not report.
    if !path.is_absolute() {
        return None;
    }
    let mut done = PathBuf::new();
    let mut todo: VecDeque<OsString> = VecDeque::new();
    let push = |todo: &mut VecDeque<OsString>, path: &Path| {
        for part in path.components().rev() {
            todo.push_front(part.as_os_str().to_owned());
        }
    };
    push(&mut todo, path);
    let mut links = 0;
    while let Some(part) = todo.pop_front() {
        match Path::new(&part).components().next()? {
            Component::Prefix(_) | Component::RootDir => done.push(&part),
            Component::CurDir => {}
            Component::ParentDir => {
                // Above a missing directory there is nothing to follow.
                done.symlink_metadata().ok()?;
                done.pop();
            }
            Component::Normal(name) => {
                let next = done.join(name);
                // These lead somewhere else for each process that follows them.
                if cfg!(unix) && (next.starts_with("/proc") || next.starts_with("/dev")) {
                    return None;
                }
                match next.symlink_metadata() {
                    Ok(found) if found.file_type().is_symlink() => {
                        links += 1;
                        if links > 40 {
                            return None;
                        }
                        // One that leads nowhere yet may lead anywhere later.
                        std::fs::metadata(&next).ok()?;
                        let target = next.read_link().ok()?;
                        if target.is_absolute() {
                            done = PathBuf::new();
                        }
                        push(&mut todo, &target);
                    }
                    Ok(found) if is_hard_linked(&found) => return None,
                    Ok(found) => done.push(listed(&done, name, &found)?),
                    Err(error) if error.kind() == ErrorKind::NotFound => done = next,
                    Err(_) => return None,
                }
            }
        }
    }
    // The system's own spelling of what exists, such as for a short name.
    let existing = done.ancestors().find(|part| part.exists())?;
    let rest = done.strip_prefix(existing).ok()?.to_path_buf();
    let real = plain(std::fs::canonicalize(existing).ok()?);
    Some(if rest.as_os_str().is_empty() {
        real
    } else {
        real.join(rest)
    })
}

/// The name under which `dir` lists what `dir.join(name)` opens. That is another
/// one where letter case or accent forms are ignored. `None` if the directory
/// cannot be read.
#[cfg(unix)]
fn listed(dir: &Path, name: &OsStr, found: &std::fs::Metadata) -> Option<OsString> {
    use std::os::unix::fs::{DirEntryExt, MetadataExt};
    let mut same = None;
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        if entry.file_name() == name {
            return Some(entry.file_name());
        }
        if entry.ino() == found.ino() {
            same = Some(entry.file_name());
        }
    }
    same
}

/// Windows gives its own spelling when the path is resolved.
#[cfg(not(unix))]
fn listed(_: &Path, name: &OsStr, _: &std::fs::Metadata) -> Option<OsString> {
    Some(name.to_owned())
}

/// On Windows `canonicalize` spells a path in a form that nothing else uses,
/// which would make every path look like a link.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(rest) => match rest.strip_prefix(r"UNC\") {
            Some(share) => format!(r"\\{share}").into(),
            None => rest.into(),
        },
        None => path,
    }
}

/// A file with a second name may be a settings file under an innocent one.
#[cfg(unix)]
fn is_hard_linked(found: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    found.is_file() && found.nlink() > 1
}

#[cfg(not(unix))]
fn is_hard_linked(_: &std::fs::Metadata) -> bool {
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The file is asked for under a name its folder does not list, as happens
    /// where the file system ignores letter case.
    #[test]
    fn rig_auth_003_a_file_is_named_as_its_folder_lists_it() {
        let dir = std::env::temp_dir().join(format!("zrig-{}-listed", std::process::id()));
        std::fs::create_dir_all(&dir).expect("directory");
        std::fs::write(dir.join("a.txt"), "").expect("file");
        let found = dir.join("a.txt").symlink_metadata().expect("metadata");
        for asked in ["a.txt", "A.txt"] {
            let name = listed(&dir, OsStr::new(asked), &found);
            assert_eq!(name, Some("a.txt".into()), "{asked}");
        }
        std::fs::remove_dir_all(&dir).expect("removed");
    }
}
