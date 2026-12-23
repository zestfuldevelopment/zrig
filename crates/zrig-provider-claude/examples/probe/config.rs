//! Checks that a probe saved nothing into the user's Claude Code
//! configuration: no settings change, trusted folder, project entry,
//! permission rule or MCP server. Nothing read from those files is printed or
//! kept beyond the comparison. Other folders' entries are not compared: other
//! sessions on the machine change them.

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The parts of the configuration a probe must leave alone. Claude Code also
/// keeps counters in the same file, which every session changes.
pub struct Snapshot {
    settings: [Option<Vec<u8>>; 2],
    servers: Value,
    /// Consents the state file records, such as for skipping prompts.
    consents: Map<String, Value>,
    projects: Map<String, Value>,
}

/// Where the settings directory and the state file are.
pub fn paths() -> (PathBuf, PathBuf) {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from) {
        return (dir.clone(), dir.join(".claude.json"));
    }
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    let home = PathBuf::from(home.expect("a home directory"));
    (home.join(".claude"), home.join(".claude.json"))
}

pub fn snapshot((dir, state): &(PathBuf, PathBuf)) -> Snapshot {
    let read = |path: &Path| match std::fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => panic!("cannot read the configuration: {error}"),
    };
    let state: Value = read(state)
        .map(|bytes| serde_json::from_slice(&bytes).expect("Claude Code's state file is JSON"))
        .unwrap_or_default();
    Snapshot {
        settings: ["settings.json", "settings.local.json"].map(|name| read(&dir.join(name))),
        servers: state["mcpServers"].clone(),
        consents: state
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| key.contains("ypass") || key.contains("Accepted"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
        projects: state["projects"].as_object().cloned().unwrap_or_default(),
    }
}

/// What changed that a probe run in `dir` could have caused, in words that
/// carry nothing from the files.
pub fn changes(before: &Snapshot, after: &Snapshot, dir: &Path) -> Vec<&'static str> {
    // What a person grants a folder.
    const GRANTS: [&str; 4] = [
        "hasTrustDialogAccepted",
        "allowedTools",
        "mcpServers",
        "enabledMcpjsonServers",
    ];
    let granted = |entry: Option<&Value>| {
        GRANTS.map(|key| {
            let value = entry.and_then(|entry| entry.get(key));
            // Absent, false and empty all grant nothing.
            value.cloned().filter(|value| {
                *value != Value::Bool(false)
                    && !value.as_array().is_some_and(Vec::is_empty)
                    && !value.as_object().is_some_and(Map::is_empty)
            })
        })
    };
    let mut changed = Vec::new();
    if before.settings != after.settings {
        changed.push("a user settings file");
    }
    if before.servers != after.servers {
        changed.push("the user's MCP servers");
    }
    if before.consents != after.consents {
        changed.push("a recorded consent");
    }
    if after
        .projects
        .keys()
        .any(|key| key.contains("zrig-probe") && !before.projects.contains_key(key))
    {
        changed.push("a project entry for a probe directory");
    }
    // A grant to the directory or to one above it would cover the probe.
    if after
        .projects
        .iter()
        .filter(|(key, _)| dir.starts_with(key))
        .any(|(key, entry)| granted(Some(entry)) != granted(before.projects.get(key)))
    {
        changed.push("trust, permission rules or MCP servers for the probe's directory");
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::{changes, snapshot};
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn what_a_probe_could_save_is_noticed() {
        let dir = std::env::temp_dir().join(format!("zrig-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch directory");
        let at = (dir.clone(), dir.join(".claude.json"));
        let write = |state: serde_json::Value| {
            std::fs::write(&at.1, state.to_string()).expect("state file");
            snapshot(&at)
        };
        let probe = Path::new("/t/zrig-probe-1");
        let before = write(json!({"numStartups": 1, "projects": {"/t": {}}}));
        // Counters, empty entries and other folders' grants are not the probe's.
        let same = write(json!({"numStartups": 2, "projects": {
            "/t": {"allowedTools": [], "hasTrustDialogAccepted": false, "lastCost": 1},
            "/elsewhere": {"hasTrustDialogAccepted": true}}}));
        assert_eq!(changes(&before, &same, probe), [] as [&str; 0]);
        let trusted = write(json!({"projects": {"/t": {"hasTrustDialogAccepted": true}}}));
        assert_eq!(changes(&before, &trusted, probe).len(), 1);
        let added = write(json!({"projects": {"/t": {}, "/t/zrig-probe-1": {}}}));
        assert_eq!(changes(&before, &added, probe).len(), 1);
        std::fs::write(dir.join("settings.json"), "{}").expect("settings");
        assert_eq!(
            changes(&added, &snapshot(&at), probe),
            ["a user settings file"]
        );
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }
}
