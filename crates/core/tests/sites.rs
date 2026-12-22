//! What facts say of single calls, in the cases where languages make that hard: comments and
//! brackets among arguments, type arguments, macros, tagged templates.

mod common;

use common::link_all;

/// Asserts that `files` give the facts of `yes` and none that starts with one of `no`.
fn gives(files: &[(&str, &str)], yes: &[&str], no: &[&str]) {
    let facts = link_all(files);
    for f in yes {
        assert!(facts.contains(*f), "missing {f} in {facts:#?}");
    }
    for start in no {
        let found = facts.iter().find(|f| f.starts_with(start));
        assert_eq!(found, None, "unexpected");
    }
}

#[test]
fn rust_sites_agree_between_facts() {
    let lib = r#"use std::fs;

pub fn save(p: &str) {
    fs::write(p, fs::read(p).unwrap_or_default());
}

pub fn fill(out: &mut Vec<u8>) {}

pub fn run() {
    let mut buf = vec![];
    fill(/* why */ &mut buf);
    fs::write("  padded", "x");
}

thread_local! { static A: u8 = 1; }
"#;
    let manifest = "[package]\nname = \"shop\"\n";
    gives(
        &[("Cargo.toml", manifest), ("src/lib.rs", lib)],
        &[
            // What is thrown away is the outer call, not one of its arguments.
            r#"target(at("src/lib.rs",4,3),"std.fs.write")"#,
            r#"discarded(at("src/lib.rs",4,3))"#,
            // A comment is no argument, and what a function may change flows into it.
            r#"arg(at("src/lib.rs",11,5),0,ref("shop.run.buf"))"#,
            r#"flow(local("shop.run","buf"),input(at("src/lib.rs",11,5),0),copy)"#,
            r#"arg(at("src/lib.rs",12,6),0,str("  padded"))"#,
            r#"call(at("src/lib.rs",15,7),"shop",body,"thread_local!")"#,
        ],
        &[
            r#"discarded(at("src/lib.rs",4,1"#,
            r#"discarded(at("src/lib.rs",4,2"#,
            r#"arg(at("src/lib.rs",11,5),1"#,
        ],
    );
}

#[test]
fn go_calls_with_type_arguments_are_calls() {
    let a = "package a

func Map[T any](x T, n int) T { return x }

func Run() {
\tMap[int](1, 2)
\tMap(1, /* two */ 2)
}
";
    gives(
        &[("go.mod", "module m\n"), ("a.go", a)],
        &[
            r#"target(at("a.go",6,1),"m.Map")"#,
            r#"arg(at("a.go",6,1),1,int(2))"#,
            r#"param("m.Map",1,"n")"#,
            r#"arg(at("a.go",7,2),1,int(2))"#,
        ],
        &[r#"arg(at("a.go",7,2),2"#],
    );
}

#[test]
fn python_values_flow_through_brackets() {
    let m = "import os

def source():
    return os.getenv('A')

def run():
    os.system((source()))
    x = (source())
    os.system(x)

def g[T = int](x: T): pass
";
    gives(
        &[("m.py", m)],
        &[
            r#"flow(result(at("m.py",7,3)),input(at("m.py",7,2),0),copy)"#,
            r#"flow(result(at("m.py",8,4)),local("m.run","x"),copy)"#,
            r#"ref("m.g","builtins.int",header)"#,
        ],
        &["parse_error("],
    );
}

#[test]
fn typescript_templates_and_type_arguments_are_calls() {
    let a = "import { sql, load } from './b';

export async function run(id: string) {
    sql`select ${id} from t`;
    await load<string>(/* first */ id, 2);
    using file = load(id);
}
";
    let b = "export function sql(s: any, ...v: any[]) {}
export async function load<T>(x: T, n?: number) {}
";
    gives(
        &[("a.ts", a), ("b.ts", b)],
        &[
            // The text comes first, then what is put into it.
            r#"flow(local("a.run","id"),input(at("a.ts",4,1),1),copy)"#,
            r#"target(at("a.ts",5,2),"b.load")"#,
            r#"flow(local("a.run","id"),input(at("a.ts",5,2),0),copy)"#,
            r#"arg(at("a.ts",5,2),1,int(2))"#,
            r#"flow(result(at("a.ts",6,3)),local("a.run","file"),copy)"#,
        ],
        &[r#"arg(at("a.ts",5,2),2"#, "parse_error("],
    );
}

#[test]
fn async_functions_and_awaited_calls() {
    gives(
        &[(
            "a.py",
            "class C:\n    async def m(self): ...\n\nasync def f(c: C):\n    await c.m()\n    c.m()\n    x = [await g(1)]\n\ndef g(n): ...\n",
        )],
        &[
            r#"async("a.C.m")"#,
            r#"async("a.f")"#,
            r#"awaited(at("a.py",5,1))"#,
            r#"discarded(at("a.py",6,2))"#,
            r#"awaited(at("a.py",7,3))"#,
        ],
        &[
            r#"async("a.g")"#,
            r#"awaited(at("a.py",6"#,
            r#"discarded(at("a.py",5"#,
            r#"discarded(at("a.py",7"#,
        ],
    );
    gives(
        &[(
            "a.ts",
            "export async function f() { await g(); g(); }\nexport const g = async (x = 1) => x;\nexport const asyncish = (x) => x;\nclass C { private async m() {} async() {} }\n",
        )],
        &[
            r#"async("a.f")"#,
            r#"async("a.g")"#,
            r#"async("a.C.m")"#,
            r#"awaited(at("a.ts",1,1))"#,
            r#"discarded(at("a.ts",1,2))"#,
        ],
        &[
            r#"async("a.asyncish")"#,
            r#"async("a.C.async")"#,
            r#"discarded(at("a.ts",1,1))"#,
        ],
    );
    let lib = "pub async fn f() { g().await; let _x = g(); }\nasync fn g() {}\nfn h() {}\n";
    gives(
        &[
            ("Cargo.toml", "[package]\nname = \"shop\"\n"),
            ("src/lib.rs", lib),
        ],
        &[
            r#"async("shop.f")"#,
            r#"async("shop.g")"#,
            r#"awaited(at("src/lib.rs",1,1))"#,
        ],
        &[r#"async("shop.h")"#, r#"awaited(at("src/lib.rs",1,2"#],
    );
}

#[test]
fn a_file_says_what_it_is_for() {
    gives(
        &[
            ("go.mod", "module shop\n"),
            ("cart.go", "package shop\n\nfunc A() {}\n"),
            ("cart_test.go", "package shop\n"),
            (
                "gen.go",
                "// Code generated by x. DO NOT EDIT.\npackage shop\n",
            ),
        ],
        &[
            r#"file("cart.go",code,3)"#,
            r#"file("cart_test.go",test,1)"#,
            r#"file("gen.go",generated,2)"#,
        ],
        &[],
    );
}

#[test]
fn an_empty_handler_may_say_why() {
    let py = "def f():\n    try: g()\n    except KeyError: pass\n    try: g()\n    except OSError:\n        pass  # not there\n    try: g()\n    except ValueError:\n        # not there\n        ...\n";
    let ts =
        "try { f() } catch {}\ntry { f() } catch { /* fine */ }\ntry { f() } catch {} // fine\n";
    let go =
        "package p\nfunc F() {\n\tif err != nil {\n\t}\n\tif err != nil {\n\t\t// fine\n\t}\n}\n";
    gives(
        &[
            ("a.py", py),
            ("b.ts", ts),
            ("go.mod", "module p\n"),
            ("c.go", go),
        ],
        &[
            r#"catches("a.f","builtins.KeyError",at("a.py",3,0),swallows)"#,
            r#"catches("a.f","builtins.OSError",at("a.py",5,0),explained)"#,
            r#"catches("a.f","builtins.ValueError",at("a.py",8,0),explained)"#,
            r#"catches("b","any",at("b.ts",1,0),swallows)"#,
            r#"catches("b","any",at("b.ts",2,0),explained)"#,
            r#"catches("b","any",at("b.ts",3,0),explained)"#,
            r#"catches("p.F","any",at("c.go",3,0),swallows)"#,
            r#"catches("p.F","any",at("c.go",5,0),explained)"#,
        ],
        &[],
    );
}

#[test]
fn a_name_used_anywhere_is_mentioned() {
    let ts = "export function used() {}\nexport function unused() {}\nfunction Tag() {}\nexport const x = [used, <Tag/>];\n// unused\nexport { gone as back } from './b';\n";
    let go = "package p\nfunc handler() {}\nfunc idle() {}\nvar C = Cmd{Run: handler}\n// idle\n";
    let rust = "fn read() {}\nfn rest() {}\n#[serde(with = \"read\")]\nstruct S;\n// rest\n";
    let used = ["used", "Tag", "gone", "handler", "read"].map(|n| format!(r#"mentioned("{n}")"#));
    let unused = ["unused", "idle", "rest"].map(|n| format!(r#"mentioned("{n}")"#));
    gives(
        &[
            ("a.tsx", ts),
            ("go.mod", "module p\n"),
            ("c.go", go),
            ("Cargo.toml", "[package]\nname = \"s\"\n"),
            ("src/lib.rs", rust),
        ],
        &used.each_ref().map(String::as_str),
        &unused.each_ref().map(String::as_str),
    );
}

#[test]
fn a_template_with_a_value_in_it_is_no_constant() {
    gives(
        &[("a.ts", "f(`plain`);\nf(`with ${x}`);\n")],
        &[
            r#"arg(at("a.ts",1,1),0,str("plain"))"#,
            r#"arg(at("a.ts",2,2),0,other)"#,
        ],
        &[],
    );
}

#[test]
fn parameter_names_have_words() {
    gives(
        &[
            ("a.py", "def f(user_token): pass\n"),
            ("b.ts", "function f(userId: string) {}\n"),
        ],
        &[r#"word("user_token","token")"#, r#"word("userId","user")"#],
        &[],
    );
}

#[test]
fn assertions_of_test_libraries_count() {
    let go = "package p\nfunc TestA(t *testing.T) {\n\tassert.JSONEq(t, a, b)\n\trequire.NoError(t, err)\n}\n";
    let rust = "#[test]\nfn a() { insta::assert_snapshot!(f()); cmd_snapshot!(g()); }\n";
    gives(
        &[
            ("go.mod", "module p\n"),
            ("a_test.go", go),
            ("Cargo.toml", "[package]\nname = \"q\"\n"),
            ("tests/b.rs", rust),
        ],
        &[
            r#"asserts("p.TestA",strong,1)"#,
            r#"asserts("p.TestA",weak,1)"#,
            r#"asserts("q.tests.b.a",strong,2)"#,
        ],
        &[],
    );
}

#[test]
fn a_constant_that_is_a_function_is_one() {
    let facts = link_all(&[(
        "a.ts",
        "export const save = async (id: number, to = 1): Promise<number> => send(id);\n\
         const send = x => { return x }\n\
         const old = function (y) { return send(y) }\n\
         const LIMIT = 3;\n\
         export default function Page() { const inner = () => save(1); return inner }\n",
    )]);
    let has = |start: &str| facts.iter().any(|f| f.starts_with(start));
    for name in ["save", "send", "old", "Page"] {
        assert!(has(&format!("def(\"a.{name}\",function,")), "{name}");
    }
    assert!(has("def(\"a.LIMIT\",variable,") && !has("def(\"a.inner\""));
    assert!(has("async(\"a.save\")") && has("optional(\"a.save\",\"to\")"));
    assert!(has("param(\"a.send\",0,\"x\")") && has("returns(\"a.save\","));
    let calls: Vec<&String> = facts.iter().filter(|f| f.starts_with("target(")).collect();
    assert_eq!(calls.len(), 3, "{calls:?}");
    // Nobody has to call a default export by its name.
    assert!(has("mentioned(\"Page\")") && !has("mentioned(\"old\")"));
}

#[test]
fn tests_can_check_types() {
    let test = |body: &str| {
        let text = format!("test(\"t\", () => {{ {body} }});\n");
        let facts = link_all(&[("a.test.ts", &text)]);
        let of = |how: &str| {
            let start = format!("asserts(\"a.test.test_t\",{how},");
            let found = facts.iter().find_map(|f| f.strip_prefix(&start));
            found.and_then(|n| n.trim_end_matches(')').parse::<u32>().ok())
        };
        (of("strong"), of("weak"))
    };
    assert_eq!(test("type T = Expect<Equal<A, B>>;"), (Some(1), Some(0)));
    assert_eq!(test("/* @ts-expect-error no */ f(1);"), (Some(0), Some(1)));
    assert_eq!(
        test("expectTypeOf<A>().toMatchTypeOf<B>();"),
        (Some(0), Some(1))
    );
    assert_eq!(
        test("expect(a).toBe(1); expect(b); assert.ok(c);"),
        (Some(1), Some(2))
    );
    assert_eq!(test("unexpect(1); myassert.equal(2)"), (Some(0), Some(0)));
}
