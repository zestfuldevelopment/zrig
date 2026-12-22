//! An in-memory [`Disk`] that separates written from durable state and can
//! crash at any operation.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;

use zrig_store::Disk;

pub struct Rng(pub u64);

impl Rng {
    /// SplitMix64.
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

#[derive(Clone)]
enum Pending {
    Write(usize, Vec<u8>),
    Truncate(usize),
}

#[derive(Clone, Default)]
struct Inode {
    durable: Vec<u8>,
    now: Vec<u8>,
    pending: Vec<Pending>,
}

#[derive(Clone)]
enum DirOp {
    Create(String, usize),
    Rename(String, String),
    Remove(String),
}

#[derive(Clone, Default)]
struct State {
    inodes: Vec<Inode>,
    durable_dir: BTreeMap<String, usize>,
    dir: BTreeMap<String, usize>,
    pending_dir: Vec<DirOp>,
    ops: usize,
    /// Fails this operation and every later one.
    crash_at: Option<usize>,
    /// Fails only this operation, a sync, the way Linux can: the pages stay
    /// readable, count as clean, and never reach the disk.
    lose_sync_at: Option<usize>,
    /// How much of the failing write reaches the file, in 1/256ths.
    partial: usize,
    log: Vec<&'static str>,
}

fn apply_dir(dir: &mut BTreeMap<String, usize>, op: &DirOp) {
    match op {
        DirOp::Create(name, inode) => {
            dir.insert(name.clone(), *inode);
        }
        DirOp::Rename(from, to) => {
            if let Some(inode) = dir.remove(from) {
                dir.insert(to.clone(), inode);
            }
        }
        DirOp::Remove(name) => {
            dir.remove(name);
        }
    }
}

fn apply_write(content: &mut Vec<u8>, at: usize, bytes: &[u8]) {
    if content.len() < at + bytes.len() {
        content.resize(at + bytes.len(), 0);
    }
    content[at..at + bytes.len()].copy_from_slice(bytes);
}

#[derive(Clone, Default)]
pub struct MemDisk(Rc<RefCell<State>>);

impl std::fmt::Debug for MemDisk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.files()).finish()
    }
}

impl MemDisk {
    pub fn fork(&self) -> Self {
        Self(Rc::new(RefCell::new(self.0.borrow().clone())))
    }

    pub fn ops(&self) -> usize {
        self.0.borrow().ops
    }

    pub fn op_names(&self) -> Vec<&'static str> {
        self.0.borrow().log.clone()
    }

    pub fn crash_at(&self, op: usize, partial: usize) {
        let mut state = self.0.borrow_mut();
        state.crash_at = Some(op);
        state.partial = partial;
    }

    pub fn lose_sync_at(&self, op: usize) {
        self.0.borrow_mut().lose_sync_at = Some(op);
    }

    /// The process died. Everything written is still readable.
    pub fn after_kill(&self) -> Self {
        let next = self.fork();
        next.0.borrow_mut().crash_at = None;
        next
    }

    /// The machine lost power. Any subset of unsynced writes survives, each in
    /// part, and a file may be left longer with zeros or garbage. Unsynced
    /// directory changes survive in part, not always in order.
    pub fn after_power_loss(&self, rng: &mut Rng) -> Self {
        let next = self.after_kill();
        {
            let mut state = next.0.borrow_mut();
            for inode in &mut state.inodes {
                let mut content = std::mem::take(&mut inode.durable);
                for op in std::mem::take(&mut inode.pending) {
                    match (op, rng.below(4)) {
                        (_, 0) => {}
                        (Pending::Truncate(len), _) => content.truncate(len),
                        (Pending::Write(at, bytes), 1) => apply_write(&mut content, at, &bytes),
                        (Pending::Write(at, bytes), 2) => {
                            let kept = rng.below(bytes.len() + 1);
                            apply_write(&mut content, at, &bytes[..kept]);
                        }
                        (Pending::Write(at, bytes), _) => {
                            // Full length, but part of it never arrived.
                            let hole = rng.below(bytes.len() + 1);
                            let fill = if rng.below(2) == 0 {
                                0
                            } else {
                                rng.next() as u8
                            };
                            let mut bytes = bytes;
                            bytes[hole..].fill(fill);
                            apply_write(&mut content, at, &bytes);
                        }
                    }
                }
                inode.durable.clone_from(&content);
                inode.now = content;
            }
            // Either the first few directory changes survive or any of them do.
            let ops = std::mem::take(&mut state.pending_dir);
            let kept = rng.below(ops.len() + 1);
            let ordered = rng.below(2) == 0;
            let mut dir = std::mem::take(&mut state.durable_dir);
            for (position, op) in ops.iter().enumerate() {
                if if ordered {
                    position < kept
                } else {
                    rng.below(2) == 0
                } {
                    apply_dir(&mut dir, op);
                }
            }
            state.dir = dir.clone();
            state.durable_dir = dir;
        }
        next
    }

    pub fn files(&self) -> Vec<(String, usize)> {
        let state = self.0.borrow();
        state
            .dir
            .iter()
            .map(|(name, &inode)| (name.clone(), state.inodes[inode].now.len()))
            .collect()
    }

    // Not every test binary reads it.
    #[allow(dead_code)]
    pub fn content(&self, name: &str) -> Vec<u8> {
        let state = self.0.borrow();
        state.inodes[state.dir[name]].now.clone()
    }

    /// Changes durable content behind the store's back.
    pub fn corrupt(&self, name: &str, change: impl Fn(&mut Vec<u8>)) {
        let mut state = self.0.borrow_mut();
        let inode = state.dir[name];
        let inode = &mut state.inodes[inode];
        change(&mut inode.now);
        inode.durable = inode.now.clone();
        inode.pending.clear();
    }

    pub fn delete(&self, name: &str) {
        let mut state = self.0.borrow_mut();
        state.dir.remove(name);
        state.durable_dir.remove(name);
    }

    fn step(&self, name: &'static str) -> io::Result<()> {
        let mut state = self.0.borrow_mut();
        let op = state.ops;
        state.ops += 1;
        state.log.push(name);
        match state.crash_at {
            Some(at) if op >= at => Err(io::Error::other("injected crash")),
            _ => Ok(()),
        }
    }

    fn inode(&self, name: &str) -> io::Result<usize> {
        self.0
            .borrow()
            .dir
            .get(name)
            .copied()
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn put(&self, name: &str, at: usize, bytes: &[u8]) {
        let mut state = self.0.borrow_mut();
        let inode = match state.dir.get(name) {
            Some(&inode) => inode,
            None => {
                state.inodes.push(Inode::default());
                let inode = state.inodes.len() - 1;
                state.dir.insert(name.to_owned(), inode);
                state
                    .pending_dir
                    .push(DirOp::Create(name.to_owned(), inode));
                inode
            }
        };
        let inode = &mut state.inodes[inode];
        apply_write(&mut inode.now, at, bytes);
        inode.pending.push(Pending::Write(at, bytes.to_vec()));
    }

    fn change_dir(&self, op: DirOp) {
        let mut state = self.0.borrow_mut();
        apply_dir(&mut state.dir, &op);
        state.pending_dir.push(op);
    }
}

impl Disk for MemDisk {
    fn list(&mut self) -> io::Result<Vec<String>> {
        self.step("list")?;
        Ok(self.0.borrow().dir.keys().cloned().collect())
    }

    fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        self.step("read")?;
        let inode = self.inode(name)?;
        Ok(self.0.borrow().inodes[inode].now.clone())
    }

    fn write(&mut self, name: &str, offset: u64, bytes: &[u8]) -> io::Result<()> {
        if let Err(error) = self.step("write") {
            let (first_failure, partial) = {
                let state = self.0.borrow();
                (state.crash_at == Some(state.ops - 1), state.partial)
            };
            let kept = bytes.len() * partial / 256;
            if first_failure && kept > 0 {
                self.put(name, offset as usize, &bytes[..kept]);
            }
            return Err(error);
        }
        self.put(name, offset as usize, bytes);
        Ok(())
    }

    fn truncate(&mut self, name: &str, len: u64) -> io::Result<()> {
        self.step("truncate")?;
        let inode = self.inode(name)?;
        let inode = &mut self.0.borrow_mut().inodes[inode];
        inode.now.truncate(len as usize);
        inode.pending.push(Pending::Truncate(len as usize));
        Ok(())
    }

    fn sync(&mut self, name: &str) -> io::Result<()> {
        self.step("sync")?;
        let inode = self.inode(name)?;
        let mut state = self.0.borrow_mut();
        let lose = state.lose_sync_at == Some(state.ops - 1);
        let inode = &mut state.inodes[inode];
        let pending = std::mem::take(&mut inode.pending);
        if lose {
            return Err(io::Error::other("injected sync failure"));
        }
        // Not simply `now`: bytes from a lost sync are not written again.
        for op in pending {
            match op {
                Pending::Write(at, bytes) => apply_write(&mut inode.durable, at, &bytes),
                Pending::Truncate(len) => inode.durable.truncate(len),
            }
        }
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.step("rename")?;
        self.inode(from)?;
        self.change_dir(DirOp::Rename(from.to_owned(), to.to_owned()));
        Ok(())
    }

    fn remove(&mut self, name: &str) -> io::Result<()> {
        self.step("remove")?;
        self.inode(name)?;
        self.change_dir(DirOp::Remove(name.to_owned()));
        Ok(())
    }

    fn sync_dir(&mut self) -> io::Result<()> {
        self.step("sync_dir")?;
        let mut state = self.0.borrow_mut();
        let ops = std::mem::take(&mut state.pending_dir);
        if state.lose_sync_at == Some(state.ops - 1) {
            return Err(io::Error::other("injected sync failure"));
        }
        for op in &ops {
            apply_dir(&mut state.durable_dir, op);
        }
        Ok(())
    }
}
