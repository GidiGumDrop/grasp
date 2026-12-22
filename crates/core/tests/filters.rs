//! A check in one pass makes only the facts its rules can match; a session makes all it has
//! rules for and tests them after. Both have to find the same, whatever constants rules name.

mod common;

use common::{Rng, TmpDir};
use grasp_core::check::{Outcome, Session};
use grasp_core::once::{Request, check};
use grasp_core::rules::{self, RuleSet};
use grasp_engine::Engine;
use std::collections::BTreeSet;

const FILES: [(&str, &str); 6] = [
    (
        "app.py",
        "import os\nfrom lib import Field, get, Base\n\nclass Order(Base):\n    user_id: int = Field(0, alias='id')\n    secret_key = Field(default=None)\n\n@get('/a', tags=['x'], safe=1)\ndef list_orders(x: 'get(1) | Field(2)', limit=get(5)):\n    if x == Order.user_id:\n        return os.getenv('HOME', limit)\n    return get(get(x), safe=x.id, tags={'a': 1})\n",
    ),
    (
        "lib.py",
        "class Base:\n    def save(self, how, *, safe=True):\n        self.save('now', safe=0)\n\ndef Field(default=None, alias=''):\n    return get(default, alias=alias)\n\ndef get(path, **more):\n    return Base().save(path, safe=1)\n",
    ),
    (
        "web/a.ts",
        "import { get } from './b';\nexport function run(id: string) {\n  get('/a', { safe: 1 });\n  if (id === 'x') { return get(id, 2); }\n  return console.log(`n ${id}`);\n}\n",
    ),
    (
        "web/b.ts",
        "export function get(path: string, more?: any) { return fetch(path, more); }\n",
    ),
    (
        "src/lib.rs",
        "pub fn get(path: &str, n: u32) -> u32 { save(path, 1); n }\nfn save(path: &str, how: u32) { std::fs::write(path, \"x\").unwrap(); get(\"/a\", how); }\n",
    ),
    (
        "pkg/one.go",
        "package pkg\n\nimport \"os\"\n\nfunc get(path string) string { return os.Getenv(\"HOME\") }\n\nfunc save() { get(\"/a\"); os.Remove(get(\"x\")) }\n",
    ),
];

const SITE: [&str; 3] = ["S", "S", "T"];
const NAME: [&str; 7] = [
    "\"get\"",
    "\"save\"",
    "\"Field\"",
    "\"getenv\"",
    "N",
    "N",
    "_",
];
const SYMBOL: [&str; 7] = [
    "\"lib.get\"",
    "\"lib.Field\"",
    "\"os.getenv\"",
    "\"lib.Base.save\"",
    "X",
    "X",
    "_",
];
const KEY: [&str; 7] = ["0", "1", "\"safe\"", "\"tags\"", "\"alias\"", "K", "_"];
const VALUE: [&str; 8] = [
    "int(1)",
    "str(\"/a\")",
    "str(X)",
    "ref(X)",
    "result(T)",
    "none",
    "V",
    "_",
];

fn literal(r: &mut Rng, helpers: usize) -> String {
    let (s, n, x) = (*r.pick(&SITE), *r.pick(&NAME), *r.pick(&SYMBOL));
    match r.below(12 + 2 * helpers) {
        0..3 => format!("arg({s},{},{})", r.pick(&KEY), r.pick(&VALUE)),
        3 | 4 => format!(
            "call({s},_,{},{n})",
            r.pick(&["body", "decorator", "header", "_"])
        ),
        5 | 6 => format!("target({s},{x})"),
        7 => format!("name({n})"),
        8 => format!(
            "call({s},F,_,{n}), named(F,M), word(M,{})",
            r.pick(&["\"orders\"", "\"get\"", "N"])
        ),
        9 => format!("call({s},F,_,_), compares(F,X,{x},_)"),
        10 => format!(
            "call({s},F,_,_), ref(F,{x},{})",
            r.pick(&["body", "header", "_"])
        ),
        11 => format!("symbol({x})"),
        h => format!("h{}({s},{})", (h - 12) / 2, r.pick(&["X", "N", "_"])),
    }
}

fn body(r: &mut Rng, helpers: usize) -> String {
    let mut all = vec![literal(r, helpers)];
    for _ in 0..r.below(3) {
        let l = literal(r, helpers);
        let one = !l.contains("), ");
        all.push(match r.below(7) {
            0 if one => format!("not {l}"),
            1 if one => format!("#count{{ K,V : arg(S,K,V), {l} }} > {}", r.below(2)),
            _ => l,
        });
    }
    all.join(", ")
}

/// The first rule that has all its variables bound: most random ones do not.
fn safe(r: &mut Rng, mut draw: impl FnMut(&mut Rng) -> String) -> String {
    loop {
        let rule = draw(r);
        if Engine::new(&rule).is_ok() {
            return rule;
        }
    }
}

const HEADER: &str = "rule(\"r\", error). title(\"r\",\"t\"). why(\"r\",\"w\"). fix(\"r\",\"f\"). applies(\"r\",\"a\").\n\
         scope(\"r\",M) :- module(M,_,_).\n\
         name((\"get\";\"save\")). symbol((\"lib.get\";\"os.getenv\";\"lib.Base.save\")).\n";

/// Random rules about calls, on top of helpers that say what some calls are.
fn program(r: &mut Rng) -> String {
    let mut text = String::from(HEADER);
    for h in 0..3 {
        for _ in 0..1 + r.below(2) {
            text += &safe(r, |r| {
                let (site, more) = (*r.pick(&SITE), *r.pick(&["X", "N", "\"get\""]));
                format!("h{h}({site},{more}) :- {}.\n", body(r, h))
            });
        }
    }
    text + &safe(r, |r| {
        let on = *r.pick(&SITE);
        format!(
            "violation(\"r\",O,{on}) :- {}, call({on},O,_,_).\n",
            body(r, 3)
        )
    })
}

fn places(o: Outcome) -> BTreeSet<String> {
    o.violations.iter().map(|v| format!("{v:?}")).collect()
}

/// What both ways of checking find, which has to be the same.
fn both(root: &TmpDir, rules: &RuleSet) -> BTreeSet<String> {
    let request = Request {
        root: root.path(),
        head: None,
        base: None,
        facts: &[],
        scip: &[],
        examples: false,
        cache: None,
    };
    let once = places(check(rules, &request).unwrap());
    let mut session = Session::new(rules.clone(), root.path(), None).unwrap();
    let all = places(session.check(false).unwrap());
    assert_eq!(once, all, "{}", rules.text);
    all
}

fn files() -> TmpDir {
    let root = TmpDir::new("filters");
    FILES.iter().for_each(|(path, text)| root.write(path, text));
    root
}

#[test]
fn arguments_are_there_for_all_a_rule_can_mean() {
    let (root, dir) = (files(), TmpDir::new("filters-rules"));
    let cases = [
        // What must not hold says nothing of the calls it is about.
        "arg(S,\"alias\",_), not call(S,_,_,\"get\")",
        "arg(S,\"alias\",_), not other(S)",
        "arg(S,\"safe\",V), #count{ N : call(S,_,_,N), N = \"nothing\" } < 1",
        // Two calls in one quoted annotation have one position.
        "arg(S,0,int(2)), call(S,_,_,\"get\"), call(S,_,_,\"Field\")",
        "arg(S,0,int(2)), target(S,\"lib.get\"), call(S,_,param,_)",
        // The value is another call's.
        "arg(S,0,result(T)), target(T,\"lib.get\"), arg(T,0,_)",
    ];
    for case in cases {
        dir.write(
            "r.lp",
            &format!(
                "{HEADER}other(S) :- call(S,_,_,\"get\").\n\
                 violation(\"r\",O,S) :- {case}, call(S,O,_,_).\n"
            ),
        );
        let rules = rules::load(dir.path()).expect(case);
        assert!(!both(&root, &rules).is_empty(), "{case}");
    }
}

#[test]
fn facts_that_are_never_made_are_not_missed() {
    let (root, dir) = (files(), TmpDir::new("filters-rules"));
    let (mut r, mut ran, mut found) = (Rng::new(5), 0, 0);
    while ran < 200 {
        dir.write("r.lp", &program(&mut r));
        // Many leave a variable unbound.
        let Ok(rules) = rules::load(dir.path()) else {
            continue;
        };
        ran += 1;
        let all = both(&root, &rules);
        found += usize::from(!all.is_empty());
    }
    assert!(found > 60, "only {found} programs found anything");
}
