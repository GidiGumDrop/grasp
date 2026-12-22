//! A check that reuses what the last one saved finds what a check from scratch finds, whatever
//! happened to the files, or to what was saved, in between.

mod common;

use common::{Rng, TmpDir, repo_root, run_git, run_grasp};
use grasp_core::check::{Outcome, Session};
use grasp_core::once::{Cache, Request, check};
use grasp_core::rules::{self, RuleSet};
use grasp_engine::split::Kind;
use grasp_link::{A, Linker, SCHEMA, owners, source};
use rustc_hash::FxHashSet;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Rules that join facts of a file with those of files it imports, by every kind of argument.
const RULES: &str = r#"
rule("old-base", error). title("old-base", "t"). why("old-base", "w"). fix("old-base", "f"). applies("old-base", "a").
scope("old-base", S) :- def(S, class, _, _).
violation("old-base", S, A) :- def(S, class, _, A), base(S, "core.Old").

rule("private-call", error). title("private-call", "t"). why("private-call", "w"). fix("private-call", "f"). applies("private-call", "a").
scope("private-call", F) :- call(_, F, _, _).
violation("private-call", F, A) :- call(A, F, _, _), target(A, T), def(T, function, _, _),
    named(T, N), private(N).

rule("unused", warn). title("unused", "t"). why("unused", "w"). fix("unused", "f"). applies("unused", "a").
scope("unused", F) :- def(F, function, _, _).
used(T) :- target(_, T).
used(T) :- ref(_, T, _).
violation("unused", F, A) :- def(F, function, _, A), not used(F).

rule("two-homes", error). title("two-homes", "t"). why("two-homes", "w"). fix("two-homes", "f"). applies("two-homes", "a").
scope("two-homes", M) :- module(M, _, _).
violation("two-homes", M, at(P, 1, 0)) :- module(M, P, _), module(M, Q, _), P != Q, module(M, _, python).

rule("beside-two", error). title("beside-two", "t"). why("beside-two", "w"). fix("beside-two", "f"). applies("beside-two", "a").
scope("beside-two", M) :- module(M, _, _).
violation("beside-two", F, A) :- def(F, function, M, A), def(G, function, M, _), named(G, "two"), F != G.

rule("many-calls", warn). title("many-calls", "t"). why("many-calls", "w"). fix("many-calls", "f"). applies("many-calls", "a").
scope("many-calls", F) :- def(F, function, _, _).
violation("many-calls", F, A) :- def(F, function, _, A), #count{ C : call(C, F, _, _) } > 2.
"#;

const FILES: [(&str, &str); 11] = [
    ("pyproject.toml", "[project]\nname = \"demo\"\n"),
    (
        "core.py",
        "class Old:\n    pass\n\ndef _hidden(x):\n    return x\n\ndef shown():\n    return _hidden(1)\n",
    ),
    (
        "mid.py",
        "from core import Old\n\nclass Mid(Old):\n    def go(self):\n        return 1\n",
    ),
    (
        "leaf.py",
        "from mid import Mid\nfrom core import *\nimport core\n\nclass Leaf(Mid):\n    pass\n\ndef run():\n    core._hidden(2)\n    core.shown()\n    Leaf().go()\n",
    ),
    (
        "web/a.ts",
        "import { b } from './b';\nexport function _a() { return b(); }\nexport class A {}\n",
    ),
    (
        "web/b.ts",
        "import { _a } from './a';\nexport function b() { _a(); _a(); _a(); return 1; }\n",
    ),
    ("go.mod", "module example.com/m\n"),
    (
        "pkg/one.go",
        "package pkg\n\ntype T struct{}\n\nfunc one() int { return two() }\n",
    ),
    (
        "pkg/two.go",
        "package pkg\n\nfunc (t T) M() int { return one() }\n\nfunc two() int { return 2 }\n",
    ),
    (
        "src/lib.rs",
        "pub mod shape;\npub fn area(s: &shape::Shape) -> u32 { s.size() + _twice(1) }\nfn _twice(x: u32) -> u32 { x * 2 }\n",
    ),
    (
        "src/shape.rs",
        "pub struct Shape;\nimpl Shape {\n    pub fn size(&self) -> u32 { crate::area(self) }\n}\n",
    ),
];

struct Project {
    root: TmpDir,
    rules: RuleSet,
    /// Its `states` directory is the cache.
    saved: TmpDir,
}

/// What a check found, comparable.
type Found = (String, BTreeMap<String, (String, i64)>);

fn found(o: Outcome) -> Found {
    let o = Outcome {
        timings: vec![],
        n_parsed: 0,
        ..o
    };
    let places = o.locations.into_iter().collect();
    let rest = Outcome {
        locations: Default::default(),
        ..o
    };
    (format!("{rest:#?}"), places)
}

impl Project {
    fn new(name: &str) -> Project {
        let (root, dir) = (TmpDir::new(name), TmpDir::new("rules"));
        FILES.iter().for_each(|(p, text)| root.write(p, text));
        dir.write("r.lp", RULES);
        Project {
            root,
            rules: rules::load(dir.path()).unwrap(),
            saved: TmpDir::new("saved"),
        }
    }

    fn cache(&self) -> Cache {
        Cache {
            dir: self.saved.path().join("states"),
            name: "p".into(),
            build: "b".into(),
        }
    }

    fn request<'a>(
        &'a self,
        root: &'a Path,
        base: Option<&'a str>,
        cache: Option<Cache>,
    ) -> Request<'a> {
        Request {
            root,
            head: None,
            base,
            facts: &[],
            scip: &[],
            examples: true,
            cache,
        }
    }

    fn fresh(&self, base: Option<&str>) -> Found {
        found(check(&self.rules, &self.request(self.root.path(), base, None)).unwrap())
    }

    fn cached(&self, base: Option<&str>) -> Found {
        let r = self.request(self.root.path(), base, Some(self.cache()));
        found(check(&self.rules, &r).unwrap())
    }

    /// The first line that differs.
    fn assert_same(left: &Found, right: &Found, what: &str) {
        let mut lines = left.0.lines().zip(right.0.lines());
        let first = lines.find(|(a, b)| a != b);
        assert!(left == right, "{what}: {first:?}");
    }

    fn state(&self) -> PathBuf {
        self.saved.path().join("states/p-spec.state")
    }

    fn same(&self, what: &str) {
        Self::assert_same(&self.cached(None), &self.fresh(None), what);
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.root.path().join(path)).unwrap();
        assert!(text.contains(from), "{path} has no {from}");
        self.root.write(path, &text.replace(from, to));
    }
}

#[test]
fn one_pass_agrees_with_a_session() {
    let p = Project::new("session");
    let mut s = Session::new(p.rules.clone(), p.root.path(), None).unwrap();
    let whole = s.check(true).unwrap();
    let r = p.request(p.root.path(), None, None);
    let once = check(&p.rules, &r).unwrap();
    assert!(whole.violations.len() > 6, "{:?}", whole.violations);
    let rules: BTreeSet<&str> = whole.violations.iter().map(|v| &*v.rule).collect();
    assert_eq!(rules.len(), 5, "{rules:?}");
    assert_eq!(whole.violations, once.violations);
    assert_eq!(whole.unknowns, once.unknowns);
    assert_eq!((whole.scope, whole.exemplars), (once.scope, once.exemplars));
}

#[test]
fn each_edit_gives_what_a_fresh_check_gives() {
    let p = Project::new("edits");
    p.same("first");
    p.same("nothing changed");
    p.edit("core.py", "class Old", "class New");
    p.same("a base class two files away is gone");
    p.edit("core.py", "class New", "class Old");
    p.same("and is back");
    p.edit("mid.py", "(Old)", "");
    p.same("a file between them changed");
    p.edit("pkg/one.go", "func one", "func three");
    p.same("a file whose package another file is in changed");
    p.edit("pkg/two.go", "func two", "func too");
    p.same("a rule about the other file no longer holds");
    p.edit("pkg/two.go", "func too", "func two");
    p.same("and holds again");
    p.edit(
        "src/lib.rs",
        "pub mod shape;",
        "pub mod shape;\nimpl shape::Shape { fn more(&self) {} }",
    );
    p.same("a type has a second impl elsewhere");
    p.root.write("other.py", "class Old:\n    pass\n");
    p.root.write("hub.py", "from other import *\n");
    p.root
        .write("far.py", "from hub import Old\nclass Far(Old):\n    pass\n");
    p.same("a module passes on another's names");
    p.edit("hub.py", "other", "core");
    p.same("and now those of a third");
    p.edit("go.mod", "example.com/m", "example.com/n");
    p.edit("web/b.ts", "_a(); _a(); _a();", "_a();");
    p.same("a manifest renamed modules");
    std::fs::rename(p.root.path().join("core.py"), p.root.path().join("kern.py")).unwrap();
    p.same("a module moved");
    p.root.write("core/__init__.py", "class Old:\n    pass\n");
    p.root.write("core.py", "class Old:\n    x = 1\n");
    p.same("two files are one module");
    std::fs::remove_file(p.root.path().join("core/__init__.py")).unwrap();
    p.same("one of them is gone");
    p.root.write("leaf.py", "def (:\n");
    p.same("a file stopped parsing");
    p.root.write("leaf.py", "import core\nx = core.Old()\n");
    p.same("and parses again");
}

#[test]
fn random_edits_give_what_fresh_checks_give() {
    let p = Project::new("random");
    let mut r = Rng::new(5);
    let paths: Vec<&str> = FILES.iter().map(|f| f.0).collect();
    for i in 0..60 {
        for _ in 0..=r.below(3) {
            let (path, text) = *r.pick(&FILES);
            let other = *r.pick(&paths);
            match r.below(5) {
                0 => p.root.write(path, text),
                1 => p.root.write(path, &text.replace(['1', 'T'], "2")),
                2 => p.root.write(path, &text.replace("_", "")),
                3 => drop(std::fs::remove_file(p.root.path().join(path))),
                _ => drop(std::fs::rename(
                    p.root.path().join(path),
                    p.root.path().join(other),
                )),
            }
        }
        p.same(&format!("step {i}"));
    }
}

#[test]
fn a_base_revision_is_saved_too() {
    let rules = TmpDir::new("rules");
    rules.write(
        "r.lp",
        r#"rule("kept", error). title("kept", "t"). why("kept", "w"). fix("kept", "f"). applies("kept", "a").
        scope("kept", M) :- module(M, _, _).
        violation("kept", F, at("gone", 1, 0)) :- was(def(F, function, _, _)), not def(F, function, _, _).
        "#
        .replace("at(\"gone\", 1, 0)", "A").replace("was(def(F, function, _, _))", "was(def(F, function, _, A))")
        .as_str(),
    );
    let mut p = Project::new("base");
    p.rules = rules::load(rules.path()).unwrap();
    for args in [
        &["init", "-q"][..],
        &["add", "."],
        &["commit", "-qm", "one"],
    ] {
        run_git(p.root.path(), args);
    }
    let base = |p: &Project| {
        let (cached, fresh) = (p.cached(Some("HEAD")), p.fresh(Some("HEAD")));
        assert_eq!(cached, fresh);
        fresh.0.matches("rule: \"kept\"").count()
    };
    assert_eq!(base(&p), 0);
    p.edit("core.py", "def shown", "def renamed");
    assert_eq!(base(&p), 1);
    // A check without one leaves out rules that need one, and does not disturb the other's state.
    let alone = p.cached(None);
    assert_eq!(alone, p.fresh(None));
    assert_eq!(alone.0.matches("rule: \"kept\"").count(), 0);
    assert_eq!(base(&p), 1);
    assert_eq!(p.cached(None), alone);
    run_git(p.root.path(), &["commit", "-qam", "two"]);
    assert_eq!(base(&p), 0);
}

#[test]
fn a_damaged_state_is_not_believed() {
    let p = Project::new("damage");
    let want = p.cached(None);
    let good = std::fs::read(p.state()).unwrap();
    let mut r = Rng::new(3);
    for i in 0..150 {
        let mut bad = good.clone();
        match i % 3 {
            0 => bad.truncate(r.below(good.len())),
            1 => bad[r.below(good.len())] ^= 1 << r.below(8),
            _ => {
                let at = r.below(good.len());
                bad[at..].iter_mut().take(64).for_each(|b| *b = 0);
            }
        }
        std::fs::write(p.state(), bad).unwrap();
        if i % 2 == 0 {
            p.root.write("leaf.py", &format!("{}# {i}\n", FILES[3].1));
        }
        Project::assert_same(&p.cached(None), &want, &format!("damage {i}"));
    }
}

#[test]
fn a_state_serves_other_copies_of_a_repository() {
    let p = Project::new("copy");
    p.cached(None);
    let copy = TmpDir::new("copy");
    FILES.iter().for_each(|(path, text)| copy.write(path, text));
    let at = |name: &str| {
        let cache = Cache {
            name: name.into(),
            ..p.cache()
        };
        let out = check(&p.rules, &p.request(copy.path(), None, Some(cache))).unwrap();
        (out.n_parsed, found(out))
    };
    assert_eq!(at("q"), (0, p.fresh(None)));
    copy.write("core.py", "class Other:\n    pass\n");
    let r = p.request(copy.path(), None, None);
    let (parsed, out) = at("q");
    assert_eq!(out, found(check(&p.rules, &r).unwrap()));
    // The file itself, and those that import it.
    assert!((1..5).contains(&parsed), "{parsed}");
}

/// Another machine has the same grasp as another file, and the repository in another place.
#[test]
fn a_state_serves_other_machines() {
    let p = Project::new("here");
    let there = TmpDir::new("there");
    let copy = there.path().join("repo");
    FILES
        .iter()
        .for_each(|(path, text)| there.write(&format!("repo/{path}"), text));
    for root in [p.root.path(), &copy] {
        std::fs::create_dir_all(root.join(".grasp")).unwrap();
        std::fs::write(root.join(".grasp/r.lp"), RULES).unwrap();
    }
    let parsed = |bin: &Path, root: &Path| {
        let out = std::process::Command::new(bin)
            .env("GRASP_CACHE_DIR", p.saved.path())
            .args(["check", "--no-server", "--json"])
            .arg(root)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let text = String::from_utf8(out.stdout).unwrap();
        let (_, n) = text.split_once("\"n_parsed\": ").unwrap();
        let digits: String = n.chars().take_while(char::is_ascii_digit).collect();
        digits.parse::<usize>().unwrap()
    };
    let bin = there.path().join("grasp");
    std::fs::copy(common::grasp_bin(), &bin).unwrap();
    assert_eq!(parsed(&common::grasp_bin(), p.root.path()), 9);
    assert_eq!(parsed(&bin, &copy), 0);
}

#[test]
fn a_state_that_only_grew_is_written_anew() {
    let p = Project::new("grow");
    p.cached(None);
    let mut most = 0;
    // Each step leaves the old links and rows of a large file behind.
    for i in 0..40 {
        let functions = (0..2000).map(|n| format!("def f{n}(a{i}):\n    return {i}\n"));
        p.root.write("big.py", &functions.collect::<String>());
        p.cached(None);
        most = most.max(std::fs::metadata(p.state()).unwrap().len());
    }
    p.same("after many edits");
    let last = std::fs::metadata(p.state()).unwrap().len();
    let one = {
        std::fs::remove_file(p.state()).unwrap();
        p.cached(None);
        std::fs::metadata(p.state()).unwrap().len()
    };
    let bound = 4 * one + (1 << 20);
    assert!(most < bound && last < bound, "{one} {last} {most}");
}

#[test]
fn checks_at_the_same_time_do_not_disturb_each_other() {
    let p = Project::new("race");
    for i in 0..15 {
        p.root.write("leaf.py", &format!("{}# {i}\n", FILES[3].1));
        let want = p.fresh(None);
        std::thread::scope(|s| {
            let runs: Vec<_> = (0..4).map(|_| s.spawn(|| p.cached(None))).collect();
            for r in runs {
                Project::assert_same(&r.join().unwrap(), &want, "at once");
            }
        });
    }
    let left = std::fs::read_dir(p.saved.path().join("states")).unwrap();
    let left: Vec<_> = left.map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["p-spec.state"]);
}

#[test]
fn a_state_made_with_other_rules_is_not_used() {
    let mut p = Project::new("rules");
    p.cached(None);
    let dir = TmpDir::new("rules");
    dir.write("r.lp", &RULES.replace("> 2.", "> 0."));
    p.rules = rules::load(dir.path()).unwrap();
    let old = p.fresh(None);
    Project::assert_same(&p.cached(None), &old, "other rules");
    assert!(old.0.matches("rule: \"many-calls\"").count() > 1);
}

#[test]
fn what_a_killed_run_left_is_removed() {
    let p = Project::new("killed");
    p.cached(None);
    let left = p.saved.path().join("states/q-spec.1-0.tmp");
    let running = std::fs::File::create(&left).unwrap();
    running.lock().unwrap();
    p.edit("core.py", "class Old", "class New");
    p.cached(None);
    assert!(left.exists());
    drop(running);
    p.edit("core.py", "class New", "class Old");
    p.cached(None);
    assert!(!left.exists());
}

#[test]
fn a_check_works_where_nothing_can_be_saved() {
    let p = Project::new("nowhere");
    std::fs::write(p.saved.path().join("states"), "a file").unwrap();
    p.same("the cache directory is a file");
}

#[test]
fn the_cache_can_be_left_out() {
    let p = Project::new("flags");
    let rules = TmpDir::new("rules");
    rules.write("r.lp", RULES);
    let dir = p.saved.path().join("by-flag");
    let run = |extra: &[&str]| {
        let out = std::process::Command::new(common::grasp_bin())
            .env("GRASP_CACHE_DIR", &dir)
            .args(["check", "--json", "--rules", rules.path().to_str().unwrap()])
            .args(extra)
            .arg(p.root.path())
            .output()
            .unwrap();
        (out.status.code(), dir.exists())
    };
    assert_eq!(run(&["--no-cache"]), (Some(1), false));
    run_grasp(&["lock", "--rules", rules.path().to_str().unwrap()]);
    assert_eq!(run(&["--profile", "strict"]), (Some(1), false));
    assert_eq!(run(&[]), (Some(1), true));
}

/// The kinds the linker's schema gives arguments, over real sources: files that share an owner
/// are evaluated together and others are not, so a file's facts must name no other owner.
#[test]
fn facts_name_only_their_files_owners() {
    let root = repo_root();
    let mut files: Vec<(String, Vec<u8>)> = vec![];
    for dir in ["crates/link/src", "crates/engine/src", "crates/core/src"] {
        for e in std::fs::read_dir(root.join(dir)).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "rs") {
                let name = p.strip_prefix(&root).unwrap().display().to_string();
                files.push((name, std::fs::read(p).unwrap()));
            }
        }
    }
    files.extend(FILES.map(|(p, t)| (p.to_string(), t.into())));
    files.sort();
    let irs = grasp_core::program::Program::default().irs(files);
    let wanted: FxHashSet<&str> = SCHEMA.iter().map(|(p, _)| *p).collect();
    let (mut seen, mut bad) = (0, vec![]);
    for lang in grasp_core::facts::LANGUAGES {
        let mut lk = Linker::for_lang(lang);
        lk.update(irs.iter().filter(|ir| ir.lang == lang).cloned());
        for ir in irs.iter().filter(|ir| ir.lang == lang) {
            let own = owners(&grasp_ir::Numbered::of(ir));
            let quoted = format!("\"{}\"", ir.path);
            lk.stream_file_facts(&ir.path, &wanted, &mut |pred, args| {
                let kinds = source(pred, args.len()).unwrap().kinds;
                for (kind, arg) in kinds.iter().zip(args) {
                    let fits = match (kind, arg) {
                        (Kind::Owner, A::Q(s) | A::S(_, s) | A::R(s)) => {
                            own.binary_search(&grasp_link::links::name_hash(s)).is_ok()
                        }
                        (Kind::At, A::At(p, ..)) => *p == quoted,
                        (Kind::At, A::R(s)) => s.starts_with(&format!("at({quoted},")),
                        (Kind::Path, A::Q(p)) => *p == &*ir.path,
                        (Kind::Path, A::R(p)) => *p == quoted,
                        (Kind::Owner | Kind::At | Kind::Path, _) => false,
                        _ => true,
                    };
                    seen += 1;
                    if !fits {
                        bad.push(format!("{}: {pred}", ir.path));
                    }
                }
            });
        }
    }
    assert!(seen > 10_000 && bad.is_empty(), "{seen} {bad:?}");
}
