use std::io;

/// One session directory, reduced to the operations the store needs.
///
/// This is the fault-injection seam. It sits below the log format so that
/// injected faults run the real recovery code.
///
/// A value of this type owns the session exclusively. Constructing a second one
/// for the same directory must fail while the first is alive.
///
/// Before [`sync`](Disk::sync) returns, a power loss may keep any part of the
/// earlier writes to that file, and may leave it longer with arbitrary content.
/// Before [`sync_dir`](Disk::sync_dir) returns, a power loss may undo creations,
/// renames and removals. A process kill loses nothing that was written.
pub trait Disk {
    /// Names of all files in the directory, in any order.
    fn list(&mut self) -> io::Result<Vec<String>>;
    /// The whole content of a file.
    fn read(&mut self, name: &str) -> io::Result<Vec<u8>>;
    /// Writes at an offset, creating the file if it does not exist.
    fn write(&mut self, name: &str, offset: u64, bytes: &[u8]) -> io::Result<()>;
    /// Cuts an existing file to `len` bytes.
    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()>;
    /// Makes the content and length of a file durable.
    fn sync(&mut self, name: &str) -> io::Result<()>;
    /// Renames a file, atomically replacing any file at `to`.
    fn rename(&mut self, from: &str, to: &str) -> io::Result<()>;
    /// Deletes a file.
    fn remove(&mut self, name: &str) -> io::Result<()>;
    /// Makes creations, renames and removals durable.
    fn sync_dir(&mut self) -> io::Result<()>;
}
