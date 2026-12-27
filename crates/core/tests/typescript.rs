//! The TypeScript/JavaScript extractor and linker: facts checked by hand and random edits.

mod common;

use common::{Rng, check_incremental, everything, fresh_map, link_all};
use grasp_core::facts::{Facts, Patterns};
use grasp_core::program::Program;
use std::collections::BTreeMap;

const API: &[(&str, &str)] = &[
    (
        "src/api/client.ts",
        "// @generated
import { User, type Role } from './types';

export interface HttpClient {
    get(url: string): Promise<User>;
}

export class Client implements HttpClient {
    baseUrl: string = '';

    async get(url: string): Promise<User> {
        const res = fetch('/users/:id');
        return res;
    }

    bad(x: any): void {
        console.log(x);
        eval(x);
    }

    isOptional(def: any): boolean {
        return def.type === 'optional';
    }
}

export { User as Account } from './types';

export function routeSetup(app: any) {
    app.get('/users/:id', () => {});
}

test('loads user', () => {
    expect(1).toBe(1);
    expectTypeOf(1).toEqualTypeOf<number>();
    helperCheck();
});

it.skip('ignored case', () => {
    expect(2).toBe(2);
});
",
    ),
    (
        "src/api/types.ts",
        "export interface User {
    id: string;
}

export type Role = 'admin' | 'user';
",
    ),
];

#[test]
fn typescript_modules_defs_and_visibility() {
    let facts = link_all(API);
    for f in [
        r#"module("src/api/client","src/api/client.ts",typescript)"#,
        r#"module("src/api/types","src/api/types.ts",typescript)"#,
        r#"def("src/api/client.Client",class,"src/api/client",at("src/api/client.ts",8,0))"#,
        r#"def("src/api/client.HttpClient",interface,"src/api/client",at("src/api/client.ts",4,0))"#,
        r#"def("src/api/types.User",interface,"src/api/types",at("src/api/types.ts",1,0))"#,
        r#"visibility("src/api/client.Client",public)"#,
        r#"visibility("src/api/types.Role",public)"#,
        r#"implements("src/api/client.Client","src/api/client.HttpClient")"#,
    ] {
        assert!(facts.contains(f), "missing fact: {f}");
    }
}

#[test]
fn typescript_semantic_facts_and_tests() {
    let facts = link_all(API);
    assert!(facts.contains(r#"test("src/api/client.test_loads_user")"#));
    assert!(facts.contains(r#"asserts("src/api/client.test_loads_user",strong,1)"#));
    assert!(facts.contains(r#"asserts("src/api/client.test_loads_user",weak,1)"#));
    assert!(facts.contains(r#"test("src/api/client.test_ignored_case")"#));
    assert!(facts.contains(
        r#"imports("src/api/client","src/api/types.User",at("src/api/client.ts",2,0),top)"#
    ));
    assert!(facts.iter().any(|f| {
        f.starts_with("call(")
            && f.contains(r#""src/api/client.test_loads_user""#)
            && f.ends_with(r#","helperCheck")"#)
    }));
    assert!(facts.contains(
        r#"compares("src/api/client.Client.isOptional","def.type","optional",at("src/api/client.ts",22,0))"#
    ));
    assert!(
        facts
            .iter()
            .any(|f| f.starts_with("on(") && f.ends_with(r#","console")"#))
    );
}

#[test]
fn what_a_typescript_test_checks_is_seen_in_each_way_of_saying_it() {
    let facts = link_all(&[
        (
            "a.test.js",
            "it('refuses', () => { assert.throws(f); console.log(1); });
it('waits', function (done) { f({}, done); });
it.each([1, 2])('adds %d', (n) => { expect(n).toBe(n); });
it('only runs', () => { f(1); });
test.only = (name, g) => { it.only(name, g); };
",
        ),
        ("b.test-d.ts", "test('takes a number', () => { f(1); });\n"),
        ("C.vue", "<script>useCart()</script>\n"),
        ("env.ts", "export const url = import.meta.env.URL;\n"),
    ]);
    for f in [
        r#"asserts("a.test.test_refuses",weak,1)"#,
        r#"asserts("a.test.test_waits",weak,1)"#,
        r#"asserts("a.test.test_adds_%d",strong,1)"#,
        r#"asserts("a.test.test_only_runs",weak,0)"#,
        r#"asserts("b.test-d.test_takes_a_number",weak,1)"#,
        r#"word("throws","throws")"#,
        r#"mentioned("useCart")"#,
        r#"file("C.vue",component,1)"#,
        r#"access("env","URL","env","import.meta",at("env.ts",1,0))"#,
    ] {
        assert!(facts.contains(f), "missing fact: {f}");
    }
    assert!(!facts.iter().any(|f| f.starts_with("skipped(")));
}

#[test]
fn typescript_body_catch_new_function_and_chains() {
    let files: &[(&str, &str)] = &[(
        "src/checks.ts",
        "import crypto from 'crypto';
export function expectDenied(r: any) {
    expect(r.ok).toBe(false);
}
export function risky(code: string) {
    const fn = new Function(code);
    const h = crypto.createHash('md5').update(code).digest('hex');
    const ci = process.env.CI;
    try { return fn(h, ci); } catch (e) { /* ignored */ }
    try { return 1; } catch { /* do not throw */ return 2; }
    try { return 1; } catch (e) { throw e; }
}
test('moved', () => {
    expect(1).toBe(1);
});
test.only('focused', () => {
    expect(1).toBe(1);
});
",
    )];
    let facts = link_all(files);
    assert!(
        facts
            .iter()
            .any(|f| f.starts_with(r#"body("src/checks.test_moved","#)),
        "TS test should emit body hash"
    );
    assert!(
        facts.contains(r#"skipped("src/checks.test_focused",only)"#),
        "test.only should emit skipped(..., only)"
    );
    assert!(
        facts.contains(r#"asserts("src/checks.expectDenied",strong,1)"#)
            && !facts.contains(r#"test("src/checks.expectDenied")"#),
        "assertion helper should emit asserts with collected=false"
    );
    assert!(
        facts
            .iter()
            .any(|f| f.starts_with("dynamic(") && f.ends_with(",eval)")),
        "new Function() should emit dynamic(..., eval)"
    );
    assert!(
        facts
            .iter()
            .any(|f| f.starts_with("call(") && f.contains("createHash")),
        "chained call crypto.createHash(...).update(...) should emit createHash"
    );
    assert!(
        facts
            .contains(r#"access("src/checks.risky","CI","env","process",at("src/checks.ts",8,0))"#),
        "process.env.CI should emit access fact"
    );
    assert!(
        facts.contains(r#"catches("src/checks.risky","any",at("src/checks.ts",9,0),explained)"#),
        "a catch with only a comment says why"
    );
    assert!(
        facts.contains(r#"catches("src/checks.risky","any",at("src/checks.ts",10,0),handles)"#),
        "catch mentioning throw in a comment should be handles"
    );
    assert!(
        facts.contains(r#"catches("src/checks.risky","any",at("src/checks.ts",11,0),reraises)"#),
        "catch with throw statement should be reraises"
    );
    assert!(
        facts.contains(r#"within("src/checks","src")"#),
        "TS within/2 should split on '/'"
    );
    assert!(
        facts.contains(r#"segment("src/checks","src")"#),
        "TS segment/2 should split on '/'"
    );
}

const PAGE: &[(&str, &str)] = &[
    (
        "web/ui.tsx",
        "export const Select = (p: any) => <select {...p} multiple />;\n",
    ),
    (
        "web/page.tsx",
        "import * as ui from './ui';
import { Select } from './ui';
import { motion } from 'framer-motion';

const HOME = 'https://x.example';

export function Links({ to }: any) {
    return (
        <>
            <a href=\"a\\b\" target=\"_blank\">x</a>
            <a href={HOME} rel='noopener' target={to ? \"_blank\" : undefined}>y</a>
            <Select value={pick()} onChange={() => {}} data-id=\"3\" />
            <ui.Select><motion.div /></ui.Select>
            <my-box style={{ color: 1 }} xlink:href=\"#i\" icon=<b /> />
        </>
    );
}
",
    ),
];

/// The facts called `name` about `web/page.tsx`, without the path and without the number that
/// tells apart what is on one line.
fn on_page(facts: &std::collections::BTreeSet<String>, name: &str) -> Vec<String> {
    let start = format!("{name}(at(\"web/page.tsx\",");
    let short = |f: &String| {
        let (line, rest) = f.strip_prefix(&start)?.split_once(',')?;
        Some(format!(
            "{line} {}",
            rest.split_once("),")?.1.strip_suffix(')')?
        ))
    };
    let mut out: Vec<String> = facts.iter().filter_map(short).collect();
    out.sort();
    out
}

#[test]
fn elements_of_a_page_and_their_attributes_are_seen() {
    let facts = link_all(PAGE);
    let by = "\"web/page.Links\"";
    let elements = [
        ("10", "\"a\""),
        ("11", "\"a\""),
        ("12", "\"web/ui.Select\""),
        ("13", "\"framer-motion.motion.div\""),
        ("13", "\"web/ui.Select\""),
        ("14", "\"b\""),
        ("14", "\"my-box\""),
    ];
    let elements = elements.map(|(line, what)| format!("{line} {by},{what}"));
    assert_eq!(on_page(&facts, "element"), elements);
    assert_eq!(
        on_page(&facts, "attribute"),
        [
            r#"10 "href",str("a\\b")"#,
            r#"10 "target",str("_blank")"#,
            r#"11 "href",ref("web/page.HOME")"#,
            r#"11 "rel",str("noopener")"#,
            r#"11 "target",none"#,
            r#"11 "target",str("_blank")"#,
            r#"12 "data-id",str("3")"#,
            r#"12 "onChange",other"#,
            r#"12 "value",result(at("web/page.tsx",12,1))"#,
            r#"14 "icon",other"#,
            r#"14 "style",int(1)"#,
            r#"14 "style",key(str("color"))"#,
            r##"14 "xlink:href",str("#i")"##,
        ]
    );
    let spread = facts
        .iter()
        .filter(|f| f.starts_with("attribute(at(\"web/ui.tsx\","));
    let mut spread: Vec<&str> = spread
        .filter_map(|f| f.split_once("),"))
        .map(|f| f.1)
        .collect();
    spread.sort_unstable();
    assert_eq!(spread, [r#""**",unknown)"#, r#""multiple",int(1))"#]);
}

#[test]
fn an_element_is_no_definition_of_what_it_uses() {
    let facts = link_all(&[
        (
            "web/app.tsx",
            "function App() { return 1; }\nexport default <App />;\n",
        ),
        (
            "web/use.tsx",
            "import app from './app';\nexport const it = () => app();\n",
        ),
    ]);
    assert!(facts.contains("visibility(\"web/app.App\",private)"));
    let calls = |f: &&String| f.starts_with("target(") && f.contains("App");
    assert_eq!(facts.iter().find(calls), None);
}

#[test]
fn braces_with_nothing_in_them_say_nothing() {
    let text = "export const A = () => <a {/* c */} b={/* c */} c />;\n";
    let facts = link_all(&[("web/page.tsx", text)]);
    assert_eq!(
        on_page(&facts, "attribute"),
        [r#"1 "b",other"#, r#"1 "c",int(1)"#]
    );
}

#[test]
fn typescript_incremental_matches_fresh() {
    let paths = ["src/a.ts", "src/b.ts", "src/c/index.ts"];
    let bodies = [
        "export function f(x: number): number { return x; }\n",
        "import { f } from './a';\nexport const y = f(1);\n",
        "export class C { n: number = 0; m() { return this.n; } }\n",
        "function broken(\n",
    ];
    for seed in 0..30u64 {
        let mut rng = Rng::new(seed);
        let mut files = BTreeMap::new();
        for &p in &paths {
            if rng.chance(0.8) {
                files.insert(p.to_string(), rng.pick(&bodies).as_bytes().to_vec());
            }
        }
        let mut prog = Program::default();
        let mut live = Facts::new(everything(), Patterns::default());
        let irs = prog.irs(files.iter().map(|(p, b)| (p.clone(), b.clone())).collect());
        let mut have = live
            .update(irs)
            .0
            .into_iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(have, fresh_map(&files));
        for _ in 0..5 {
            let p = *rng.pick(&paths);
            if files.contains_key(p) && rng.chance(0.3) {
                files.remove(p);
            } else {
                files.insert(p.to_string(), rng.pick(&bodies).as_bytes().to_vec());
            }
            check_incremental(&mut files, &mut prog, &mut live, &mut have);
        }
    }
}
