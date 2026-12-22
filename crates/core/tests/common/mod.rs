//! Shared helpers for grasp-core integration tests.
#![allow(dead_code)]

use grasp_core::facts::{self, Facts, LANGUAGES, Patterns};
use grasp_core::program::Program;
use grasp_link::{Linker, SCHEMA};
use rustc_hash::FxHashSet;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Deterministic PRNG (xorshift64*) so randomized tests need no extra crate.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }

    pub fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.below(hi - lo + 1)
    }

    pub fn chance(&mut self, p: f64) -> bool {
        (self.next() as f64 / u64::MAX as f64) < p
    }

    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            let j = self.below(i + 1);
            items.swap(i, j);
        }
    }

    pub fn sample<T: Clone>(&mut self, items: &[T], k: usize) -> Vec<T> {
        let mut copy = items.to_vec();
        self.shuffle(&mut copy);
        copy.truncate(k.min(copy.len()));
        copy
    }
}

/// Unique temporary directory deleted on drop.
pub struct TmpDir(pub PathBuf);

impl TmpDir {
    pub fn new(prefix: &str) -> Self {
        let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("grasp-test-{prefix}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TmpDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn write(&self, rel: &str, text: &str) {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(p, text).expect("write file");
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

pub fn grasp_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_grasp"))
}

pub fn run_git(dir: &Path, args: &[&str]) -> Output {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

pub fn everything() -> Patterns {
    facts::patterns(SCHEMA.iter().map(|&(p, n)| (p, vec![None; n])))
}

pub fn link_all(files: &[(&str, &str)]) -> BTreeSet<String> {
    let owned: Vec<(String, Vec<u8>)> = files
        .iter()
        .map(|(p, s)| (p.to_string(), s.as_bytes().to_vec()))
        .collect();
    let irs = Program::default().irs(owned);
    let wanted: FxHashSet<&str> = SCHEMA.iter().map(|(p, _)| *p).collect();
    let mut out = BTreeSet::new();
    for lang in LANGUAGES {
        let mut lk = Linker::for_lang(lang);
        lk.update(irs.iter().filter(|ir| ir.lang == lang).cloned());
        out.extend(lk.facts(&wanted).into_iter().map(|f| f.text().to_string()));
    }
    out
}

pub fn fresh_map(files: &BTreeMap<String, Vec<u8>>) -> BTreeSet<String> {
    let mut prog = Program::default();
    let mut f = Facts::new(everything(), Patterns::default());
    let irs = prog.irs(files.iter().map(|(p, b)| (p.clone(), b.clone())).collect());
    f.update(irs).0.into_iter().map(|s| s.to_string()).collect()
}

pub fn check_incremental(
    files: &mut BTreeMap<String, Vec<u8>>,
    prog: &mut Program,
    live: &mut Facts,
    have: &mut BTreeSet<String>,
) {
    let irs = prog.irs(files.iter().map(|(p, b)| (p.clone(), b.clone())).collect());
    let (add, remove) = live.update(irs);
    let add: BTreeSet<String> = add.into_iter().map(|s| s.to_string()).collect();
    let remove: BTreeSet<String> = remove.into_iter().map(|s| s.to_string()).collect();
    assert!(have.is_disjoint(&add), "re-added existing facts: {add:?}");
    assert!(
        have.is_superset(&remove),
        "removed absent facts: {remove:?}"
    );
    for r in &remove {
        have.remove(r);
    }
    have.extend(add);
    let want = fresh_map(files);
    assert_eq!(have, &want, "incremental disagreed with fresh");
}

pub fn run_grasp(args: &[&str]) -> Output {
    Command::new(grasp_bin())
        // Not the cache of whoever runs the tests.
        .env("GRASP_CACHE_DIR", env!("CARGO_TARGET_TMPDIR"))
        .args(args)
        .output()
        .expect("run grasp")
}
