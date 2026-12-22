//! Statements of rules as things to look at: written out with what their variables stand for,
//! cut down to what one question needs, and taken apart to see where they stop matching.

use crate::reads::{literals, reads};
use crate::rules::RuleSet;
use grasp_engine::syntax::{AggFun, Ast, Atom, Cmp, Lit, Rule};
use std::collections::{BTreeMap, BTreeSet};

/// What variables stand for, as facts render it.
pub type Values = BTreeMap<String, String>;

/// `t` with its variables replaced by what is known of them.
fn fill(t: &Ast, known: &Values) -> Ast {
    let all = |xs: &[Ast]| xs.iter().map(|x| fill(x, known)).collect();
    match t {
        // A constant is written as it is, whatever it holds.
        Ast::Var(v) => known.get(v).map_or(t.clone(), |s| Ast::Const(s.clone())),
        Ast::Fun(f, xs) => Ast::Fun(f.clone(), all(xs)),
        Ast::Pool(xs) => Ast::Pool(all(xs)),
        Ast::Arith(op, a, b) => Ast::Arith(*op, Box::new(fill(a, known)), Box::new(fill(b, known))),
        _ => t.clone(),
    }
}

fn joined(parts: impl Iterator<Item = String>, by: &str) -> String {
    parts.collect::<Vec<_>>().join(by)
}

/// A fact or conclusion as rules write it; `was x` is how the engine calls `was(x(..))`.
pub fn atom(name: &str, args: &[String]) -> String {
    let (old, name) = match name.strip_prefix("was ") {
        Some(name) => (true, name),
        None => (false, name),
    };
    let text = match args {
        [] => name.to_string(),
        args => format!("{name}({})", args.join(",")),
    };
    if old { format!("was({text})") } else { text }
}

fn atom_text(a: &Atom, known: &Values) -> String {
    let args: Vec<String> = a.args.iter().map(|x| fill(x, known).to_string()).collect();
    atom(&a.name, &args)
}

/// One part of a body as it is written, with what is known of its variables.
pub fn text(l: &Lit, known: &Values) -> String {
    match l {
        Lit::Atom { neg, atom } => {
            let not = if *neg { "not " } else { "" };
            format!("{not}{}", atom_text(atom, known))
        }
        Lit::Cmp(op, a, b) => format!("{} {} {}", fill(a, known), op.text(), fill(b, known)),
        Lit::Agg { fun, elems, guards } => {
            let fun = match fun {
                AggFun::Count => "count",
                AggFun::Sum => "sum",
                AggFun::Min => "min",
                AggFun::Max => "max",
            };
            let elems = elems.iter().map(|e| {
                let tuple = joined(e.tuple.iter().map(|t| fill(t, known).to_string()), ",");
                let cond = joined(e.cond.iter().map(|c| text(c, known)), ", ");
                format!("{tuple} : {cond}")
            });
            let elems = joined(elems, "; ");
            let guards = guards
                .iter()
                .map(|(op, t)| format!(" {} {}", op.text(), fill(t, known)));
            format!("#{fun}{{ {elems} }}{}", joined(guards, ""))
        }
    }
}

/// Add the variables in `t` that are not in `out` yet.
fn variables(t: &Ast, out: &mut Vec<String>) {
    match t {
        Ast::Var(v) if !out.contains(v) => out.push(v.clone()),
        Ast::Fun(_, xs) | Ast::Pool(xs) => xs.iter().for_each(|x| variables(x, out)),
        Ast::Arith(_, a, b) => [a, b].iter().for_each(|x| variables(x, out)),
        _ => {}
    }
}

/// The variables of one part that the rest of its body can see: not those an aggregate counts.
fn outer(l: &Lit, out: &mut Vec<String>) {
    match l {
        Lit::Atom { atom, .. } => atom.args.iter().for_each(|t| variables(t, out)),
        Lit::Cmp(_, a, b) => [a, b].iter().for_each(|t| variables(t, out)),
        Lit::Agg { guards, .. } => guards.iter().for_each(|(_, t)| variables(t, out)),
    }
}

/// The variables of a body, in the order they are first written.
pub fn visible(body: &[Lit]) -> Vec<String> {
    let mut out = vec![];
    body.iter().for_each(|l| outer(l, &mut out));
    out
}

/// The variables that an aggregate's elements use.
fn inner(l: &Lit) -> Vec<String> {
    let mut out = vec![];
    if let Lit::Agg { elems, .. } = l {
        for e in elems {
            e.tuple.iter().for_each(|t| variables(t, &mut out));
            e.cond.iter().for_each(|c| outer(c, &mut out));
        }
    }
    out
}

/// The statements that `wanted` are made of, themselves first.
pub fn made_of<'r>(parsed: &'r [Rule], mut wanted: Vec<&'r Rule>) -> Vec<&'r Rule> {
    let mut i = 0;
    while let Some(r) = wanted.get(i) {
        let read = literals(&r.body);
        let concludes = |r: &&Rule| read.contains(&(&*r.head.name, r.head.args.len()));
        for r in parsed.iter().filter(concludes) {
            if !wanted.iter().any(|w| std::ptr::eq(*w, r)) {
                wanted.push(r);
            }
        }
        i += 1;
    }
    wanted
}

/// `rules` with these statements only, so that no fact is made that they do not read.
pub fn narrowed(rules: &RuleSet, parsed: Vec<Rule>) -> RuleSet {
    let [used, used_base] = reads(&parsed, &rules.external);
    let read: BTreeSet<&str> = parsed
        .iter()
        .flat_map(|r| literals(&r.body))
        .map(|(name, _)| name)
        .collect();
    let external_used = rules.external_used.iter();
    let external_used = external_used
        .filter(|p| read.contains(p.as_str()))
        .cloned()
        .collect();
    RuleSet {
        used,
        used_base,
        external_used,
        parsed,
        ..rules.clone()
    }
}

/// Whether `l` can be checked, and says something about `bound`, once those have values.
fn ready(l: &Lit, bound: &[String], body: &[Lit]) -> bool {
    let known = |vs: &[String]| vs.iter().all(|v| bound.contains(v));
    let side = |t: &Ast| {
        let mut vs = vec![];
        variables(t, &mut vs);
        known(&vs)
    };
    match l {
        Lit::Atom { neg: false, .. } => {
            let mine = visible(std::slice::from_ref(l));
            bound.is_empty() || mine.is_empty() || mine.iter().any(|v| bound.contains(v))
        }
        Lit::Atom { .. } => known(&visible(std::slice::from_ref(l))),
        Lit::Cmp(Cmp::Eq, a, b) => side(a) || side(b),
        Lit::Cmp(_, a, b) => side(a) && side(b),
        Lit::Agg { guards, .. } => {
            let all = visible(body);
            let group = inner(l).into_iter().filter(|v| all.contains(v));
            let gives = |(op, t): &(Cmp, Ast)| *op == Cmp::Eq || side(t);
            known(&group.collect::<Vec<_>>()) && guards.iter().all(gives)
        }
    }
}

/// `body` in an order in which each part is about what those before it found.
pub fn ordered(body: &[Lit]) -> Vec<Lit> {
    let mut left: Vec<&Lit> = body.iter().collect();
    let mut out: Vec<Lit> = vec![];
    while !left.is_empty() {
        let bound = visible(&out);
        let next = left.iter().position(|l| ready(l, &bound, body));
        out.push(left.remove(next.unwrap_or(0)).clone());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use grasp_engine::read::parse;

    fn body(text: &str) -> Vec<Lit> {
        let mut rules = parse(&format!("p :- {text}.")).expect("the body parses");
        rules.remove(0).body
    }

    #[test]
    fn a_body_is_written_as_it_was_read() {
        for text_of in [
            "call(At,_,body,\"x\")",
            "not was(def(F,_,_,_))",
            "N >= (M+1)",
            "#count{ I,J : param(F,I,J), not p(J) } > 7",
        ] {
            assert_eq!(text(&body(text_of)[0], &Values::new()), text_of);
        }
        let known = Values::from([("F".to_string(), "\"a.f\"".to_string())]);
        let counted = body("#count{ I : param(F,I,_) } > 7");
        let filled = "#count{ I : param(\"a.f\",I,_) } > 7";
        assert_eq!(text(&counted[0], &known), filled);
    }

    #[test]
    fn parts_wait_for_what_they_are_about() {
        let written = body(
            "not q(M), N > 3, N = #count{ F : def(F,_,M,_) }, lines(L,K), module(M,_,_), same(L,M)",
        );
        let order: Vec<String> = ordered(&written)
            .iter()
            .map(|l| text(l, &Values::new()))
            .collect();
        assert_eq!(
            order,
            [
                "lines(L,K)",
                "same(L,M)",
                "not q(M)",
                "#count{ F : def(F,_,M,_) } = N",
                "N > 3",
                "module(M,_,_)",
            ]
        );
        assert_eq!(visible(&written), ["M", "N", "L", "K"]);
    }
}
