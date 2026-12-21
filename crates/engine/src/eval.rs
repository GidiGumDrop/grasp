//! Stratified evaluation, kept up to date by delete-and-rederive.
//!
//! An update first retracts every conclusion that used something now gone, then
//! restores those still provable another way, then adds new conclusions. Strata are
//! processed in dependency order, so a negated relation is final before it is read.

use crate::ir::{Aggregate, Goal, Rule, Stratum};
use crate::pat::UNSET;
use crate::plan::{Plan, Start};
use crate::read;
use crate::run::Run;
use crate::store::{Id, NEW, OLD, Rel, Terms};
use rustc_hash::FxHashMap;
use std::rc::Rc;

#[derive(Default)]
pub struct Engine {
    pub terms: Terms,
    pub(crate) names: FxHashMap<(String, usize), usize>,
    pub(crate) labels: Vec<String>,
    pub(crate) rels: Vec<Rel>,
    pub(crate) derived: Vec<bool>,
    pub(crate) rules: Vec<Rule>,
    pub(crate) aggs: Vec<Aggregate>,
    /// Rules and aggregates of each stratum, in evaluation order.
    pub(crate) strata: Vec<Stratum>,
    pub(crate) stratum_of: Vec<usize>,
    pub(crate) plans: FxHashMap<(usize, Start), Rc<Plan>>,
    pub(crate) distinct: FxHashMap<(usize, usize), f64>,
    pub(crate) frequency: FxHashMap<(usize, usize, Id), f64>,
    pub(crate) loaded: bool,
}

impl Engine {
    pub fn new(text: &str) -> Result<Self, String> {
        let mut e = Engine::default();
        for r in read::parse(text)? {
            e.compile(r)?;
        }
        for r in 0..e.rules.len() {
            e.derived[e.rules[r].head] = true;
        }
        for r in 0..e.rules.len() {
            e.plan(r, Start::Nothing)?; // reports unsafe rules up front
        }
        e.stratify()?;
        e.forget_plans();
        Ok(e)
    }

    /// Head tuples `rule` derives in `view`, given the tuple its start matched.
    fn derive(
        &mut self,
        rule: usize,
        start: Start,
        tuple: &[Id],
        view: u8,
        once: bool,
    ) -> (usize, Vec<Id>) {
        let plan = self
            .plan(rule, start)
            .expect("checked when the rules were loaded");
        let r = &self.rules[rule];
        let (mut env, mut trail) = (vec![UNSET; r.names.len()], vec![]);
        if !plan
            .first
            .iter()
            .all(|&c| plan.given[c].unify(tuple[c], &mut self.terms, &mut env, &mut trail))
        {
            return (0, vec![]);
        }
        let mut run = Run {
            rels: &self.rels,
            terms: &mut self.terms,
            aggs: &self.aggs,
            ops: &plan.ops,
            head: &r.args,
            given: tuple,
            view,
            env,
            trail: Vec::with_capacity(r.names.len()),
            out: vec![],
            count: 0,
            once,
        };
        run.go(0);
        (run.count, run.out)
    }

    /// Goals of this stratum's rules that read relation `rel` positively.
    fn readers(&self, stratum: usize, rel: usize) -> Vec<(usize, usize)> {
        let mut out = vec![];
        for &r in &self.strata[stratum].rules {
            for (g, goal) in self.rules[r].body.iter().enumerate() {
                if matches!(goal, Goal::Atom { neg: false, rel: x, .. } if *x == rel) {
                    out.push((r, g));
                }
            }
        }
        out
    }

    /// Goals fed by a finished relation, with changed rows flattened by arity.
    fn changes(
        &self,
        stratum: usize,
        deleting: bool,
    ) -> Vec<(usize, usize, usize, usize, Vec<Id>)> {
        let mut out = vec![];
        for &r in &self.strata[stratum].rules {
            for (g, goal) in self.rules[r].body.iter().enumerate() {
                let (neg, rel) = match goal {
                    Goal::Atom { neg, rel, .. } => (*neg, *rel),
                    Goal::Agg { agg, .. } => {
                        let a = &self.aggs[*agg];
                        if !self.rels[a.rel].touched.is_empty() {
                            let (arity, flat) = a.changes(&self.rels, deleting);
                            if !flat.is_empty() {
                                let count = flat.len() / arity;
                                out.push((r, g, arity, count, flat));
                            }
                        }
                        continue;
                    }
                    Goal::Cmp(..) => continue,
                };
                let x = &self.rels[rel];
                if self.stratum_of[rel] == stratum || x.touched.is_empty() {
                    continue;
                }
                let want = if deleting != neg {
                    (true, false)
                } else {
                    (false, true)
                };
                let mut rows: Vec<u32> = x
                    .touched
                    .iter()
                    .copied()
                    .filter(|&t| (x.has(t, OLD), x.has(t, NEW)) == want)
                    .collect();
                rows.sort_unstable();
                rows.dedup();
                if !rows.is_empty() {
                    let arity = x.arity;
                    let mut flat = Vec::with_capacity(rows.len() * arity);
                    for &t in &rows {
                        flat.extend_from_slice(x.row(t));
                    }
                    out.push((r, g, arity, rows.len(), flat));
                }
            }
        }
        out
    }

    fn add(&mut self, rel: usize, (n, flat): (usize, Vec<Id>), queue: &mut Vec<(usize, u32)>) {
        let a = self.rels[rel].arity;
        for i in 0..n {
            if let Some(row) = self.rels[rel].insert(&flat[i * a..(i + 1) * a]) {
                queue.push((rel, row));
            }
        }
    }

    fn drop(&mut self, rel: usize, (n, flat): (usize, Vec<Id>), queue: &mut Vec<(usize, u32)>) {
        let a = self.rels[rel].arity;
        for i in 0..n {
            if let Some(row) = self.rels[rel].find(&flat[i * a..(i + 1) * a])
                && self.rels[rel].remove(row)
            {
                queue.push((rel, row));
            }
        }
    }

    fn spread(&mut self, s: usize, mut queue: Vec<(usize, u32)>) {
        while let Some((rel, row)) = queue.pop() {
            let readers = self.readers(s, rel);
            if readers.is_empty() {
                continue;
            }
            let t = self.rels[rel].row(row).to_vec();
            for (r, g) in readers {
                let found = self.derive(r, Start::Goal(g), &t, NEW, false);
                self.add(self.rules[r].head, found, &mut queue);
            }
        }
    }

    fn first_load(&mut self) {
        for s in 0..self.strata.len() {
            for a in self.strata[s].aggs.clone() {
                self.refresh(a);
            }
            let mut queue = vec![];
            for r in self.strata[s].rules.clone() {
                let found = self.derive(r, Start::Nothing, &[], NEW, false);
                self.add(self.rules[r].head, found, &mut queue);
            }
            self.spread(s, queue);
        }
        // These plans were chosen while relations were still filling up.
        self.forget_plans();
        self.loaded = true;
    }

    fn maintain(&mut self, s: usize) {
        for a in self.strata[s].aggs.clone() {
            self.refresh(a);
        }
        let mut gone: Vec<(usize, u32)> = vec![];
        let mut queue = vec![];
        for (r, g, arity, count, flat) in self.changes(s, true) {
            for i in 0..count {
                let t = &flat[i * arity..(i + 1) * arity];
                let found = self.derive(r, Start::Goal(g), t, OLD, false);
                self.drop(self.rules[r].head, found, &mut queue);
            }
        }
        while let Some((rel, row)) = queue.pop() {
            gone.push((rel, row));
            let t = self.rels[rel].row(row).to_vec();
            for (r, g) in self.readers(s, rel) {
                let found = self.derive(r, Start::Goal(g), &t, OLD, false);
                self.drop(self.rules[r].head, found, &mut queue);
            }
        }
        for (rel, row) in gone {
            let t = self.rels[rel].row(row).to_vec();
            let rules: Vec<usize> = self.strata[s]
                .rules
                .iter()
                .copied()
                .filter(|&r| self.rules[r].head == rel)
                .collect();
            if rules
                .into_iter()
                .any(|r| self.derive(r, Start::Head, &t, NEW, true).0 > 0)
            {
                self.add(rel, (1, t), &mut queue);
            }
        }
        for (r, g, arity, count, flat) in self.changes(s, false) {
            for i in 0..count {
                let t = &flat[i * arity..(i + 1) * arity];
                let found = self.derive(r, Start::Goal(g), t, NEW, false);
                self.add(self.rules[r].head, found, &mut queue);
            }
        }
        self.spread(s, queue);
    }

    /// Queue one source fact for the next `commit`.
    pub fn stage(&mut self, fact: &str, present: bool, buf: &mut Vec<Id>) -> Result<(), String> {
        let name = read::fact(fact, &mut self.terms, buf)?;
        let rel = self.rel(&name, buf.len());
        self.stage_rel(rel, &name, present, buf)
    }

    /// Resolve a source relation id once so callers can stage many rows without name hashing.
    pub fn source_rel(&mut self, pred: &str, is_was: bool, arity: usize) -> Result<usize, String> {
        let name;
        let label = if is_was {
            name = crate::syntax::was(pred);
            name.as_str()
        } else {
            pred
        };
        let rel = self.rel(label, arity);
        if self.derived[rel] {
            return Err(format!(
                "`{label}` is derived by rules and cannot be given as a fact"
            ));
        }
        if self.stratum_of.len() < self.rels.len() {
            self.stratum_of.resize(self.rels.len(), usize::MAX);
        }
        Ok(rel)
    }

    /// Insert a tuple directly into a relation returned by `source_rel`.
    pub fn insert_rel(&mut self, rel: usize, args: &[Id]) {
        self.rels[rel].insert(args);
    }

    /// Total rows across all non-derived (source) relations.
    pub fn source_fact_count(&self) -> usize {
        self.rels
            .iter()
            .enumerate()
            .filter(|(i, _)| !self.derived[*i])
            .map(|(_, r)| r.len())
            .sum()
    }

    fn stage_rel(
        &mut self,
        rel: usize,
        name: &str,
        present: bool,
        args: &[Id],
    ) -> Result<(), String> {
        if self.derived[rel] {
            return Err(format!(
                "`{name}` is derived by rules and cannot be given as a fact"
            ));
        }
        if self.stratum_of.len() < self.rels.len() {
            self.stratum_of.resize(self.rels.len(), usize::MAX);
        }
        if present {
            self.rels[rel].insert(args);
        } else if let Some(row) = self.rels[rel].find(args) {
            self.rels[rel].remove(row);
        }
        Ok(())
    }

    /// Drop staged facts after an error, leaving the last committed state.
    pub fn rollback(&mut self) {
        for r in &mut self.rels {
            for t in r.touched.clone() {
                if r.has(t, OLD) && !r.has(t, NEW) {
                    let row = r.row(t).to_vec();
                    r.insert(&row);
                } else if !r.has(t, OLD) && r.has(t, NEW) {
                    r.remove(t);
                }
            }
            r.commit();
        }
    }

    pub fn commit(&mut self) {
        if self.loaded {
            for s in 0..self.strata.len() {
                self.maintain(s);
            }
        } else {
            self.first_load();
        }
        self.rels.iter_mut().for_each(Rel::commit);
    }

    pub fn rows(&self, name: &str, arity: usize) -> Vec<&[Id]> {
        match self.names.get(&(name.to_string(), arity)) {
            Some(&i) => self.rels[i]
                .rows(NEW)
                .map(|r| self.rels[i].row(r))
                .collect(),
            None => vec![],
        }
    }

    /// Every conclusion, in clingo's syntax.
    pub fn model(&self) -> Vec<String> {
        let mut out = vec![];
        for (i, r) in self.rels.iter().enumerate() {
            // Helper relations (`any ..`, `agg ..`) have a space in their names.
            if !self.derived[i] || self.labels[i].contains(' ') {
                continue;
            }
            for row in r.rows(NEW) {
                let mut s = self.labels[i].clone();
                self.terms.show_args(r.row(row), &mut s);
                out.push(s);
            }
        }
        out
    }
}
