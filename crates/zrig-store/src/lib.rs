//! Durable storage for one session: an append-only log plus snapshots.
//!
//! Records are opaque bytes. The store guarantees that:
//!
//! - [`Store::append`] returns only after the whole batch is synced.
//! - Any storage error poisons the store. A sync is never retried, because a
//!   second sync can succeed after the kernel has dropped the dirty pages.
//! - Everything [`Store::open`] returns is durable, so the caller can publish
//!   it. Records that are not known to be synced are written out again first.
//! - A torn tail that was never synced is dropped and the incarnation is kept.
//!   Damage to synced data is reported as [`Status::Lost`] and changes the
//!   incarnation.
//! - One process at a time holds a session's store. [`Copied`] reads one that nobody holds,
//!   without changing it.
//!
//! All I/O goes through [`Disk`], which a simulator can replace. See
//! `docs/design/store.md` for the format and its limits.

mod disk;
mod format;
mod fs;
mod store;

pub use disk::Disk;
pub use format::{Incarnation, MAX_RECORD};
pub use fs::{Copied, FsDisk};
pub use store::{Record, Recovery, Snapshot, Status, Store, StoreError, read};
