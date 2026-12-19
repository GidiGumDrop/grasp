//! Each rule as a pipeline of relational operators, ordered by estimated cost.
//!
//! The planner runs per rule and per starting point: from nothing (first load), from one changed
//! row of a body relation, or from a head tuple (is it still provable?). Filters run as soon as
//! their variables are known, then assignments, then whichever join is estimated smallest.

use crate::eval::Engine;
use crate::ir::Goal;
use crate::pat::{Pat, order};
use crate::store::{NEW, OLD, Terms};
use crate::syntax::Cmp;
use rustc_hash::FxHashSet;
use std::fmt::Write;
use std::rc::Rc;

pub enum Op {
    /// Every row of `rel` agreeing with `key` on the index columns extends the binding through
    /// `bind`; with no index, every row. `est` is the planner's estimate of rows per binding.
    Join {
        rel: usize,
        index: Option<usize>,
        key: Vec<Pat>,
        bind: Vec<(usize, Pat)>,
        est: f64,
        args: Vec<Pat>,
    },
    /// Every argument is known: keep the binding if the row is present (semi-join) or, with
    /// `neg`, absent (anti-join).
    Exists {
        rel: usize,
        args: Vec<Pat>,
        neg: bool,
    },
    /// Keep the binding if the comparison holds.
    Filter(Cmp, Pat, Pat),
    /// Match `pat` against the term `value` denotes: `Y = X+1`, `X = f(Y)`.
    Let { pat: Pat, value: Pat },
    /// The aggregate's value for the group `key`, or its value for an empty group, matched with `out`.
    Agg { agg: usize, key: Vec<Pat>, out: Pat },
    /// Column `col` of the starting tuple must match `pat`, which could not be matched up front.
    Given { col: usize, pat: Pat },
}

/// What a plan is given before it starts.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Start {
    Nothing,
    Goal(usize),
    Head,
}

pub struct Plan {
    pub ops: Vec<Op>,
    /// The patterns a starting tuple is matched against, and the columns matched before the first op.
    pub given: Vec<Pat>,
    pub first: Vec<usize>,
}

enum Item {
    Goal(usize),
    Given(usize),
}

impl Engine {
    pub(crate) fn forget_plans(&mut self) {
        self.plans.clear();
        self.distinct.clear();
        self.frequency.clear();
    }

    /// Estimated rows of `rel` that agree with the arguments already known.
    fn estimate(&mut self, rel: usize, args: &[Pat], known: &[bool]) -> f64 {
        let r = &self.rels[rel];
        let n = r.len() as f64;
        if n == 0.0 {
            return if self.derived[rel] { 100.0 } else { 0.0 };
        }
        let mut est = n;
        for (c, p) in args.iter().enumerate() {
            est *= match p {
                Pat::Id(id) => {
                    *self.frequency.entry((rel, c, *id)).or_insert_with(|| {
                        r.rows(OLD | NEW).filter(|&x| r.row(x)[c] == *id).count() as f64
                    }) / n
                }
                p if p.bound(known) => {
                    1.0 / *self.distinct.entry((rel, c)).or_insert_with(|| {
                        r.rows(OLD | NEW)
                            .map(|x| r.row(x)[c])
                            .collect::<FxHashSet<_>>()
                            .len()
                            .max(1) as f64
                    })
                }
                _ => 1.0,
            };
        }
        est
    }

    pub(crate) fn plan(&mut self, rule: usize, start: Start) -> Result<Rc<Plan>, String> {
        if let Some(p) = self.plans.get(&(rule, start)) {
            return Ok(p.clone());
        }
        let r = &self.rules[rule];
        let (body, line) = (r.body.clone(), r.line);
        let mut known = vec![false; r.names.len()];
        let given: Vec<Pat> = match start {
            Start::Nothing => vec![],
            Start::Head => r.args.clone(),
            Start::Goal(g) => match &body[g] {
                Goal::Atom { args, .. } => args.clone(),
                Goal::Agg { key, out, .. } => key.iter().chain([out]).cloned().collect(),
                Goal::Cmp(..) => unreachable!("a comparison never starts a plan"),
            },
        };
        let mut left: Vec<Item> = (0..body.len())
            .filter(|&i| start != Start::Goal(i))
            .map(Item::Goal)
            .collect();
        let mut first = vec![];
        for c in order(&given) {
            let mut k = known.clone();
            if given[c].binds(&mut k) {
                known = k;
                first.push(c);
            } else {
                left.push(Item::Given(c));
            }
        }
        let mut ops = vec![];
        while !left.is_empty() {
            let op = match ready(&body, &given, &mut left, &mut known) {
                Some(op) => op,
                None => match assignment(&body, &mut left, &mut known) {
                    Some(op) => op,
                    None => self.cheapest_join(&body, &mut left, &mut known, line)?,
                },
            };
            ops.push(op);
        }
        if !self.rules[rule].args.iter().all(|p| p.bound(&known)) {
            return Err(format!(
                "line {line}: a head variable is not bound by the body"
            ));
        }
        let plan = Rc::new(Plan { ops, given, first });
        self.plans.insert((rule, start), plan.clone());
        Ok(plan)
    }

    /// The positive atom that joins in fewest rows, by estimate.
    fn cheapest_join(
        &mut self,
        body: &[Goal],
        left: &mut Vec<Item>,
        known: &mut Vec<bool>,
        line: usize,
    ) -> Result<Op, String> {
        let mut best: Option<(f64, usize, Vec<bool>)> = None;
        for (k, it) in left.iter().enumerate() {
            let Item::Goal(i) = it else { continue };
            let Goal::Atom {
                neg: false,
                rel,
                args,
            } = &body[*i]
            else {
                continue;
            };
            let mut after = known.clone();
            let joinable = order(args)
                .into_iter()
                .filter(|&c| !args[c].bound(known))
                .all(|c| args[c].binds(&mut after));
            if !joinable {
                continue;
            }
            let e = self.estimate(*rel, args, known);
            if best.as_ref().is_none_or(|(b, ..)| e < *b) {
                best = Some((e, k, after));
            }
        }
        let Some((est, k, after)) = best else {
            let hint = if body.iter().any(|g| match g {
                Goal::Atom { args, .. } => args.iter().any(Pat::has_arith),
                Goal::Cmp(_, a, b) => a.has_arith() || b.has_arith(),
                Goal::Agg { .. } => false,
            }) {
                " (variables inside arithmetic must be bound elsewhere)"
            } else {
                ""
            };
            return Err(format!(
                "line {line}: a variable is not bound by any positive body atom{hint}"
            ));
        };
        let Item::Goal(i) = left.remove(k) else {
            unreachable!()
        };
        let Goal::Atom { rel, args, .. } = body[i].clone() else {
            unreachable!()
        };
        let (mut cols, mut key) = (vec![], vec![]);
        for (c, p) in args.iter().enumerate() {
            if p.bound(known) {
                cols.push(c);
                key.push(p.clone());
            }
        }
        let bind = order(&args)
            .into_iter()
            .filter(|&c| !args[c].bound(known) && args[c] != Pat::Any)
            .map(|c| (c, args[c].clone()))
            .collect();
        *known = after;
        let index = (!cols.is_empty()).then(|| self.rels[rel].index(&cols));
        Ok(Op::Join {
            rel,
            index,
            key,
            bind,
            est,
            args,
        })
    }

    /// Every stratum's plans from scratch, as text.
    pub fn explain(&mut self) -> String {
        let mut out = String::new();
        for s in 0..self.strata.len() {
            for a in self.strata[s].aggs.clone() {
                let a = &self.aggs[a];
                let _ = writeln!(
                    out,
                    "stratum {s}, line {}: {} = #{:?} of `{}` by its first {} column(s)\n",
                    a.line, self.labels[a.rel], a.fun, self.labels[a.elems], a.group
                );
            }
            for r in self.strata[s].rules.clone() {
                if self.rules[r].body.is_empty() {
                    continue; // a fact
                }
                let plan = self.plan(r, Start::Nothing).expect("checked when loaded");
                let rule = &self.rules[r];
                let show = |p: &Pat| show(p, &rule.names, &self.terms);
                let atom = |rel: usize, args: &[Pat]| {
                    let args: Vec<String> = args.iter().map(show).collect();
                    format!("{}({})", self.labels[rel], args.join(", "))
                };
                let _ = writeln!(
                    out,
                    "stratum {s}, line {}: {}",
                    rule.line,
                    atom(rule.head, &rule.args)
                );
                for op in &plan.ops {
                    let _ = match op {
                        Op::Join {
                            rel,
                            args,
                            key,
                            est,
                            ..
                        } => {
                            let key: Vec<String> = key.iter().map(show).collect();
                            let how = match key.is_empty() {
                                true => "scan".to_string(),
                                false => format!("by {}", key.join(", ")),
                            };
                            writeln!(out, "  join   {}  {how}, ~{est:.0} rows", atom(*rel, args))
                        }
                        Op::Exists { rel, args, neg } => {
                            let what = if *neg { "absent" } else { "exists" };
                            writeln!(out, "  {what:6} {}", atom(*rel, args))
                        }
                        Op::Filter(c, a, b) => {
                            writeln!(out, "  filter {} {} {}", show(a), c.text(), show(b))
                        }
                        Op::Let { pat, value } => {
                            writeln!(out, "  let    {} = {}", show(pat), show(value))
                        }
                        Op::Agg { agg, key, out: o } => {
                            let key: Vec<String> = key.iter().map(show).collect();
                            writeln!(
                                out,
                                "  agg    {} = {}({})",
                                show(o),
                                self.labels[self.aggs[*agg].rel],
                                key.join(", ")
                            )
                        }
                        Op::Given { .. } => unreachable!("plans from nothing are given nothing"),
                    };
                }
                let _ = writeln!(out);
            }
        }
        out
    }
}

/// A pattern as rule text, variables by name.
fn show(p: &Pat, names: &[String], terms: &Terms) -> String {
    match p {
        Pat::Any => "_".into(),
        Pat::Id(id) => {
            let mut s = String::new();
            terms.show(*id, &mut s);
            s
        }
        Pat::Var(v) => names[*v].clone(),
        Pat::Fun(f, xs) => {
            let xs: Vec<String> = xs.iter().map(|x| show(x, names, terms)).collect();
            format!("{f}({})", xs.join(","))
        }
        Pat::Arith(op, a, b) => format!(
            "({}{}{})",
            show(a, names, terms),
            op.text(),
            show(b, names, terms)
        ),
    }
}

/// The first item whose arguments are all known: a check, a comparison or an aggregate.
fn ready(body: &[Goal], given: &[Pat], left: &mut Vec<Item>, known: &mut [bool]) -> Option<Op> {
    let k = left.iter().position(|it| match it {
        Item::Given(c) => given[*c].bound(known),
        Item::Goal(i) => match &body[*i] {
            Goal::Cmp(_, a, b) => a.bound(known) && b.bound(known),
            Goal::Atom { args, .. } => args.iter().all(|p| p.bound(known)),
            Goal::Agg { key, .. } => key.iter().all(|p| p.bound(known)),
        },
    })?;
    Some(match left.remove(k) {
        Item::Given(c) => Op::Given {
            col: c,
            pat: given[c].clone(),
        },
        Item::Goal(i) => match body[i].clone() {
            Goal::Cmp(op, a, b) => Op::Filter(op, a, b),
            Goal::Atom { neg, rel, args } => Op::Exists { rel, args, neg },
            Goal::Agg { agg, key, out } => {
                out.binds(known);
                Op::Agg { agg, key, out }
            }
        },
    })
}

/// An equality with one side known binds the other: at most one result.
fn assignment(body: &[Goal], left: &mut Vec<Item>, known: &mut Vec<bool>) -> Option<Op> {
    let (k, pat, value, after) = left.iter().enumerate().find_map(|(k, it)| {
        let Item::Goal(i) = it else { return None };
        let Goal::Cmp(Cmp::Eq, a, b) = &body[*i] else {
            return None;
        };
        [(a, b), (b, a)].into_iter().find_map(|(value, pat)| {
            let mut after = known.clone();
            (value.bound(known) && pat.binds(&mut after))
                .then(|| (k, pat.clone(), value.clone(), after))
        })
    })?;
    left.remove(k);
    *known = after;
    Some(Op::Let { pat, value })
}
