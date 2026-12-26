//! What each language's code says: names that lead somewhere, and where values go. Each fact here
//! was once missing or wrong.

mod common;

use common::link_all;
use std::collections::BTreeSet;

/// Checks that the facts of `files` have each line of `has`, and none that begins as one of `not`.
fn check(files: &[(&str, &str)], has: &str, not: &[&str]) {
    let facts: BTreeSet<String> = link_all(files).into_iter().collect();
    let missing: Vec<&str> = has
        .lines()
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .collect();
    let missing: Vec<&str> = missing
        .into_iter()
        .filter(|f| !facts.contains(*f))
        .collect();
    let wrong: Vec<&String> = facts
        .iter()
        .filter(|f| not.iter().any(|n| f.starts_with(n)))
        .collect();
    assert!(
        missing.is_empty() && wrong.is_empty(),
        "missing: {missing:#?}\nwrong: {wrong:#?}\nall: {facts:#?}"
    );
}

const MANIFEST: (&str, &str) = ("Cargo.toml", "[package]\nname = \"demo\"\n");

#[test]
fn rust_names_lead_where_they_say() {
    let lib = "use std::io as sio;
pub use a::b as c;
pub use d::{e, f as g};
pub use l::*;
pub struct S<T> { pub x: T, y: Vec<u8> }
struct Pair(u32, String);
impl<T: Clone> S<T> {
    pub async fn go(&self, n: u32, (a, b): (u32, u32), _: u8, z: Pair) -> u32 { n }
    pub fn tail(&self, q: u32) -> u32 { q }
}
pub trait Tr { const N: u32; async fn need(&self); }
fn call(s: S<u8>) {
    if let Err(e) = s.tail(1) {}
    let _ = s.tail(2);
}
";
    check(
        &[MANIFEST, ("src/lib.rs", lib)],
        r#"
        reexports("demo","a.b","c")
        reexports("demo","d.f","g")
        reexports("demo","l","*")
        imports("demo","l",at("src/lib.rs",4,0),top)
        field_type("demo.S","y","std.vec.Vec")
        field_type("demo.Pair","1","std.string.String")
        param("demo.S.go",2,"(a, b)")
        param("demo.S.go",4,"z")
        param_type("demo.S.go","z","demo.Pair")
        param_type("demo.S.go","n","u32")
        async("demo.S.go")
        async("demo.Tr.need")
        visibility("demo.Tr.N",public)
        catches("demo.call","Err",at("src/lib.rs",13,0),swallows)
        discarded(at("src/lib.rs",14,2))
        "#,
        &["reexports(\"demo\",\"d.{", "async(\"demo.S<"],
    );
}

#[test]
fn rust_values_go_where_they_are_put() {
    let lib = "pub struct S { x: u32, y: u32 }
impl S {
    fn tail(&self, q: u32) -> u32 { let z = q; z }
}
fn make(o: Option<u32>, t: (u32, u32), s: S) -> Option<u32> {
    let w = match o { Some(v) => v, None => 3 };
    let (p, mut q) = t;
    q += p;
    let S { x, y: k } = s;
    let u = if p > 1 { p } else { unsafe { q } };
    let m = format!(\"{u:?} {{no}}\");
    let c = |n: u32| { return n; };
    let n = S { x: w, y: k };
    S::tail(&n, u);
    Some(u)
}
";
    check(
        &[MANIFEST, ("src/lib.rs", lib)],
        r#"
        flow(param("demo.S.tail",0),local("demo.S.tail","q"),copy)
        flow(local("demo.S.tail","z"),ret("demo.S.tail"),copy)
        flow(local("demo.make","o"),local("demo.make","v"),derived)
        flow(local("demo.make","v"),local("demo.make","w"),copy)
        flow(local("demo.make","t"),local("demo.make","q"),derived)
        flow(local("demo.make","p"),local("demo.make","q"),derived)
        flow(field("any","y"),local("demo.make","k"),copy)
        flow(local("demo.make","p"),local("demo.make","u"),copy)
        flow(local("demo.make","q"),local("demo.make","u"),copy)
        flow(local("demo.make","u"),local("demo.make","m"),derived)
        flow(local("demo.make","w"),field("any","x"),copy)
        flow(local("demo.make","u"),ret("demo.make"),derived)
        flow(input(at("src/lib.rs",14,3),1),param("demo.S.tail",0),copy)
        "#,
        &[
            "flow(local(\"demo.make\",\"n\"),ret",
            "flow(local(\"demo.make\",\"no\")",
        ],
    );
}

#[test]
fn rust_web_calls_say_their_method() {
    let lib = "fn web(client: Client) {
    let app = Router::new().route(\"/u/{id}\", get(a).post(b));
    client.delete(\"https://x/y\");
    client.get(\"key\");
}
fn text() { log(\"a\\\"b\\u{41}\"); }
";
    check(
        &[MANIFEST, ("src/lib.rs", lib)],
        r#"
        route("demo.web",get,"/u/{}")
        route("demo.web",post,"/u/{}")
        request(at("src/lib.rs",3,5),delete,"https://x/y")
        arg(at("src/lib.rs",6,7),0,str("a\"bA"))
        "#,
        &["request(at(\"src/lib.rs\",4"],
    );
}

#[test]
fn typescript_names_lead_where_they_say() {
    let store = "export class Store {
  constructor(private db: Db, readonly name: string) { super.x(); }
  find(id: string, ...more: string[]) { return this.db.run(id); }
}
export interface Db { run(q: string): string }
export default class Main extends Store {}
export * from './other';
";
    let app = "import Main, { Store as S } from './store';
import * as all from './store';
const fs = require('fs');
export function go({ a, b: c }: Opts, s: S) {
  s.find(a);
  const made = new S(c, 'x');
  made.find(c);
  new all.Store(a, c);
  fs.readFileSync(a);
}
const later = async () => { await (go(1)); };
if (go === later) f(go)(1);
";
    check(
        &[("src/store.ts", store), ("src/app.ts", app)],
        r#"
        reexports("src/store","src/other","*")
        base("src/store.Main","src/store.Store")
        param("src/app.go",0,"{ a, b: c }")
        param_type("src/app.go","s","src/store.Store")
        visibility("src/store.Store.db",private)
        target(at("src/app.ts",5,2),"src/store.Store.find")
        target(at("src/app.ts",6,3),"src/store.Store")
        target(at("src/app.ts",7,4),"src/store.Store.find")
        target(at("src/app.ts",8,5),"src/store.Store")
        target(at("src/app.ts",9,6),"fs.readFileSync")
        awaited(at("src/app.ts",11,7))
        "#,
        &["target(at(\"src/app.ts\",5,2),\"src/app"],
    );
}

#[test]
fn typescript_values_go_where_they_are_put() {
    let a = "class Box { constructor(v: string) { this.v = v; } }
function go(x: any, { y, z: w = x }: any) {
  let q;
  q = x || y;
  const o = { k: q, y };
  const { k: kk } = o;
  for (const e of kk) sink(e);
  new Box(w);
  a[0] = x;
  return `${kk}`;
}
fetch('/u', { method: 'POST' });
";
    check(
        &[("a.ts", a)],
        r#"
        flow(param("a.go",1),local("a.go","y"),derived)
        flow(field("any","z"),local("a.go","w"),copy)
        flow(local("a.go","x"),local("a.go","w"),copy)
        flow(local("a.go","y"),local("a.go","q"),copy)
        flow(local("a.go","q"),field("any","k"),copy)
        flow(field("any","k"),local("a.go","kk"),copy)
        flow(local("a.go","kk"),local("a.go","e"),derived)
        flow(local("a.go","kk"),ret("a.go"),derived)
        flow(input(at("a.ts",8,2),0),param("a.Box.constructor",0),copy)
        flow(param("a.Box.constructor",0),local("a.Box.constructor","v"),copy)
        request(at("a.ts",12,3),post,"/u")
        "#,
        &[],
    );
}

#[test]
fn typescript_tests_are_marked_by_the_group_around_them() {
    let a = "describe.only('sums', () => {
  it('adds', () => { expect(1).toBe(1); });
  it.skip('later', () => {});
});
xdescribe('old', () => { it('gone', () => {}); });
it.concurrent('fast', () => {});
test.each([1])('all', () => {});
";
    check(
        &[("a.test.ts", a)],
        r#"
        skipped("a.test.test_adds",only)
        skipped("a.test.test_later",skip)
        skipped("a.test.test_gone",skip)
        test("a.test.test_fast")
        call(at("a.test.ts",7,9),"a.test",body,"?")
        "#,
        &[
            "skipped(\"a.test.test_fast\"",
            "skipped(\"a.test.test_all\"",
        ],
    );
}

#[test]
fn go_names_lead_where_they_say() {
    let store = "package store

import \"example.com/m/base\"

type DB interface { Run(q string) (string, error) }
type Store struct { base.Base; db DB; mode int }
func New(db DB) (*Store, error) { return &Store{db: db, mode: 0644}, nil }
func (s *Store) Find(id string, more ...string) string { r, _ := s.db.Run(id); return r }
";
    let app = "package app

import (
\t\"net/http\"
\tst \"example.com/m/store\"
\t\"example.com/x/lib/v2\"
)

func Go(d st.DB) {
\ts, err := st.New(d)
\ts.Find(\"a\")
\tst.Store.Find(*s, \"b\")
\tlib.Do(err)
\thttp.HandleFunc(\"GET /u/{id}\", nil)
}
";
    check(
        &[
            ("go.mod", "module example.com/m\n"),
            ("base/base.go", "package base\ntype Base struct{}\n"),
            ("store/store.go", store),
            ("app/app.go", app),
        ],
        r#"
        base("example.com/m/store.Store","example.com/m/base.Base")
        def("example.com/m/store.DB.Run",method,"example.com/m/store",at("store/store.go",5,0))
        param_type("example.com/m/app.Go","d","example.com/m/store.DB")
        target(at("app/app.go",10,1),"example.com/m/store.New")
        target(at("app/app.go",11,2),"example.com/m/store.Store.Find")
        target(at("app/app.go",12,3),"example.com/m/store.Store.Find")
        target(at("app/app.go",13,4),"example.com/x/lib/v2.Do")
        target(at("store/store.go",8,1),"example.com/m/store.DB.Run")
        flow(input(at("app/app.go",11,2),0),param("example.com/m/store.Store.Find",0),copy)
        flow(input(at("app/app.go",12,3),1),param("example.com/m/store.Store.Find",0),copy)
        flow(local("example.com/m/store.New","db"),field("any","db"),copy)
        route("example.com/m/app.Go",get,"/u/{}")
        "#,
        &[],
    );
}

#[test]
fn python_values_go_where_they_are_put() {
    let a = "from b import *
class Box:
    def __init__(self, v, *rest, key=None):
        self.v = v
def go(x, y=1):
    q: str = x or y
    a, (b, *c) = q
    with open(a) as f:
        pass
    for i, j in enumerate(b): sink(j)
    z = [k for k in c if k]
    Box(q, 2, 3, key=z)
    if (w := x): return w
    try: pass
    except (KeyError, ValueError): pass
    Box.__init__(None, y)
";
    check(
        &[("a.py", a)],
        r#"
        flow(local("a.go","x"),local("a.go","q"),copy)
        flow(local("a.go","y"),local("a.go","q"),copy)
        flow(local("a.go","q"),local("a.go","c"),derived)
        flow(result(at("a.py",10,2)),local("a.go","j"),derived)
        flow(local("a.go","c"),local("a.go","k"),derived)
        flow(local("a.go","x"),local("a.go","w"),copy)
        flow(local("a.go","w"),ret("a.go"),copy)
        flow(param("a.Box.__init__",0),local("a.Box.__init__","v"),copy)
        flow(local("a.Box.__init__","v"),field("any","v"),copy)
        flow(input(at("a.py",12,4),0),param("a.Box.__init__",0),copy)
        flow(input(at("a.py",12,4),2),param("a.Box.__init__",1),copy)
        flow(input(at("a.py",12,4),"key"),param("a.Box.__init__",2),copy)
        flow(input(at("a.py",16,5),1),param("a.Box.__init__",0),copy)
        catches("a.go","builtins.KeyError",at("a.py",15,0),swallows)
        catches("a.go","builtins.ValueError",at("a.py",15,0),swallows)
        target(at("a.py",8,1),"builtins.open")
        "#,
        &[],
    );
}

#[test]
fn python_packages_give_what_they_import() {
    check(
        &[
            (
                "p/__init__.py",
                "from .a import one as uno\nfrom .b import *\n",
            ),
            ("p/a.py", "def one(): pass\n"),
            ("p/b.py", "def two(): pass\n"),
        ],
        r#"
        reexports("p","p.a.one","uno")
        reexports("p","p.b","*")
        "#,
        &[],
    );
}

/// Generated code is long in ways nobody writes: what it takes to read grows with its length.
#[test]
fn long_code_is_read() {
    let twice = |s: &str| s.repeat(1000);
    let py = format!("{}y = a{}\n", "x = 1\n".repeat(5000), twice(".b()"));
    let go = format!("package a\nfunc f() {{ x := a{} }}\n", twice(".b()"));
    let rs = format!("fn f() {{ let x = a{}; }}\n", twice(".b()"));
    let ts = format!("const x = a{};\n", twice(".b()"));
    check(
        &[("a.py", &py), ("b.go", &go), ("c.rs", &rs), ("d.ts", &ts)],
        r#"
        call(at("a.py",5001,1000),"a.y",header,"b")
        call(at("b.go",2,1000),"main.f",body,"b")
        call(at("c.rs",1,1000),"c.f",body,"b")
        call(at("d.ts",1,1000),"d",body,"b")
        "#,
        &[],
    );
}
