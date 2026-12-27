//! Which of the facts that files give some rule can match. Any other is never made.

use grasp_engine::syntax::{Ast, Atom, Lit, Rule};
use grasp_link::{SCHEMA, q};
use std::collections::{BTreeMap, BTreeSet};

/// The constants an argument can be, as facts render them, or None for any value.
pub type Values = Option<BTreeSet<String>>;
/// A fact's arguments.
pub type Pattern = Vec<Values>;
/// Schema predicate -> the patterns some rule reads.
pub type Uses = BTreeMap<String, BTreeSet<Pattern>>;

/// With more values than this an argument counts as any.
const MANY: usize = 256;

/// The predicates a body reads, those in aggregates included.
pub fn literals(body: &[Lit]) -> BTreeSet<(&str, usize)> {
    let mut out = BTreeSet::new();
    for l in body {
        match l {
            Lit::Atom { atom, .. } => drop(out.insert((&*atom.name, atom.args.len()))),
            Lit::Agg { elems, .. } => out.extend(elems.iter().flat_map(|e| literals(&e.cond))),
            Lit::Cmp(..) => {}
        }
    }
    out
}

/// A predicate, its arity where that is asked for, and for some of them the rule it is about.
type Concluded<'r> = (&'r str, usize, Option<&'r str>);

/// The id that a clause of a rule begins with.
fn rule_of(r: &Rule) -> Option<&str> {
    match r.head.args.first() {
        Some(Ast::Str(id)) => Some(id),
        _ => None,
    }
}

/// Whether a body reads the base revision, or what is in `old`. `closely`, so does an aggregate
/// if all that it is over does.
fn reads_old(body: &[Lit], old: &BTreeSet<Concluded>, closely: bool) -> bool {
    body.iter().any(|l| match l {
        Lit::Atom { atom, .. } => {
            let arity = if closely { atom.args.len() } else { 0 };
            atom.name.starts_with("was ") || old.contains(&(&*atom.name, arity, None))
        }
        Lit::Agg { elems, .. } => {
            let all = elems.iter().all(|e| reads_old(&e.cond, old, closely));
            closely && !elems.is_empty() && all
        }
        Lit::Cmp(..) => false,
    })
}

/// What needs the base revision in every way there is to conclude it.
fn concluded(parsed: &[Rule], closely: bool) -> BTreeSet<Concluded<'_>> {
    // What says who concludes it: a rule's id for these two, else the predicate alone.
    fn by(r: &Rule, closely: bool) -> Concluded<'_> {
        let id = rule_of(r).filter(|_| matches!(&*r.head.name, "scope" | "violation"));
        (
            &r.head.name,
            if closely { r.head.args.len() } else { 0 },
            id,
        )
    }
    let mut old = BTreeSet::new();
    loop {
        let mut needs = BTreeMap::new();
        for r in parsed {
            *needs.entry(by(r, closely)).or_insert(true) &= reads_old(&r.body, &old, closely);
        }
        let now: BTreeSet<_> = needs
            .into_iter()
            .filter(|(_, n)| *n)
            .map(|(c, _)| c)
            .collect();
        if now == old {
            return old;
        }
        old = now;
    }
}

/// The rules about change: what they check or find depends on a base revision. Without one, all
/// code is new to them, or none is.
pub fn about_change(parsed: &[Rule]) -> BTreeSet<String> {
    let old = concluded(parsed, false).into_iter();
    old.filter_map(|(.., id)| id.map(str::to_string)).collect()
}

/// The rules whose findings are about change, also where they count what was there, or have
/// nothing but what they cannot tell. This is for what to report: such a rule may have something to
/// say without a base revision too.
pub fn finding_change(parsed: &[Rule]) -> BTreeSet<String> {
    let old = concluded(parsed, true);
    let mut unsure = BTreeMap::new();
    for r in parsed.iter().filter(|r| r.head.name == "unknown") {
        if let Some(id) = rule_of(r) {
            *unsure.entry(id).or_insert(true) &= reads_old(&r.body, &old, true);
        }
    }
    let sure = parsed.iter().filter(|r| r.head.name == "violation");
    for id in sure.filter_map(rule_of) {
        unsure.remove(id);
    }
    let unsure = unsure.into_iter().filter_map(|(id, old)| old.then_some(id));
    let ids = old.iter().filter_map(|(.., id)| *id).chain(unsure);
    ids.map(str::to_string).collect()
}

/// The rules to evaluate. Without a base revision, those about change find nothing.
pub fn with_base(parsed: &[Rule], base: bool) -> Vec<Rule> {
    let mut out = parsed.to_vec();
    if !base {
        let changes = about_change(parsed);
        out.retain(|r| match r.head.args.first() {
            Some(Ast::Str(id)) if matches!(&*r.head.name, "violation" | "unknown") => {
                !changes.contains(id)
            }
            _ => true,
        });
    }
    out
}

/// The values variables can have, for those where that is known.
pub(crate) type Bound = BTreeMap<String, BTreeSet<String>>;

/// A constant as facts render it, or None for any other term.
pub(crate) fn constant(t: &Ast) -> Option<String> {
    let values = values(t, &Bound::new())?;
    let mut values = values.into_iter();
    values.next().filter(|_| values.next().is_none())
}

pub(crate) fn values(t: &Ast, bound: &Bound) -> Values {
    let one = |s: String| Some(BTreeSet::from([s]));
    match t {
        Ast::Str(s) => one(q(s)),
        Ast::Int(n) => one(n.to_string()),
        Ast::Const(c) => one(c.clone()),
        Ast::Var(v) => bound.get(v).cloned(),
        Ast::Pool(xs) => {
            let each = xs.iter().map(|x| values(x, bound));
            let all: BTreeSet<String> = each
                .collect::<Option<Vec<_>>>()?
                .into_iter()
                .flatten()
                .collect();
            (!all.is_empty() && all.len() <= MANY).then_some(all)
        }
        Ast::Fun(name, xs) => {
            let mut parts = vec![String::new()];
            for x in xs {
                let next = values(x, bound)?;
                if parts.len() * next.len() > MANY {
                    return None;
                }
                let longer = |p: &String| {
                    let sep = if p.is_empty() { "" } else { "," };
                    next.iter()
                        .map(|v| format!("{p}{sep}{v}"))
                        .collect::<Vec<_>>()
                };
                parts = parts.iter().flat_map(longer).collect();
            }
            Some(parts.iter().map(|p| format!("{name}({p})")).collect())
        }
        Ast::Any | Ast::Arith(..) => None,
    }
}

/// Predicates that only facts written in the rules give, with those facts' arguments.
pub(crate) struct Tables<'r>(BTreeMap<(&'r str, usize), Option<Vec<&'r [Ast]>>>);

impl<'r> Tables<'r> {
    pub fn of(rules: &'r [Rule], external: &BTreeMap<String, usize>) -> Self {
        let mut all = BTreeMap::new();
        for r in rules {
            let args = &r.head.args[..];
            let table = all
                .entry((r.head.name.as_str(), args.len()))
                .or_insert_with(|| (!external.contains_key(&r.head.name)).then(Vec::new));
            match table {
                Some(rows) if r.body.is_empty() => rows.push(args),
                _ => *table = None,
            }
        }
        Tables(all)
    }

    /// What the tables `body` reads leave its variables, where `outer` holds what is known.
    pub fn bind(&self, body: &[Lit], outer: &Bound) -> Bound {
        let mut out = outer.clone();
        for l in body {
            let Lit::Atom { neg: false, atom } = l else {
                continue;
            };
            let Some(Some(rows)) = self.0.get(&(atom.name.as_str(), atom.args.len())) else {
                continue;
            };
            for (i, a) in atom.args.iter().enumerate() {
                let column = rows.iter().map(|r| values(&r[i], &Bound::new()));
                if let Ast::Var(v) = a
                    && let Some(column) = column.collect::<Option<Vec<_>>>()
                {
                    let column: BTreeSet<String> = column.into_iter().flatten().collect();
                    if column.len() <= MANY {
                        out.insert(v.clone(), column);
                    }
                }
            }
        }
        out
    }

    fn read(&self, body: &[Lit], bound: &Bound, uses: &mut [Uses; 2]) {
        for l in body {
            match l {
                Lit::Atom { atom, .. } => add(atom, bound, uses),
                Lit::Cmp(..) => {}
                Lit::Agg { elems, .. } => {
                    for e in elems {
                        self.read(&e.cond, &self.bind(&e.cond, bound), uses);
                    }
                }
            }
        }
    }
}

fn add(atom: &Atom, bound: &Bound, uses: &mut [Uses; 2]) {
    let old = atom.name.strip_prefix("was ");
    let name = old.unwrap_or(&atom.name);
    if SCHEMA.contains(&(name, atom.args.len())) {
        uses[usize::from(old.is_some())]
            .entry(name.to_string())
            .or_default()
            .insert(atom.args.iter().map(|a| values(a, bound)).collect());
    }
}

/// What `rules` read of files as they are now, and of the base revision's.
pub(crate) fn reads(rules: &[Rule], external: &BTreeMap<String, usize>) -> [Uses; 2] {
    let tables = Tables::of(rules, external);
    let mut uses = [Uses::new(), Uses::new()];
    for r in rules {
        tables.read(&r.body, &tables.bind(&r.body, &Bound::new()), &mut uses);
    }
    uses
}

#[cfg(test)]
mod tests {
    use super::*;
    use grasp_engine::read::parse;

    fn read(text: &str) -> [Vec<(String, Vec<String>)>; 2] {
        let external = BTreeMap::from([("given".to_string(), 1)]);
        let rules = parse(text).expect("the rules parse");
        reads(&rules, &external).map(|uses| {
            let all = uses
                .iter()
                .flat_map(|(p, ps)| ps.iter().map(move |a| (p, a)));
            all.map(|(p, a)| (p.clone(), a.iter().map(show).collect()))
                .collect()
        })
    }

    fn show(v: &Values) -> String {
        let join = |v: &BTreeSet<String>| v.iter().cloned().collect::<Vec<_>>().join("|");
        v.as_ref().map_or("_".into(), join)
    }

    fn fact(pred: &str, args: &[&str]) -> (String, Vec<String>) {
        (pred.into(), args.iter().map(|a| a.to_string()).collect())
    }

    #[test]
    fn a_table_of_constants_limits_what_is_joined_with_it() {
        let [now, was] = read(
            "bad((\"x\";\"y\")). part(\"a\",1).\n\
             p(N) :- word(N,W), bad(W).\n\
             q(N) :- last_word(N,W), part(W,_), not split(N,W,_).\n\
             r(S) :- arg(S,\"k\",ref(W)), bad(W), was(word(S,W)).\n\
             s(F) :- def(F,_,_,_), #count{ W : word(F,W), part(W,_) } > 1.",
        );
        assert_eq!(
            now,
            [
                fact("arg", &["_", "\"k\"", "ref(\"x\")|ref(\"y\")"]),
                fact("def", &["_", "_", "_", "_"]),
                fact("last_word", &["_", "\"a\""]),
                fact("split", &["_", "\"a\"", "_"]),
                fact("word", &["_", "\"a\""]),
                fact("word", &["_", "\"x\"|\"y\""]),
            ]
        );
        assert_eq!(was, [fact("word", &["_", "\"x\"|\"y\""])]);
    }

    #[test]
    fn what_a_rule_finds_may_be_about_change_where_the_rule_is_not() {
        let rules = parse(
            "gone(T) :- was(test(T)), not test(T).\n\
             violation(\"plain\",T,T) :- gone(T).\n\
             violation(\"fewer\",M,M) :- module(M,_), #count{ T : was(def(T,_,M,_)) } > 0.\n\
             violation(\"gone\",M,M) :- module(M,_), #count{ T : gone(T) } > 2.\n\
             violation(\"both\",M,M) :- module(M,_), #count{ T : gone(T); T : test(T) } > 2.\n\
             violation(\"now\",M,M) :- module(M,_), #count{ T : test(T) } > 2.\n\
             test(T,M) :- was(test(T)), was(def(T,_,M,_)).\n\
             unknown(\"now\",T,T) :- gone(T).\n\
             unknown(\"unsure\",T,T) :- gone(T).",
        )
        .expect("the rules parse");
        assert_eq!(about_change(&rules), ["plain"].map(String::from).into());
        let found = finding_change(&rules);
        let all = ["fewer", "gone", "plain", "unsure"];
        assert_eq!(found, all.map(String::from).into());
    }

    #[test]
    fn what_a_rule_cannot_tell_can_be_read_by_another() {
        let rules = |more: &str| {
            let text = "unknown(\"skip\",T,T) :- test(T), was(test(T)).\n\
                        violation(\"review\",T,T) :- test(T), not unknown(\"skip\",T,T).\n";
            parse(&format!("{text}{more}")).expect("the rules parse")
        };
        let all = rules("");
        assert_eq!(about_change(&all), ["review"].map(String::from).into());
        // Some of it can be told without a base revision, so all of it stays.
        let some = rules("unknown(\"review\",T,T) :- def(T,_,_,_).");
        assert_eq!(about_change(&some), BTreeSet::new());
        assert_eq!(with_base(&some, false).len(), some.len());
    }

    #[test]
    fn a_predicate_with_other_sources_limits_nothing() {
        let [now, _] = read(
            "given(\"x\"). derived(\"x\"). derived(N) :- mentioned(N). open(\"x\"). open(1+1).\n\
             p(N) :- word(N,W), given(W).\n\
             q(N) :- word(N,W), derived(W).\n\
             r(N) :- word(N,W), open(W).\n\
             s(N) :- word(N,W), not open(W).",
        );
        assert_eq!(now, [fact("mentioned", &["_"]), fact("word", &["_", "_"])]);
    }
}
