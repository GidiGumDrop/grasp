//! Looking through every unit's rows for those that some relation asks for, on every core.
//!
//! Threads look rows up among the terms the engine has. What they find goes into the engine in
//! the order of the units, so its results do not depend on which thread was first.

use crate::demand::{Units, malformed};
use crate::rows::{Blob, Lookup, Set};
use crate::store::{Id, Terms};
use rustc_hash::{FxHashMap, FxHashSet};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Units a thread takes at a time.
const CHUNK: usize = 64;

/// The values one column has to have. Digests rule most rows out before their terms are looked
/// at.
pub(crate) struct Sieve {
    pub col: usize,
    pub digests: Set,
    pub ids: FxHashSet<Id>,
}

/// A relation to read rows into.
pub(crate) struct Target {
    /// Its number in the engine.
    pub rel: usize,
    pub arity: usize,
    pub sieves: Vec<Sieve>,
}

/// What to read of the units.
#[derive(Default)]
pub(crate) struct Wanted {
    pub targets: Vec<Target>,
    /// The targets that rows of each export are for.
    pub of: FxHashMap<usize, Vec<usize>>,
}

/// Rows of consecutive units.
#[derive(Default)]
pub(crate) struct Found {
    /// A target and its row's terms, one after the other.
    pub rows: Vec<u32>,
    /// Terms the engine does not have.
    pub new: Terms,
    lookup: Lookup,
}

/// Call `f` with each unit's bytes and an `R` that a chunk of units shares. Gives the `R`s in
/// the order of the units.
pub(crate) fn each_chunk<R: Default + Send>(
    units: &dyn Units,
    f: impl Fn(&[u8], &mut R) -> Result<(), String> + Sync,
) -> Result<Vec<R>, String> {
    let n = units.count();
    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, R)>, String> {
        let (mut out, mut buf) = (vec![], vec![]);
        loop {
            let chunk = next.fetch_add(1, Ordering::Relaxed);
            let first = chunk * CHUNK;
            if first >= n {
                return Ok(out);
            }
            let mut r = R::default();
            for i in first..n.min(first + CHUNK) {
                f(malformed(units.read(i, &mut buf))?, &mut r)?;
            }
            out.push((chunk, r));
        }
    };
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let mut all = std::thread::scope(|s| {
        let others = 1..cores.min(n.div_ceil(CHUNK));
        let others: Vec<_> = others.map(|_| s.spawn(work)).collect();
        let mut all = work()?;
        for o in others {
            all.extend(o.join().map_err(|_| "reading results failed")??);
        }
        Ok::<_, String>(all)
    })?;
    all.sort_unstable_by_key(|x| x.0);
    Ok(all.into_iter().map(|x| x.1).collect())
}

impl Found {
    /// Add the rows of one unit that are wanted.
    pub fn add(&mut self, bytes: &[u8], wanted: &Wanted, terms: &Terms) -> Option<()> {
        let mut blob = Blob::read(bytes)?;
        let mut open = false;
        let mut row: Vec<u32> = vec![];
        for mut s in std::mem::take(&mut blob.segments) {
            let Some(targets) = wanted.of.get(&s.export) else {
                continue;
            };
            let arity = wanted.targets.get(*targets.first()?)?.arity;
            // A relation without columns can have one row only.
            for _ in 0..if arity == 0 { 1 } else { s.rows } {
                row.clear();
                for _ in 0..arity {
                    row.push(u32::try_from(s.bytes.num()?).ok()?);
                }
                for &t in targets {
                    let sieves = &wanted.targets.get(t)?.sieves;
                    if !may_match(&blob, &row, sieves)? {
                        continue;
                    }
                    // Most units have no row that gets here.
                    if !std::mem::replace(&mut open, true) {
                        self.lookup.open(&blob)?;
                    }
                    if !self.matches(&blob, &row, sieves, terms)? {
                        continue;
                    }
                    self.rows.push(u32::try_from(t).ok()?);
                    for &n in &row {
                        let id = self.lookup.intern(&blob, n, terms, &mut self.new)?;
                        self.rows.push(id);
                    }
                }
            }
        }
        Some(())
    }

    fn matches(&mut self, blob: &Blob, row: &[u32], by: &[Sieve], terms: &Terms) -> Option<bool> {
        for s in by {
            let id = self.lookup.find(blob, *row.get(s.col)?, terms)?;
            if !id.is_some_and(|id| s.ids.contains(&id)) {
                return Some(false);
            }
        }
        Some(true)
    }
}

fn may_match(blob: &Blob, row: &[u32], by: &[Sieve]) -> Option<bool> {
    for s in by {
        if !blob.may_be_in(*row.get(s.col)?, &s.digests)? {
            return Some(false);
        }
    }
    Some(true)
}
