//! CLI, validator, baseline, source discovery, resolution, and Polar fixture integration tests.

mod common;

use common::{TmpDir, link_all, repo_root, run_git, run_grasp};
use grasp_core::baseline;
use grasp_core::check::{Outcome, Session};
use grasp_core::rules;
use grasp_core::source;
use grasp_link::SCHEMA;
use std::collections::{BTreeMap, BTreeSet};

const META: &str = "rule(\"r\", error). title(\"r\",\"t\"). why(\"r\",\"w\"). fix(\"r\",\"f\"). applies(\"r\",\"*\").\n";

fn check_rule(rule: &str, files: &[(&str, &str)]) -> Outcome {
    let rmap = vec![("r.lp".to_string(), format!("{META}{rule}"))];
    let rs = rules::validate(rmap).unwrap();
    let fvec: BTreeMap<String, Vec<u8>> = files
        .iter()
        .map(|(p, s)| (p.to_string(), s.as_bytes().to_vec()))
        .collect();
    let tmp = TmpDir::new("check");
    let mut s = Session::with_files(rs, tmp.path(), None).unwrap();
    s.check_files(fvec, false).unwrap()
}

fn targets(src: &str, extra: &[(&str, &str)]) -> BTreeSet<String> {
    let mut files = vec![("m.py", src)];
    files.extend_from_slice(extra);
    link_all(&files)
        .into_iter()
        .filter_map(|f| {
            let rest = f.strip_prefix("target(")?;
            let sym = rest.rsplit_once(',')?.1.strip_suffix(')')?;
            Some(sym.trim_matches('"').to_string())
        })
        .collect()
}

#[test]
fn own_rules_fixtures_pass() {
    let rules_dir = repo_root().join(".grasp");
    let out = run_grasp(&["test", "--rules", rules_dir.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn resolution_handles_aliases_reexports_inheritance_and_unions() {
    let extra = [
        ("pkg/__init__.py", "from .impl import f"),
        ("pkg/impl.py", "def f(): ..."),
    ];
    let cases = [
        ("import a.b as x\nx.f()", "a.b.f"),
        ("from a import f as g\ng()", "a.f"),
        ("from pkg import f\nf()", "pkg.impl.f"),
        (
            "class A:\n  def f(self): ...\nclass B(A): ...\nb = B()\nb.f()",
            "m.A.f",
        ),
        (
            "class A:\n  def g(self): ...\n  def f(self): self.g()",
            "m.A.g",
        ),
        (
            "class A:\n  def g(self): ...\ndef f(a: 'A | None'): a.g()",
            "m.A.g",
        ),
    ];
    for (src, want) in cases {
        assert!(
            targets(src, &extra).contains(want),
            "missing {want} for {src}"
        );
    }
    assert!(
        link_all(&[("m.py", "def f(x): x.go()")])
            .iter()
            .any(|f| f.starts_with("unresolved("))
    );
}

#[test]
fn nul_and_source_text_cannot_inject_or_hide_facts() {
    let r = check_rule(
        "scope(\"r\",F) :- def(F,_,_,_). violation(\"r\",\"z.evil\",A) :- def(\"z.evil\",_,_,A), arg(_,_,str(_)).",
        &[("a.py", "f(\"\\0\")\n"), ("z.py", "def evil(): ...\n")],
    );
    assert_eq!(r.violations.len(), 1);

    let r2 = check_rule(
        "scope(\"r\",1) :- arg(_,_,str(_)). violation(\"r\",\"v\",at(\"m.py\",1,0)) :- scope(\"r\",1), not ok. ok :- arg(_,_,none).",
        &[("m.py", "f(\"\\\"). public(\\\"x\\\"). a(\\\"\")\n")],
    );
    assert_eq!(r2.violations.len(), 1);
}

#[test]
fn vacuous_rule_and_unparseable_file_fail() {
    let tmp = TmpDir::new("vac");
    tmp.write(
        "r.lp",
        &format!("{META}scope(\"r\",F) :- def(F,class,_,_)."),
    );
    tmp.write("src/m.py", "x = 1\n");
    let res = run_grasp(&[
        "check",
        "--no-server",
        "--rules",
        tmp.path().to_str().unwrap(),
        tmp.path().join("src").to_str().unwrap(),
    ]);
    assert_eq!(res.status.code(), Some(2));

    let tmp2 = TmpDir::new("bad");
    tmp2.write("r.lp", &format!("{META}scope(\"r\",M) :- module(M,_,_)."));
    tmp2.write("src/m.py", "def (:\n");
    tmp2.write("src/n.py", "");
    let res2 = run_grasp(&[
        "check",
        "--no-server",
        "--rules",
        tmp2.path().to_str().unwrap(),
        tmp2.path().join("src").to_str().unwrap(),
    ]);
    assert_eq!(res2.status.code(), Some(2));
}

#[test]
fn validator_rejects_bad_rules() {
    let cases = [
        ("{a}.", "only a single atom"),
        (":- module(_,_,_).", "only a single atom"),
        ("target(1,\"forged\").", "facts come only from source"),
        (
            "a(X) :- module(X,_,_), not b(X). b(X) :- module(X,_,_), not a(X).",
            "stratified",
        ),
        ("a(X) :- modul(X,_).", "nothing defines modul/2"),
        ("a(X) :- module(X).", "schema has module/3"),
        ("a(X,Y) :- module(X,_,_), def(Y,_,_,_).", "cross product"),
        ("#script(python) print(\"x\") #end.", "not allowed"),
        ("rule(\"q\", error).", "missing title"),
        (
            "a(N) :- N = #count{ X : modul(X,_) }.",
            "nothing defines modul/2",
        ),
        (
            "a(N) :- N = #count{ X : was(modul(X,_)) }.",
            "was.* must wrap a schema fact",
        ),
        (
            "a(F) :- def(F,_,_,_), #count{ M : module(M,_,_), def(D,_,_,_) } > 1.",
            "cross product",
        ),
        (
            "a(F,M) :- def(F,_,_,_), module(M,_,_), #count{ X : lines(X,_) } > 1.",
            "cross product",
        ),
        ("a(N) :- N = #sum+{ X : lines(X,_) }.", "not supported"),
        ("exclude(X) :- module(X,_,_).", "exclude takes"),
        ("exclude(gen).", "exclude takes"),
        ("exclude(\"a\",\"b\").", "exclude takes"),
    ];
    for (rule, needle) in cases {
        let rmap = vec![("r.lp".to_string(), format!("{META}{rule}"))];
        let err = match rules::validate(rmap) {
            Err(e) => e,
            Ok(_) => panic!("{rule}: expected validation error"),
        };
        if needle.contains(".*") {
            assert!(
                err.contains("was") && err.contains("schema fact"),
                "{rule}: {err}"
            );
        } else {
            assert!(
                err.contains(needle),
                "{rule}: expected {needle:?}, got {err}"
            );
        }
    }
}

#[test]
fn baseline_tracks_individual_violations() {
    let rule = "scope(\"r\",F) :- def(F,_,_,_). violation(\"r\",F,A) :- def(F,function,_,A).";
    let old = check_rule(rule, &[("m.py", "def a(): ...\ndef b(): ...\n")]).violations;
    let text = baseline::to_baseline(&old, &[]);
    let (base, _) = baseline::read_baseline(&text).unwrap();
    let moved = check_rule(rule, &[("m.py", "\n\n\ndef a(): ...\ndef b(): ...\n")]).violations;
    assert_eq!(baseline::ratchet(&moved, &base), (vec![], 2, 0));
    let next = check_rule(rule, &[("m.py", "def a(): ...\ndef c(): ...\n")]).violations;
    let (swapped, accepted, fixed) = baseline::ratchet(&next, &base);
    assert_eq!(
        swapped
            .iter()
            .map(|f| f.subject.as_str())
            .collect::<Vec<_>>(),
        vec!["m.c"]
    );
    assert_eq!((accepted, fixed), (1, 1));
}

#[test]
fn from_git_matches_working_tree_and_excludes() {
    let tmp = TmpDir::new("git");
    tmp.write("pkg/m.py", "x = 'é'\n");
    tmp.write("pkg/empty.py", "");
    tmp.write("pkg/.hidden/test_x.py", "def test_x(): ...\n");
    run_git(tmp.path(), &["init", "-q"]);
    run_git(tmp.path(), &["add", "."]);
    run_git(tmp.path(), &["commit", "-qm", "x"]);
    let pkg = tmp.path().join("pkg");
    assert_eq!(
        source::from_git(&pkg, "HEAD", &[]).unwrap(),
        source::from_dir(&pkg, &[])
    );

    let ex = TmpDir::new("ex");
    for p in ["app/m.py", "gen/out.py", "app/gen/kept.py"] {
        ex.write(p, "x = 1\n");
    }
    run_git(ex.path(), &["init", "-q"]);
    run_git(ex.path(), &["add", "."]);
    run_git(ex.path(), &["commit", "-qm", "x"]);
    let rmap = vec![(
        "r.lp".to_string(),
        format!("{META}scope(\"r\",M) :- module(M,_,_). exclude(\"gen/*\")."),
    )];
    let exclude = rules::validate(rmap).unwrap().exclude;
    assert_eq!(exclude, vec!["gen/*".to_string()]);
    let want: BTreeSet<String> = ["app/m.py", "app/gen/kept.py"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(
        source::from_dir(ex.path(), &exclude)
            .into_keys()
            .collect::<BTreeSet<_>>(),
        want
    );
    assert_eq!(
        source::stamps(ex.path(), &exclude)
            .into_keys()
            .collect::<BTreeSet<_>>(),
        want
    );
    assert_eq!(
        source::from_git(ex.path(), "HEAD", &exclude)
            .unwrap()
            .into_keys()
            .collect::<BTreeSet<_>>(),
        want
    );
}

#[test]
fn cli_discovery_explain_errors_only_and_missing_rules() {
    let tmp = TmpDir::new("cli");
    tmp.write(
        ".grasp/r.lp",
        &format!(
            "{META}scope(\"r\",M) :- module(M,_,_). violation(\"r\",M,at(P,1,0)) :- module(M,P,_)."
        ),
    );
    tmp.write("src/deep/m.py", "x = 1\n");
    let deep = tmp.path().join("src/deep");
    let out = run_grasp(&["check", "--no-server", deep.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("[r]"));

    let explain = TmpDir::new("exp");
    explain.write(
        "r.lp",
        &format!("{META}scope(\"r\",M) :- module(M,_,_).\nviolation(\"r\",M,at(P,1,0)) :- module(M,P,_), lines(M,N), N > 2.\n"),
    );
    explain.write("m.py", "x = 1\n");
    let eo = run_grasp(&[
        "explain",
        "--no-server",
        "--rules",
        explain.path().to_str().unwrap(),
        explain.path().to_str().unwrap(),
    ]);
    assert_eq!(eo.status.code(), Some(0));
    let es = String::from_utf8_lossy(&eo.stdout);
    assert!(
        es.contains("r.lp:3: violation(")
            && es.contains("filter N > 2")
            && es.contains("join   lines(M, N)")
    );

    let empty = TmpDir::new("empty");
    let miss = run_grasp(&["check", "--no-server", empty.path().to_str().unwrap()]);
    assert_eq!(miss.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&miss.stderr).contains(".grasp/"));

    let eo2 = TmpDir::new("erronly");
    let w_rule = format!(
        "{}scope(\"w\",M) :- module(M,_,_). violation(\"w\",M,at(P,1,0)) :- module(M,P,_).\n",
        META.replace("\"r\", error", "\"w\", warn")
            .replace("\"r\"", "\"w\"")
    );
    let e_rule = format!(
        "{}scope(\"e\",M) :- module(M,_,_). violation(\"e\",M,at(P,1,0)) :- module(M,P,_).\n",
        META.replace("\"r\"", "\"e\"")
    );
    eo2.write("r.lp", &format!("{w_rule}{e_rule}"));
    eo2.write("src/m.py", "x = 1\n");
    let a = eo2.path().to_str().unwrap();
    let s = eo2.path().join("src");
    let full = run_grasp(&["check", "--no-server", "--rules", a, s.to_str().unwrap()]);
    assert_eq!(full.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&full.stdout).contains("[w]"));
    let only = run_grasp(&[
        "check",
        "--no-server",
        "--errors-only",
        "--rules",
        a,
        s.to_str().unwrap(),
    ]);
    assert_eq!(only.status.code(), Some(1));
    let os = String::from_utf8_lossy(&only.stdout);
    assert!(os.contains("[e]") && !os.contains("[w]") && os.contains("2 new"));
}

#[test]
fn schema_arity_import_source_lines_and_aggregates() {
    let facts = link_all(&[
        ("pkg/__init__.py", ""),
        (
            "pkg/m.py",
            "import os.path\nfrom a.b import c\nfrom . import d\n",
        ),
        (
            "tests/test_m.py",
            "import a\nclass C(a.B):\n  x: int = 1\n  def f(self, p=None):\n    assert p.q.r == a.b\n    raise E({'k': 1})\n",
        ),
        ("l1.py", "a = 1\nb = 2\n\n"),
        ("l2.py", "a = 1"),
    ]);
    for f in &facts {
        let (pred, rest) = f.split_once('(').unwrap();
        let &arity = SCHEMA
            .iter()
            .find(|(p, _)| *p == pred)
            .map(|(_, a)| a)
            .unwrap();
        assert!(arity >= 1 && rest.ends_with(')'), "{f}");
    }
    let srcs: BTreeSet<&str> = facts
        .iter()
        .filter_map(|f| f.strip_prefix("import_source("))
        .filter_map(|r| r.split(',').nth(1))
        .collect();
    assert_eq!(
        srcs,
        ["\"a\"", "\"a.b\"", "\"os.path\"", "\"pkg\""]
            .into_iter()
            .collect()
    );
    assert!(facts.contains("lines(\"l1\",3)"));
    assert!(facts.contains("lines(\"l2\",1)"));

    let found = check_rule(
        "scope(\"r\",M) :- module(M,_,_). violation(\"r\",M,at(P,1,0)) :- module(M,P,_), #count{ F : def(F,function,M,_) } > 1, lines(M,N), N*2 > 5.",
        &[
            ("a.py", "def f(): ...\ndef g(): ...\n\n"),
            ("b.py", "def f(): ...\n"),
            ("c.py", "def f(): ...\ndef g(): ...\n"),
        ],
    );
    assert_eq!(
        found
            .violations
            .iter()
            .map(|f| f.subject.as_str())
            .collect::<Vec<_>>(),
        vec!["a"]
    );
    let loaded = rules::load(&repo_root().join(".grasp")).unwrap();
    assert!(!loaded.used.is_empty());
}

#[test]
fn a_report_is_short_and_plain_unless_asked() {
    let t = TmpDir::new("text");
    let rule = |id: &str, severity: &str, kind: &str| {
        format!(
            "rule(\"{id}\",{severity}). title(\"{id}\",\"about {id}\"). why(\"{id}\",\"reason\"). \
             fix(\"{id}\",\"do it\"). applies(\"{id}\",\"x\"). scope(\"{id}\",M) :- module(M,_,_). \
             violation(\"{id}\",F,A) :- def(F,{kind},_,A).\n"
        )
    };
    t.write(
        "rules/r.lp",
        &(rule("e", "error", "class") + &rule("w", "warn", "function")),
    );
    let functions: String = (0..12).map(|i| format!("def f{i}(): pass\n")).collect();
    t.write("src/m.py", &format!("{functions}class C: pass\n"));
    let (rules, src) = (t.path().join("rules"), t.path().join("src"));
    let run = |extra: &[&str]| {
        let mut args = vec!["check", "--no-server", "--no-cache", "--rules"];
        args.push(rules.to_str().unwrap());
        args.extend(extra);
        args.push(src.to_str().unwrap());
        let out = run_grasp(&args);
        assert_eq!(out.status.code(), Some(1));
        String::from_utf8(out.stdout).unwrap()
    };
    let text = run(&[]);
    assert!(text.is_ascii() && !text.contains('\x1b'), "{text}");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "warning[w]: about w");
    assert_eq!(lines[1], "  m.py:1   def f0(): pass");
    assert_eq!(lines[10], "  m.py:10  def f9(): pass");
    assert_eq!(
        lines[11..15],
        ["  and 2 more", "  fix: do it", "", "error[e]: about e"]
    );
    assert_eq!(
        lines[15..18],
        ["  m.py:13  class C: pass", "  fix: do it", ""]
    );
    assert_eq!(lines[18], "Failed: 13 new findings (1 error, 12 warnings)");
    assert!(lines[19].starts_with("2 rules in ") && lines[19].ends_with("-v shows the rest"));
    assert_eq!(lines.len(), 20);

    let all = run(&["-v"]);
    assert!(all.contains("m.py:12") && all.contains("why: reason") && !all.contains("more"));
    let colours = run(&["--color", "always"]);
    assert!(colours.contains("\x1b[1;31merror\x1b[0m") && colours.contains("\x1b[1;33mwarning"));
    assert_eq!(run(&["--color", "never"]).lines().count(), 20);
}

#[test]
fn a_reader_that_stops_is_not_an_error() {
    let mut run = std::process::Command::new(common::grasp_bin())
        .args(["spec", "--no-server", "--no-cache", "--no-examples"])
        .arg(repo_root())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(run.stdout.take());
    let out = run.wait_with_output().unwrap();
    assert!(!out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn help_and_mistakes() {
    for args in [&["--help"][..], &["help"], &["check", "-h"]] {
        let out = run_grasp(args);
        assert_eq!(out.status.code(), Some(0));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains("Usage: grasp") && text.is_ascii());
        assert!(text.lines().all(|l| l.len() <= 95));
    }
    for (args, said) in [
        (&["chek"][..], "no command `chek`. Did you mean check?"),
        (&["check", "--frob"], "no option `--frob`"),
        (&["check", "--color", "red"], "always or never, not `red`"),
        (&["check", "--base"], "--base needs a value"),
        (&["check", "a", "b"], "what is `b`?"),
    ] {
        let out = run_grasp(args);
        assert_eq!(out.status.code(), Some(2));
        let text = String::from_utf8(out.stderr).unwrap();
        assert!(text.contains(said) && text.lines().count() == 2, "{text}");
    }
}
