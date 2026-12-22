//! What a file's facts must say for a global rule to have use for them.
//!
//! `wide(S) :- call(S,_), chosen(S)` keeps every call for the rest of the rules to look through,
//! when `chosen` takes more than one unit to decide. But if every rule for `chosen(S)` asks for
//! facts about `S` that are in the same unit as the call, the unit can ask for them too, and most
//! calls go no further.

use crate::ir::collect;
use crate::locality::{Class, Pred, class_of, names, outer_vars, pred};
use crate::part::{Part, parts};
use crate::split::Splitter;
use crate::syntax::{Ast, Atom, Lit, Rule};
use std::collections::BTreeSet;

/// A predicate's argument, in one revision.
pub(crate) type Key = (Pred, usize, Option<bool>);

impl Splitter<'_> {
    /// Conditions on `part`'s variables that `rest` implies, as literals to add to it.
    pub(crate) fn needs(&mut self, part: &Part, rest: &[Lit]) -> Vec<Lit> {
        let mut out: Vec<Lit> = vec![];
        if part.base.is_none() {
            return out; // it is not known whose facts these are
        }
        for l in rest {
            let Lit::Atom { neg: false, atom } = l else {
                continue;
            };
            if *class_of(&self.classes, atom) != Class::Global {
                continue;
            }
            for (i, t) in atom.args.iter().enumerate() {
                let Ast::Var(v) = t else { continue };
                if !part.owns_value(v) {
                    continue;
                }
                if let Some(name) = self.need(&(pred(atom), i, part.base)) {
                    let args = vec![t.clone()];
                    let atom = Atom { name, args };
                    out.push(Lit::Atom { neg: false, atom });
                }
            }
        }
        out
    }

    /// A local predicate that holds for every value `key`'s argument can have, if there is one
    /// that rules anything out.
    fn need(&mut self, key: &Key) -> Option<String> {
        if let Some(known) = self.needed.get(key) {
            return known.clone();
        }
        // For a rule that reads its own predicate there is none.
        self.needed.insert(key.clone(), None);
        let ((name, n), i, base) = key;
        let rules = self.by_head.get(&key.0).cloned().unwrap_or_default();
        let bodies = rules.iter().map(|r| self.need_of(r, *i, *base));
        let bodies = bodies
            .collect::<Option<Vec<_>>>()
            .filter(|b| !b.is_empty())?;
        let need = format!("need {name}/{n} {i} {base:?}");
        for (r, (value, body)) in rules.iter().zip(bodies) {
            let args = vec![value];
            let head = Atom {
                name: need.clone(),
                args,
            };
            self.local(*base).rules.push(Rule {
                head,
                body,
                line: r.line,
            });
        }
        self.needed.insert(key.clone(), Some(need.clone()));
        Some(need)
    }

    /// The head's `i`-th argument and what one unit's facts have to say of it for `r` to hold.
    fn need_of(&mut self, r: &Rule, i: usize, base: Option<bool>) -> Option<(Ast, Vec<Lit>)> {
        let value = &r.head.args[i];
        let Ast::Var(v) = value else { return None };
        let outer = outer_vars(&r.head.args, &r.body);
        let (parts, rest) = parts(&r.body, &outer, &self.classes);
        let of_value = |p: &&Part| p.owns_value(v) && p.base == base;
        let part = parts.iter().find(of_value)?;
        let needs = self.needs(part, &rest);
        if needs.is_empty() && !part.lits.iter().any(|l| self.selects(l)) {
            return None;
        }
        Some((value.clone(), [&part.lits[..], &needs].concat()))
    }

    /// Whether a literal names what it is looking for.
    fn selects(&self, l: &Lit) -> bool {
        let Lit::Atom { neg: false, atom } = l else {
            return false;
        };
        let known = |t: &Ast| {
            let mut vars = vec![];
            collect(t, &mut vars);
            *t != Ast::Any && names(vars).collect::<BTreeSet<_>>().is_empty()
        };
        *class_of(&self.classes, atom) == Class::Const || atom.args.iter().any(known)
    }
}
