//! The strata rules are evaluated in: a relation is complete before anything reads it through
//! negation or an aggregate.

use crate::eval::Engine;
use crate::ir::{Goal, Stratum};
use rustc_hash::FxHashSet;

impl Engine {
    /// What each derived relation reads, and whether through negation or an aggregate.
    fn edges(&self) -> Vec<(usize, usize, bool, usize)> {
        let mut out = vec![];
        for r in &self.rules {
            for g in &r.body {
                match g {
                    Goal::Atom { neg, rel, .. } => out.push((r.head, *rel, *neg, r.line)),
                    Goal::Agg { agg, .. } => out.push((r.head, self.aggs[*agg].rel, true, r.line)),
                    Goal::Cmp(..) => {}
                }
            }
        }
        for a in &self.aggs {
            out.push((a.rel, a.elems, true, a.line));
        }
        out
    }

    /// What to call `rel` in a message: an aggregate has no name of its own, but the predicate that
    /// it is read for does.
    fn said(&self, mut rel: usize, edges: &[(usize, usize, bool, usize)]) -> &str {
        while self.labels[rel].starts_with("agg ") {
            match edges.iter().find(|(_, read, ..)| *read == rel) {
                Some((head, ..)) => rel = *head,
                None => break,
            }
        }
        &self.labels[rel]
    }

    pub(crate) fn stratify(&mut self) -> Result<(), String> {
        // Relax levels: a relation is at least as high as what it reads, strictly higher than
        // what it negates or aggregates.
        let n = self.rels.len();
        let edges = self.edges();
        let mut level = vec![0usize; n];
        loop {
            let mut changed = false;
            for &(head, rel, strict, line) in &edges {
                let want = level[rel] + strict as usize;
                if level[head] < want {
                    level[head] = want;
                    changed = true;
                    if want > n {
                        let name = self.said(head, &edges).trim_start_matches("any ");
                        return Err(format!(
                            "line {line}: `{name}` depends on its own negation or aggregate: rules must be stratified"
                        ));
                    }
                }
            }
            if !changed {
                break;
            }
        }
        // Split each level into strongly connected components, so only true recursion iterates.
        let mut reads = vec![FxHashSet::default(); n];
        for &(head, rel, _, _) in &edges {
            reads[head].insert(rel);
        }
        let reach: Vec<FxHashSet<usize>> = (0..n)
            .map(|s| {
                let (mut seen, mut todo) = (FxHashSet::from_iter([s]), vec![s]);
                while let Some(x) = todo.pop() {
                    for &y in &reads[x] {
                        if seen.insert(y) {
                            todo.push(y);
                        }
                    }
                }
                seen
            })
            .collect();
        let mut heads: Vec<usize> = (0..n).filter(|&i| self.derived[i]).collect();
        // Whatever a relation reads reaches strictly less, unless both are in one component.
        heads.sort_by_key(|&i| (reach[i].len(), i));
        self.stratum_of = vec![usize::MAX; n];
        for &h in &heads {
            if self.stratum_of[h] != usize::MAX {
                continue;
            }
            let s = self.strata.len();
            for &o in &heads {
                if reach[h].contains(&o) && reach[o].contains(&h) {
                    self.stratum_of[o] = s;
                }
            }
            self.strata.push(Stratum {
                rules: (0..self.rules.len())
                    .filter(|&r| self.stratum_of[self.rules[r].head] == s)
                    .collect(),
                aggs: (0..self.aggs.len())
                    .filter(|&a| self.stratum_of[self.aggs[a].rel] == s)
                    .collect(),
            });
        }
        Ok(())
    }
}
