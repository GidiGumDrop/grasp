//! grasp checks grasp: every rule in `.grasp/` must catch a planted violation in grasp's own
//! Rust codebase.

mod common;

use common::{TmpDir, repo_root, run_git, run_grasp};
use std::collections::BTreeSet;
use std::path::Path;

fn copy_tree(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if matches!(
            name.as_ref(),
            "target" | "tree-sitter-python" | "__pycache__"
        ) || name.ends_with(".so")
        {
            continue;
        }
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            std::fs::copy(from, to).unwrap();
        }
    }
}

fn planted() -> Vec<(&'static str, &'static str, Option<&'static str>, String)> {
    let mut big = String::from("fn _big(x: i32) -> i32 {\n");
    for i in 0..101 {
        big.push_str(&format!("    let x{i} = x + {i};\n"));
    }
    big.push_str("    x0\n}\n");
    vec![
        (
            "ir-is-pure",
            "crates/rust/src/lib.rs",
            None,
            "\nuse std::fs;\nfn _peek() { let _ = fs::read_to_string(\"x\"); }\n".to_string(),
        ),
        (
            "library-is-quiet",
            "crates/link/src/lib.rs",
            None,
            "\nfn _say() { println!(\"loading\"); }\n".to_string(),
        ),
        (
            "no-hash-order",
            "crates/link/src/lib.rs",
            None,
            "\nfn _order(m: &std::collections::HashMap<String, i32>) -> usize { m.keys().count() }\n"
                .to_string(),
        ),
        (
            "no-dead-code",
            "crates/link/src/lib.rs",
            None,
            "\nfn forgotten_rust_helper() -> i32 { 1 }\n".to_string(),
        ),
        ("function-size", "crates/engine/src/lib.rs", None, format!("\n{big}")),
        ("file-size", "crates/ir/src/lib.rs", None, "\n// padding\n".repeat(300)),
        (
            "tests-assert",
            "crates/syntax/src/lib.rs",
            Some("    #[test]\n    fn par_map_keeps_the_order() {"),
            "    #[test]\n    fn checks_nothing() { let _ = 1 + 1; }\n    #[test]\n    fn par_map_keeps_the_order() {".to_string(),
        ),
        (
            "no-deleted-tests",
            "crates/syntax/src/lib.rs",
            Some("    #[test]\n    fn par_map_keeps_the_order() {"),
            "    fn _par_map_keeps_the_order() {".to_string(),
        ),
        (
            "no-weakened-tests",
            "crates/syntax/src/lib.rs",
            Some("    #[test]\n    fn par_map_keeps_the_order() {"),
            "    #[test]\n    #[ignore]\n    fn par_map_keeps_the_order() {".to_string(),
        ),
        (
            "regression-test",
            "crates/syntax/src/lib.rs",
            Some("128 * 1024"),
            "256 * 1024".to_string(),
        ),
    ]
}

fn check_rules(root: &Path) -> (BTreeSet<String>, i32, bool) {
    let out = run_grasp(&[
        "check",
        "--no-server",
        "--json",
        "--base",
        "HEAD",
        root.to_str().unwrap(),
    ]);
    let text = String::from_utf8_lossy(&out.stdout);
    let mut rules = BTreeSet::new();
    for line in text.split("\"rule\": \"").skip(1) {
        if let Some(name) = line.split('"').next() {
            rules.insert(name.to_string());
        }
    }
    let vacuous = !text.contains("\"vacuous\": []");
    (rules, out.status.code().unwrap_or(-1), vacuous)
}

fn make_repo() -> TmpDir {
    let root = repo_root();
    let tmp = TmpDir::new("self");
    for part in [".grasp", "crates"] {
        copy_tree(&root.join(part), &tmp.path().join(part));
    }
    std::fs::copy(root.join("Cargo.toml"), tmp.path().join("Cargo.toml")).unwrap();
    run_git(tmp.path(), &["init", "-q"]);
    run_git(tmp.path(), &["add", "."]);
    run_git(tmp.path(), &["commit", "-qm", "start"]);
    tmp
}

#[test]
fn every_rule_has_a_planted_violation() {
    let mut rules = BTreeSet::new();
    for entry in std::fs::read_dir(repo_root().join(".grasp")).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_some_and(|e| e == "lp") {
            for line in std::fs::read_to_string(p).unwrap().lines() {
                if let Some(rest) = line.strip_prefix("rule(\"")
                    && let Some(id) = rest.split('"').next()
                {
                    rules.insert(id.to_string());
                }
            }
        }
    }
    let mut covered: BTreeSet<String> =
        planted().into_iter().map(|(r, ..)| r.to_string()).collect();
    covered.insert("no-duplicate-functions".to_string());
    assert_eq!(rules, covered);
}

#[test]
fn codebase_passes_and_catches_every_planted_violation() {
    let repo = make_repo();
    let (clean, code, vacuous) = check_rules(repo.path());
    assert!(
        clean.is_empty() && code == 0 && !vacuous,
        "clean={clean:?} code={code} vacuous={vacuous}"
    );

    for (rule, rel, old, new_text) in planted() {
        let file = repo.path().join(rel);
        let original = std::fs::read_to_string(&file).unwrap();
        let edited = match old {
            None => format!("{original}{new_text}"),
            Some(pat) => {
                assert_eq!(original.matches(pat).count(), 1, "{rel} missing {pat:?}");
                original.replace(pat, &new_text)
            }
        };
        std::fs::write(&file, edited).unwrap();
        let (found, _, _) = check_rules(repo.path());
        std::fs::write(&file, original).unwrap();
        assert!(found.contains(rule), "expected {rule} in {found:?}");
    }

    let syntax = std::fs::read_to_string(repo.path().join("crates/syntax/src/lib.rs")).unwrap();
    let start = syntax.find("pub fn par_map<").unwrap();
    let end = syntax.find("#[cfg(test)]").unwrap();
    let dup = syntax[start..end].replacen("pub fn par_map<", "pub fn dup_par_map<", 1);
    let link_path = repo.path().join("crates/link/src/lib.rs");
    let link_orig = std::fs::read_to_string(&link_path).unwrap();
    std::fs::write(&link_path, format!("{link_orig}\n\n{dup}")).unwrap();
    let (found, _, _) = check_rules(repo.path());
    std::fs::write(&link_path, link_orig).unwrap();
    assert!(found.contains("no-duplicate-functions"), "got {found:?}");
}
