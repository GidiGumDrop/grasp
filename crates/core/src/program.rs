//! A source tree's IRs, parsing only what changed.

use grasp_ir::{Ir, Want};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// A file that names Rust crates or Go modules, which no extractor reads.
pub fn is_manifest(path: &str) -> bool {
    path == "Cargo.toml"
        || path.ends_with("/Cargo.toml")
        || path == "go.mod"
        || path.ends_with("/go.mod")
}

fn digest(bytes: &[u8]) -> u64 {
    let mut h = FxHasher::default();
    bytes.len().hash(&mut h);
    bytes.hash(&mut h);
    h.finish()
}

/// The IR of each file, kept while its content digest and module key stay the same, so the
/// linker sees the same `Rc` and knows the file did not change without holding raw file bytes.
pub struct Program {
    files: FxHashMap<String, (u64, String, Rc<Ir>)>,
    pub want: Want,
}

impl Default for Program {
    fn default() -> Self {
        Program {
            files: FxHashMap::default(),
            want: Want::ALL,
        }
    }
}

impl Program {
    pub fn with_want(want: Want) -> Self {
        Program {
            files: FxHashMap::default(),
            want,
        }
    }

    fn queue(
        &mut self,
        p: String,
        s: Vec<u8>,
        crates: &[grasp_rust::Crate],
        go_mods: &[grasp_go::GoModule],
        todo: &mut Pending,
    ) {
        let (module, root) = if p.ends_with(".rs") {
            grasp_rust::module_name(&p, crates)
        } else if p.ends_with(".go") {
            (grasp_go::package_name(&p, go_mods), String::new())
        } else {
            (String::new(), String::new())
        };
        let key = format!("{module}\0{root}");
        let hash = digest(&s);
        if self
            .files
            .get(&p)
            .is_some_and(|(old, k, _)| *old == hash && *k == key)
        {
            return;
        }
        if p.ends_with(".rs") {
            todo.rust_meta.push((hash, key));
            todo.rust.push((p, module, root, s));
        } else if p.ends_with(".go") {
            todo.go_meta.push((hash, key));
            todo.go.push((p, module, s));
        } else if grasp_typescript::is_source(&p) {
            todo.ts_meta.push(hash);
            todo.ts.push((p, s));
        } else {
            todo.python_meta.push(hash);
            todo.python.push((p, s));
        }
    }

    fn flush(&mut self, todo: Pending) {
        if !todo.python.is_empty() {
            let irs = grasp_python::parse_many_with(&todo.python, self.want);
            for (((p, _), h), ir) in todo.python.into_iter().zip(todo.python_meta).zip(irs) {
                self.files.insert(p, (h, "\0".into(), Rc::new(ir)));
            }
        }
        if !todo.rust.is_empty() {
            let irs = grasp_rust::parse_many_with(&todo.rust, self.want);
            for (((p, _, _, _), (h, key)), ir) in todo.rust.into_iter().zip(todo.rust_meta).zip(irs)
            {
                self.files.insert(p, (h, key, Rc::new(ir)));
            }
        }
        if !todo.ts.is_empty() {
            let irs = grasp_typescript::parse_many_with(&todo.ts, self.want);
            for (((p, _), h), ir) in todo.ts.into_iter().zip(todo.ts_meta).zip(irs) {
                self.files.insert(p, (h, "\0".into(), Rc::new(ir)));
            }
        }
        if !todo.go.is_empty() {
            let irs = grasp_go::parse_many_with(&todo.go, self.want);
            for (((p, _, _), (h, key)), ir) in todo.go.into_iter().zip(todo.go_meta).zip(irs) {
                self.files.insert(p, (h, key, Rc::new(ir)));
            }
        }
    }

    /// The IRs of exactly these files, in their order, manifests left out.
    pub fn irs(&mut self, files: Vec<(String, Vec<u8>)>) -> Vec<Rc<Ir>> {
        let (crates, go_mods) = manifests(&files);
        let mut todo = Pending::default();
        let mut order = Vec::with_capacity(files.len());
        for (p, s) in files {
            if is_manifest(&p) {
                continue;
            }
            order.push(p.clone());
            self.queue(p, s, &crates, &go_mods, &mut todo);
        }
        self.flush(todo);
        let keep: FxHashSet<&str> = order.iter().map(String::as_str).collect();
        self.files.retain(|p, _| keep.contains(p.as_str()));
        order.iter().map(|p| self.files[p].2.clone()).collect()
    }

    /// Incremental update: only `changed` files are re-read/re-parsed, and `present` lists every
    /// source file that currently exists (unchanged ones reuse their cached `Rc<Ir>`).
    pub fn irs_incremental(
        &mut self,
        present: &[String],
        changed: Vec<(String, Vec<u8>)>,
        manifests_data: &[(String, Vec<u8>)],
    ) -> Vec<Rc<Ir>> {
        let (crates, go_mods) = manifests(manifests_data);
        let mut todo = Pending::default();
        for (p, s) in changed {
            if !is_manifest(&p) {
                self.queue(p, s, &crates, &go_mods, &mut todo);
            }
        }
        self.flush(todo);
        let keep: FxHashSet<&str> = present
            .iter()
            .filter(|p| !is_manifest(p))
            .map(String::as_str)
            .collect();
        self.files.retain(|p, _| keep.contains(p.as_str()));
        present
            .iter()
            .filter(|p| !is_manifest(p))
            .filter_map(|p| self.files.get(p).map(|e| e.2.clone()))
            .collect()
    }
}

/// Parsed manifests for resolving Rust crate and Go module names across files.
pub struct Manifests {
    crates: Vec<grasp_rust::Crate>,
    go_mods: Vec<grasp_go::GoModule>,
}

impl Manifests {
    pub fn from_files(files: &[(String, Vec<u8>)]) -> Self {
        let (crates, go_mods) = manifests(files);
        Manifests { crates, go_mods }
    }

    pub fn lang_of(&self, path: &str) -> &'static str {
        if path.ends_with(".rs") {
            "rust"
        } else if path.ends_with(".go") {
            "go"
        } else if grasp_typescript::is_source(path) {
            "typescript"
        } else {
            "python"
        }
    }

    pub fn parse_batch(&self, lang: &str, batch: &[(String, Vec<u8>)], want: Want) -> Vec<Ir> {
        match lang {
            "rust" => {
                let items: Vec<_> = batch
                    .iter()
                    .map(|(p, s)| {
                        let (m, r) = grasp_rust::module_name(p, &self.crates);
                        (p.clone(), m, r, s.clone())
                    })
                    .collect();
                grasp_rust::parse_many_with(&items, want)
            }
            "go" => {
                let items: Vec<_> = batch
                    .iter()
                    .map(|(p, s)| {
                        let m = grasp_go::package_name(p, &self.go_mods);
                        (p.clone(), m, s.clone())
                    })
                    .collect();
                grasp_go::parse_many_with(&items, want)
            }
            "typescript" => grasp_typescript::parse_many_with(batch, want),
            _ => grasp_python::parse_many_with(batch, want),
        }
    }
}

/// Parse files once without retaining a cache or wrapping in `Rc` (for one-shot checks).
pub fn parse_all(files: Vec<(String, Vec<u8>)>, want: Want) -> Vec<Ir> {
    let (crates, go_mods) = manifests(&files);
    let mut todo = Pending::default();
    for (p, s) in files {
        if is_manifest(&p) {
            continue;
        }
        if p.ends_with(".rs") {
            let (m, r) = grasp_rust::module_name(&p, &crates);
            todo.rust.push((p, m, r, s));
        } else if p.ends_with(".go") {
            let m = grasp_go::package_name(&p, &go_mods);
            todo.go.push((p, m, s));
        } else if grasp_typescript::is_source(&p) {
            todo.ts.push((p, s));
        } else {
            todo.python.push((p, s));
        }
    }
    let mut out =
        Vec::with_capacity(todo.python.len() + todo.rust.len() + todo.ts.len() + todo.go.len());
    if !todo.python.is_empty() {
        out.extend(grasp_python::parse_many_with(&todo.python, want));
        drop(todo.python);
    }
    if !todo.rust.is_empty() {
        out.extend(grasp_rust::parse_many_with(&todo.rust, want));
        drop(todo.rust);
    }
    if !todo.ts.is_empty() {
        out.extend(grasp_typescript::parse_many_with(&todo.ts, want));
        drop(todo.ts);
    }
    if !todo.go.is_empty() {
        out.extend(grasp_go::parse_many_with(&todo.go, want));
        drop(todo.go);
    }
    out
}

fn manifests(files: &[(String, Vec<u8>)]) -> (Vec<grasp_rust::Crate>, Vec<grasp_go::GoModule>) {
    let mut crates: Vec<grasp_rust::Crate> = files
        .iter()
        .filter(|(p, _)| p == "Cargo.toml" || p.ends_with("/Cargo.toml"))
        .filter_map(|(p, s)| grasp_rust::crate_of(p, std::str::from_utf8(s).ok()?))
        .collect();
    crates.sort();
    let mut go_mods: Vec<grasp_go::GoModule> = files
        .iter()
        .filter(|(p, _)| p == "go.mod" || p.ends_with("/go.mod"))
        .filter_map(|(p, s)| grasp_go::module_of(p, std::str::from_utf8(s).ok()?))
        .collect();
    go_mods.sort();
    (crates, go_mods)
}

#[derive(Default)]
struct Pending {
    python: Vec<(String, Vec<u8>)>,
    python_meta: Vec<u64>,
    rust: Vec<(String, String, String, Vec<u8>)>,
    rust_meta: Vec<(u64, String)>,
    ts: Vec<(String, Vec<u8>)>,
    ts_meta: Vec<u64>,
    go: Vec<(String, String, Vec<u8>)>,
    go_meta: Vec<(u64, String)>,
}
