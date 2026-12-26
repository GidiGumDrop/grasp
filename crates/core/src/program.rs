//! A source tree's IRs, parsing only what changed.

use crate::language::language;
use grasp_ir::{Ir, Want};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

/// A file that says how modules are named, which no extractor reads.
pub fn is_manifest(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    matches!(name, "Cargo.toml" | "go.mod") || grasp_python::is_project_file(path)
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

    fn queue(&mut self, p: String, s: Vec<u8>, names: &Manifests, todo: &mut Pending) {
        let lang = language(&p, &s).unwrap_or("python");
        let (module, root) = names.module(&p, lang);
        let key = format!("{module}\0{root}");
        let hash = digest(&s);
        if self
            .files
            .get(&p)
            .is_some_and(|(old, k, _)| *old == hash && *k == key)
        {
            return;
        }
        match lang {
            "rust" => {
                todo.rust_meta.push((hash, key));
                todo.rust.push((p, module, root, s));
            }
            "go" => {
                todo.go_meta.push((hash, key));
                todo.go.push((p, module, s));
            }
            "typescript" => {
                todo.ts_meta.push(hash);
                todo.ts.push((p, s));
            }
            "bash" => {
                todo.bash_meta.push(hash);
                todo.bash.push((p, s));
            }
            _ => {
                todo.python_meta.push((hash, key));
                todo.python.push((p, module, s));
            }
        }
    }

    fn flush(&mut self, todo: Pending) {
        if !todo.python.is_empty() {
            let irs = grasp_python::parse_many_with(&todo.python, self.want);
            for (((p, _, _), (h, key)), ir) in
                todo.python.into_iter().zip(todo.python_meta).zip(irs)
            {
                self.files.insert(p, (h, key, Rc::new(ir)));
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
        if !todo.bash.is_empty() {
            let irs = grasp_bash::parse_many_with(&todo.bash, self.want);
            for (((p, _), h), ir) in todo.bash.into_iter().zip(todo.bash_meta).zip(irs) {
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
        let names = Manifests::from_files(&files, files.iter().map(|(p, _)| p.as_str()));
        let mut todo = Pending::default();
        let mut order = Vec::with_capacity(files.len());
        for (p, s) in files {
            if is_manifest(&p) {
                continue;
            }
            order.push(p.clone());
            self.queue(p, s, &names, &mut todo);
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
        names: &Manifests,
    ) -> Vec<Rc<Ir>> {
        let mut todo = Pending::default();
        for (p, s) in changed {
            if !is_manifest(&p) {
                self.queue(p, s, names, &mut todo);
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

/// What a tree's manifests say about how its modules are named.
#[derive(Default, PartialEq)]
pub struct Manifests {
    crates: Vec<grasp_rust::Crate>,
    go_mods: Vec<grasp_go::GoModule>,
    python: grasp_python::Roots,
}

impl Manifests {
    /// Read from the manifests among `files`, for a tree of the files at `paths`.
    pub fn from_files<'a>(
        files: &'a [(String, Vec<u8>)],
        paths: impl IntoIterator<Item = &'a str> + Clone,
    ) -> Self {
        let named = |name: &'static str| {
            let of = move |p: &str| p.rsplit('/').next() == Some(name);
            let all = files.iter().filter(move |(p, _)| of(p));
            all.filter_map(|(p, s)| Some((p, std::str::from_utf8(s).ok()?)))
        };
        let crates = named("Cargo.toml").filter_map(|(p, s)| grasp_rust::crate_of(p, s));
        let go_mods = named("go.mod").filter_map(|(p, s)| grasp_go::module_of(p, s));
        let projects = files.iter().map(|(p, _)| p.as_str());
        let projects = projects.filter(|p| grasp_python::is_project_file(p));
        let mut out = Manifests {
            crates: crates.collect(),
            go_mods: go_mods.collect(),
            python: grasp_python::Roots::find(projects, paths),
        };
        out.crates.sort();
        out.go_mods.sort();
        out
    }

    /// The module that `path`, in the language `lang`, is, and the root module of its crate: what
    /// its extractor is told.
    pub fn module(&self, path: &str, lang: &str) -> (String, String) {
        match lang {
            "rust" => grasp_rust::module_name(path, &self.crates),
            "go" => (grasp_go::package_name(path, &self.go_mods), String::new()),
            "python" => (self.python.module_name(path), String::new()),
            _ => Default::default(),
        }
    }
}

#[derive(Default)]
struct Pending {
    python: Vec<(String, String, Vec<u8>)>,
    python_meta: Vec<(u64, String)>,
    rust: Vec<(String, String, String, Vec<u8>)>,
    rust_meta: Vec<(u64, String)>,
    ts: Vec<(String, Vec<u8>)>,
    ts_meta: Vec<u64>,
    bash: Vec<(String, Vec<u8>)>,
    bash_meta: Vec<u64>,
    go: Vec<(String, String, Vec<u8>)>,
    go_meta: Vec<(u64, String)>,
}
