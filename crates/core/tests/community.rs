//! The packs in `community/`: each holds what a pack has to, and the catalog says what is there.

mod common;

use common::{TmpDir, repo_root, run_grasp};
use grasp_core::external_packs::catalog::{self, Entry};
use grasp_core::external_packs::fetch::Source;
use grasp_core::external_packs::manifest::Version;
use grasp_core::external_packs::pack::Pack;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The packs that are next to the catalog.
fn directories() -> Vec<PathBuf> {
    let all = std::fs::read_dir(repo_root().join("community/packs")).unwrap();
    let mut all: Vec<PathBuf> = all.flatten().map(|e| e.path()).collect();
    all.sort();
    all
}

fn is_here(e: &Entry) -> bool {
    matches!(&e.source, Source::Git { url, .. } if url == "https://github.com/GidiGumDrop/grasp")
}

#[test]
fn the_catalog_lists_the_packs_that_are_here() {
    let all = catalog::load(None).unwrap();
    let names: Vec<&str> = all.iter().map(|e| e.name.as_str()).collect();
    assert!(names.is_sorted(), "sort them by name: {names:?}");
    let mut listed: BTreeSet<PathBuf> = BTreeSet::new();
    for e in all.iter().filter(|e| is_here(e)) {
        let dir = repo_root().join("community/packs").join(&e.name);
        let source = Source::Local(dir.display().to_string());
        let files = source.fetch(&dir, &dir).unwrap().files;
        let pack = Pack::read(files, Version::of_grasp().unwrap()).unwrap();
        assert_eq!(pack.sha256(), e.sha256, "the checksum of {}", e.name);
        let m = &pack.manifest;
        assert_eq!(m.name, e.name);
        assert_eq!(m.version, e.version, "{}", e.name);
        assert_eq!(m.summary, e.summary, "{}", e.name);
        assert_eq!(m.languages, e.languages, "{}", e.name);
        let Source::Git { dir: at, .. } = &e.source else {
            continue;
        };
        assert_eq!(at, &format!("community/packs/{}", e.name));
        assert!(dir.join("README.md").is_file(), "{} has no README", e.name);
        listed.insert(dir);
    }
    assert_eq!(listed.into_iter().collect::<Vec<_>>(), directories());
}

#[test]
fn the_packs_go_together_and_find_nothing_in_plain_code() {
    let t = TmpDir::new("community");
    std::fs::create_dir(t.path().join(".grasp")).unwrap();
    t.write("app.py", "def f(x):\n    return x\n");
    t.write("main.go", "package main\n\nfunc main() {}\n");
    t.write("src/a.ts", "export const f = (x: number) => x;\n");
    let rules = t.path().join(".grasp");
    let rules = rules.to_str().unwrap();
    let run = |args: &[&str]| {
        let out = run_grasp(&[args, &["--rules", rules]].concat());
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(out.status.code(), Some(0), "{args:?}: {said}");
    };
    for dir in directories() {
        run(&["pack", "add", dir.to_str().unwrap()]);
    }
    run(&["test"]);
    // Also: a rule that has nothing to look at here does not count as broken.
    run(&["check", t.path().to_str().unwrap(), "--no-server"]);
}
