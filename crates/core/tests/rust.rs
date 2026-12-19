//! The Rust extractor and linker: facts checked by hand and random edits.

mod common;

use common::{Rng, check_incremental, everything, fresh_map, link_all};
use grasp_core::facts::{Facts, Patterns};
use grasp_core::program::Program;
use std::collections::{BTreeMap, BTreeSet};

const SHOP: &[(&str, &str)] = &[
    ("Cargo.toml", "[package]\nname = \"shop-core\"\n"),
    (
        "src/lib.rs",
        "pub mod cart;
mod price;
pub use cart::Cart;

pub trait Total {
    fn total(&self) -> u64;
}

pub const LIMIT: u64 = 10;
",
    ),
    (
        "src/cart.rs",
        "use crate::price::Price;
use std::collections::HashMap;

/// A cart.
#[derive(Debug, Clone)]
pub struct Cart {
    pub items: Vec<Price>,
    seen: HashMap<String, u32>,
}

pub enum State { Open, Paid(u64), Gone { why: String } }

impl Cart {
    pub fn new() -> Self { Cart { items: vec![], seen: HashMap::new() } }
    pub fn add(&mut self, p: Price) { self.items.push(p); }
}

mod inner {
    use super::*;
    pub(crate) fn make() -> Cart { let c = Cart::new(); c.check(); c }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adds() {
        let mut c = Cart::new();
        c.add(Price(1));
        assert_eq!(c.items.len(), 1);
    }
    #[test]
    #[should_panic]
    fn panics() { panic!(\"no\"); }
}
",
    ),
    (
        "src/price.rs",
        "use crate::{cart::Cart, Total};

pub struct Price(pub u64);

impl Total for Cart {
    fn total(&self) -> u64 { self.items.iter().map(|p| p.0).sum() }
}

impl Cart {
    pub fn check(&self) -> bool { self.total() <= crate::LIMIT }
}
",
    ),
    (
        "tests/it.rs",
        "use shop_core::Cart;
#[test]
fn works() { let c = Cart::new(); assert!(c.check()); c.items.first().unwrap(); }
",
    ),
];

#[test]
fn modules_are_named_by_crate_and_path() {
    let facts = link_all(SHOP);
    let mods: BTreeSet<&str> = facts
        .iter()
        .map(String::as_str)
        .filter(|f| f.starts_with("module("))
        .collect();
    let want: BTreeSet<&str> = [
        r#"module("shop_core","src/lib.rs",rust)"#,
        r#"module("shop_core.cart","src/cart.rs",rust)"#,
        r#"module("shop_core.cart.inner","src/cart.rs",rust)"#,
        r#"module("shop_core.cart.tests","src/cart.rs",rust)"#,
        r#"module("shop_core.price","src/price.rs",rust)"#,
        r#"module("shop_core.tests.it","tests/it.rs",rust)"#,
    ]
    .into_iter()
    .collect();
    assert_eq!(mods, want);
}

#[test]
fn items_have_kinds_and_impl_blocks_join_their_type() {
    let facts = link_all(SHOP);
    for f in [
        r#"def("shop_core.LIMIT",constant,"shop_core",at("src/lib.rs",9,0))"#,
        r#"def("shop_core.Total",interface,"shop_core",at("src/lib.rs",5,0))"#,
        r#"def("shop_core.cart.Cart",struct,"shop_core.cart",at("src/cart.rs",6,0))"#,
        r#"def("shop_core.cart.Cart.items",field,"shop_core.cart",at("src/cart.rs",7,0))"#,
        r#"def("shop_core.cart.State",enum,"shop_core.cart",at("src/cart.rs",11,0))"#,
        r#"def("shop_core.cart.State.Paid",variant,"shop_core.cart",at("src/cart.rs",11,0))"#,
        r#"def("shop_core.cart.inner.make",function,"shop_core.cart.inner",at("src/cart.rs",20,0))"#,
        r#"def("shop_core.cart.Cart.check",method,"shop_core.price",at("src/price.rs",10,0))"#,
        r#"def("shop_core.cart.Cart.total",method,"shop_core.price",at("src/price.rs",6,0))"#,
        r#"implements("shop_core.cart.Cart","shop_core.Total")"#,
        r#"value("shop_core.LIMIT",int(10))"#,
        r#"visibility("shop_core.cart.Cart.seen",private)"#,
        r#"visibility("shop_core.cart.inner.make",package)"#,
        r#"visibility("shop_core.cart.Cart.items",public)"#,
        r#"decorated("shop_core.cart.Cart","derive")"#,
    ] {
        assert!(facts.contains(f), "missing fact: {f}");
    }
}

#[test]
fn calls_resolve_through_use_globs_impls_and_crate_names() {
    let facts = link_all(SHOP);
    for f in [
        r#"imports("shop_core.cart","std.collections.HashMap",at("src/cart.rs",2,0),top)"#,
        r#"imports("shop_core.price","shop_core.Total",at("src/price.rs",1,0),top)"#,
        r#"target(at("src/cart.rs",20,5),"shop_core.cart.Cart.new")"#,
        r#"target(at("src/cart.rs",20,6),"shop_core.cart.Cart.check")"#,
        r#"target(at("src/price.rs",10,4),"shop_core.cart.Cart.total")"#,
        r#"target(at("src/cart.rs",15,4),"std.vec.Vec.push")"#,
        r#"target(at("src/cart.rs",14,1),"std.vec")"#,
        r#"target(at("tests/it.rs",3,1),"shop_core.cart.Cart.new")"#,
        r#"target(at("tests/it.rs",3,2),"shop_core.cart.Cart.check")"#,
        r#"arg(at("tests/it.rs",3,3),0,result(at("tests/it.rs",3,2)))"#,
        r#"arg(at("src/cart.rs",34,12),0,str("no"))"#,
    ] {
        assert!(facts.contains(f), "missing fact: {f}");
    }
}

#[test]
fn tests_count_their_asserts_and_panics() {
    let facts = link_all(SHOP);
    let got: BTreeSet<&str> = facts
        .iter()
        .map(String::as_str)
        .filter(|f| {
            let p = f.split('(').next().unwrap_or("");
            matches!(p, "test" | "asserts" | "raises")
        })
        .collect();
    let want: BTreeSet<&str> = [
        r#"test("shop_core.cart.tests.adds")"#,
        r#"test("shop_core.cart.tests.panics")"#,
        r#"test("shop_core.tests.it.works")"#,
        r#"asserts("shop_core.cart.tests.adds",strong,1)"#,
        r#"asserts("shop_core.cart.tests.adds",weak,0)"#,
        r#"asserts("shop_core.cart.tests.panics",strong,1)"#,
        r#"asserts("shop_core.cart.tests.panics",weak,0)"#,
        r#"asserts("shop_core.tests.it.works",strong,0)"#,
        r#"asserts("shop_core.tests.it.works",weak,1)"#,
        r#"raises("shop_core.cart.tests.panics","std.panic",at("src/cart.rs",34,0),plain)"#,
        r#"raises("shop_core.tests.it.works","std.panic",at("tests/it.rs",3,0),plain)"#,
    ]
    .into_iter()
    .collect();
    assert_eq!(got, want);
}

#[test]
fn a_lib_path_moves_the_crate_root() {
    let files = [
        (
            "v/Cargo.toml",
            "[package]\nname = \"tree-sitter-x\"\n[lib]\npath = \"bindings/rust/lib.rs\"\n",
        ),
        (
            "v/bindings/rust/lib.rs",
            "mod build;\npub fn language() {}\n",
        ),
        ("v/bindings/rust/build.rs", "fn main() {}\n"),
        (
            "w/src/main.rs",
            "fn main() { tree_sitter_x::language(); }\n",
        ),
        ("w/Cargo.toml", "[package]\nname = \"w\"\n"),
    ];
    let facts = link_all(&files);
    assert!(facts.contains(r#"module("tree_sitter_x","v/bindings/rust/lib.rs",rust)"#));
    assert!(facts.contains(r#"module("tree_sitter_x.build","v/bindings/rust/build.rs",rust)"#));
    assert!(facts.contains(r#"module("w.main","w/src/main.rs",rust)"#));
    assert!(facts.contains(r#"target(at("w/src/main.rs",1,1),"tree_sitter_x.language")"#));
}

#[test]
fn inline_mod_imports_belong_to_the_inline_module() {
    let files = [
        ("Cargo.toml", "[package]\nname = \"shop\"\n"),
        (
            "src/lib.rs",
            "pub fn parse() {}\n#[cfg(test)]\nmod tests {\n    use std::fs;\n    #[test]\n    fn t() { let _ = fs::read_to_string(\"x\"); assert_eq!(1, 1); }\n}\n",
        ),
    ];
    let facts = link_all(&files);
    assert!(facts.contains(r#"imports("shop.tests","std.fs",at("src/lib.rs",4,0),top)"#));
    assert!(!facts.contains(r#"imports("shop","std.fs",at("src/lib.rs",4,0),top)"#));
}

#[test]
fn rust_and_python_of_one_name_do_not_meet() {
    let files = [
        ("Cargo.toml", "[package]\nname = \"app\"\n"),
        ("src/lib.rs", "pub fn run() {}\n"),
        ("app/__init__.py", "def run(): ...\n"),
        ("main.py", "import app\napp.run()\n"),
    ];
    let facts = link_all(&files);
    assert!(facts.contains(r#"def("app.run",function,"app",at("src/lib.rs",1,0))"#));
    assert!(facts.contains(r#"def("app.run",function,"app",at("app/__init__.py",1,0))"#));
    assert!(facts.contains(r#"module("app","app/__init__.py",python)"#));
    assert!(facts.contains(r#"module("app","src/lib.rs",rust)"#));
}

fn rand_item(rng: &mut Rng) -> String {
    let tys = ["S", "T", "U"];
    let fns = ["f", "g", "h"];
    let mods = [
        "crate::a",
        "crate::b",
        "crate::a::c",
        "super",
        "crate",
        "ext::lib",
    ];
    let mnames = ["m", "n"];
    let t = |r: &mut Rng| *r.pick(&tys);
    let f = |r: &mut Rng| *r.pick(&fns);
    let m = |r: &mut Rng| *r.pick(&mods);
    match rng.below(14) {
        0 => format!("use {}::{};", m(rng), t(rng)),
        1 => format!("use {}::*;", m(rng)),
        2 => format!("use {}::{{{}, {} as {}}};", m(rng), t(rng), f(rng), f(rng)),
        3 => format!("pub use {}::{};", m(rng), t(rng)),
        4 => format!(
            "pub struct {} {{ pub x: {}, y: Vec<{}> }}",
            t(rng),
            t(rng),
            t(rng)
        ),
        5 => format!("pub struct {}(u8);", t(rng)),
        6 => format!(
            "pub enum {} {{ A, B({}), C {{ z: {} }} }}",
            t(rng),
            t(rng),
            t(rng)
        ),
        7 => format!(
            "pub trait {}: {} {{ fn {}(&self) -> {}; }}",
            t(rng),
            t(rng),
            f(rng),
            t(rng)
        ),
        8 => format!(
            "impl {} {{ pub fn {}(&self, p: &{}) -> {} {{ self.x.{}(p).{}() }} }}",
            t(rng),
            f(rng),
            t(rng),
            t(rng),
            f(rng),
            f(rng)
        ),
        9 => format!(
            "impl {} for {} {{ fn {}(&self) -> Self {{ {}::new() }} }}",
            t(rng),
            t(rng),
            f(rng),
            t(rng)
        ),
        10 => format!(
            "pub fn {}(x: {}) -> Option<{}> {{ let y = {}::{}(&x); y.{}(); {}!(x.0) }}",
            f(rng),
            t(rng),
            t(rng),
            t(rng),
            f(rng),
            f(rng),
            f(rng)
        ),
        11 => format!("const {}: {} = {}::{}();", t(rng), t(rng), t(rng), f(rng)),
        12 => format!(
            "mod {} {{ use super::*; pub fn {}() -> {} {{ {}({}) }} }}",
            rng.pick(&mnames),
            f(rng),
            t(rng),
            f(rng),
            t(rng)
        ),
        _ => format!(
            "#[cfg(test)]\nmod tests {{ use super::*; #[test] fn {}() {{ assert_eq!({}({}), None); }} }}",
            f(rng),
            f(rng),
            t(rng)
        ),
    }
}

fn rand_rust(rng: &mut Rng) -> Vec<u8> {
    if rng.chance(0.05) {
        return b"fn (".to_vec();
    }
    let n = rng.range(1, 6);
    let mut lines: Vec<String> = (0..n).map(|_| rand_item(rng)).collect();
    lines.push(String::new());
    lines.join("\n").into_bytes()
}

fn rand_manifest(rng: &mut Rng) -> Vec<u8> {
    let opts = [
        "[package]\nname = \"k\"\n",
        "[package]\nname = \"q-r\"\n",
        "[lib]\nname = \"z\"\n[package]\nname = \"k\"\n",
    ];
    rng.pick(&opts).as_bytes().to_vec()
}

#[test]
fn random_edits() {
    let paths = [
        "src/lib.rs",
        "src/a.rs",
        "src/b.rs",
        "src/a/c.rs",
        "src/b/mod.rs",
        "tests/t.rs",
        "ext/src/lib.rs",
    ];
    let all_paths: Vec<&str> = paths
        .iter()
        .copied()
        .chain(["Cargo.toml", "ext/Cargo.toml"])
        .collect();
    for seed in 0..150u64 {
        let mut rng = Rng::new(seed);
        let mut files = BTreeMap::new();
        for &p in &paths {
            if rng.chance(0.8) {
                files.insert(p.to_string(), rand_rust(&mut rng));
            }
        }
        files.insert("Cargo.toml".to_string(), rand_manifest(&mut rng));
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
        for _ in 0..10 {
            let k = *rng.pick(&[1, 1, 1, 2, 4]);
            for p in rng.sample(&all_paths, k) {
                if files.contains_key(p) && rng.chance(0.25) {
                    files.remove(p);
                } else {
                    let body = if p.ends_with(".toml") {
                        rand_manifest(&mut rng)
                    } else {
                        rand_rust(&mut rng)
                    };
                    files.insert(p.to_string(), body);
                }
            }
            check_incremental(&mut files, &mut prog, &mut live, &mut have);
        }
    }
}

#[test]
fn file_order_does_not_matter() {
    for seed in 0..60u64 {
        let mut rng = Rng::new(seed);
        let mut fwd = BTreeMap::new();
        for p in ["src/lib.rs", "src/a.rs", "src/b.rs", "src/a/c.rs"] {
            fwd.insert(p.to_string(), rand_rust(&mut rng));
        }
        fwd.insert(
            "Cargo.toml".to_string(),
            b"[package]\nname = \"k\"\n".to_vec(),
        );
        let rev_files: Vec<(&str, &str)> = fwd
            .iter()
            .rev()
            .map(|(p, b)| (p.as_str(), std::str::from_utf8(b).unwrap()))
            .collect();
        assert_eq!(fresh_map(&fwd), link_all(&rev_files));
    }
}
