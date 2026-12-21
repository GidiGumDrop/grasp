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
    pub trail: Vec<usize>,
    /// Head tuples found, flattened, and how many.
    pub out: Vec<Id>,
    pub count: usize,
    /// Stop at the first result, without building it.
    pub once: bool,
}

impl Run<'_> {
    /// Returns true to stop the search.
    pub fn go(&mut self, i: usize) -> bool {
        let Some(op) = self.ops.get(i) else {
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
            Op::Exists { rel, args, neg } => self.op_exists(*rel, args, *neg, i),
            Op::Let { pat, value } => match value.build(self.terms, &self.env) {
                Some(v) => self.bind(pat, v, i),
                None => false,
            },
            Op::Given { col, pat } => self.bind(pat, self.given[*col], i),
            Op::Agg { agg, key, out } => self.op_agg(*agg, key, out, i),
            Op::Join {
                rel,
                index,
                key,
                bind,
                ..
            } => self.op_join(*rel, *index, key, bind, i),
        }
    }

    fn op_exists(&mut self, rel: usize, args: &[Pat], neg: bool, i: usize) -> bool {
        let mut stack = [0u32; 8];
        let mut missing = false;
        let found = if args.len() <= stack.len() {
            for (j, p) in args.iter().enumerate() {
                match p.lookup(self.terms, &self.env) {
                    Err(_) => return false,
                    Ok(Some(id)) => stack[j] = id,
                    Ok(None) => missing = true,
                }
            }
            let r = &self.rels[rel];
            !missing
                && r.find(&stack[..args.len()])
                    .is_some_and(|x| r.has(x, self.view))
        } else {
            let mut v = Vec::with_capacity(args.len());
            for p in args {
                match p.lookup(self.terms, &self.env) {
                    Err(_) => return false,
                    Ok(Some(id)) => v.push(id),
                    Ok(None) => missing = true,
                }
            }
            let r = &self.rels[rel];
            !missing && r.find(&v).is_some_and(|x| r.has(x, self.view))
        };
        found != neg && self.go(i + 1)
    }

    fn op_agg(&mut self, agg: usize, key: &[Pat], out: &Pat, i: usize) -> bool {
        let mut stack = [0u32; 8];
        let value = if key.len() <= stack.len() {
            for (j, p) in key.iter().enumerate() {
                stack[j] = match p {
                    Pat::Var(v) => self.env[*v],
                    Pat::Id(id) => *id,
                    _ => unreachable!("a group is variables"),
                };
            }
            self.aggs[agg].value(self.rels, &stack[..key.len()], self.view)
        } else {
            let key: Vec<Id> = key
                .iter()
                .map(|p| match p {
                    Pat::Var(v) => self.env[*v],
                    Pat::Id(id) => *id,
                    _ => unreachable!("a group is variables"),
                })
                .collect();
            self.aggs[agg].value(self.rels, &key, self.view)
        };
        self.bind(out, value, i)
    }

    fn op_join(
        &mut self,
        rel: usize,
        index: Option<usize>,
        key: &[Pat],
        bind: &[(usize, Pat)],
        i: usize,
    ) -> bool {
        let r = &self.rels[rel];
        let Some(ix) = index else {
            return r.rows(self.view).any(|row| self.row(r, row, bind, i));
        };
        let mut stack = [0u32; 8];
        if key.len() <= stack.len() {
            for (j, p) in key.iter().enumerate() {
                match p.lookup(self.terms, &self.env) {
                    Ok(Some(id)) => stack[j] = id,
                    _ => return false,
                }
            }
            for row in r.probe(ix, &stack[..key.len()]) {
                if r.has(row, self.view) && self.row(r, row, bind, i) {
                    return true;
                }
            }
        } else {
            let mut ids = Vec::with_capacity(key.len());
            for p in key {
                match p.lookup(self.terms, &self.env) {
                    Ok(Some(id)) => ids.push(id),
                    _ => return false,
                }
            }
            for row in r.probe(ix, &ids) {
                if r.has(row, self.view) && self.row(r, row, bind, i) {
                    return true;
                }
            }
        }
        false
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
        let mark = self.trail.len();
        let stop = pat.unify(id, self.terms, &mut self.env, &mut self.trail) && self.go(i + 1);
        for v in self.trail.drain(mark..) {
            self.env[v] = UNSET;
        }
        stop
    }

    fn row(&mut self, r: &Rel, row: u32, bind: &[(usize, Pat)], i: usize) -> bool {
        let mark = self.trail.len();
        let t = r.row(row);
        let hit = bind
            .iter()
            .all(|(c, p)| p.unify(t[*c], self.terms, &mut self.env, &mut self.trail));
        let stop = hit && self.go(i + 1);
        for v in self.trail.drain(mark..) {
            self.env[v] = UNSET;
        }
        stop
    }
}
