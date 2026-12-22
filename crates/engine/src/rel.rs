//! Indexed relations with OLD/NEW views for incremental maintenance.

use crate::store::Id;
use hashbrown::HashTable;
use rustc_hash::FxHasher;
use std::hash::Hasher;

/// Row was present before the current update / is present now.
pub const OLD: u8 = 1;
pub const NEW: u8 = 2;
const NIL: u32 = u32::MAX;

/// Rows sharing a key form a list through `next`. It holds the rows before `next.len()`: later
/// ones are linked when the index is needed.
#[derive(Default)]
struct Index {
    cols: Vec<usize>,
    heads: HashTable<u32>,
    next: Vec<u32>,
    /// The way back, kept from when a row is first taken out.
    prev: Option<Vec<u32>>,
}

#[derive(Default)]
pub struct Rel {
    pub arity: usize,
    data: Vec<Id>,
    flags: Vec<u8>,
    free: Vec<u32>,
    table: HashTable<u32>,
    indexes: Vec<Index>,
    /// Rows whose flags were changed by the current update.
    pub touched: Vec<u32>,
}

fn key_hash(data: &[Id], arity: usize, row: u32, cols: &[usize]) -> u64 {
    let mut h = FxHasher::default();
    for &c in cols {
        h.write_u32(data[row as usize * arity + c]);
    }
    h.finish()
}

fn ids_hash(ids: &[Id]) -> u64 {
    let mut h = FxHasher::default();
    for &i in ids {
        h.write_u32(i);
    }
    h.finish()
}

/// Keep the entries `keep` accepts, about `n` of them. Sweeping a table costs its size, so
/// one that a large file blew up is replaced where that is possible.
pub(crate) fn shrink(table: &mut HashTable<u32>, n: usize, keep: impl Fn(&u32) -> bool) {
    if n == 0 && table.capacity() > 1 << 12 {
        *table = HashTable::new();
    } else {
        table.retain(|r| keep(r));
    }
}

impl Index {
    fn link(&mut self, data: &[Id], arity: usize, row: u32) {
        let r = row as usize;
        let Index {
            cols,
            heads,
            next,
            prev,
        } = self;
        let same = |&o: &u32| {
            cols.iter()
                .all(|&c| data[o as usize * arity + c] == data[r * arity + c])
        };
        let h = key_hash(data, arity, row, cols);
        match heads.find_mut(h, same) {
            Some(head) => {
                next[r] = *head;
                if let Some(prev) = prev {
                    prev[*head as usize] = row;
                }
                *head = row;
            }
            None => {
                heads.insert_unique(h, row, |&o| key_hash(data, arity, o, cols));
            }
        }
    }

    fn unlink(&mut self, data: &[Id], arity: usize, row: u32) {
        let next = &self.next;
        let prev = self.prev.get_or_insert_with(|| {
            let mut prev = vec![NIL; next.len()];
            for (r, &n) in next.iter().enumerate().filter(|(_, n)| **n != NIL) {
                prev[n as usize] = r as u32;
            }
            prev
        });
        let (n, p) = (next[row as usize], prev[row as usize]);
        (self.next[row as usize], prev[row as usize]) = (NIL, NIL);
        if n != NIL {
            prev[n as usize] = p;
        }
        if p != NIL {
            self.next[p as usize] = n;
            return;
        }
        let h = key_hash(data, arity, row, &self.cols);
        let entry = self
            .heads
            .find_entry(h, |&o| o == row)
            .expect("indexed row");
        if n == NIL {
            entry.remove();
        } else {
            *entry.into_mut() = n;
        }
    }
}

impl Rel {
    pub fn new(arity: usize) -> Self {
        Rel {
            arity,
            ..Default::default()
        }
    }

    pub fn len(&self) -> usize {
        self.table.len()
    }

    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    /// Rows ever added, present or not: where the next new one goes when none is free.
    pub fn slots(&self) -> u32 {
        self.flags.len() as u32
    }

    /// Forget every row but the first `n`. Only for a relation nothing was removed from.
    pub fn truncate(&mut self, n: u32) {
        self.touched.clear();
        if self.slots() == n {
            return;
        }
        let keep = n as usize;
        self.data.truncate(keep * self.arity);
        self.flags.truncate(keep);
        shrink(&mut self.table, keep, |&r| r < n);
        for ix in &mut self.indexes {
            ix.next.clear();
            ix.prev = None;
            shrink(&mut ix.heads, 0, |_| false);
        }
    }

    pub fn row(&self, r: u32) -> &[Id] {
        &self.data[r as usize * self.arity..][..self.arity]
    }

    pub fn has(&self, r: u32, view: u8) -> bool {
        self.flags[r as usize] & view != 0
    }

    pub fn find(&self, tuple: &[Id]) -> Option<u32> {
        self.find_hashed(ids_hash(tuple), tuple)
    }

    fn find_hashed(&self, hash: u64, tuple: &[Id]) -> Option<u32> {
        self.table.find(hash, |&r| self.row(r) == tuple).copied()
    }

    pub fn rows(&self, view: u8) -> impl Iterator<Item = u32> + '_ {
        (0..self.flags.len() as u32).filter(move |&r| self.has(r, view))
    }

    /// Make `tuple` present now. Returns its row if it was absent.
    pub fn insert(&mut self, tuple: &[Id]) -> Option<u32> {
        let hash = ids_hash(tuple);
        if let Some(r) = self.find_hashed(hash, tuple) {
            if self.has(r, NEW) {
                return None;
            }
            self.flags[r as usize] |= NEW;
            self.touched.push(r);
            return Some(r);
        }
        let r = match self.free.pop() {
            Some(r) => {
                self.data[r as usize * self.arity..][..self.arity].copy_from_slice(tuple);
                self.flags[r as usize] = NEW;
                r
            }
            None => {
                self.data.extend_from_slice(tuple);
                self.flags.push(NEW);
                self.flags.len() as u32 - 1
            }
        };
        let (data, arity) = (&self.data, self.arity);
        self.table
            .insert_unique(hash, r, |&o| ids_hash(&data[o as usize * arity..][..arity]));
        for ix in &mut self.indexes {
            // In a slot a row was taken out of.
            if (r as usize) < ix.next.len() {
                ix.link(data, arity, r);
            }
        }
        self.touched.push(r);
        Some(r)
    }

    /// Make row `r` absent now; it stays visible in the OLD view until `commit`.
    pub fn remove(&mut self, r: u32) -> bool {
        let was = self.has(r, NEW);
        if was {
            self.flags[r as usize] &= !NEW;
            self.touched.push(r);
        }
        was
    }

    pub fn commit(&mut self) {
        for r in std::mem::take(&mut self.touched) {
            let (i, arity) = (r as usize, self.arity);
            if self.flags[i] & NEW != 0 {
                self.flags[i] = OLD | NEW;
            } else if self.flags[i] != 0 || self.find(self.row(r)) == Some(r) {
                for ix in &mut self.indexes {
                    if i < ix.next.len() {
                        ix.unlink(&self.data, arity, r);
                    }
                }
                let h = ids_hash(self.row(r));
                if let Ok(e) = self.table.find_entry(h, |&o| o == r) {
                    e.remove();
                }
                self.flags[i] = 0;
                self.free.push(r);
            }
        }
    }

    /// Position of the index on `cols`.
    pub fn index(&mut self, cols: &[usize]) -> usize {
        let known = self.indexes.iter().position(|ix| ix.cols == cols);
        known.unwrap_or_else(|| {
            let cols = cols.to_vec();
            self.indexes.push(Index {
                cols,
                ..Index::default()
            });
            self.indexes.len() - 1
        })
    }

    /// Bring index `i` up to the rows there are, before it is probed.
    pub fn catch_up(&mut self, i: usize) {
        let from = self.indexes[i].next.len();
        if from == self.flags.len() {
            return;
        }
        let mut ix = std::mem::take(&mut self.indexes[i]);
        ix.next.resize(self.flags.len(), NIL);
        if let Some(prev) = &mut ix.prev {
            prev.resize(self.flags.len(), NIL);
        }
        for r in from as u32..self.slots() {
            // One in a slot of `free` is no row, though one with no flags can be.
            if self.flags[r as usize] != 0 || self.find(self.row(r)) == Some(r) {
                ix.link(&self.data, self.arity, r);
            }
        }
        self.indexes[i] = ix;
    }

    /// Rows matching `key` in index `i`, from any view. The index has to be up to date.
    pub fn probe(&self, i: usize, key: &[Id]) -> impl Iterator<Item = u32> + '_ {
        let ix = &self.indexes[i];
        let same = |&r: &u32| {
            ix.cols
                .iter()
                .zip(key)
                .all(|(&c, &k)| self.data[r as usize * self.arity + c] == k)
        };
        let first = ix.heads.find(ids_hash(key), same).copied();
        std::iter::successors(first, move |&r| {
            Some(ix.next[r as usize]).filter(|&n| n != NIL)
        })
    }
}
