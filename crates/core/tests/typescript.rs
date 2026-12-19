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
