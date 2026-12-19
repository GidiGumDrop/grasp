//! The Python linker: incremental agreement with fresh linking, unprintable quoting,
//! file-order independence, minimal relinking, base facts, and Session working-tree tracking.

mod common;

use common::{Rng, TmpDir, check_incremental, everything, fresh_map, link_all};
use grasp_core::check::Session;
use grasp_core::facts::{Facts, Patterns};
use grasp_core::program::Program;
use grasp_core::rules;
use std::collections::{BTreeMap, BTreeSet};

fn rand_module(rng: &mut Rng, names: &[&str]) -> String {
    let things = ["A", "B", "C", "f", "g", "x", "y"];
    let mut out = vec![];
    for _ in 0..rng.range(1, 4) {
        let p = *rng.pick(names);
        let t = *rng.pick(&things);
        let t2 = *rng.pick(&things);
        out.push(match rng.below(5) {
            0 => format!("from {p} import {t}"),
            1 => format!("from {p} import {t} as {t2}"),
            2 => format!("import {p}"),
            3 => format!("from {p} import *"),
            _ => format!("import {p} as {t}"),
        });
    }
    for _ in 0..rng.range(1, 6) {
        let (c, d, e) = (*rng.pick(&things), *rng.pick(&things), *rng.pick(&things));
        let t1 = *rng.pick(&things);
        let t2 = *rng.pick(&things);
        out.push(match rng.below(8) {
            0 => format!(
                "class {c}({d}):\n  {e}: '{t1}' = {t2}()\n  def g(self, p: {d} = None) -> '{e}':\n    return self.{e}.g({c})"
            ),
            1 => format!(
                "class {c}:\n  @property\n  def x(self) -> {d}: ...\n  def f(self) -> 'Self':\n    self.x.f().g()\n    return self"
            ),
            2 => format!(
                "def {c}(p: {d}) -> {e}:\n  v = {d}()\n  with {e}() as w:\n    w.g(v)\n  return v.f().x"
            ),
            3 => format!("{c} = {d}"),
            4 => format!("{c} = {d}()"),
            5 => format!("{c}: {d} | None = {e}.x"),
            6 => format!("{c}.{d}.{e}(x={t1}.f)"),
            _ => format!("{c} = {c}.{d}({c})"),
        });
    }
    if rng.chance(0.5) {
        rng.shuffle(&mut out);
    }
    format!("{}{}\n", "# pad\n".repeat(rng.below(3)), out.join("\n"))
}

fn rand_source(rng: &mut Rng, names: &[&str]) -> Vec<u8> {
    if rng.chance(0.95) {
        rand_module(rng, names).into_bytes()
    } else {
        b"def (".to_vec()
    }
}

#[test]
fn random_edits() {
    let paths = [
        "m.py",
        "n.py",
        "src/o.py",
        "pkg/__init__.py",
        "pkg/a.py",
        "pkg/b.py",
        "ns/c.py",
        "o.py",
    ];
    let names = [
        "m", "n", "o", "pkg", "pkg.a", "pkg.b", "ns.c", "ns", "ext.lib",
    ];
    for seed in 0..250u64 {
        let mut rng = Rng::new(seed);
        let mut files = BTreeMap::new();
        for &p in &paths {
            if rng.chance(0.8) {
                files.insert(p.to_string(), rand_source(&mut rng, &names));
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
        for _ in 0..12 {
            let k = *rng.pick(&[1, 1, 1, 2, 4]);
            for p in rng.sample(&paths, k) {
                if files.contains_key(p) && rng.chance(0.25) {
                    files.remove(p);
                } else {
                    files.insert(p.to_string(), rand_source(&mut rng, &names));
                }
            }
            check_incremental(&mut files, &mut prog, &mut live, &mut have);
        }
    }
}

#[test]
fn unprintable_text_is_quoted_safely() {
    let mut files = BTreeMap::new();
    files.insert(
        "m.py".to_string(),
        b"# coding: latin-1\nx = ['\\ud800\\x00\\n', 'caf\xe9', '\\u2028']\n".to_vec(),
    );
    let facts = fresh_map(&files);
    assert!(facts.contains(r#"value("m.x",str("<U+D800><U+0000>\n"))"#));
    assert!(facts.contains(r#"value("m.x",str("café"))"#));
}

#[test]
fn file_order_does_not_matter() {
    let names = ["a", "b", "c", "d"];
    for seed in 0..60u64 {
        let mut rng = Rng::new(seed);
        let mut fwd = BTreeMap::new();
        for n in names {
            fwd.insert(
                format!("{n}.py"),
                rand_module(&mut rng, &names).into_bytes(),
            );
        }
        let rev: Vec<(&str, &str)> = fwd
            .iter()
            .rev()
            .map(|(p, b)| (p.as_str(), std::str::from_utf8(b).unwrap()))
            .collect();
        assert_eq!(fresh_map(&fwd), link_all(&rev));
    }
}

#[test]
fn moving_lines_does_not_relink_importers() {
    let a = "class S:\n  def f(self): ...\ns = S()\n";
    let b = ("b.py".to_string(), b"from a import s\ns.f()\n".to_vec());
    let mut prog = Program::default();
    let mut f = Facts::new(everything(), Patterns::default());
    let irs = prog.irs(vec![("a.py".to_string(), a.as_bytes().to_vec()), b.clone()]);
    f.update(irs);

    let irs_moved = prog.irs(vec![
        ("a.py".to_string(), format!("\n\n{a}").into_bytes()),
        b.clone(),
    ]);
    let mut redo: Vec<String> = f
        .relink(irs_moved)
        .into_iter()
        .map(|p| p.to_string())
        .collect();
    redo.sort();
    assert_eq!(redo, vec!["a.py"]);

    let irs_sig = prog.irs(vec![
        ("a.py".to_string(), a.replace("f(", "g(").into_bytes()),
        b,
    ]);
    let mut redo: Vec<String> = f
        .relink(irs_sig)
        .into_iter()
        .map(|p| p.to_string())
        .collect();
    redo.sort();
    assert_eq!(redo, vec!["a.py", "b.py"]);
}

#[test]
fn base_facts_do_not_depend_on_the_current_program() {
    let names = ["a", "b", "c", "ext"];
    for seed in 0..40u64 {
        let mut rng = Rng::new(seed);
        let mut old = BTreeMap::new();
        let mut new = BTreeMap::new();
        for n in ["a", "b", "c"] {
            old.insert(
                format!("{n}.py"),
                rand_module(&mut rng, &names).into_bytes(),
            );
        }
        for n in ["a", "b", "c"] {
            new.insert(
                format!("{n}.py"),
                rand_module(&mut rng, &names).into_bytes(),
            );
        }
        new.insert("a.py".to_string(), old["a.py"].clone());
        let mut prog = Program::default();
        let mut f = Facts::new(everything(), everything());
        let old_irs = prog.irs(old.iter().map(|(p, b)| (p.clone(), b.clone())).collect());
        let (now, was) = f.start(old_irs);
        let was_set: BTreeSet<String> = was.into_iter().collect();
        let from_now: BTreeSet<String> = now.into_iter().map(|x| format!("was({x})")).collect();
        let from_fresh: BTreeSet<String> = fresh_map(&old)
            .into_iter()
            .map(|x| format!("was({x})"))
            .collect();
        assert_eq!(from_now, was_set);
        assert_eq!(was_set, from_fresh);

        let new_irs = prog.irs(new.iter().map(|(p, b)| (p.clone(), b.clone())).collect());
        f.update(new_irs);
        let count_keys: BTreeSet<String> = f.count.keys().map(|s| s.to_string()).collect();
        assert_eq!(count_keys, fresh_map(&new));
    }
}

#[test]
fn session_follows_the_working_tree() {
    let tmp = TmpDir::new("session");
    let rmap = vec![(
        "r.lp".to_string(),
        "rule(\"r\", error). title(\"r\",\"t\"). why(\"r\",\"w\"). fix(\"r\",\"f\"). applies(\"r\",\"*\").\n\
         scope(\"r\",S) :- call(S,_,_,_). violation(\"r\",F,S) :- call(S,F,_,_), target(S,\"lib.bad\")."
            .to_string(),
    )];
    let rs = rules::validate(rmap).unwrap();
    tmp.write("a.py", "from lib import ok as f\n");
    tmp.write("b.py", "from a import f\ndef go():\n  f()\n");
    let mut s = Session::new(rs, tmp.path(), None).unwrap();
    let locs = |s: &mut Session| -> Vec<(String, i64)> {
        s.check(false)
            .unwrap()
            .violations
            .into_iter()
            .map(|f| (f.path, f.line))
            .collect()
    };
    assert_eq!(locs(&mut s), vec![]);
    tmp.write("a.py", "from lib import bad as f\n");
    assert_eq!(locs(&mut s), vec![("b.py".to_string(), 3)]);
    tmp.write("b.py", "from a import f\n\ndef go():\n  f()\n");
    assert_eq!(locs(&mut s), vec![("b.py".to_string(), 4)]);
    tmp.write("a.py", "def (");
    let broken = s.check(false).unwrap();
    assert!(!broken.parse_errors.is_empty() && broken.violations.is_empty());
    tmp.write("a.py", "from lib import ok as f\n");
    let clean = s.check(false).unwrap();
    assert!(clean.violations.is_empty() && clean.parse_errors.is_empty());
    tmp.write("a.py", "");
    assert_eq!(locs(&mut s), vec![]);
    std::fs::remove_file(tmp.path().join("a.py")).unwrap();
    tmp.write("b.py", "from lib import bad\nbad()\n");
    assert_eq!(locs(&mut s), vec![("b.py".to_string(), 2)]);
    tmp.write("lib.py", "from a import other as bad\n");
    assert_eq!(locs(&mut s), vec![]);
}

#[test]
fn session_leaves_excluded_files_out() {
    let tmp = TmpDir::new("exclude");
    let rmap = vec![(
        "r.lp".to_string(),
        "rule(\"r\", error). title(\"r\",\"t\"). why(\"r\",\"w\"). fix(\"r\",\"f\"). applies(\"r\",\"*\").\n\
         exclude(\"gen/*\"). scope(\"r\",M) :- module(M,_,_). violation(\"r\",M,at(P,1,0)) :- module(M,P,_)."
            .to_string(),
    )];
    let rs = rules::validate(rmap).unwrap();
    tmp.write("a.py", "x = 1\n");
    tmp.write("gen/b.py", "x = 1\n");
    let mut s = Session::new(rs, tmp.path(), None).unwrap();
    let got: Vec<String> = s
        .check(false)
        .unwrap()
        .violations
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(got, vec!["a.py"]);
    tmp.write("gen/c.py", "x = 1\n");
    let got: Vec<String> = s
        .check(false)
        .unwrap()
        .violations
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(got, vec!["a.py"]);
}
