//! Splitting a rule's body into parts that one unit of files decides each.

use crate::locality::{Class, Classes, Kind, all_vars, class_of, term_vars};
use crate::syntax::{Ast, Atom, Cmp, Lit};
use std::collections::BTreeSet;

/// Literals of a body that only one unit's facts can satisfy together.
pub(crate) struct Part {
    pub base: Option<bool>,
    pub lits: Vec<Lit>,
    /// Variables the part gives values to.
    pub bound: BTreeSet<String>,
    /// All it says follows from the name in it, so every unit with that name says the same.
    pub pure: bool,
    ties: Ties,
}

/// The variables of atoms that say which unit they are about.
#[derive(Clone, Default)]
struct Ties {
    /// Those only one unit has a value of.
    owned: BTreeSet<String>,
    /// Those that are names the unit has.
    names: BTreeSet<String>,
}

impl Ties {
    fn of(a: &Atom, kinds: &[Kind]) -> Ties {
        let mut out = Ties::default();
        for (t, &k) in a.args.iter().zip(kinds) {
            out.add(t, k);
        }
        out
    }

    /// Add what `t` says as an argument of kind `k`.
    fn add(&mut self, t: &Ast, k: Kind) {
        match (t, k) {
            (Ast::Var(v), Kind::At | Kind::Path | Kind::Owner) => {
                self.owned.insert(v.clone());
            }
            (Ast::Var(v), Kind::Name) => {
                self.names.insert(v.clone());
            }
            (Ast::Var(v), Kind::Every) => {
                self.owned.insert(v.clone());
                self.names.insert(v.clone());
            }
            (Ast::Fun(f, xs), Kind::At) if f == "at" && xs.len() == 3 => {
                self.add(&xs[0], Kind::Path);
            }
            (Ast::Fun(f, xs), Kind::Value) if f == "result" && xs.len() == 1 => {
                self.add(&xs[0], Kind::At);
            }
            _ => {}
        }
    }

    /// Whether some unit has all facts that match either, where `pure` says that one of them
    /// follows from its name.
    fn meet(&self, other: &Ties, pure: bool) -> bool {
        !self.owned.is_disjoint(&other.owned) || pure && !self.names.is_disjoint(&other.names)
    }

    fn extend(&mut self, other: Ties) {
        self.owned.extend(other.owned);
        self.names.extend(other.names);
    }
}

/// Variables an aggregate shares with the rest of the rule, where `outer` holds the rest's.
pub(crate) fn seen_vars(l: &Lit, outer: &BTreeSet<String>) -> BTreeSet<String> {
    match l {
        Lit::Agg { guards, .. } => {
            let guards: BTreeSet<String> = guards.iter().flat_map(|(_, t)| term_vars(t)).collect();
            let all = all_vars(l);
            all.into_iter()
                .filter(|v| outer.contains(v) || guards.contains(v))
                .collect()
        }
        l => all_vars(l),
    }
}

/// Both revisions the same, or one still unknown.
pub(crate) fn same_base(a: Option<bool>, b: Option<bool>) -> bool {
    a.is_none() || b.is_none() || a == b
}

/// A body as parts, each evaluable per unit, and the literals that belong to none.
pub(crate) fn parts(
    body: &[Lit],
    outer: &BTreeSet<String>,
    classes: &Classes,
) -> (Vec<Part>, Vec<Lit>) {
    let (mut parts, mut rest): (Vec<Part>, Vec<Lit>) = (vec![], vec![]);
    for l in body {
        let Lit::Atom { neg: false, atom } = l else {
            rest.push(l.clone());
            continue;
        };
        let Class::Local(scope) = class_of(classes, atom) else {
            rest.push(l.clone());
            continue;
        };
        let mut new = Part {
            base: scope.base,
            lits: vec![l.clone()],
            bound: all_vars(l),
            pure: scope.pure,
            ties: Ties::of(atom, &scope.kinds),
        };
        let mut apart = vec![];
        for p in parts {
            if same_base(p.base, new.base) && p.ties.meet(&new.ties, p.pure || new.pure) {
                new.base = p.base.or(new.base);
                new.lits.splice(0..0, p.lits);
                new.bound.extend(p.bound);
                new.pure &= p.pure;
                new.ties.extend(p.ties);
            } else {
                apart.push(p);
            }
        }
        apart.push(new);
        parts = apart;
    }
    // Move what a part can decide into it, until nothing moves: a table lookup may bind what
    // the next comparison needs.
    loop {
        let before = rest.len();
        let mut stay = vec![];
        for l in rest {
            let owner = (0..parts.len()).find(|&i| parts[i].takes(&l, outer, classes));
            match owner {
                Some(i) => parts[i].lits.push(l),
                None => stay.push(l),
            }
        }
        rest = stay;
        if rest.len() == before {
            return (parts, rest);
        }
    }
}

impl Part {
    /// Whether all facts about a value of this variable are in the part's unit.
    pub fn owns_value(&self, v: &str) -> bool {
        self.ties.owned.contains(v)
    }

    /// Whether `l` can be decided inside this part; what it binds is then bound here.
    fn takes(&mut self, l: &Lit, outer: &BTreeSet<String>, classes: &Classes) -> bool {
        match l {
            Lit::Atom { neg: false, atom } => {
                let vars = all_vars(l);
                let ok = *class_of(classes, atom) == Class::Const && !vars.is_disjoint(&self.bound);
                if ok {
                    self.bound.extend(vars);
                }
                ok
            }
            Lit::Atom { neg: true, atom } => {
                let vars = all_vars(l);
                !vars.is_empty()
                    && vars.is_subset(&self.bound)
                    && match class_of(classes, atom) {
                        Class::Const => true,
                        Class::Local(s) => {
                            // A pure part takes only what is as pure as it is: that shares no
                            // owned variable with it.
                            same_base(self.base, s.base)
                                && Ties::of(atom, &s.kinds).meet(&self.ties, s.pure)
                        }
                        Class::Global => false,
                    }
            }
            Lit::Cmp(op, a, b) => self.takes_cmp(*op, a, b),
            Lit::Agg { elems, guards, .. } => {
                let group: BTreeSet<String> = elems
                    .iter()
                    .flat_map(|e| {
                        let mut v: BTreeSet<String> = e.tuple.iter().flat_map(term_vars).collect();
                        v.extend(e.cond.iter().flat_map(all_vars));
                        v
                    })
                    .filter(|v| outer.contains(v))
                    .collect();
                if group.is_empty()
                    || !group.is_subset(&self.bound)
                    || !elems.iter().all(|e| self.owns(&e.cond, classes))
                {
                    return false;
                }
                let mut gives = BTreeSet::new();
                for (op, t) in guards {
                    let vars = term_vars(t);
                    if vars.is_subset(&self.bound) {
                        continue;
                    }
                    match t {
                        Ast::Var(_) if *op == Cmp::Eq => gives.extend(vars),
                        _ => return false,
                    }
                }
                self.bound.extend(gives);
                true
            }
        }
    }

    fn takes_cmp(&mut self, op: Cmp, a: &Ast, b: &Ast) -> bool {
        let (va, vb) = (term_vars(a), term_vars(b));
        if va.is_empty() && vb.is_empty() {
            return false;
        }
        let (ka, kb) = (va.is_subset(&self.bound), vb.is_subset(&self.bound));
        if ka && kb {
            return true;
        }
        // `Y = X+1` gives Y a value once X has one.
        let (from_a, from_b) = (ka && !va.is_empty(), kb && !vb.is_empty());
        let gives = match (a, b) {
            (_, Ast::Var(_)) if from_a => vb,
            (Ast::Var(_), _) if from_b => va,
            _ => return false,
        };
        if op == Cmp::Eq {
            self.bound.extend(gives);
        }
        op == Cmp::Eq
    }

    /// Whether every fact an aggregate's condition can match is in this part's unit.
    fn owns(&self, cond: &[Lit], classes: &Classes) -> bool {
        let mut known = self.ties.clone();
        let mut left: Vec<(bool, bool, Ties)> = vec![];
        for l in cond {
            let Lit::Atom { neg, atom } = l else { continue };
            match class_of(classes, atom) {
                Class::Const => {}
                Class::Global => return false,
                Class::Local(s) => {
                    if !same_base(self.base, s.base) {
                        return false;
                    }
                    left.push((*neg, s.pure, Ties::of(atom, &s.kinds)));
                }
            }
        }
        loop {
            let before = left.len();
            left.retain(|(neg, pure, ties)| {
                let linked = ties.meet(&known, *pure);
                if linked && !neg {
                    known.extend(ties.clone());
                }
                !linked
            });
            if left.is_empty() {
                return true;
            }
            if left.len() == before {
                return false;
            }
        }
    }

    /// What a head argument built from this part says about the unit.
    pub fn kind(&self, t: &Ast, classes: &Classes) -> Kind {
        match t {
            Ast::Var(v) => {
                let of = self.uses(v, classes);
                [
                    Kind::At,
                    Kind::Path,
                    Kind::Owner,
                    Kind::Every,
                    Kind::Value,
                    Kind::Name,
                ]
                .into_iter()
                .find(|k| of.contains(k))
                .unwrap_or(Kind::Free)
            }
            Ast::Int(_) | Ast::Const(_) | Ast::Str(_) => Kind::Value,
            Ast::Fun(f, xs) if f == "at" && xs.len() == 3 => match self.kind(&xs[0], classes) {
                Kind::Path => Kind::At,
                _ => Kind::Free,
            },
            Ast::Fun(f, xs) if f == "result" && xs.len() == 1 => match self.kind(&xs[0], classes) {
                Kind::At => Kind::Value,
                _ => Kind::Free,
            },
            _ => Kind::Free,
        }
    }

    /// The kinds of the positions `v` is matched at. One is enough: they all hold one term.
    fn uses(&self, v: &str, classes: &Classes) -> Vec<Kind> {
        let var = Ast::Var(v.to_string());
        let mut out = vec![];
        for l in &self.lits {
            let Lit::Atom { neg: false, atom } = l else {
                continue;
            };
            let Class::Local(s) = class_of(classes, atom) else {
                continue;
            };
            for (t, &k) in atom.args.iter().zip(&s.kinds) {
                match t {
                    t if *t == var => out.push(k),
                    Ast::Fun(f, xs)
                        if k == Kind::Value
                            && f == "result"
                            && xs == std::slice::from_ref(&var) =>
                    {
                        out.push(Kind::At);
                    }
                    Ast::Fun(f, xs)
                        if k == Kind::At && f == "at" && xs.first().is_some_and(|x| *x == var) =>
                    {
                        out.push(Kind::Path);
                    }
                    _ => {}
                }
            }
        }
        out
    }
}
