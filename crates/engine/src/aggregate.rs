//! Aggregate values: computed per group from the element rows, recomputed for the groups an
//! update touched. A group's value is one row; an empty group has none and reads as `empty`.

use crate::eval::Engine;
use crate::ir::Aggregate;
use crate::store::{Id, NEW, OLD, Rel, Term, Terms};
use crate::syntax::AggFun;

impl Aggregate {
    /// Bring what a value is looked up through up to date.
    pub fn catch_up(&self, rels: &mut [Rel]) {
        for (rel, index) in [(self.rel, self.by_group), (self.elems, self.elems_by_group)] {
            if let Some(i) = index {
                rels[rel].catch_up(i);
            }
        }
    }

    /// The value stored for a group in `view`, or the value of an empty group.
    pub fn value(&self, rels: &[Rel], key: &[Id], view: u8) -> Id {
        let r = &rels[self.rel];
        let row = match self.by_group {
            Some(ix) => r.probe(ix, key).find(|&x| r.has(x, view)),
            None => r.rows(view).next(),
        };
        row.map_or(self.empty, |x| r.row(x)[self.group])
    }

    /// A group's value from its element rows in `view`; None if it has none.
    fn compute(&self, rels: &[Rel], terms: &mut Terms, key: &[Id], view: u8) -> Option<Id> {
        let e = &rels[self.elems];
        let rows: Vec<u32> = match self.elems_by_group {
            Some(ix) => e.probe(ix, key).filter(|&x| e.has(x, view)).collect(),
            None => e.rows(view).collect(),
        };
        if rows.is_empty() {
            return None;
        }
        // Rows are distinct tuples; the first tuple element sits after the group and the length.
        let first = rows.iter().map(|&x| e.row(x)[self.group + 1]);
        Some(match self.fun {
            AggFun::Count => terms.intern_int(rows.len() as i32 as i64),
            AggFun::Sum => {
                let mut total: i32 = 0;
                for w in first {
                    if let Term::Int(n) = terms.get(w) {
                        total = total.wrapping_add(n as i32);
                    }
                }
                terms.intern_int(total.into())
            }
            AggFun::Min => first.min_by(|&a, &b| terms.cmp(a, b)).expect("not empty"),
            AggFun::Max => first.max_by(|&a, &b| terms.cmp(a, b)).expect("not empty"),
        })
    }

    /// Groups with element rows (all of them), or whose element rows this update changed.
    fn groups(&self, rels: &[Rel], all: bool) -> Vec<Vec<Id>> {
        let e = &rels[self.elems];
        let mut keys: Vec<Vec<Id>> = if all {
            e.rows(NEW)
                .map(|x| e.row(x)[..self.group].to_vec())
                .collect()
        } else {
            e.touched
                .iter()
                .map(|&t| e.row(t)[..self.group].to_vec())
                .collect()
        };
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// For each group whose value changed, flattened rows of length `self.group + 1`:
    /// the group followed by its old value (`deleting`) or new value, empty groups included.
    pub fn changes(&self, rels: &[Rel], deleting: bool) -> (usize, Vec<Id>) {
        let r = &rels[self.rel];
        let mut keys: Vec<&[Id]> = r.touched.iter().map(|&t| &r.row(t)[..self.group]).collect();
        keys.sort_unstable();
        keys.dedup();
        let arity = self.group + 1;
        let mut out = Vec::with_capacity(keys.len() * arity);
        for key in keys {
            let (old, new) = (self.value(rels, key, OLD), self.value(rels, key, NEW));
            if old != new {
                out.extend_from_slice(key);
                out.push(if deleting { old } else { new });
            }
        }
        (arity, out)
    }
}

impl Engine {
    /// Bring the values of aggregate `a` up to date: every group on first load, else those touched.
    pub(crate) fn refresh(&mut self, a: usize) {
        self.aggs[a].catch_up(&mut self.rels);
        for key in self.aggs[a].groups(&self.rels, !self.loaded) {
            let agg = &self.aggs[a];
            let old = agg.compute(&self.rels, &mut self.terms, &key, OLD);
            let new = agg.compute(&self.rels, &mut self.terms, &key, NEW);
            if old == new {
                continue;
            }
            let rel = &mut self.rels[agg.rel];
            let mut row = key;
            if let Some(o) = old {
                row.push(o);
                if let Some(x) = rel.find(&row) {
                    rel.remove(x);
                }
                row.pop();
            }
            if let Some(n) = new {
                row.push(n);
                rel.insert(&row);
            }
        }
        self.aggs[a].catch_up(&mut self.rels);
    }
}
