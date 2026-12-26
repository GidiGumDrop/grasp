//! Evaluating rules over rows that stay where they are until some rule needs them.
//!
//! What units export is mostly rows no rule will match: every call site, say, for a rule that
//! joins them with the few sites of one kind. So a relation is read for each goal that uses it,
//! once the relations that goal joins with are complete, and of its rows only those are kept
//! whose values are in them. Goals wait for each other in rounds, each a pass over all units.

use crate::eval::Engine;
use crate::ir::Goal;
use crate::pat::Pat;
use crate::rows::{Blob, Digests, adopt, settled};
use crate::scan::{Found, Sieve, Target, Wanted, each_chunk};
use crate::store::{Id, NEW};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeSet;

/// Where rows made by `Batch` are.
pub trait Units: Sync {
    fn count(&self) -> usize;

    /// The rows of one unit, which `buf` may hold.
    fn read<'a>(&'a self, unit: usize, buf: &'a mut Vec<u8>) -> Option<&'a [u8]>;
}

/// The rows of one split's units, with the relations they are of.
pub struct Input<'a> {
    pub exports: &'a [(String, usize)],
    pub units: &'a dyn Units,
}

/// Rows of the relation have to have, in column `col`, a value that is in column `of` of `rel`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Filter {
    col: usize,
    rel: usize,
    of: usize,
}

/// A relation to read rows into.
struct Load {
    from: usize,
    to: usize,
    filters: Vec<Filter>,
    round: usize,
    /// The rules that read it.
    rules: Vec<usize>,
}

/// When everything is read and evaluated.
struct Schedule {
    loads: Vec<Load>,
    /// The load of a relation with given filters.
    shared: FxHashMap<(usize, Vec<Filter>), usize>,
    /// The round each stratum is evaluated in.
    strata: Vec<usize>,
    /// The first round each relation is complete in.
    ready: Vec<usize>,
}

impl Schedule {
    fn add(&mut self, from: usize, to: usize, filters: Vec<Filter>, round: usize) -> usize {
        let n = self.loads.len();
        self.shared.insert((from, filters.clone()), n);
        self.loads.push(Load {
            from,
            to,
            filters,
            round,
            rules: vec![],
        });
        n
    }
}

pub(crate) fn malformed<T>(x: Option<T>) -> Result<T, String> {
    x.ok_or_else(|| "saved results cannot be read".to_string())
}

impl Engine {
    /// Evaluate the rules over `inputs` and the facts staged before. All rows of the relations
    /// in `outputs` and of those with at most `small` rows are read, of others only what can
    /// matter.
    pub fn evaluate(
        &mut self,
        inputs: &[Input],
        outputs: &[(String, usize)],
        small: u64,
    ) -> Result<(), String> {
        let rels: Vec<Vec<usize>> = inputs
            .iter()
            .map(|i| i.exports.iter().map(|(n, a)| self.rel(n, *a)).collect())
            .collect();
        self.stratum_of.resize(self.rels.len(), usize::MAX);
        let mut sizes: FxHashMap<usize, u64> = rels.iter().flatten().map(|&r| (r, 0)).collect();
        for (input, rels) in inputs.iter().zip(&rels) {
            let parts = each_chunk(input.units, |bytes, n: &mut Vec<u64>| {
                n.resize(rels.len(), 0);
                for s in malformed(Blob::read(bytes))?.segments {
                    *malformed(n.get_mut(s.export))? += s.rows;
                }
                Ok(())
            })?;
            for part in parts {
                for (rel, n) in rels.iter().zip(part) {
                    *sizes.entry(*rel).or_default() += n;
                }
            }
        }
        let whole: FxHashSet<usize> = outputs.iter().map(|(n, a)| self.rel(n, *a)).collect();
        self.stratum_of.resize(self.rels.len(), usize::MAX);
        let Schedule {
            loads,
            strata,
            ready,
            ..
        } = self.schedule(&sizes, |r| whole.contains(&r) || sizes[&r] <= small);

        let rounds = strata.iter().chain(loads.iter().map(|l| &l.round)).max();
        for round in 0..=rounds.copied().unwrap_or(0) {
            let now: Vec<&Load> = loads
                .iter()
                .filter(|l| l.round == round && self.wanted(l, &ready, &whole))
                .collect();
            if !now.is_empty() {
                for (input, rels) in inputs.iter().zip(&rels) {
                    self.read(input.units, rels, &now)?;
                }
            }
            for s in (0..strata.len()).filter(|&s| strata[s] == round) {
                self.first_stratum(s)?;
            }
        }
        self.settle();
        Ok(())
    }

    /// Whether some rule that reads what `l` loads can still derive something.
    fn wanted(&self, l: &Load, ready: &[usize], whole: &FxHashSet<usize>) -> bool {
        let empty = |rel: usize| ready[rel] <= l.round && self.rels[rel].is_empty();
        let alive = |&r: &usize| {
            !self.rules[r].body.iter().any(
                |g| matches!(g, Goal::Atom { neg: false, rel, .. } if *rel != l.to && empty(*rel)),
            )
        };
        whole.contains(&l.to) || l.rules.iter().any(alive)
    }

    /// Give each goal that reads a relation in `sizes` a relation of its own, and find when to
    /// read what. Goals that would read the same share one.
    fn schedule(
        &mut self,
        sizes: &FxHashMap<usize, u64>,
        small: impl Fn(usize) -> bool,
    ) -> Schedule {
        let mut plan = self.read_whole(sizes, small);
        for s in 0..self.strata.len() {
            for r in self.strata[s].rules.clone() {
                for g in self.source_goals(r, sizes) {
                    self.divert(r, g, sizes, &mut plan);
                }
            }
            let round = self.round_of(s, &plan.ready);
            plan.strata[s] = round;
            for rel in 0..plan.ready.len() {
                if self.stratum_of[rel] == s {
                    plan.ready[rel] = round + 1;
                }
            }
        }
        plan
    }

    /// What is read whole, before anything is evaluated: a relation some goal needs all of
    /// serves the others too.
    fn read_whole(&self, sizes: &FxHashMap<usize, u64>, small: impl Fn(usize) -> bool) -> Schedule {
        let mut whole: BTreeSet<usize> = sizes.keys().copied().filter(|&r| small(r)).collect();
        for r in 0..self.rules.len() {
            for g in self.source_goals(r, sizes) {
                if let Goal::Atom { rel, .. } = self.rules[r].body[g]
                    && self.filters(r, g, sizes).is_empty()
                {
                    whole.insert(rel);
                }
            }
        }
        let mut plan = Schedule {
            loads: vec![],
            shared: FxHashMap::default(),
            strata: vec![0; self.strata.len()],
            ready: vec![0; self.rels.len()],
        };
        for rel in whole {
            plan.ready[rel] = 1;
            plan.add(rel, rel, vec![], 0);
        }
        plan
    }

    /// Make a goal read a relation that holds only what it can match, if its own is not read
    /// whole.
    fn divert(
        &mut self,
        rule: usize,
        goal: usize,
        sizes: &FxHashMap<usize, u64>,
        plan: &mut Schedule,
    ) {
        let Goal::Atom { rel: from, .. } = self.rules[rule].body[goal] else {
            return;
        };
        let filters = match plan.shared.contains_key(&(from, vec![])) {
            true => vec![],
            false => self.filters(rule, goal, sizes),
        };
        let found = plan.shared.get(&(from, filters.clone())).copied();
        let i = found.unwrap_or_else(|| {
            let label = format!("{} from {}", self.labels[from], plan.loads.len());
            let to = self.rel(&label, self.rels[from].arity);
            self.stratum_of.push(usize::MAX);
            let round = filters.iter().map(|f| plan.ready[f.rel]).max().unwrap_or(0);
            plan.ready.push(round + 1);
            plan.add(from, to, filters, round)
        });
        plan.loads[i].rules.push(rule);
        if let Goal::Atom { rel, .. } = &mut self.rules[rule].body[goal] {
            *rel = plan.loads[i].to;
        }
    }

    /// The first round in which all that a stratum reads of others is there.
    fn round_of(&self, s: usize, ready: &[usize]) -> usize {
        let reads = self.strata[s]
            .rules
            .iter()
            .flat_map(|&r| &self.rules[r].body);
        let aggs = self.strata[s].aggs.iter().map(|&a| self.aggs[a].elems);
        reads
            .filter_map(|g| match g {
                Goal::Atom { rel, .. } => Some(*rel),
                Goal::Agg { agg, .. } => Some(self.aggs[*agg].rel),
                Goal::Cmp(..) => None,
            })
            .chain(aggs)
            .filter(|&rel| self.stratum_of[rel] != s)
            // Rows read in a round, and strata before this one, are there in that round.
            .map(|rel| ready[rel].saturating_sub(1))
            .max()
            .unwrap_or(0)
    }

    /// The goals of a rule that read a relation in `sizes`, smallest first.
    fn source_goals(&self, rule: usize, sizes: &FxHashMap<usize, u64>) -> Vec<usize> {
        let mut out: Vec<(u64, usize)> = vec![];
        for (g, goal) in self.rules[rule].body.iter().enumerate() {
            if let Goal::Atom { rel, .. } = goal
                && let Some(&n) = sizes.get(rel)
            {
                out.push((n, g));
            }
        }
        out.sort_unstable();
        out.into_iter().map(|(_, g)| g).collect()
    }

    /// What a goal's rows have to be in: every column whose variable another goal gives a value
    /// to, if that goal's relation is complete before this one's is read.
    fn filters(&self, rule: usize, goal: usize, sizes: &FxHashMap<usize, u64>) -> Vec<Filter> {
        let r = &self.rules[rule];
        let Goal::Atom {
            rel: from, args, ..
        } = &r.body[goal]
        else {
            return vec![];
        };
        let size = sizes.get(from).map(|&n| (n, goal));
        let mut out = vec![];
        for (g, other) in r.body.iter().enumerate() {
            let Goal::Atom {
                neg: false,
                rel,
                args: theirs,
            } = other
            else {
                continue;
            };
            let first = match sizes.get(rel) {
                Some(&n) => Some((n, g)) < size,
                None if self.derived[*rel] => self.stratum_of[*rel] < self.stratum_of[r.head],
                // Given before the rules were run, or read into for a goal looked at before.
                None => g != goal,
            };
            if !first {
                continue;
            }
            for (col, a) in args.iter().enumerate() {
                let Pat::Var(_) = a else { continue };
                if let Some(of) = theirs.iter().position(|t| t == a) {
                    out.push(Filter { col, rel: *rel, of });
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    fn sieve(&self, f: &Filter, digests: &mut Digests) -> Sieve {
        let rel = &self.rels[f.rel];
        let there = (0..rel.slots()).filter(|&r| rel.has(r, NEW));
        let ids: FxHashSet<Id> = there.map(|r| rel.row(r)[f.of]).collect();
        Sieve {
            col: f.col,
            digests: digests.set(ids.iter().copied(), &self.terms),
            ids,
        }
    }

    /// Read the rows `loads` ask for, all in one pass.
    fn read(&mut self, units: &dyn Units, rels: &[usize], loads: &[&Load]) -> Result<(), String> {
        let mut digests = Digests::default();
        let mut wanted = Wanted::default();
        for (i, l) in loads.iter().enumerate() {
            for (export, _) in rels.iter().enumerate().filter(|(_, r)| **r == l.from) {
                wanted.of.entry(export).or_default().push(i);
            }
            let sieves = l.filters.iter().map(|f| self.sieve(f, &mut digests));
            wanted.targets.push(Target {
                rel: l.to,
                arity: self.rels[l.to].arity,
                sieves: sieves.collect(),
            });
        }
        let terms = &self.terms;
        let found = each_chunk(units, |bytes, out: &mut Found| {
            malformed(out.add(bytes, &wanted, terms))
        })?;
        let mut ids = vec![];
        for part in found {
            let new = malformed(adopt(&mut self.terms, &part.new))?;
            let mut rest = &part.rows[..];
            while let [t, after @ ..] = rest {
                let to = &wanted.targets[*t as usize];
                let (row, after) = after.split_at(to.arity);
                rest = after;
                ids.clear();
                for &id in row {
                    ids.push(malformed(settled(id, &new))?);
                }
                self.rels[to.rel].insert(&ids);
            }
        }
        Ok(())
    }
}
