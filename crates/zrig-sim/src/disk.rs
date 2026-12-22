//! A single log file with a page cache.
//!
//! `cache` is what a read returns. `durable` is what survives a power loss.
//! The two differ until a sync succeeds, and stay different after a failed
//! sync: the pages are then clean, so a later sync succeeds without writing
//! them. Only writing the same bytes again makes them durable.

use std::collections::BTreeSet;

use crate::rng::Rng;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct IoError;

/// The unit that is dirty or clean, and is written back whole. Smaller than a
/// real page, because the simulated records are small too.
const PAGE: usize = 48;

#[derive(Debug, Default)]
pub struct Disk {
    cache: Vec<u8>,
    durable: Vec<u8>,
    dirty: BTreeSet<usize>,
}

impl Disk {
    pub fn read(&self) -> &[u8] {
        &self.cache
    }

    pub fn durable(&self) -> &[u8] {
        &self.durable
    }

    pub fn write(&mut self, offset: usize, bytes: &[u8]) {
        // A write past the end fills the gap with zeros, and dirties it.
        let from = offset.min(self.cache.len());
        let end = offset + bytes.len();
        if end > self.cache.len() {
            self.cache.resize(end, 0);
        }
        self.cache[offset..end].copy_from_slice(bytes);
        self.dirty.extend(from / PAGE..end.div_ceil(PAGE));
    }

    /// Modelled as durable at once. If power fails first, a real file could
    /// get the torn tail back, which recovery would drop again.
    pub fn truncate(&mut self, len: usize) {
        self.cache.truncate(len);
        self.durable.truncate(len);
        self.dirty.retain(|page| page * PAGE < len);
    }

    /// Change stored bytes, as failing hardware or another program could.
    pub fn damage(&mut self, from: usize, len: usize, rng: &mut Rng) {
        for at in from..from + len {
            let mask = rng.range(1, 256) as u8;
            for bytes in [&mut self.cache, &mut self.durable] {
                if let Some(byte) = bytes.get_mut(at) {
                    *byte ^= mask;
                }
            }
        }
    }

    pub fn sync(&mut self) {
        for page in std::mem::take(&mut self.dirty) {
            self.persist(page * PAGE, (page + 1) * PAGE);
        }
    }

    /// Report failure and forget which pages were dirty.
    pub fn fail_sync(&mut self) {
        self.dirty.clear();
    }

    /// Keep an arbitrary subset of what was never synced, as the kernel may
    /// have written some of it back already. Parts that were not written read
    /// as zeros if the file had already grown past them. Returns true if
    /// anything that could be read before is gone.
    pub fn power_loss(&mut self, rng: &mut Rng) -> bool {
        let dirty = std::mem::take(&mut self.dirty);
        if let Some(first) = dirty.first() {
            let from = (first * PAGE) as u64;
            let upto = rng.range(from, self.cache.len() as u64 + 1) as usize;
            for at in dirty.into_iter().map(|page| page * PAGE) {
                let end = (at + PAGE).min(upto);
                if at >= end {
                    break;
                }
                if rng.chance(80) {
                    self.persist(at, end);
                } else if self.durable.len() < end {
                    self.durable.resize(end, 0);
                }
            }
        }
        let lost = self.cache != self.durable;
        self.cache.clone_from(&self.durable);
        lost
    }

    fn persist(&mut self, from: usize, upto: usize) {
        let upto = upto.min(self.cache.len());
        if self.durable.len() < upto {
            // Bytes between the old end and `from` were lost by a failed sync.
            self.durable.resize(upto, 0);
        }
        self.durable[from..upto].copy_from_slice(&self.cache[from..upto]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_sync_does_not_repair_a_failed_one() {
        let mut d = Disk::default();
        d.write(0, b"abc");
        d.fail_sync();
        d.sync();
        assert_eq!((d.read(), d.durable()), (&b"abc"[..], &b""[..]));
        d.write(0, b"abc");
        d.sync();
        assert_eq!(d.durable(), b"abc", "rewriting does");
    }

    #[test]
    fn a_later_write_elsewhere_does_not_repair_a_failed_sync() {
        let mut d = Disk::default();
        d.write(0, &[0; 4 * PAGE]);
        d.sync();
        d.write(2 * PAGE, b"lost");
        d.fail_sync();
        d.write(0, b"first");
        d.sync();
        assert_eq!(&d.read()[2 * PAGE..][..4], b"lost");
        assert_eq!(&d.durable()[2 * PAGE..][..4], [0; 4]);
        assert!(d.durable().starts_with(b"first"));
    }

    #[test]
    fn power_loss_keeps_synced_bytes_and_part_of_the_rest() {
        let mut lengths = std::collections::BTreeSet::new();
        for seed in 0..50 {
            let mut d = Disk::default();
            d.write(0, b"ab");
            d.sync();
            d.write(2, b"cd");
            d.power_loss(&mut Rng::new(seed));
            assert!(d.read().starts_with(b"ab"));
            lengths.insert(d.read().len());
        }
        assert_eq!(lengths.len(), 3, "none, part and all of the tail");
    }
}
