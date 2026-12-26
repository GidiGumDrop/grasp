//! Evaluating rules file by file and joining the results gives what evaluating them over all
//! facts at once gives.

use grasp_engine::batch::Batch;
use grasp_engine::demand::{Input, Units};
use grasp_engine::split::{Kind, Source, split};
use grasp_engine::{Engine, read};
use std::collections::BTreeSet;

fn source(pred: &str, arity: usize) -> Option<Source> {
    use Kind::*;
    let kinds = match pred {
        "call" => vec![At, Owner],
        "target" => vec![At, Free],
        "arg" => vec![At, Name, Value],
        "chain" => vec![At, At],
        "module" => vec![Owner, Path],
        "def" => vec![Owner, At],
        "named" => vec![Owner, Name],
        "ref" => vec![Owner, Free],
        "word" => vec![Name, Free],
        _ => return None,
    };
    let pure = pred == "word";
    (kinds.len() == arity).then_some(Source { kinds, pure })
}

/// The arguments of a fact's text, split at its top-level commas.
fn args(fact: &str) -> Vec<&str> {
    let (_, inner) = fact.split_once('(').expect(fact);
    let inner = &inner[..inner.len() - 1];
    let (mut out, mut depth, mut from) = (vec![], 0, 0);
    for (i, c) in inner.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&inner[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&inner[from..]);
    out
}

/// Files as units: those with one value where the kind is `Owner` become one.
fn units(files: &[Vec<String>]) -> Vec<Vec<String>> {
    let mut out: Vec<(BTreeSet<String>, Vec<String>)> = vec![];
    for facts in files {
        let mut own = BTreeSet::new();
        for f in facts {
            let a = args(f);
            let s = source(f.split_once('(').expect(f).0, a.len()).expect(f);
            let is = |k: &Kind| *k == Kind::Owner;
            own.extend(
                s.kinds
                    .iter()
                    .zip(a)
                    .filter(|(k, _)| is(k))
                    .map(|(_, v)| v.to_string()),
            );
        }
        let mut new = (own, facts.clone());
        for u in std::mem::take(&mut out) {
            if u.0.is_disjoint(&new.0) {
                out.push(u);
            } else {
                new.0.extend(u.0);
                new.1.extend(u.1);
            }
        }
        out.push(new);
    }
    out.into_iter().map(|u| u.1).collect()
}

struct Memory(Vec<Vec<u8>>);

impl Units for Memory {
    fn count(&self) -> usize {
        self.0.len()
    }

    fn read<'a>(&'a self, unit: usize, _: &'a mut Vec<u8>) -> Option<&'a [u8]> {
        self.0.get(unit).map(Vec::as_slice)
    }
}

/// `outputs` over the facts of each file, `(now, base)`, evaluated at once and unit by unit.
/// Relations with more than `small` rows are read as they are needed.
fn both(
    rules: &str,
    outputs: &[(&str, usize)],
    files: &[(Vec<String>, Vec<String>)],
    small: u64,
) -> [BTreeSet<String>; 2] {
    let mut whole = Engine::new(rules).expect(rules);
    let mut buf = vec![];
    for (now, base) in files {
        for f in now {
            whole.stage(f, true, &mut buf).expect(f);
        }
        for f in base {
            whole.stage(&format!("was({f})"), true, &mut buf).expect(f);
        }
    }
    whole.commit().unwrap();

    let wanted: Vec<(String, usize)> = outputs.iter().map(|(n, a)| (n.to_string(), *a)).collect();
    let s = split(&read::parse(rules).expect(rules), &wanted, &source);
    let mut global = Engine::from_rules(s.global).expect(rules);
    let sides = [(s.now, false), (s.base, true)].map(|(local, base)| {
        let exports = local.exports.clone();
        let mut batch = Batch::new(local).expect(rules);
        let mut rows = vec![batch.constant()];
        let side: Vec<Vec<String>> = files
            .iter()
            .map(|f| if base { f.1.clone() } else { f.0.clone() })
            .collect();
        for unit in units(&side) {
            for fact in &unit {
                let text = if base {
                    format!("was({fact})")
                } else {
                    fact.clone()
                };
                let name = read::fact(&text, batch.terms(), &mut buf).expect(fact);
                if let Some(rel) = batch.source(&name, buf.len()) {
                    batch.insert(rel, &buf);
                }
            }
            rows.push(batch.finish().unwrap().0);
        }
        (exports, Memory(rows))
    });
    let inputs = sides
        .each_ref()
        .map(|(exports, units)| Input { exports, units });
    global.evaluate(&inputs, &wanted, small).expect(rules);
    [&whole, &global].map(|e| {
        let mut out = BTreeSet::new();
        for (name, arity) in outputs {
            for row in e.rows(name, *arity) {
                let mut s = name.to_string();
                e.terms.show_args(row, &mut s);
                out.insert(s);
            }
        }
        out
    })
}

/// A small deterministic generator (splitmix64).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n as u64) as usize
    }

    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
}

const NAMES: [&str; 3] = ["\"n_a\"", "\"n_b\"", "\"b\""];

/// What the name `n` says wherever it is.
fn words(n: &str) -> Vec<String> {
    match n {
        "\"n_a\"" => vec![format!("word({n},\"a\")"), format!("word({n},\"n\")")],
        "\"n_b\"" => vec![format!("word({n},\"b\")"), format!("word({n},\"n\")")],
        _ => vec![format!("word({n},{n})")],
    }
}

fn facts(r: &mut Rng, file: usize) -> Vec<String> {
    let at = |r: &mut Rng| format!("at(\"f{file}\",{},{})", 1 + r.below(2), r.below(3));
    let sym = |r: &mut Rng| {
        r.pick(&["\"a\"", "\"b\"", "\"c\"", "\"n_a\"", "\"n_b\""])
            .to_string()
    };
    // Mostly symbols of its own, so that most files are units.
    let own = |r: &mut Rng| match r.below(6) {
        0 => r.pick(&["\"a\"", "\"b\"", "\"c\""]).to_string(),
        _ => [["\"a\"", "\"d\""], ["\"b\"", "\"e\""], ["\"c\"", "\"g\""]][file][r.below(2)]
            .to_string(),
    };
    let mut out = vec![format!("module(\"m{file}\",\"f{file}\")")];
    for _ in 0..r.below(12) {
        let s = at(r);
        let fact = match r.below(7) {
            0 => format!("call({s},{})", own(r)),
            1 => format!("target({s},{})", sym(r)),
            2 => format!("chain({s},{})", at(r)),
            3 => format!("def({},{s})", own(r)),
            4 => format!("ref({},{})", own(r), sym(r)),
            5 => {
                let n = r.pick(&NAMES);
                out.extend(words(n));
                format!("named({},{n})", own(r))
            }
            _ => {
                let v = match r.below(4) {
                    0 => format!("result({})", at(r)),
                    1 => format!("ref({})", sym(r)),
                    2 => "2".to_string(),
                    _ => sym(r),
                };
                let k = r.pick(&["0", "1", "\"b\"", "\"n_a\""]);
                if k.starts_with('"') {
                    out.extend(words(k));
                }
                format!("arg({s},{k},{v})")
            }
        };
        out.push(fact);
    }
    out
}

/// A random rule about names and what follows from them, with few variables, so that they join.
fn name_rule(r: &mut Rng, rank: usize) -> String {
    const W: [&str; 2] = ["W", "V"];
    const X: [&str; 4] = ["X", "Y", "W", "_"];
    let atom = |r: &mut Rng, below: usize| match r.below(10 + 2 * below) {
        0 | 1 => format!("named({},{})", r.pick(&X), r.pick(&W)),
        2 => format!("arg(_,{},{})", r.pick(&W), r.pick(&X)),
        3..6 => format!("word({},{})", r.pick(&W), r.pick(&X)),
        6 => format!("k({},{})", r.pick(&X), r.pick(&W)),
        7 => format!("def({},_)", r.pick(&X)),
        8 | 9 => format!("target(_,{})", r.pick(&X)),
        n => format!(
            "p{}({},{})",
            (n - 10) / 2,
            r.pick(&["W", "V", "X"]),
            r.pick(&X)
        ),
    };
    let mut body: Vec<String> = (0..1 + r.below(3)).map(|_| atom(r, rank + 1)).collect();
    match r.below(5) {
        0 => body.push(format!("not {}", atom(r, rank))),
        1 => body.push(format!(
            "#count{{ G : {} }} > 1",
            atom(r, rank).replace('_', "G")
        )),
        _ => {}
    }
    let head = [r.pick(&["W", "V", "X"]), r.pick(&["X", "Y", "W", "\"b\""])];
    format!("p{rank}({},{}) :- {}.", head[0], head[1], body.join(", "))
}

/// A random rule that chooses places by what is said of them there and in other files.
fn choice_rule(r: &mut Rng, rank: usize) -> String {
    const X: [&str; 4] = ["X", "Y", "\"a\"", "_"];
    let about = |r: &mut Rng, s: &str| {
        let world = if r.below(6) == 0 { "was" } else { "" };
        let x = r.pick(&X);
        let a = match r.below(6) {
            0 | 1 => format!("target({s},{})", r.pick(&["\"a\"", "\"b\"", "X"])),
            2 => format!("arg({s},{},{x})", r.pick(&["0", "\"b\"", "_"])),
            3 => format!("def({x},{s})"),
            4 => format!("chain({s},T)"),
            _ => format!("call({s},{x})"),
        };
        if world.is_empty() {
            a
        } else {
            format!("{world}({a})")
        }
    };
    let mut body = vec![about(r, "S")];
    for _ in 0..1 + r.below(3) {
        let s = r.pick(&["S", "S", "T"]);
        body.push(match r.below(6) {
            0 => about(r, s),
            1 => format!("named(Y,{})", r.pick(&NAMES)),
            2 => format!("k({},_)", r.pick(&X)),
            3 if rank > 0 => format!("not p{}({s},_)", r.below(rank)),
            _ => format!("p{}({s},{})", r.below(rank + 1), r.pick(&X)),
        });
    }
    let head = [r.pick(&["S", "S", "S", "T"]), r.pick(&["X", "Y", "\"a\""])];
    format!("p{rank}({},{}) :- {}.", head[0], head[1], body.join(", "))
}

/// A random rule over the sources, constants `k`, and `p`..`t` of lower rank than the head.
fn rule(r: &mut Rng, rank: usize) -> String {
    const S: [&str; 3] = ["S", "T", "at(P,L,N)"];
    const X: [&str; 5] = ["X", "Y", "Z", "\"a\"", "_"];
    let atom = |r: &mut Rng, base: &str| {
        let (s, x) = (r.pick(&S), r.pick(&X));
        let a = match r.below(9) {
            0 => format!("call({s},{x})"),
            1 => format!("target({s},{x})"),
            2 => format!("chain({s},{})", r.pick(&S)),
            3 => format!("def({x},{s})"),
            4 => format!("ref({x},{})", r.pick(&X)),
            5 => format!("module({x},P)"),
            6 => format!("named({x},{})", r.pick(&["W", "Y", "\"b\"", "_"])),
            7 => format!(
                "word({},{})",
                r.pick(&["W", "Y", "W", "\"n_a\""]),
                r.pick(&X)
            ),
            _ => {
                let v = r.pick(&["result(T)", "result(S)", "ref(X)", "V", "Y", "I", "_"]);
                format!("arg({s},{},{v})", r.pick(&["0", "1", "I", "I+1", "W", "_"]))
            }
        };
        if base.is_empty() {
            a
        } else {
            format!("was({a})")
        }
    };
    let derived = |r: &mut Rng, below: usize| match r.below(below + 1) {
        0 => format!(
            "k({},{})",
            r.pick(&["X", "Y", "I", "W"]),
            r.pick(&["Z", "Y", "I", "_"])
        ),
        n => format!(
            "p{}({},{})",
            n - 1,
            r.pick(&["S", "X", "T", "V", "W"]),
            r.pick(&["X", "Y", "Z", "W"])
        ),
    };
    let world = if r.below(8) == 0 { "was" } else { "" };
    // Start from facts or, half the time where there are any, from earlier conclusions.
    let mut body = match r.below(2) {
        0 if rank > 0 => vec![derived(r, rank), derived(r, rank)],
        _ => vec![atom(r, world)],
    };
    for _ in 0..r.below(4) {
        body.push(match r.below(10) {
            0..4 => atom(r, world),
            4 => atom(r, "was"),
            // The head's own predicate too, positively: recursion.
            5 | 6 => derived(r, rank + 1),
            7 => format!("not {}", atom(r, world)),
            8 if rank > 0 => format!("not {}", derived(r, rank)),
            8 => r
                .pick(&["X != Y", "S != T", "Z = X", "J = I+1", "X < Y"])
                .to_string(),
            _ => {
                let cond = if r.below(3) == 0 && rank > 0 {
                    derived(r, rank)
                } else {
                    atom(r, world)
                };
                let guard = r.pick(&["> 1", "= 0", "= M", "< 2"]);
                format!(
                    "#count{{ G,W : {}, target(G,W) }} {guard}",
                    cond.replace('T', "G")
                )
            }
        });
    }
    let head = [
        r.pick(&["S", "X", "T", "V", "W", "at(P,1,0)"]),
        r.pick(&["X", "Y", "Z", "W", "\"a\"", "M"]),
    ];
    format!("p{rank}({},{}) :- {}.", head[0], head[1], body.join(", "))
}

/// Joins on a name that another file's facts are needed for.
#[test]
fn names_join_across_files() {
    let file = |facts: &[&str]| (facts.iter().map(|f| f.to_string()).collect(), vec![]);
    let words = ["word(\"n_a\",\"a\")", "word(\"n_a\",\"n\")"];
    let cases = [
        // A name one rule takes from a place that says nothing about it.
        (
            "p(W,X) :- named(X,W). p(W,X) :- target(X,W). q(X,Z) :- p(W,X), word(W,Z).",
            [
                file(&["target(at(\"f0\",1,0),\"n_a\")"]),
                file(&["named(\"b\",\"n_a\")", words[0], words[1]]),
            ],
        ),
        // A name that is another file's symbol.
        (
            "p(W,X) :- named(X,W). p(W,S) :- def(W,S). q(X,Z) :- p(W,X), word(W,Z).",
            [
                file(&["def(\"n_a\",at(\"f0\",1,0))"]),
                file(&["named(\"b\",\"n_a\")", words[0], words[1]]),
            ],
        ),
        // One rule follows from the name alone, the other does not.
        (
            "p(W,X) :- word(W,X). p(W,X) :- named(X,W). q(S,X) :- arg(S,W,_), p(W,X).",
            [
                file(&["arg(at(\"f0\",1,0),\"n_a\",2)", words[0], words[1]]),
                file(&["named(\"b\",\"n_a\")", words[0], words[1]]),
            ],
        ),
    ];
    for (rules, files) in cases {
        let [whole, split] = both(rules, &[("q", 2)], &files, 0);
        assert!(
            whole.iter().any(|f| f.starts_with("q(at(\"f0\"")),
            "{rules}: {whole:?}"
        );
        assert_eq!(whole, split, "{rules}");
    }
}

/// Whether a file's rules check what rules over all files are going to ask.
fn asks_early(rules: &str, outputs: &[(&str, usize)]) -> bool {
    let wanted: Vec<(String, usize)> = outputs.iter().map(|(n, a)| (n.to_string(), *a)).collect();
    let s = split(&read::parse(rules).expect(rules), &wanted, &source);
    let of = |rules: &[grasp_engine::syntax::Rule]| {
        rules.iter().any(|r| r.head.name.starts_with("need "))
    };
    of(&s.now.rules) || of(&s.base.rules)
}

/// A file keeps only the calls that a rule over all files can choose, and the result stays.
#[test]
fn files_ask_what_a_joined_rule_needs() {
    let file = |facts: &[&str]| (facts.iter().map(|f| f.to_string()).collect(), vec![]);
    let files = [
        file(&[
            "call(at(\"f0\",1,0),\"a\")",
            "target(at(\"f0\",1,0),\"x\")",
            "call(at(\"f0\",2,0),\"a\")",
            "target(at(\"f0\",2,0),\"y\")",
        ]),
        file(&["def(\"b\",at(\"f1\",1,0))", "named(\"b\",\"n\")"]),
    ];
    let chosen = "chosen(S) :- target(S,\"x\"), def(X,_), named(X,\"n\").";
    let q = "q(S,F) :- call(S,F), chosen(S).";
    let cases = [
        (format!("{chosen} {q}"), true, 1),
        // Another way to be chosen, that says nothing of what the call is.
        (
            format!("{chosen} chosen(S) :- target(S,_), def(X,_). {q}"),
            false,
            2,
        ),
        // One that names something else.
        (
            format!("{chosen} chosen(S) :- target(S,\"y\"), def(X,_). {q}"),
            true,
            2,
        ),
        // Its own predicate is no condition.
        (
            format!("{chosen} chosen(S) :- chosen(S), def(X,_). {q}"),
            false,
            1,
        ),
    ];
    for (rules, early, n) in cases {
        assert_eq!(asks_early(&rules, &[("q", 2)]), early, "{rules}");
        let [whole, split] = both(&rules, &[("q", 2)], &files, 0);
        assert_eq!(whole.len(), n, "{rules}: {whole:?}");
        assert_eq!(whole, split, "{rules}");
    }
}

#[test]
fn random_programs_agree() {
    let mut r = Rng(7);
    let (mut ran, mut nonempty, mut early) = (0, 0, 0);
    while ran < 5000 {
        let mut text = String::from("k(\"a\",\"b\"). k(\"b\",\"b\"). k(1,2). k(\"n\",\"n_b\").\n");
        let draw = [rule, name_rule, choice_rule][r.below(3)];
        for rank in 0..3 {
            for _ in 0..1 + r.below(2) {
                // Most random rules leave a variable unbound: draw until one is safe.
                let safe = std::iter::repeat_with(|| draw(&mut r, rank))
                    .find(|t| Engine::new(t).is_ok())
                    .expect("an endless iterator");
                text.push_str(&safe);
                text.push('\n');
            }
        }
        if r.below(4) == 0 {
            text.push_str("p0(\"a\",\"b\").\n");
        }
        if Engine::new(&text).is_err() {
            continue; // not stratified
        }
        ran += 1;
        let files: Vec<_> = (0..3)
            .map(|f| (facts(&mut r, f), facts(&mut r, f)))
            .collect();
        // Only the last relation is always read whole.
        let outputs = [("p2", 2), ("p1", 2), ("p0", 2)];
        let outputs = &outputs[..1 + r.below(3)];
        let [whole, split] = both(&text, outputs, &files, r.below(3) as u64);
        nonempty += usize::from(whole.len() > 1);
        early += usize::from(asks_early(&text, outputs));
        assert_eq!(whole, split, "rules:\n{text}\nfacts: {files:#?}");
    }
    assert!(nonempty > 1000, "only {nonempty} programs derived anything");
    assert!(early > 100, "only {early} programs ask early");
}
