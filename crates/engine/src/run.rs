//! Running a plan: depth first, one binding at a time, against one view of the relations.

use crate::ir::Aggregate;
use crate::pat::{Env, Pat, UNSET};
use crate::plan::Op;
use crate::store::{Id, Rel, Terms};
use crate::syntax::Cmp;

pub struct Run<'a> {
    pub rels: &'a [Rel],
    pub terms: &'a mut Terms,
    pub aggs: &'a [Aggregate],
    pub ops: &'a [Op],
    pub head: &'a [Pat],
    /// The tuple the plan started from, for `Given` checks.
    pub given: &'a [Id],
    pub view: u8,
    pub env: Env,
    /// Head tuples found, flattened, and how many.
    pub out: Vec<Id>,
    pub count: usize,
    /// Stop at the first result, without building it.
    pub once: bool,
}

impl Run<'_> {
    /// Returns true to stop the search.
    pub fn go(&mut self, i: usize) -> bool {
        let (ops, rels) = (self.ops, self.rels);
        let Some(op) = ops.get(i) else {
            return self.emit();
        };
        match op {
            Op::Filter(c, a, b) => {
                // A constructed term that exists nowhere else still has to compare correctly.
                let (Some(a), Some(b)) = (
                    a.build(self.terms, &self.env),
                    b.build(self.terms, &self.env),
                ) else {
                    return false;
                };
                let o = self.terms.cmp(a, b);
                let hit = match c {
                    Cmp::Eq => o.is_eq(),
                    Cmp::Ne => o.is_ne(),
                    Cmp::Lt => o.is_lt(),
                    Cmp::Le => o.is_le(),
                    Cmp::Gt => o.is_gt(),
                    Cmp::Ge => o.is_ge(),
                };
                hit && self.go(i + 1)
            }
            Op::Exists { rel, args, neg } => {
                let (mut key, mut missing) = (Vec::with_capacity(args.len()), false);
                for p in args {
                    match p.lookup(self.terms, &self.env) {
                        Err(_) => return false,
                        Ok(Some(id)) => key.push(id),
                        Ok(None) => missing = true,
                    }
                }
                let r = &rels[*rel];
                let found = !missing && r.find(&key).is_some_and(|x| r.has(x, self.view));
                found != *neg && self.go(i + 1)
            }
            Op::Let { pat, value } => match value.build(self.terms, &self.env) {
                Some(v) => self.bind(pat, v, i),
                None => false,
            },
            Op::Given { col, pat } => self.bind(pat, self.given[*col], i),
            Op::Agg { agg, key, out } => {
                let key: Vec<Id> = key
                    .iter()
                    .map(|p| match p {
                        Pat::Var(v) => self.env[*v],
                        Pat::Id(id) => *id,
                        _ => unreachable!("a group is variables"),
                    })
                    .collect();
                let value = self.aggs[*agg].value(rels, &key, self.view);
                self.bind(out, value, i)
            }
            Op::Join {
                rel,
                index,
                key,
                bind,
                ..
            } => {
                let r = &rels[*rel];
                match index {
                    None => {
                        for row in r.rows(self.view) {
                            if self.row(r, row, bind, i) {
                                return true;
                            }
                        }
                    }
                    Some(ix) => {
                        let mut ids = Vec::with_capacity(key.len());
                        for p in key {
                            match p.lookup(self.terms, &self.env) {
                                Ok(Some(id)) => ids.push(id),
                                _ => return false,
                            }
                        }
                        for row in r.probe(*ix, &ids) {
                            if r.has(row, self.view) && self.row(r, row, bind, i) {
                                return true;
                            }
                        }
                    }
                }
                false
            }
        }
    }

    fn emit(&mut self) -> bool {
        if self.once {
            self.count += 1;
            return true;
        }
        let start = self.out.len();
        for p in self.head {
            match p.build(self.terms, &self.env) {
                Some(id) => self.out.push(id),
                None => {
                    self.out.truncate(start);
                    return false;
                }
            }
        }
        self.count += 1;
        false
    }

    fn bind(&mut self, pat: &Pat, id: Id, i: usize) -> bool {
        let mut trail = vec![];
        let stop = pat.unify(id, self.terms, &mut self.env, &mut trail) && self.go(i + 1);
        for v in trail {
            self.env[v] = UNSET;
        }
        stop
    }

    fn row(&mut self, r: &Rel, row: u32, bind: &[(usize, Pat)], i: usize) -> bool {
        let mut trail = vec![];
        let t = r.row(row);
        let hit = bind
            .iter()
            .all(|(c, p)| p.unify(t[*c], self.terms, &mut self.env, &mut trail));
        let stop = hit && self.go(i + 1);
        for v in trail {
            self.env[v] = UNSET;
        }
        stop
    }
}
