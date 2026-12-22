//! Leaving out rules that can never derive anything.

use crate::locality::{Pred, pred};
use crate::syntax::{Lit, Rule};
use std::collections::BTreeSet;

/// The rules that some facts can make derive something, given whether a predicate no rule
/// derives can have facts.
pub fn live(mut rules: Vec<Rule>, given: &dyn Fn(&str, usize) -> bool) -> Vec<Rule> {
    let mut heads: BTreeSet<Pred> = BTreeSet::new();
    loop {
        let can = |l: &Lit| match l {
            Lit::Atom { neg: false, atom } => {
                heads.contains(&pred(atom)) || given(&atom.name, atom.args.len())
            }
            _ => true,
        };
        let more = rules.iter().filter(|r| r.body.iter().all(can));
        let more: BTreeSet<Pred> = more.map(|r| pred(&r.head)).collect();
        if more.len() == heads.len() {
            rules.retain(|r| r.body.iter().all(can));
            return rules;
        }
        heads = more;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::parse;

    #[test]
    fn rules_without_a_source_go() {
        let rules = parse(
            "a(X) :- f(X).\n b(X) :- a(X), old(X).\n c(X) :- b(X).\n d(X) :- a(X), not old(X).\n\
             e(1).\n g(X) :- g(X), f(X).\n h(N) :- N = #count{X : old(X)}.",
        )
        .expect("the rules parse");
        let left = live(rules, &|p, n| (p, n) == ("f", 1));
        let heads: Vec<&str> = left.iter().map(|r| r.head.name.as_str()).collect();
        assert_eq!(heads, ["a", "d", "e", "h"]);
    }
}
