//! `grasp learn --history`: repositories whose commits keep correcting something, and what rules
//! that gives.

mod common;

use common::{TmpDir, run_git, run_grasp};

/// A repository in the making.
struct Repo(TmpDir);

impl Repo {
    fn new(name: &str, files: &[(&str, &str)]) -> Repo {
        let t = TmpDir::new(name);
        run_git(t.path(), &["init", "-q", "-b", "main"]);
        Repo(t).commit("Start", files)
    }

    fn commit(self, title: &str, files: &[(&str, &str)]) -> Repo {
        for (path, text) in files {
            self.0.write(path, text);
        }
        run_git(self.0.path(), &["add", "-A"]);
        run_git(self.0.path(), &["commit", "-q", "-m", title]);
        self
    }

    /// With rules of its own, which find nothing.
    fn with_rules(self) -> Repo {
        self.0.write(
            ".grasp/own.lp",
            "rule(\"no-eval\", error). title(\"no-eval\", \"t\"). why(\"no-eval\", \"w\").\n\
             fix(\"no-eval\", \"f\"). applies(\"no-eval\", \"*\").\n\
             scope(\"no-eval\", M) :- module(M, _, _).\n\
             violation(\"no-eval\", O, At) :- target(At, \"builtins.eval\"), call(At, O, _, _).\n",
        );
        for (case, text) in [("good", "x = 1\n"), ("bad", "eval(\"x\")\n")] {
            self.0
                .write(&format!(".grasp/fixtures/no-eval/{case}/a.py"), text);
        }
        self
    }

    /// Run a command here, and expect this exit code.
    fn grasp(&self, args: &[&str], code: i32) -> String {
        let root = self.0.path().to_str().unwrap();
        let mut all = args.to_vec();
        all.push(root);
        let out = run_grasp(&all);
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let said = said + &String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(code), "{args:?}\n{said}");
        said
    }

    fn learn(&self) -> String {
        self.grasp(&["learn", "--history"], 0)
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.0.path().join(path)).unwrap()
    }

    /// What git sees that is not committed.
    fn uncommitted(&self) -> String {
        let out = run_git(self.0.path(), &["status", "--porcelain", "-uall"]);
        String::from_utf8(out.stdout).unwrap()
    }
}

fn has(said: &str, parts: &[&str]) {
    for part in parts {
        assert!(said.contains(part), "no `{part}` in\n{said}");
    }
}

/// The names of the rules that were suggested.
fn suggested(said: &str) -> Vec<&str> {
    let ids = said.lines().filter_map(|l| {
        let rest = l
            .strip_prefix("error[")
            .or_else(|| l.strip_prefix("warning["))?;
        rest.split(']').next()
    });
    ids.collect()
}

const HTTP: &str = "\
import requests


def fetch(url):
    return requests.get(url, timeout=5)
";

fn raw(name: &str) -> String {
    format!("import requests\n\n\ndef {name}(url):\n    return requests.get(url)\n")
}

fn through(name: &str) -> String {
    format!("from app.http import fetch\n\n\ndef {name}(url):\n    return fetch(url)\n")
}

/// Three commits that send requests through a wrapper, and one in between that forgot it.
fn wrapped(name: &str) -> Repo {
    Repo::new(
        name,
        &[
            ("app/http.py", HTTP),
            ("app/ads.py", &raw("ads")),
            ("app/bills.py", &raw("bills")),
            ("app/carts.py", &raw("carts")),
        ],
    )
    .commit("Fetch ads properly", &[("app/ads.py", &through("ads"))])
    .commit("Add deals", &[("app/deals.py", &raw("deals"))])
    .commit(
        "Fetch bills and carts properly",
        &[
            ("app/bills.py", &through("bills")),
            ("app/carts.py", &through("carts")),
        ],
    )
    .commit("Deals too", &[("app/deals.py", &through("deals"))])
}

#[test]
fn a_package_that_went_behind_a_wrapper_stays_there() {
    let repo = wrapped("wrapped");
    let said = repo.learn();
    // Calls of requests.get are part of the same correction.
    assert_eq!(suggested(&said), ["no-import-requests"], "{said}");
    has(
        &said,
        &[
            "error[no-import-requests] Import app.http, not requests",
            "Allowed   in app.http",
            "Corrected 4 places in 3 commits",
            "Fetch bills and carts properly",
            "app/deals.py:1\n        - import requests\n        + from app.http import fetch",
            "1 commit did it again since the first; nothing breaks it today",
            "Nothing was written",
            "grasp learn --history --accept no-import-requests",
        ],
    );
    assert_eq!(repo.uncommitted(), "");
}

#[test]
fn an_accepted_rule_is_written_with_examples_and_works() {
    let repo = wrapped("accepted").with_rules();
    let repo = repo.commit("Add rules", &[]);
    repo.grasp(&["learn", "--history", "--accept", "nope"], 2);
    assert_eq!(repo.uncommitted(), "");

    let accept = ["learn", "--history", "--accept", "no-import-requests"];
    let said = repo.grasp(&accept, 0);
    has(
        &said,
        &["Added", ".grasp/corrections/no-import-requests.lp"],
    );
    let written = repo.uncommitted();
    assert_eq!(written.lines().count(), 4, "{written}");
    assert!(
        written.lines().all(|l| l.starts_with("?? .grasp/")),
        "{written}"
    );
    let rule = repo.read(".grasp/corrections/no-import-requests.lp");
    has(&rule, &["Deals too", "not within(M, \"app.http\")"]);

    has(&repo.grasp(&["test"], 0), &["4 examples for 2 rules"]);
    repo.grasp(&["check"], 0);
    repo.0.write("app/events.py", &raw("events"));
    let found = repo.grasp(&["check"], 1);
    has(&found, &["error[no-import-requests]", "app/events.py:1"]);

    // What is a rule already is not suggested again.
    let said = repo.learn();
    has(&said, &["corrected nothing often enough"]);
    has(&repo.grasp(&accept, 2), &["nothing is suggested"]);
}

#[test]
fn accepting_needs_rules_to_add_to() {
    let repo = wrapped("bare");
    let said = repo.grasp(&["learn", "--history", "--accept", "all"], 2);
    has(&said, &["Create one with grasp init"]);
    assert_eq!(repo.uncommitted(), "");
    let said = repo.grasp(&["learn"], 2);
    has(&said, &["needs --history"]);
}

#[test]
fn a_replaced_call_is_told_from_the_rest_of_its_package() {
    let old =
        |n: &str| format!("import os\n\n\ndef {n}(p):\n    os.getcwd()\n    return os.popen(p)\n");
    let new = |n: &str| {
        format!(
            "import os\nimport subprocess\n\n\ndef {n}(p):\n    os.getcwd()\n    return subprocess.run(p)\n"
        )
    };
    let repo = Repo::new(
        "call",
        &[
            ("a.py", &old("a")),
            ("b.py", &old("b")),
            ("c.py", &old("c")),
        ],
    )
    .commit("One", &[("a.py", &new("a"))])
    .commit("Two", &[("b.py", &new("b")), ("c.py", &new("c"))]);
    let said = repo.learn();
    assert_eq!(suggested(&said), ["no-os-popen"], "{said}");
    has(
        &said,
        &[
            "Call subprocess.run, not os.popen",
            "a.py:6\n        - return os.popen(p)\n        + return subprocess.run(p)",
        ],
    );
}

#[test]
fn a_call_that_went_to_various_functions_of_one_module_is_confined_to_it() {
    let db = "import db\n\n\ndef get_user(i):\n    return db.execute(i)\n\n\n\
              def get_order(i):\n    return db.execute(i)\n\n\n\
              def get_item(i):\n    return db.execute(i)\n";
    let old = "import db\n\n\ndef show(i):\n    db.connect()\n    return db.execute(i)\n";
    let new = |f: &str| {
        format!(
            "import db\nfrom app import store\n\n\ndef show(i):\n    db.connect()\n    return store.{f}(i)\n"
        )
    };
    let repo = Repo::new(
        "confined",
        &[
            ("app/__init__.py", ""),
            ("app/store.py", db),
            ("app/a.py", old),
            ("app/b.py", old),
            ("app/c.py", old),
        ],
    )
    .commit("One", &[("app/a.py", &new("get_user"))])
    .commit("Two", &[("app/b.py", &new("get_order"))])
    .commit("Three", &[("app/c.py", &new("get_item"))]);
    let said = repo.learn();
    assert_eq!(suggested(&said), ["no-db-execute"], "{said}");
    has(
        &said,
        &["Use app.store, not db.execute", "Allowed   in app.store"],
    );
}

#[test]
fn a_forgotten_argument_is_asked_for() {
    let with = |n: &str, args: &str| {
        format!("import requests\n\n\ndef {n}(u):\n    return requests.get(u{args})\n")
    };
    let repo = Repo::new(
        "argument",
        &[
            ("a.py", &with("a", "")),
            ("b.py", &with("b", "")),
            ("c.py", &with("c", "")),
            ("d.py", &with("d", "")),
            ("e.py", &with("e", ", **OPTIONS")),
        ],
    )
    .commit("Do not hang", &[("a.py", &with("a", ", timeout=5"))])
    .commit(
        "Nor here",
        &[
            ("b.py", &with("b", ", timeout=5")),
            ("c.py", &with("c", ", timeout=9")),
        ],
    )
    .with_rules();
    let said = repo.learn();
    assert_eq!(suggested(&said), ["requests-get-needs-timeout"], "{said}");
    // One place is left, so the rule warns; `**` may have the argument in it.
    has(
        &said,
        &[
            "warning[requests-get-needs-timeout]",
            "1 place left today, as d.py:5",
        ],
    );
    let said = repo.grasp(&["learn", "--history", "--accept", "all"], 0);
    has(&said, &["It only warns, as 1 place still break it"]);
    repo.grasp(&["test"], 0);
    has(
        &repo.grasp(&["check"], 0),
        &["warning[requests-get-needs-timeout]", "d.py:5"],
    );
}

#[test]
fn what_was_taken_out_three_times_does_not_come_back() {
    let old = |n: &str| format!("def {n}(x):\n    breakpoint()\n    return x\n");
    let new = |n: &str| format!("def {n}(x):\n    return x\n");
    let start = [("a.py", old("a")), ("b.py", old("b")), ("c.py", old("c"))];
    let start: Vec<(&str, &str)> = start.iter().map(|(p, t)| (*p, &**t)).collect();
    let two = Repo::new("gone", &start)
        .commit("One", &[("a.py", &new("a"))])
        .commit("Two", &[("b.py", &new("b"))]);
    assert!(suggested(&two.learn()).is_empty());
    let three = two.commit("Three", &[("c.py", &new("c"))]);
    let said = three.learn();
    // Nothing says what to do instead, so the rule does not fail a check.
    has(&said, &["warning[no-builtins-breakpoint]"]);
    // Fewer commits show less.
    let said = three.grasp(&["learn", "--history", "--commits", "2"], 0);
    has(&said, &["the last 2 commits corrected nothing"]);
}

#[test]
fn what_is_done_both_ways_or_only_moved_is_no_correction() {
    let load = |n: &str, f: &str| format!("import json\n\n\ndef {n}(p):\n    return json.{f}(p)\n");
    let (load, loads) = (|n| load(n, "load"), |n| load(n, "loads"));
    let repo = Repo::new(
        "both",
        &[
            ("a.py", &load("a")),
            ("b.py", &load("b")),
            ("c.py", &load("c")),
            ("d.py", &load("d")),
            ("e.py", &load("e")),
        ],
    )
    .commit("One", &[("a.py", &loads("a"))])
    .commit("Two", &[("b.py", &loads("b")), ("c.py", &loads("c"))])
    .commit("Back", &[("a.py", &load("a")), ("b.py", &load("b"))]);
    assert!(suggested(&repo.learn()).is_empty());

    let inline = |n: &str| format!("import json\n\n\ndef {n}(p):\n    return json.load(p)\n");
    let helper = |n: &str| {
        format!(
            "import json\n\n\ndef _read(p):\n    return json.load(p)\n\n\ndef {n}(p):\n    return _read(p)\n"
        )
    };
    let repo = Repo::new(
        "moved",
        &[
            ("a.py", &inline("a")),
            ("b.py", &inline("b")),
            ("c.py", &inline("c")),
        ],
    )
    .commit("One", &[("a.py", &helper("a"))])
    .commit("Two", &[("b.py", &helper("b"))])
    .commit("Three", &[("c.py", &helper("c"))]);
    assert!(suggested(&repo.learn()).is_empty());
}

#[test]
fn a_function_of_ones_own_that_is_gone_needs_no_rule() {
    let user =
        |n: &str, f: &str| format!("from lib import {f}\n\n\ndef {n}(p):\n    return {f}(p)\n");
    let lib = |gone: &str| format!("{gone}def new(p):\n    return p\n");
    let repo = Repo::new(
        "renamed",
        &[
            ("lib.py", &lib("def old(p):\n    return new(p)\n\n\n")),
            ("a.py", &user("a", "old")),
            ("b.py", &user("b", "old")),
            ("c.py", &user("c", "old")),
        ],
    )
    .commit("One", &[("a.py", &user("a", "new"))])
    .commit(
        "Two",
        &[("b.py", &user("b", "new")), ("c.py", &user("c", "new"))],
    );
    assert_eq!(suggested(&repo.learn()), ["no-lib-old"]);
    let repo = repo.commit("Delete it", &[("lib.py", &lib(""))]);
    assert!(suggested(&repo.learn()).is_empty());
}

#[test]
fn a_call_that_cannot_be_resolved_any_more_is_not_gone() {
    let typed =
        |n: &str| format!("import redis\n\n\ndef {n}(r: redis.Redis):\n    return r.get(1)\n");
    let untyped = |n: &str| format!("import redis\n\n\ndef {n}(r):\n    return r.get(1)\n");
    let repo = Repo::new(
        "unclear",
        &[
            ("a.py", &typed("a")),
            ("b.py", &typed("b")),
            ("c.py", &typed("c")),
        ],
    )
    .commit("One", &[("a.py", &untyped("a"))])
    .commit("Two", &[("b.py", &untyped("b"))])
    .commit("Three", &[("c.py", &untyped("c"))]);
    assert!(suggested(&repo.learn()).is_empty());
}

#[test]
fn what_is_still_called_by_that_name_is_not_said_to_be_gone() {
    let old = |n: &str| {
        format!("import redis\n\n\ndef {n}(r: redis.Redis):\n    r.ping()\n    return 1\n")
    };
    let new = |n: &str| format!("import redis\n\n\ndef {n}(r: redis.Redis):\n    return 1\n");
    let start = |others: &str| {
        Repo::new(
            "named",
            &[
                ("a.py", &old("a")),
                ("b.py", &old("b")),
                ("c.py", &old("c")),
                ("others.py", others),
            ],
        )
        .commit("One", &[("a.py", &new("a"))])
        .commit("Two", &[("b.py", &new("b"))])
        .commit("Three", &[("c.py", &new("c"))])
    };
    assert_eq!(suggested(&start("x = 1\n").learn()), ["no-redis-ping"]);
    let others = "def f(r):\n    r.ping()\n    r.ping()\n";
    assert!(suggested(&start(others).learn()).is_empty());
}

#[test]
fn a_call_that_resolves_to_something_else_is_not_corrected() {
    let user = |n: &str, base: &str| {
        format!(
            "import kv\n\n\nclass {n}({base}):\n    pass\n\n\n\
             def use_{n}():\n    return {n}.get(1)\n"
        )
    };
    let (old, new) = (|n| user(n, "kv.Old"), |n| user(n, "kv.New"));
    let files = |f: &dyn Fn(&'static str) -> String| ["a", "b", "c"].map(f);
    let ([a, b, c], [x, y, z]) = (files(&old), files(&new));
    let repo = Repo::new("same", &[("a.py", &a), ("b.py", &b), ("c.py", &c)])
        .commit("One", &[("a.py", &x)])
        .commit("Two", &[("b.py", &y)])
        .commit("Three", &[("c.py", &z)]);
    // The classes and the types changed, and none of the calls did.
    let said = repo.learn();
    assert!(!said.contains(".get"), "{said}");
}

#[test]
fn there_has_to_be_a_history() {
    let t = TmpDir::new("no-git");
    t.write("a.py", "x = 1\n");
    let out = run_grasp(&["learn", "--history", t.path().to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    let repo = Repo::new("one-commit", &[("a.py", "x = 1\n")]);
    has(&repo.learn(), &["the last 0 commits corrected nothing"]);
}

/// Accept all that the history suggests, run its examples, and give the names of the rules.
fn accepted(repo: Repo) -> Vec<String> {
    let repo = repo.with_rules();
    let said = repo.learn();
    let ids = suggested(&said).into_iter().map(str::to_string).collect();
    repo.grasp(&["learn", "--history", "--accept", "all"], 0);
    repo.grasp(&["test"], 0);
    repo.grasp(&["check"], 0);
    ids
}

#[test]
fn typescript_globals_and_packages() {
    let old = |n: &str| {
        format!(
            "import moment from \"moment\";\n\nexport function {n}(x: string) {{\n  \
             console.log(x);\n  return moment(x);\n}}\n"
        )
    };
    let new = |n: &str| {
        format!(
            "import {{ parse }} from \"date-fns\";\nimport {{ info }} from \"./log\";\n\n\
             export function {n}(x: string) {{\n  info(x);\n  return parse(x);\n}}\n"
        )
    };
    let log = "export function info(x: string) {\n  console.log(x);\n}\n";
    let repo = Repo::new(
        "ts",
        &[
            ("src/log.ts", log),
            ("src/a.ts", &old("a")),
            ("src/b.ts", &old("b")),
            ("src/c.ts", &old("c")),
        ],
    )
    .commit("One", &[("src/a.ts", &new("a"))])
    .commit("Two", &[("src/b.ts", &new("b")), ("src/c.ts", &new("c"))]);
    let said = repo.learn();
    has(
        &said,
        &[
            "Call src/log.info, not console.log",
            "Allowed   in src/log",
            "Import date-fns, not moment",
        ],
    );
    assert_eq!(accepted(repo), ["no-console-log", "no-import-moment"]);
}

#[test]
fn go_functions() {
    let old = |n: &str| {
        format!(
            "package x\n\nimport \"io/ioutil\"\n\nfunc {n}(p string) {{\n\tioutil.ReadFile(p)\n}}\n"
        )
    };
    let new = |n: &str| {
        format!("package x\n\nimport \"os\"\n\nfunc {n}(p string) {{\n\tos.ReadFile(p)\n}}\n")
    };
    let repo = Repo::new(
        "go",
        &[
            ("go.mod", "module example.com/x\n"),
            ("a/a.go", &old("A")),
            ("b/b.go", &old("B")),
            ("c/c.go", &old("C")),
        ],
    )
    .commit("One", &[("a/a.go", &new("A"))])
    .commit("Two", &[("b/b.go", &new("B")), ("c/c.go", &new("C"))]);
    assert_eq!(accepted(repo), ["no-import-io-ioutil"]);
}

#[test]
fn rust_functions_and_macros() {
    let old = |n: &str| {
        format!(
            "pub fn {n}(p: &str) {{\n    println!(\"{{p}}\");\n    std::env::var(p).ok();\n}}\n"
        )
    };
    let new = |n: &str| format!("pub fn {n}(p: &str) {{\n    crate::config::read(p);\n}}\n");
    let config = "pub fn read(p: &str) -> Option<String> {\n    std::env::var(p).ok()\n}\n";
    let lib = "pub mod a;\npub mod b;\npub mod c;\npub mod config;\n";
    let repo = Repo::new(
        "rust",
        &[
            ("Cargo.toml", "[package]\nname = \"thing\"\n"),
            ("src/lib.rs", lib),
            ("src/config.rs", config),
            ("src/a.rs", &old("a")),
            ("src/b.rs", &old("b")),
            ("src/c.rs", &old("c")),
        ],
    )
    .commit("One", &[("src/a.rs", &new("a"))])
    .commit("Two", &[("src/b.rs", &new("b"))])
    .commit("Three", &[("src/c.rs", &new("c"))]);
    let ids = accepted(repo);
    assert!(ids.contains(&"no-env-var".to_string()), "{ids:?}");
    assert!(ids.contains(&"no-std-println".to_string()), "{ids:?}");
}
