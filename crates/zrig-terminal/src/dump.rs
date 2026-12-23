//! Test-only: `ZRIG_DUMP=<directory>` writes the replica as JSON each time a
//! commit or a snapshot has been applied, so that views can be compared. The
//! file holds what the session says, so the normal program has none of this.

use std::fs;
use std::path::Path;

use zrig_core::Replica;
use zrig_core::proto::{ActorId, SessionId};

/// Writes `<incarnation>-<sequence>.json` in the form the fixtures expect. A
/// dump that cannot be written ends the program, as a test would miss it.
pub(crate) fn write(replica: &Replica, session: &SessionId, viewer: &ActorId) {
    let Some(directory) = std::env::var_os("ZRIG_DUMP") else {
        return;
    };
    let checkpoint = replica.checkpoint(viewer);
    let Some(cursor) = &checkpoint.cursor else {
        return;
    };
    let safe = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let incarnation = cursor.incarnation.as_str().replace(|c| !safe(c), "_");
    let name = format!("{incarnation}-{}", cursor.sequence);
    let mut dump = serde_json::to_value(&checkpoint).expect("a checkpoint is JSON");
    dump["session"] = session.as_str().into();
    dump["viewer"] = viewer.as_str().into();

    let directory = Path::new(&directory);
    let new = directory.join(format!("{name}.new"));
    fs::create_dir_all(directory)
        .and_then(|()| fs::write(&new, dump.to_string()))
        .and_then(|()| fs::rename(&new, directory.join(format!("{name}.json"))))
        .expect("ZRIG_DUMP can be written");
}
