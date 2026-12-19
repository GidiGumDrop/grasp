//! Indexed relations with OLD/NEW views for incremental maintenance.

use crate::store::Id;
use hashbrown::HashTable;
use rustc_hash::FxHasher;
use std::hash::Hasher;

/// Row was present before the current update / is present now.
pub const OLD: u8 = 1;
pub const NEW: u8 = 2;
const NIL: u32 = u32::MAX;

/// Rows sharing a key form a doubly linked list through `next`/`prev`.
struct Index {
    cols: Vec<usize>,
    heads: HashTable<u32>,
    next: Vec<u32>,
    prev: Vec<u32>,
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

impl Index {
    fn link(&mut self, data: &[Id], arity: usize, row: u32) {
        let r = row as usize;
        if self.next.len() <= r {
            self.next.resize(r + 1, NIL);
            self.prev.resize(r + 1, NIL);
        }
        (self.next[r], self.prev[r]) = (NIL, NIL);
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
                prev[*head as usize] = row;
                *head = row;
            }
            None => {
                heads.insert_unique(h, row, |&o| key_hash(data, arity, o, cols));
            }
        }
    }

    fn unlink(&mut self, data: &[Id], arity: usize, row: u32) {
        let (n, p) = (self.next[row as usize], self.prev[row as usize]);
        if n != NIL {
            self.prev[n as usize] = p;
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

    pub fn row(&self, r: u32) -> &[Id] {
        &self.data[r as usize * self.arity..][..self.arity]
    }

    pub fn has(&self, r: u32, view: u8) -> bool {
        self.flags[r as usize] & view != 0
    }

    pub fn find(&self, tuple: &[Id]) -> Option<u32> {
        self.table
            .find(ids_hash(tuple), |&r| self.row(r) == tuple)
            .copied()
    }

    pub fn rows(&self, view: u8) -> impl Iterator<Item = u32> + '_ {
        (0..self.flags.len() as u32).filter(move |&r| self.has(r, view))
    }

    /// Make `tuple` present now. Returns its row if it was absent.
    pub fn insert(&mut self, tuple: &[Id]) -> Option<u32> {
        if let Some(r) = self.find(tuple) {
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
        self.table.insert_unique(ids_hash(tuple), r, |&o| {
            ids_hash(&data[o as usize * arity..][..arity])
        });
        for ix in &mut self.indexes {
            ix.link(data, arity, r);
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
                    ix.unlink(&self.data, arity, r);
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

    /// Position of the index on `cols`, built on first use.
    pub fn index(&mut self, cols: &[usize]) -> usize {
        if let Some(i) = self.indexes.iter().position(|ix| ix.cols == cols) {
            return i;
        }
        let mut ix = Index {
            cols: cols.to_vec(),
            heads: HashTable::new(),
            next: vec![],
            prev: vec![],
        };
        let live: Vec<u32> = self.table.iter().copied().collect();
        for r in live {
            ix.link(&self.data, self.arity, r);
        }
        self.indexes.push(ix);
        self.indexes.len() - 1
    }

    /// Rows matching `key` in index `i`, from any view.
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
