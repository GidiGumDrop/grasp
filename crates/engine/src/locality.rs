//! Which predicates can be evaluated one unit of files at a time.
//!
//! A fact such as `call(at(P,L,N),..)` names the file it came from. Two atoms that share such a
//! term can only match facts of one file, so whatever joins through it can be evaluated on each
//! file's facts alone, and the results united. The same goes for a symbol, `def(S,..)` with
//! `named(S,..)`, once the files that share one are put into a unit and evaluated together.
//! This module finds which predicates such joins can derive; `split` rewrites the program
//! around them.

use crate::ir::{collect, lit_vars};
use crate::part::{parts, same_base};
use crate::syntax::{Ast, Atom, Cmp, Lit, Rule};
use rustc_hash::FxHashMap;
use std::collections::BTreeSet;

/// What an argument says about the unit its fact came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A position `at(Path, Line, N)` in one of its files.
    At,
    /// The path of one of its files.
    Path,
    /// Something no other unit's facts have where the kind is this one, as a symbol the unit
    /// defines.
    Owner,
    /// Anything, but a `result(At)` in it is a position in that unit.
    Value,
    /// A name whose every pure fact, like `word(Name,..)`, that unit has too.
    Name,
    /// Nothing.
    Free,
    /// The fact follows from the rules alone, so every unit has it.
    Every,
}

impl Kind {
    fn meet(self, other: Kind) -> Kind {
        match (self, other) {
            (a, b) if a == b => a,
            (Kind::Every, k) | (k, Kind::Every) => k,
            (Kind::Free | Kind::Name, _) | (_, Kind::Free | Kind::Name) => Kind::Free,
            (Kind::Value, _) | (_, Kind::Value) => Kind::Value,
            _ => Kind::Owner,
        }
    }
}

/// How a predicate's facts relate to units of files.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Class {
    /// Follows from the rules alone.
    Const,
    /// Each fact follows from one unit's facts.
    Local(Scope),
    /// May need several units' facts.
    Global,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scope {
    /// Whether the facts are the base revision's, or None when that is not known yet.
    pub base: Option<bool>,
    pub kinds: Vec<Kind>,
    /// Each fact follows from the name in it, where the kind is `Name`.
    pub pure: bool,
}

pub(crate) type Pred = (String, usize);
pub(crate) type Classes = FxHashMap<Pred, Class>;

pub(crate) fn pred(a: &Atom) -> Pred {
    (a.name.clone(), a.args.len())
}

pub(crate) fn names(vars: Vec<Ast>) -> impl Iterator<Item = String> {
    vars.into_iter().filter_map(|v| match v {
        Ast::Var(n) => Some(n),
        _ => None,
    })
}

/// A literal's variables, those inside an aggregate's elements included.
pub(crate) fn all_vars(l: &Lit) -> BTreeSet<String> {
    let mut v = vec![];
    lit_vars(l, &mut v);
    names(v).collect()
}

pub(crate) fn term_vars(t: &Ast) -> BTreeSet<String> {
    let mut v = vec![];
    collect(t, &mut v);
    names(v).collect()
}

pub(crate) fn class_of<'c>(classes: &'c Classes, a: &Atom) -> &'c Class {
    classes.get(&pred(a)).unwrap_or(&Class::Global)
}

/// The variables a rule uses outside aggregates' elements.
pub(crate) fn outer_vars(head: &[Ast], body: &[Lit]) -> BTreeSet<String> {
    let mut v = vec![];
    head.iter().for_each(|t| collect(t, &mut v));
    for l in body {
        match l {
            Lit::Agg { guards, .. } => guards.iter().for_each(|(_, t)| collect(t, &mut v)),
            l => lit_vars(l, &mut v),
        }
    }
    names(v).collect()
}

/// What holds whichever unit is looked at.
fn every(r: &Rule) -> Scope {
    Scope {
        base: None,
        kinds: vec![Kind::Every; r.head.args.len()],
        pure: true,
    }
}

/// The class a rule gives its head, taking the classes of what it reads for granted.
fn rule_class(r: &Rule, classes: &Classes) -> Class {
    let outer = outer_vars(&r.head.args, &r.body);
    let (parts, rest) = parts(&r.body, &outer, classes);
    if r.body.iter().all(|l| is_const(l, classes)) {
        return Class::Local(every(r));
    }
    match parts.as_slice() {
        // Whatever is left would have to be joined with other units' results.
        [p] if rest
            .iter()
            .all(|l| all_vars(l).is_empty() && is_const(l, classes)) =>
        {
            Class::Local(Scope {
                base: p.base,
                kinds: r.head.args.iter().map(|t| p.kind(t, classes)).collect(),
                pure: p.pure,
            })
        }
        _ => Class::Global,
    }
}

fn is_const(l: &Lit, classes: &Classes) -> bool {
    let known = |a: &Atom| *class_of(classes, a) == Class::Const;
    match l {
        Lit::Atom { atom, .. } => known(atom),
        Lit::Cmp(..) => true,
        Lit::Agg { elems, .. } => elems
            .iter()
            .flat_map(|e| &e.cond)
            .all(|l| is_const(l, classes)),
    }
}

/// A predicate that files give facts of.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub kinds: Vec<Kind>,
    /// Its facts follow from the name in them: each file with that name gives all of them.
    pub pure: bool,
}

impl Source {
    pub(crate) fn class(self, base: bool) -> Class {
        Class::Local(Scope {
            base: Some(base),
            kinds: self.kinds,
            pure: self.pure,
        })
    }
}

/// Classify every predicate. `source` describes a source predicate; the base revision's are
/// asked for by name, without the `was`.
///
/// Derived predicates start out local and lose that when some rule needs more than one unit.
/// What is left holds by induction on how a fact is derived.
pub(crate) fn classify(rules: &[Rule], source: &dyn Fn(&str, usize) -> Option<Source>) -> Classes {
    let mut classes = Classes::default();
    for r in rules {
        classes.insert(pred(&r.head), Class::Const);
    }
    let derived: Vec<Pred> = classes.keys().cloned().collect();
    for r in rules {
        for l in &r.body {
            let conds: Vec<&Lit> = match l {
                Lit::Agg { elems, .. } => elems.iter().flat_map(|e| &e.cond).collect(),
                l => vec![l],
            };
            for l in conds {
                let Lit::Atom { atom, .. } = l else { continue };
                let (bare, base) = match atom.name.strip_prefix("was ") {
                    Some(n) => (n, true),
                    None => (atom.name.as_str(), false),
                };
                classes.entry(pred(atom)).or_insert_with(|| {
                    source(bare, atom.args.len()).map_or(Class::Global, |s| s.class(base))
                });
            }
        }
    }
    settle(rules, &mut classes, |r, c| {
        match r.body.iter().all(|l| is_const(l, c)) {
            true => Class::Const,
            false => Class::Local(every(r)),
        }
    });
    for r in rules {
        let p = pred(&r.head);
        if classes[&p] != Class::Const {
            classes.insert(p, Class::Local(every(r)));
        }
    }
    settle(rules, &mut classes, |r, c| match c[&pred(&r.head)] {
        Class::Const => Class::Const,
        _ => rule_class(r, c),
    });
    // Rules that only read each other never settle on a revision, nor derive anything.
    for p in &derived {
        if matches!(classes[p], Class::Local(Scope { base: None, .. })) {
            classes.insert(p.clone(), Class::Global);
        }
    }
    classes
}

/// Lower classes until each covers what every rule for its predicate gives.
fn settle(rules: &[Rule], classes: &mut Classes, class: impl Fn(&Rule, &Classes) -> Class) {
    loop {
        let mut changed = false;
        for r in rules {
            let p = pred(&r.head);
            let new = both(&classes[&p], class(r, classes));
            if new != classes[&p] {
                classes.insert(p, new);
                changed = true;
            }
        }
        if !changed {
            return;
        }
    }
}

fn both(old: &Class, new: Class) -> Class {
    match (old, new) {
        (Class::Const, n) => n,
        (Class::Local(a), Class::Local(b)) if same_base(a.base, b.base) => Class::Local(Scope {
            base: a.base.or(b.base),
            kinds: a
                .kinds
                .iter()
                .zip(b.kinds)
                .map(|(&x, y)| x.meet(y))
                .collect(),
            pure: a.pure && b.pure,
        }),
        _ => Class::Global,
    }
}

/// `p(X+1)` as `p(T), T = X+1`: the same matches, with arithmetic in comparisons only.
pub(crate) fn flatten(r: &Rule) -> Rule {
    fn lift(t: &mut Ast, n: &mut usize, out: &mut Vec<Lit>) {
        match t {
            Ast::Arith(..) => {
                // A space keeps the name apart from any a rule can write.
                let v = Ast::Var(format!("Arith {n}"));
                *n += 1;
                out.push(Lit::Cmp(Cmp::Eq, v.clone(), std::mem::replace(t, v)));
            }
            Ast::Fun(_, xs) => xs.iter_mut().for_each(|x| lift(x, n, out)),
            _ => {}
        }
    }
    fn body(lits: &mut Vec<Lit>, n: &mut usize) {
        let mut more = vec![];
        for l in lits.iter_mut() {
            match l {
                Lit::Atom { atom, .. } => {
                    atom.args.iter_mut().for_each(|t| lift(t, n, &mut more));
                }
                Lit::Agg { elems, .. } => elems.iter_mut().for_each(|e| body(&mut e.cond, n)),
                Lit::Cmp(..) => {}
            }
        }
        lits.extend(more);
    }
    let mut r = r.clone();
    body(&mut r.body, &mut 0);
    r
}
