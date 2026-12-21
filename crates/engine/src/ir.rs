//! Rules compiled to goals over numbered relations, and aggregates lowered to helper
//! relations. strata.rs orders them.

use crate::eval::Engine;
use crate::pat::Pat;
use crate::store::{Id, Term};
use crate::syntax::{self, AggFun, Ast, Atom, Cmp, Elem, Lit};

#[derive(Clone, Debug)]
pub enum Goal {
    Atom {
        neg: bool,
        rel: usize,
        args: Vec<Pat>,
    },
    Cmp(Cmp, Pat, Pat),
    /// The value of aggregate `agg` for the group `key`, matched with `out`.
    Agg {
        agg: usize,
        key: Vec<Pat>,
        out: Pat,
    },
}

pub struct Rule {
    pub head: usize,
    pub args: Vec<Pat>,
    pub body: Vec<Goal>,
    /// Variable names by slot, for `explain`.
    pub names: Vec<String>,
    pub line: usize,
}

/// `#fun{..}` grouped by the rule's variables that its elements use. The elements' tuples are
/// rows of `elems`: the group, the tuple's length, the tuple padded to the longest. The value
/// of each non-empty group is a row of `rel`: the group, then the value.
pub struct Aggregate {
    pub fun: AggFun,
    pub rel: usize,
    pub elems: usize,
    pub group: usize,
    /// The value of a group with no elements: 0, or #sup for #min and #inf for #max.
    pub empty: Id,
    pub line: usize,
    /// Indexes on the group columns of `rel` and `elems`; none when there is no group.
    pub by_group: Option<usize>,
    pub elems_by_group: Option<usize>,
}

#[derive(Default)]
pub struct Stratum {
    pub rules: Vec<usize>,
    pub aggs: Vec<usize>,
}

fn has_any(a: &Ast) -> bool {
    match a {
        Ast::Any => true,
        Ast::Fun(_, xs) => xs.iter().any(has_any),
        Ast::Arith(_, x, y) => has_any(x) || has_any(y),
        _ => false,
    }
}

fn has_arith(a: &Ast) -> bool {
    match a {
        Ast::Arith(..) => true,
        Ast::Fun(_, xs) => xs.iter().any(has_arith),
        _ => false,
    }
}

/// Variables of a term, in order of first appearance.
fn collect(a: &Ast, out: &mut Vec<Ast>) {
    match a {
        Ast::Var(_) if !out.contains(a) => out.push(a.clone()),
        Ast::Fun(_, xs) => xs.iter().for_each(|x| collect(x, out)),
        Ast::Arith(_, x, y) => {
            collect(x, out);
            collect(y, out);
        }
        _ => {}
    }
}

fn lit_vars(l: &Lit, out: &mut Vec<Ast>) {
    match l {
        Lit::Atom { atom, .. } => atom.args.iter().for_each(|a| collect(a, out)),
        Lit::Cmp(_, a, b) => {
            collect(a, out);
            collect(b, out);
        }
        Lit::Agg { elems, guards, .. } => {
            guards.iter().for_each(|(_, t)| collect(t, out));
            elems.iter().for_each(|e| elem_vars(e, out));
        }
    }
}

fn elem_vars(e: &Elem, out: &mut Vec<Ast>) {
    e.tuple.iter().for_each(|t| collect(t, out));
    e.cond.iter().for_each(|l| lit_vars(l, out));
}

/// `v` appears in `a` where matching binds it (not inside arithmetic).
fn occurs(a: &Ast, v: &Ast) -> bool {
    match a {
        Ast::Fun(_, xs) => xs.iter().any(|x| occurs(x, v)),
        a => a == v,
    }
}

/// The ordinary literals of a body that ordinary literals alone make safe: what an aggregate's
/// elements can take the values of its group from. Literals reading an aggregate's result are
/// left out; that only adds groups nobody asks for.
fn context(body: &[Lit]) -> Vec<Lit> {
    let vars = |l: &Lit| {
        let mut v = vec![];
        lit_vars(l, &mut v);
        v
    };
    let mut bound: Vec<Ast> = vec![];
    for l in body {
        if let Lit::Atom { neg: false, atom } = l {
            for a in &atom.args {
                let mut v = vec![];
                collect(a, &mut v);
                bound.extend(v.into_iter().filter(|x| occurs(a, x)));
            }
        }
    }
    // Equalities with one side known bind the other.
    loop {
        let before = bound.len();
        for l in body {
            if let Lit::Cmp(Cmp::Eq, a, b) = l {
                for (x, y) in [(a, b), (b, a)] {
                    let (mut vx, mut vy) = (vec![], vec![]);
                    collect(x, &mut vx);
                    collect(y, &mut vy);
                    if vx.iter().all(|v| bound.contains(v)) {
                        let new: Vec<Ast> = vy
                            .into_iter()
                            .filter(|v| occurs(y, v) && !bound.contains(v))
                            .collect();
                        bound.extend(new);
                    }
                }
            }
        }
        if bound.len() == before {
            break;
        }
    }
    body.iter()
        .filter(|l| !matches!(l, Lit::Agg { .. }) && vars(l).iter().all(|v| bound.contains(v)))
        .cloned()
        .collect()
}

/// Name variables by position, so equal projections share one relation.
fn rename(args: &[Ast], vars: &[Ast]) -> Vec<Ast> {
    args.iter()
        .map(|a| match a {
            Ast::Var(_) => Ast::Var(format!(
                "V{}",
                vars.iter()
                    .position(|v| v == a)
                    .expect("variable is present in vars")
            )),
            Ast::Fun(f, xs) => Ast::Fun(f.clone(), rename(xs, vars)),
            a => a.clone(),
        })
        .collect()
}

impl Engine {
    pub(crate) fn rel(&mut self, name: &str, arity: usize) -> usize {
        if let Some(&i) = self.names.get(&(name.to_string(), arity)) {
            return i;
        }
        self.names
            .insert((name.to_string(), arity), self.rels.len());
        self.labels.push(name.to_string());
        self.rels.push(crate::store::Rel::new(arity));
        self.derived.push(false);
        self.rels.len() - 1
    }

    fn pat(&mut self, a: &Ast, vars: &mut Vec<String>) -> Pat {
        match a {
            Ast::Any => Pat::Any,
            Ast::Var(v) => Pat::Var(vars.iter().position(|x| x == v).unwrap_or_else(|| {
                vars.push(v.clone());
                vars.len() - 1
            })),
            Ast::Int(n) => Pat::Id(self.terms.intern(Term::Int(*n))),
            Ast::Const(s) => Pat::Id(self.terms.intern(Term::Const(s.as_str().into()))),
            Ast::Str(s) => Pat::Id(self.terms.intern(Term::Str(s.as_str().into()))),
            Ast::Fun(f, xs) => {
                let xs: Vec<Pat> = xs.iter().map(|x| self.pat(x, vars)).collect();
                match xs
                    .iter()
                    .map(|x| if let Pat::Id(i) = x { Some(*i) } else { None })
                    .collect::<Option<Box<[Id]>>>()
                {
                    Some(ids) => Pat::Id(self.terms.intern(Term::Fun(f.as_str().into(), ids))),
                    None => Pat::Fun(f.as_str().into(), xs),
                }
            }
            Ast::Arith(op, x, y) => {
                let (x, y) = (self.pat(x, vars), self.pat(y, vars));
                let int = |p: &Pat, e: &Self| match p {
                    Pat::Id(i) => match e.terms.get(*i) {
                        Term::Int(n) => Some(*n),
                        _ => None,
                    },
                    _ => None,
                };
                // Constant arithmetic is folded; undefined stays, and fails every match.
                let folded = match (int(&x, self), int(&y, self)) {
                    (Some(a), Some(b)) => crate::pat::arith(*op, a, b),
                    _ => None,
                };
                match folded {
                    Some(n) => Pat::Id(self.terms.intern(Term::Int(n))),
                    None => Pat::Arith(*op, Box::new(x), Box::new(y)),
                }
            }
            Ast::Pool(_) => unreachable!("expanded by the parser"),
        }
    }

    pub(crate) fn compile(&mut self, r: syntax::Rule) -> Result<(), String> {
        let fail = |m: &str| Err(format!("line {}: {m}", r.line));
        if r.head.args.iter().any(has_any) {
            return fail("`_` in a head");
        }
        let (mut vars, mut body) = (vec![], vec![]);
        for l in &r.body {
            match l {
                Lit::Cmp(_, a, b) if has_any(a) || has_any(b) => {
                    return fail("`_` in a comparison");
                }
                Lit::Cmp(op, a, b) => body.push(Goal::Cmp(
                    *op,
                    self.pat(a, &mut vars),
                    self.pat(b, &mut vars),
                )),
                Lit::Atom { neg: true, atom } if atom.args.iter().any(has_any) => {
                    body.push(self.negated_any(atom, r.line, &mut vars)?);
                }
                Lit::Atom { neg, atom } => {
                    let args = atom.args.iter().map(|a| self.pat(a, &mut vars)).collect();
                    body.push(Goal::Atom {
                        neg: *neg,
                        rel: self.rel(&atom.name, atom.args.len()),
                        args,
                    });
                }
                Lit::Agg { fun, elems, guards } => {
                    self.aggregate_goals(&r, (*fun, elems, guards), &mut vars, &mut body)?;
                }
            }
        }
        let args = r.head.args.iter().map(|a| self.pat(a, &mut vars)).collect();
        let head = self.rel(&r.head.name, r.head.args.len());
        self.rules.push(Rule {
            head,
            args,
            body,
            names: vars,
            line: r.line,
        });
        Ok(())
    }

    /// `not p(X,_)`: no p(X,..) exists, the negation of p's projection onto X.
    fn negated_any(
        &mut self,
        atom: &Atom,
        line: usize,
        vars: &mut Vec<String>,
    ) -> Result<Goal, String> {
        if atom.args.iter().any(has_arith) {
            return Err(format!(
                "line {line}: arithmetic together with `_` under `not` is not supported"
            ));
        }
        // `not p(X,_)` means no p(X,..) exists: negate the projection of p onto X.
        let mut keep = vec![];
        atom.args.iter().for_each(|a| collect(a, &mut keep));
        let shown: Vec<String> = rename(&atom.args, &keep)
            .iter()
            .map(Ast::to_string)
            .collect();
        let name = format!("any {}({})", atom.name, shown.join(","));
        if !self.names.contains_key(&(name.clone(), keep.len())) {
            let head = Atom {
                name: name.clone(),
                args: keep.clone(),
            };
            let body = vec![Lit::Atom {
                neg: false,
                atom: atom.clone(),
            }];
            self.compile(syntax::Rule { head, body, line })?;
        }
        let rel = self.rel(&name, keep.len());
        Ok(Goal::Atom {
            neg: true,
            rel,
            args: keep.iter().map(|a| self.pat(a, vars)).collect(),
        })
    }

    /// An aggregate in rule `r`'s body, with its guards.
    fn aggregate_goals(
        &mut self,
        r: &syntax::Rule,
        (fun, elems, guards): (AggFun, &[Elem], &[(Cmp, Ast)]),
        vars: &mut Vec<String>,
        body: &mut Vec<Goal>,
    ) -> Result<(), String> {
        // The group: variables of the elements that also appear outside them.
        let mut outside = vec![];
        r.head.args.iter().for_each(|a| collect(a, &mut outside));
        // Variables in any aggregate's elements are local to it.
        for m in &r.body {
            match m {
                Lit::Agg { guards, .. } => {
                    guards.iter().for_each(|(_, t)| collect(t, &mut outside))
                }
                m => lit_vars(m, &mut outside),
            }
        }
        let mut inside = vec![];
        elems.iter().for_each(|e| elem_vars(e, &mut inside));
        let group: Vec<Ast> = inside.into_iter().filter(|v| outside.contains(v)).collect();
        let agg = self.aggregate(fun, elems, &group, &context(&r.body), r.line)?;
        let out = Pat::Var(vars.len());
        vars.push(format!("#{agg}"));
        let key = group.iter().map(|g| self.pat(g, vars)).collect();
        body.push(Goal::Agg {
            agg,
            key,
            out: out.clone(),
        });
        for (op, t) in guards {
            if has_any(t) {
                return Err(format!("line {}: `_` in a comparison", r.line));
            }
            body.push(Goal::Cmp(*op, out.clone(), self.pat(t, vars)));
        }
        Ok(())
    }

    /// Lower an aggregate: one rule per element derives its tuples, grouped; the values are
    /// computed from those rows when the elements' stratum is done.
    fn aggregate(
        &mut self,
        fun: AggFun,
        elems: &[Elem],
        group: &[Ast],
        context: &[Lit],
        line: usize,
    ) -> Result<usize, String> {
        let n = self.aggs.len();
        let width = elems.iter().map(|e| e.tuple.len()).max().unwrap_or(0);
        let name = format!("agg {n} elem");
        let arity = group.len() + 1 + width;
        for e in elems {
            if e.tuple.iter().any(has_any) {
                return Err(format!("line {line}: `_` in an aggregate's tuple"));
            }
            let mut args = group.to_vec();
            args.push(Ast::Int(e.tuple.len() as i64));
            args.extend(e.tuple.iter().cloned());
            args.resize(arity, Ast::Int(0));
            // A group variable the condition does not bind takes its values from the rest of the rule.
            let binds = |g: &Ast| {
                e.cond.iter().any(|l| {
                    matches!(l, Lit::Atom { neg: false, atom } if atom.args.iter().any(|a| occurs(a, g)))
                })
            };
            let mut body = e.cond.clone();
            if !group.iter().all(binds) {
                body.extend(context.iter().cloned());
            }
            let head = Atom {
                name: name.clone(),
                args,
            };
            self.compile(syntax::Rule { head, body, line })?;
        }
        let elems = self.rel(&name, arity);
        let rel = self.rel(&format!("agg {n}"), group.len() + 1);
        self.derived[elems] = true;
        self.derived[rel] = true;
        let empty = self.terms.intern(match fun {
            AggFun::Count | AggFun::Sum => Term::Int(0),
            AggFun::Min => Term::Sup,
            AggFun::Max => Term::Inf,
        });
        let (by_group, elems_by_group) = match group.len() {
            0 => (None, None),
            g => {
                let cols: Vec<usize> = (0..g).collect();
                (
                    Some(self.rels[rel].index(&cols)),
                    Some(self.rels[elems].index(&cols)),
                )
            }
        };
        self.aggs.push(Aggregate {
            fun,
            rel,
            elems,
            group: group.len(),
            empty,
            line,
            by_group,
            elems_by_group,
        });
        Ok(n)
    }
}
