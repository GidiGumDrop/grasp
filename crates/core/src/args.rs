//! Whose arguments the rules look at. `call(S,_,_,"get"), arg(S,0,V)` has use for the arguments
//! of calls of `get` alone, and working out what an argument is costs more than anything else a
//! call says.

use crate::facts::inner;
use crate::reads::{Bound, Tables, Values};
use grasp_engine::split::Local;
use grasp_engine::syntax::{Ast, Atom, Lit};
use grasp_link::{A, Args};
use rustc_hash::FxHashMap;
use std::collections::{BTreeMap, BTreeSet};

/// What a call has to be: its context, its name and one of its targets.
type Call = [Values; 3];

/// One way in which rules read arguments: of which calls, under which keys, with which values.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Read {
    call: Call,
    key: Values,
    value: Values,
}

/// Ways are told apart by the bits of a number.
const MANY: usize = 64;
/// Ways a call can be what one literal asks. With more it counts as any.
const WAYS: usize = 16;

/// Predicate, arity and argument.
type Place = (String, usize, usize);

struct Finder<'r> {
    local: &'r Local,
    /// Its facts are `was(..)`.
    base: bool,
    tables: Tables<'r>,
    /// What calls an argument of a derived predicate can be, or None for any.
    known: BTreeMap<Place, Option<Vec<Call>>>,
}

/// What both allow.
fn both(a: &Values, b: &Values) -> Values {
    match (a, b) {
        (Some(a), Some(b)) => Some(a & b),
        (one, other) => one.clone().or_else(|| other.clone()),
    }
}

/// The literals of `body` that have to hold for it to.
fn holding(body: &[Lit]) -> impl Iterator<Item = &Atom> {
    body.iter().filter_map(|l| match l {
        Lit::Atom { neg: false, atom } => Some(atom),
        _ => None,
    })
}

impl<'r> Finder<'r> {
    /// The fact of this revision a literal is about.
    fn fact<'a>(&self, atom: &'a Atom) -> Option<&'a str> {
        match atom.name.strip_prefix("was ") {
            Some(name) => self.base.then_some(name),
            None => (!self.base).then_some(&*atom.name),
        }
    }

    /// What the call `site` stands for has to be where all of `atoms` hold.
    fn calls(&mut self, site: &str, atoms: &[&Atom], bound: &Bound) -> Vec<Call> {
        let mut ways: Vec<Call> = vec![Call::default()];
        for atom in atoms {
            let name = self.fact(atom).unwrap_or("");
            let is_site = |t: &Ast| matches!(t, Ast::Var(v) if v == site);
            for i in (0..atom.args.len()).filter(|&i| is_site(&atom.args[i])) {
                let value = |i: usize| crate::reads::values(&atom.args[i], bound);
                let more = match (name, atom.args.len(), i) {
                    ("call", 4, 0) => vec![[value(2), value(3), None]],
                    ("target", 2, 0) => vec![[None, None, value(1)]],
                    _ => match self.derived((atom.name.clone(), atom.args.len(), i)) {
                        Some(calls) => calls,
                        None => continue,
                    },
                };
                if ways.len() * more.len() <= WAYS {
                    let join = |a: &Call, b: &Call| std::array::from_fn(|i| both(&a[i], &b[i]));
                    let pairs = ways
                        .iter()
                        .flat_map(|a| more.iter().map(move |b| join(a, b)));
                    ways = pairs.collect::<BTreeSet<_>>().into_iter().collect();
                }
            }
        }
        ways
    }

    /// What calls the argument at `place` can be, if rules derive the predicate and all say.
    fn derived(&mut self, place: Place) -> Option<Vec<Call>> {
        if let Some(known) = self.known.get(&place) {
            return known.clone();
        }
        // While it is being worked out, and so for a rule that reads its own predicate: any.
        self.known.insert(place.clone(), None);
        let (name, arity, i) = &place;
        let local = self.local;
        let rules = local.rules.iter();
        let mut rules = rules.filter(|r| r.head.name == *name && r.head.args.len() == *arity);
        let all = rules.try_fold(BTreeSet::new(), |mut all, r| {
            let Ast::Var(v) = &r.head.args[*i] else {
                return None;
            };
            let atoms: Vec<&Atom> = holding(&r.body).collect();
            let bound = self.tables.bind(&r.body, &Bound::new());
            all.extend(self.calls(v, &atoms, &bound));
            Some(all)
        });
        let calls =
            all.filter(|a| !a.is_empty() && a.len() <= WAYS && !a.contains(&Call::default()));
        let calls: Option<Vec<Call>> = calls.map(|a| a.into_iter().collect());
        self.known.insert(place, calls.clone());
        calls
    }

    /// Every way `body` reads arguments, where all of `outer` has to hold too.
    fn reads(
        &mut self,
        body: &'r [Lit],
        outer: &[&'r Atom],
        bound: &Bound,
        out: &mut BTreeSet<Read>,
    ) {
        let bound = self.tables.bind(body, bound);
        let atoms: Vec<&Atom> = outer.iter().copied().chain(holding(body)).collect();
        for l in body {
            match l {
                Lit::Atom { atom, .. } => {
                    let ([site, key, value], Some("arg")) = (&atom.args[..], self.fact(atom))
                    else {
                        continue;
                    };
                    let calls = match site {
                        Ast::Var(v) => self.calls(v, &atoms, &bound),
                        _ => vec![Call::default()],
                    };
                    let [key, value] = [key, value].map(|t| crate::reads::values(t, &bound));
                    out.extend(calls.into_iter().map(|call| Read {
                        call,
                        key: key.clone(),
                        value: value.clone(),
                    }));
                }
                Lit::Cmp(..) => {}
                Lit::Agg { elems, .. } => {
                    for e in elems {
                        self.reads(&e.cond, &atoms, &bound, out);
                    }
                }
            }
        }
    }
}

/// Which ways an argument suits.
#[derive(Default)]
struct Index {
    /// Those that take any.
    any: u64,
    /// Those that take a string without escapes, by what is between its quotes.
    names: FxHashMap<Box<str>, u64>,
    rest: Vec<(String, u64)>,
}

impl Index {
    fn of<'r>(each: impl Iterator<Item = &'r Values>) -> Index {
        let mut out = Index::default();
        for (i, values) in each.enumerate() {
            let way = 1 << i;
            let Some(values) = values else {
                out.any |= way;
                continue;
            };
            for v in values {
                match inner(v) {
                    Some(name) if !name.contains('\\') => {
                        *out.names.entry(name.into()).or_default() |= way
                    }
                    _ => out.rest.push((v.clone(), way)),
                }
            }
        }
        out
    }

    /// Those of `among` that take `a`.
    fn get(&self, among: u64, a: &A) -> u64 {
        let name = match *a {
            A::Q(s) | A::S(_, s) => self.names.get(s),
            A::R(s) => inner(s).and_then(|s| self.names.get(s)),
            _ => None,
        };
        let rest = self.rest.iter();
        let rest = rest.filter(|(text, way)| among & way != 0 && a.is(text));
        let first = among & (self.any | name.unwrap_or(&0));
        rest.fold(first, |bits, (_, way)| bits | way)
    }
}

/// The ways rules read arguments, to ask about each call and argument.
pub(crate) struct ArgReads {
    /// Context, name and target.
    call: [Index; 3],
    key: Index,
    value: Index,
    /// The ways with only strings for values.
    strings: u64,
}

impl ArgReads {
    /// The ways `local` does, or None when there are too many to tell apart or it hands on
    /// every argument.
    pub fn of(local: &Local, base: bool, external: &BTreeMap<String, usize>) -> Option<ArgReads> {
        let whole = |(name, n): &(String, usize)| *n == 3 && matches!(&**name, "arg" | "was arg");
        if local.exports.iter().any(whole) {
            return None;
        }
        let mut finder = Finder {
            local,
            base,
            tables: Tables::of(&local.rules, external),
            known: BTreeMap::new(),
        };
        let mut reads = BTreeSet::new();
        for r in &local.rules {
            finder.reads(&r.body, &[], &Bound::new(), &mut reads);
        }
        if reads.len() > MANY {
            return None;
        }
        let strings = |r: &Read| {
            let values = r.value.as_ref();
            values.is_some_and(|v| v.iter().all(|v| v.starts_with("str(")))
        };
        let strings = reads.iter().enumerate().filter(|(_, r)| strings(r));
        Some(ArgReads {
            strings: strings.fold(0, |bits, (i, _)| bits | 1 << i),
            call: std::array::from_fn(|i| Index::of(reads.iter().map(move |r| &r.call[i]))),
            key: Index::of(reads.iter().map(|r| &r.key)),
            value: Index::of(reads.iter().map(|r| &r.value)),
        })
    }
}

impl Args for ArgReads {
    fn of_call(&self, ctx: &str, name: A, targets: &[A]) -> u64 {
        let [ctxs, names, all] = &self.call;
        let ways = names.get(ctxs.get(u64::MAX, &A::R(ctx)), &name);
        let each = targets.iter().map(|t| all.get(ways, t));
        each.fold(ways & all.any, |bits, more| bits | more)
    }

    fn with_key(&self, among: u64, key: A) -> u64 {
        self.key.get(among, &key)
    }

    fn strings_only(&self, among: u64) -> bool {
        among & !self.strings == 0
    }

    fn with_value(&self, among: u64, value: &A) -> bool {
        among & self.value.any != 0 || self.value.get(among, value) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grasp_engine::read::parse;

    /// What `rules` read of a call: whether they have use for its argument.
    fn uses(rules: &str) -> impl Fn(&str, &str, &[&str], &str, &str) -> bool {
        let local = Local {
            rules: parse(rules).expect("the rules parse"),
            exports: vec![("out".into(), 1)],
        };
        let reads = ArgReads::of(&local, false, &BTreeMap::new()).expect("few ways");
        move |ctx, name, targets, key, value| {
            let targets: Vec<A> = targets.iter().map(|t| A::Q(t)).collect();
            let ways = reads.of_call(ctx, A::Q(name), &targets);
            let ways = reads.with_key(ways, A::Q(key));
            ways != 0 && reads.with_value(ways, &A::R(value))
        }
    }

    #[test]
    fn only_calls_some_rule_asks_for_have_arguments() {
        let on = uses(
            "verb((\"get\";\"put\")).\n\
             out(F) :- call(S,F,decorator,V), verb(V), arg(S,\"tags\",_).\n\
             out(S) :- made(S,_), not arg(S,\"safe\",int(1)).\n\
             made(S,T) :- target(S,T), T = \"x\".\n\
             made(S,T) :- target(S,T), kind(T).\n\
             kind(\"m.K\").",
        );
        assert!(on("decorator", "get", &[], "tags", "none"));
        assert!(!on("body", "get", &[], "tags", "none"));
        assert!(!on("decorator", "post", &[], "tags", "none"));
        assert!(!on("decorator", "get", &["m.K"], "name", "none"));
        // One rule for `made` does not say which target, so any call can be meant.
        assert!(on("body", "f", &["m.L"], "safe", "int(1)"));
        assert!(!on("body", "f", &["m.L"], "safe", "int(2)"));
    }

    #[test]
    fn what_a_helper_asks_counts() {
        let on = uses(
            "out(S) :- made(S), arg(S,_,V), V != none.\n\
             made(S) :- target(S,\"m.K\").\n\
             made(S) :- call(S,_,_,\"k\"), old(S).\n\
             out(N) :- N = #count{ S : arg(S,\"n\",_), call(S,_,_,\"c\") }.",
        );
        assert!(on("body", "f", &["m.J", "m.K"], "a", "none"));
        assert!(on("body", "k", &[], "a", "none"));
        assert!(!on("body", "f", &["m.J"], "a", "none"));
        assert!(on("body", "c", &[], "n", "none"));
        assert!(!on("body", "c", &[], "a", "none"));
    }

    #[test]
    fn a_rule_that_reads_itself_asks_for_nothing() {
        let loops = "out(S) :- a(S), arg(S,\"k\",_). a(S) :- a(S), target(S,\"x\").";
        assert!(uses(loops)("body", "f", &["x"], "k", "none"));
    }

    #[test]
    fn arguments_that_are_handed_on_are_all_made() {
        let local = Local {
            rules: vec![],
            exports: vec![("arg".into(), 3)],
        };
        assert!(ArgReads::of(&local, false, &BTreeMap::new()).is_none());
    }
}
