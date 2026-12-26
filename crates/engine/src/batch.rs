//! Running a program over one file's facts after another: rules, their plans and what follows
//! from the rules alone are kept, everything a file added is forgotten before the next.

use crate::eval::Engine;
use crate::ir::Goal;
use crate::rows;
use crate::split::Local;
use crate::store::Id;

/// A local program and the relations to keep of what it derives.
pub struct Batch {
    engine: Engine,
    /// Relation of each export, in the order of `Local::exports`.
    exports: Vec<usize>,
    /// Terms and rows per relation that follow from the rules alone.
    terms: usize,
    rows: Vec<u32>,
    /// Facts in the file the plans were made for.
    planned: usize,
    facts: usize,
}

impl Batch {
    pub fn new(local: Local) -> Result<Batch, String> {
        let mut engine = Engine::from_rules(local.rules)?;
        let exports = local
            .exports
            .iter()
            .map(|(name, arity)| engine.rel(name, *arity))
            .collect();
        engine.first_strata()?;
        // What the rules say outright is there now, and stays.
        let rules = &engine.rules;
        for s in &mut engine.strata {
            s.rules.retain(|&r| !rules[r].body.is_empty());
        }
        let mut b = Batch {
            exports,
            terms: engine.terms.len(),
            rows: vec![],
            planned: 0,
            facts: 0,
            engine,
        };
        b.rows = b.engine.rels.iter().map(|r| r.slots()).collect();
        Ok(b)
    }

    /// The relation facts called `label` go to, or None when no rule reads them.
    pub fn source(&self, label: &str, arity: usize) -> Option<usize> {
        let rel = *self.engine.names.get(&(label.to_string(), arity))?;
        (!self.engine.derived[rel]).then_some(rel)
    }

    pub fn terms(&mut self) -> &mut crate::store::Terms {
        &mut self.engine.terms
    }

    pub fn insert(&mut self, rel: usize, args: &[Id]) {
        if self.engine.rels[rel].insert(args).is_some() {
            self.facts += 1;
        }
    }

    /// What the rules alone export, which holds for every file.
    pub fn constant(&self) -> Vec<u8> {
        rows::encode(&self.engine, &self.exports, &[])
    }

    /// The exports that follow from the facts inserted since the last call, and how many facts
    /// those were. Then forgets both.
    pub fn finish(&mut self) -> Result<(Vec<u8>, usize), String> {
        let n = std::mem::take(&mut self.facts);
        if n == 0 {
            return Ok((vec![], 0));
        }
        // Plans made for a small file can be poor ones for a much larger one.
        if n > 4 * self.planned {
            self.engine.forget_plans();
            self.planned = n;
        }
        self.engine.first_strata()?;
        let out = rows::encode(&self.engine, &self.exports, &self.rows);
        for (r, &keep) in self.engine.rels.iter_mut().zip(&self.rows) {
            r.truncate(keep);
        }
        self.engine.terms.truncate(self.terms);
        Ok((out, n))
    }
}

impl Engine {
    /// Everything the rules derive from the facts present, stratum by stratum.
    pub(crate) fn first_strata(&mut self) -> Result<(), String> {
        (0..self.strata.len()).try_for_each(|s| self.first_stratum(s))
    }

    pub(crate) fn first_stratum(&mut self, s: usize) -> Result<(), String> {
        for a in self.strata[s].aggs.clone() {
            self.refresh(a);
        }
        let mut queue = vec![];
        for r in self.strata[s].rules.clone() {
            if self.starved(r) {
                continue;
            }
            let found = self.derive_all(r);
            self.add(self.rules[r].head, found, &mut queue);
        }
        self.spread(s, queue)
    }

    /// Whether some relation a rule must match has no rows.
    fn starved(&self, rule: usize) -> bool {
        self.rules[rule]
            .body
            .iter()
            .any(|g| matches!(g, Goal::Atom { neg: false, rel, .. } if self.rels[*rel].is_empty()))
    }
}
