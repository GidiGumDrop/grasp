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
        if matches!(name.as_ref(), "target" | "__pycache__") || name.ends_with(".so") {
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
            // Put together, as this file is checked too: a name in a string counts as used.
            format!("\nfn forgotten_{}() -> i32 {{ 1 }}\n", "rust_helper"),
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
        (
            "no-layer-inversion-engine",
            "crates/engine/src/lib.rs",
            None,
            "\nuse grasp_core::cli;\nfn _inv() { let _ = cli::main; }\n".to_string(),
        ),
        (
            "no-cross-extractor-imports",
            "crates/rust/src/lib.rs",
            None,
            "\nuse grasp_python::parse;\nfn _cross() { let _ = parse; }\n".to_string(),
        ),
        (
            "no-io-in-engine",
            "crates/engine/src/lib.rs",
            None,
            "\nuse std::fs;\nfn _io() { let _ = fs::read_to_string(\"x\"); }\n".to_string(),
        ),
        (
            "no-shell-in-lib",
            "crates/link/src/lib.rs",
            None,
            "\nuse std::process::Command;\nfn _sh() { let _ = Command::new(\"sh\"); }\n".to_string(),
        ),
        (
            "no-unsafe",
            "crates/link/src/lib.rs",
            None,
            "\nfn _u(p: *const i32) -> i32 { unsafe { *p } }\n".to_string(),
        ),
        (
            "no-unwrap-in-lib",
            "crates/link/src/lib.rs",
            None,
            "\nfn _unw(x: Option<i32>) -> i32 { x.unwrap() }\n".to_string(),
        ),
        (
            "no-panic-in-lib",
            "crates/link/src/lib.rs",
            None,
            "\nfn _pan() { panic!(\"boom\"); }\n".to_string(),
        ),
        (
            "no-swallowed-err-arm",
            "crates/link/src/lib.rs",
            None,
            "\nfn _sw(r: Result<i32, &str>) { match r { Ok(_) => {}, Err(_) => {} } }\n".to_string(),
        ),
        (
            "no-blocking-sleep-in-lib",
            "crates/link/src/lib.rs",
            None,
            "\nfn _sl() { std::thread::sleep(std::time::Duration::from_millis(1)); }\n".to_string(),
        ),
        (
            "no-system-clock-in-logic",
            "crates/link/src/lib.rs",
            None,
            "\nfn _clk() { let _ = std::time::SystemTime::now(); }\n".to_string(),
        ),
        (
            "no-temp-dir-in-lib",
            "crates/link/src/lib.rs",
            None,
            "\nfn _td() { let _ = std::env::temp_dir(); }\n".to_string(),
        ),
        (
            "no-weak-hash",
            "crates/link/src/lib.rs",
            None,
            "\nuse md5::compute;\nfn _wh() { let _ = compute(b\"x\"); }\n".to_string(),
        ),
        (
            "no-ignored-tests",
            "crates/syntax/src/lib.rs",
            Some("    #[test]\n    fn par_map_keeps_the_order() {"),
            "    #[test]\n    #[ignore]\n    fn par_map_keeps_the_order() {".to_string(),
        ),
        (
            "no-too-many-params",
            "crates/link/src/lib.rs",
            None,
            "\nfn _many(a: i32, b: i32, c: i32, d: i32, e: i32, f: i32, g: i32, h: i32) -> i32 { a + b + c + d + e + f + g + h }\n".to_string(),
        ),
    ]
}

fn check_rules(root: &Path, facts: &Path) -> (BTreeSet<String>, i32, bool) {
    let out = run_grasp(&[
        "check",
        "--no-server",
        "--json",
        "--base",
        "HEAD",
        "--facts",
        facts.to_str().unwrap(),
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
    covered.insert("no-reachable-vuln".to_string());
    assert_eq!(rules, covered);
}

#[test]
fn codebase_passes_and_catches_every_planted_violation() {
    let repo = make_repo();
    let clean_facts = repo.path().join(".grasp/vulns.jsonl");
    let (clean, code, vacuous) = check_rules(repo.path(), &clean_facts);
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
        let (found, _, _) = check_rules(repo.path(), &clean_facts);
        std::fs::write(&file, original).unwrap();
        assert!(found.contains(rule), "expected {rule} in {found:?}");
    }

    let vuln_facts = repo.path().join("vuln-test.jsonl");
    std::fs::write(
        &vuln_facts,
        "{\"provides\": \"vuln\"}\n{\"fact\": \"vuln\", \"args\": [\"sha2\", \"RUSTSEC-TEST-0001\", \"high\"]}\n",
    )
    .unwrap();
    let (found, _, _) = check_rules(repo.path(), &vuln_facts);
    let _ = std::fs::remove_file(&vuln_facts);
    assert!(found.contains("no-reachable-vuln"), "got {found:?}");

    let syntax = std::fs::read_to_string(repo.path().join("crates/syntax/src/lib.rs")).unwrap();
    let start = syntax.find("pub fn par_map<").unwrap();
    let end = syntax.find("#[cfg(test)]").unwrap();
    let dup = syntax[start..end].replacen("pub fn par_map<", "pub fn dup_par_map<", 1);
    let link_path = repo.path().join("crates/link/src/lib.rs");
    let link_orig = std::fs::read_to_string(&link_path).unwrap();
    std::fs::write(&link_path, format!("{link_orig}\n\n{dup}")).unwrap();
    let (found, _, _) = check_rules(repo.path(), &clean_facts);
    std::fs::write(&link_path, link_orig).unwrap();
    assert!(found.contains("no-duplicate-functions"), "got {found:?}");
}
