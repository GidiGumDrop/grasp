//! A program in three: what one unit of files decides, the same for a unit of the base revision,
//! and what joins those results across units. Evaluating the first two unit by unit and the
//! last over their united results gives exactly what the whole program gives over all facts,
//! while only one unit's facts are held at a time. A unit is a set of files such that no value
//! where a predicate's kind is `Owner` is in two of them; most are single files.

use crate::ir::collect;
use crate::locality::{Class, Classes, Pred, all_vars, classify, flatten, names};
use crate::locality::{Scope, outer_vars, pred};
use crate::need::Key;
use crate::part::{parts, seen_vars};
use crate::syntax::{Ast, Atom, Elem, Lit, Rule};
use rustc_hash::FxHashMap;
use std::collections::{BTreeMap, BTreeSet};

pub use crate::locality::{Kind, Source};

/// Rules to run on each unit's facts, and the relations to keep of what they derive.
#[derive(Clone, Default)]
pub struct Local {
    pub rules: Vec<Rule>,
    pub exports: Vec<Pred>,
}

pub struct Split {
    /// For the files as they are now.
    pub now: Local,
    /// For the files of the base revision.
    pub base: Local,
    /// Over both exports and facts that come from no file.
    pub global: Vec<Rule>,
}

/// Split `rules` so that the relations in `outputs` come out in `global`. `source` describes
/// a predicate that files give facts of.
pub fn split(
    rules: &[Rule],
    outputs: &[Pred],
    source: &dyn Fn(&str, usize) -> Option<Source>,
) -> Split {
    let rules: Vec<Rule> = rules.iter().map(flatten).collect();
    let mut classes = classify(&rules, source);
    for p in outputs {
        if !classes.contains_key(p)
            && let Some(s) = source(&p.0, p.1)
        {
            classes.insert(p.clone(), s.class(false));
        }
    }
    let mut by_head: FxHashMap<Pred, Vec<&Rule>> = FxHashMap::default();
    for r in &rules {
        by_head.entry(pred(&r.head)).or_default().push(r);
    }
    let mut s = Splitter {
        classes,
        by_head,
        seen: BTreeMap::new(),
        needed: BTreeMap::new(),
        now: Local::default(),
        base: Local::default(),
        global: vec![],
    };
    s.reach(outputs);
    let (now, base) = (s.close(false), s.close(true));
    Split {
        now,
        base,
        global: s.global,
    }
}

pub(crate) struct Splitter<'r> {
    pub classes: Classes,
    pub by_head: FxHashMap<Pred, Vec<&'r Rule>>,
    /// A part's text -> the relation that holds its results.
    seen: BTreeMap<String, String>,
    /// The local predicates that say what an argument of a global one can be.
    pub needed: BTreeMap<Key, Option<String>>,
    now: Local,
    base: Local,
    global: Vec<Rule>,
}

impl Splitter<'_> {
    pub(crate) fn local(&mut self, base: Option<bool>) -> &mut Local {
        if base == Some(true) {
            &mut self.base
        } else {
            &mut self.now
        }
    }

    fn class(&self, p: &Pred) -> Class {
        self.classes.get(p).cloned().unwrap_or(Class::Global)
    }

    /// Global rules for the outputs and all they read.
    fn reach(&mut self, outputs: &[Pred]) {
        let mut todo: Vec<Pred> = outputs.to_vec();
        let mut done: BTreeSet<Pred> = BTreeSet::new();
        while let Some(p) = todo.pop() {
            if !done.insert(p.clone()) {
                continue;
            }
            if let Class::Local(Scope { base, .. }) = self.class(&p) {
                self.local(base).exports.push(p);
                continue;
            }
            for r in self.by_head.get(&p).cloned().unwrap_or_default() {
                let r = self.global_rule(r);
                todo.extend(atoms(&r.body).map(pred));
                self.global.push(r);
            }
        }
    }

    fn global_rule(&mut self, r: &Rule) -> Rule {
        let needed: BTreeSet<String> = {
            let mut v = vec![];
            r.head.args.iter().for_each(|t| collect(t, &mut v));
            names(v).collect()
        };
        let outer = outer_vars(&r.head.args, &r.body);
        Rule {
            head: r.head.clone(),
            body: self.body(&r.body, &needed, &outer, r.line),
            line: r.line,
        }
    }

    /// `body` with each part that one unit decides replaced by its results, which hold the
    /// variables in `needed` and those the rest of the body reads.
    fn body(
        &mut self,
        body: &[Lit],
        needed: &BTreeSet<String>,
        outer: &BTreeSet<String>,
        line: usize,
    ) -> Vec<Lit> {
        let (parts, rest) = parts(body, outer, &self.classes);
        let mut out = vec![];
        for (i, p) in parts.iter().enumerate() {
            let mut keep = needed.clone();
            for (_, o) in parts.iter().enumerate().filter(|(j, _)| *j != i) {
                keep.extend(o.lits.iter().flat_map(|l| seen_vars(l, outer)));
            }
            keep.extend(rest.iter().flat_map(all_vars));
            let keep: Vec<String> = keep.intersection(&p.bound).cloned().collect();
            let lits = [&p.lits[..], &self.needs(p, &rest)].concat();
            out.push(Lit::Atom {
                neg: false,
                atom: self.part(p.base, &lits, &keep, line),
            });
        }
        for l in rest {
            out.push(self.leftover(l, outer, line));
        }
        out
    }

    /// A literal no part could decide, reading results instead of files' facts.
    fn leftover(&mut self, l: Lit, outer: &BTreeSet<String>, line: usize) -> Lit {
        match l {
            Lit::Atom { neg: true, atom } => {
                let Class::Local(Scope { base, .. }) = self.class(&pred(&atom)) else {
                    return Lit::Atom { neg: true, atom };
                };
                let fact = Lit::Atom { neg: false, atom };
                let keep: Vec<String> = all_vars(&fact).into_iter().collect();
                Lit::Atom {
                    neg: true,
                    atom: self.part(base, &[fact], &keep, line),
                }
            }
            Lit::Agg { fun, elems, guards } => {
                let elems = elems
                    .into_iter()
                    .map(|e| {
                        let mut needed: Vec<Ast> = vec![];
                        e.tuple.iter().for_each(|t| collect(t, &mut needed));
                        let mut needed: BTreeSet<String> = names(needed).collect();
                        needed.extend(outer.iter().cloned());
                        Elem {
                            cond: self.body(&e.cond, &needed, &needed, line),
                            tuple: e.tuple,
                        }
                    })
                    .collect();
                Lit::Agg { fun, elems, guards }
            }
            l => l,
        }
    }

    /// The atom that holds a part's results for the variables `keep`.
    fn part(&mut self, base: Option<bool>, lits: &[Lit], keep: &[String], line: usize) -> Atom {
        // In the order they appear, so parts that differ in variable names alone are one.
        let mut keep = keep.to_vec();
        let order = order(lits);
        keep.sort_by_key(|v| order.iter().position(|x| x == v));
        let args: Vec<Ast> = keep.iter().map(|v| Ast::Var(v.clone())).collect();
        let text = canonical(base, lits, &keep);
        let n = self.seen.len();
        let name = match self.seen.get(&text) {
            Some(name) => name.clone(),
            None => {
                let name = format!("part {n}");
                self.seen.insert(text, name.clone());
                let rule = Rule {
                    head: Atom {
                        name: name.clone(),
                        args: args.clone(),
                    },
                    body: lits.to_vec(),
                    line,
                };
                let local = self.local(base);
                local.exports.push((name.clone(), args.len()));
                local.rules.push(rule);
                name
            }
        };
        Atom { name, args }
    }

    /// The rules of one side with those they read.
    fn close(&mut self, base: bool) -> Local {
        let mut local = std::mem::take(self.local(Some(base)));
        let mut todo: Vec<Pred> = local.exports.clone();
        todo.extend(local.rules.iter().flat_map(|r| atoms(&r.body).map(pred)));
        let mut done = BTreeSet::new();
        while let Some(p) = todo.pop() {
            if !done.insert(p.clone()) {
                continue;
            }
            for r in self.by_head.get(&p).into_iter().flatten() {
                todo.extend(atoms(&r.body).map(pred));
                local.rules.push((*r).clone());
            }
        }
        local.exports.sort();
        local.exports.dedup();
        local
    }
}

/// Every atom a body reads, those in aggregates included.
fn atoms(body: &[Lit]) -> impl Iterator<Item = &Atom> {
    fn go<'a>(l: &'a Lit, out: &mut Vec<&'a Atom>) {
        match l {
            Lit::Atom { atom, .. } => out.push(atom),
            Lit::Cmp(..) => {}
            Lit::Agg { elems, .. } => elems.iter().flat_map(|e| &e.cond).for_each(|l| go(l, out)),
        }
    }
    let mut out = vec![];
    body.iter().for_each(|l| go(l, &mut out));
    out.into_iter()
}

/// The variables of `lits` as they first appear.
fn order(lits: &[Lit]) -> Vec<String> {
    let mut v = vec![];
    lits.iter().for_each(|l| crate::ir::lit_vars(l, &mut v));
    let mut seen = BTreeSet::new();
    names(v).filter(|n| seen.insert(n.clone())).collect()
}

/// A part's text with its variables numbered, so rules that share a part share its results.
fn canonical(base: Option<bool>, lits: &[Lit], keep: &[String]) -> String {
    let order = order(lits);
    let kept: Vec<_> = order.iter().map(|v| keep.contains(v)).collect();
    let mut lits = lits.to_vec();
    lits.iter_mut().for_each(|l| number(l, &order));
    format!("{base:?} {kept:?} {lits:?}")
}

fn number(l: &mut Lit, order: &[String]) {
    fn term(t: &mut Ast, order: &[String]) {
        match t {
            Ast::Var(v) => {
                let i = order.iter().position(|x| x == v);
                *v = format!("V{}", i.map_or(-1, |i| i as i64));
            }
            Ast::Fun(_, xs) | Ast::Pool(xs) => xs.iter_mut().for_each(|x| term(x, order)),
            Ast::Arith(_, a, b) => {
                term(a, order);
                term(b, order);
            }
            _ => {}
        }
    }
    match l {
        Lit::Atom { atom, .. } => atom.args.iter_mut().for_each(|t| term(t, order)),
        Lit::Cmp(_, a, b) => {
            term(a, order);
            term(b, order);
        }
        Lit::Agg { elems, guards, .. } => {
            guards.iter_mut().for_each(|(_, t)| term(t, order));
            for e in elems {
                e.tuple.iter_mut().for_each(|t| term(t, order));
                e.cond.iter_mut().for_each(|l| number(l, order));
            }
        }
    }
}
