//! What a file tells other files, symbol by symbol, as bytes: its scopes, functions and class
//! bases. A linker decodes a symbol when something first asks for it, so linking one file costs
//! what that file refers to and not the size of the program.

use crate::graph::input_hash;
use crate::index::{Index, Scope, changed_inputs, join};
use crate::{Expr, FileIr, Func, Id, Strings};
pub use grasp_ir::name_hash;
use grasp_ir::pack::{Pack, Packer, Unpack, Unpacker, first_text, unpack_with};
use grasp_ir::{Named, Names, Numbered};
use rustc_hash::FxHashSet;
use std::rc::Rc;
use std::sync::Arc;

/// Modules by name, with those each imports all of.
pub type Modules = [(String, Vec<String>)];

/// Every file's links, however they are stored.
pub trait Links: Send + Sync {
    /// Call `f` with each entry filed under `hash`, by path.
    fn entries(&self, hash: u64, f: &mut dyn FnMut(&[u8]));
}

/// One file's links.
#[derive(Default)]
pub struct FileLinks {
    /// The modules it holds, with their glob imports.
    pub modules: Vec<(String, Vec<String>)>,
    /// Entries by the hash of the symbol they are about, sorted.
    pub entries: Vec<(u64, Vec<u8>)>,
}

/// What one file says about one symbol, as it is written.
struct Entry<'a> {
    /// The file defines the symbol, which decides its scope when several files add to it.
    defines: bool,
    scope: Option<&'a grasp_ir::Scope<Id>>,
    func: Option<&'a Func>,
    /// Class bases, and the interfaces of `impl Trait for Type`, which are looked through alike.
    bases: Vec<(&'a Id, &'a [Expr])>,
}

impl<'a> Entry<'a> {
    fn new() -> Self {
        Entry {
            defines: false,
            scope: None,
            func: None,
            bases: vec![],
        }
    }

    fn put(&self, name: &'a Id, p: &mut Packer<'a>) {
        name.put(p);
        p.flag(self.defines);
        p.option(self.scope);
        p.option(self.func);
        p.count(self.bases.len());
        for (scope, exprs) in &self.bases {
            scope.put(p);
            p.count(exprs.len());
            exprs.iter().for_each(|x| x.put(p));
        }
    }
}

/// The same, read back.
struct Found {
    name: Id,
    defines: bool,
    scope: Option<Scope>,
    func: Option<Func>,
    bases: Vec<(Id, Vec<Expr>)>,
}

impl Unpack for Found {
    fn get(u: &mut Unpacker) -> Option<Self> {
        Some(Found {
            name: Unpack::get(u)?,
            defines: Unpack::get(u)?,
            scope: Unpack::get(u)?,
            func: Unpack::get(u)?,
            bases: Unpack::get(u)?,
        })
    }
}

/// Take a file's links out of its IR, leaving there what facts in `wanted` are made from.
pub fn file_links(file: &mut Numbered, wanted: &FxHashSet<&str>) -> FileLinks {
    let Numbered { ir, names } = file;
    if ir.error.is_some() {
        return FileLinks::default();
    }
    let texts = |stars: &[Id]| stars.iter().map(|&s| names[s].to_string()).collect();
    let mut modules = vec![(names[ir.module].to_string(), texts(&ir.stars))];
    modules.extend(
        ir.inline
            .iter()
            .map(|(m, s)| (names[*m].to_string(), texts(s))),
    );
    let entries = entries(ir, names);
    let keep = |on: &[&str]| on.iter().any(|p| wanted.contains(p));
    // A definition's module is read off the scopes when the file holds more than one.
    if ir.inline.is_empty() {
        ir.scopes.clear();
    }
    if !keep(&["param", "optional", "param_type", "returns"]) {
        ir.funcs.clear();
    }
    if !keep(&["base"]) {
        ir.bases.clear();
    }
    if !keep(&["implements"]) {
        ir.implements.clear();
    }
    ir.stars.clear();
    FileLinks { modules, entries }
}

fn entries(ir: &FileIr, names: &Names) -> Vec<(u64, Vec<u8>)> {
    let mut all: Named<Entry> = Named::default();
    for (name, s) in &ir.scopes {
        all.or_insert_with(*name, Entry::new).scope = Some(s);
    }
    for (name, f) in &ir.funcs {
        all.or_insert_with(*name, Entry::new).func = Some(f);
    }
    for (name, (scope, bases)) in &ir.bases {
        let e = all.or_insert_with(*name, Entry::new);
        e.bases.push((scope, bases));
    }
    for (name, scope, interface) in &ir.implements {
        let one = (scope, std::slice::from_ref(interface));
        all.or_insert_with(*name, Entry::new).bases.push(one);
    }
    for d in &ir.defs {
        if let Some(e) = all.get_mut(d.sym) {
            e.defines = true;
        }
    }
    let mut p = Packer::with(names);
    let mut entries: Vec<(u64, Vec<u8>)> = all
        .iter()
        .map(|(name, e)| {
            e.put(name, &mut p);
            (names.hash(*name), p.take())
        })
        .collect();
    entries.sort_by_key(|e| e.0);
    entries
}

/// Where an index gets the symbols it has not seen.
pub(crate) struct Lazy {
    links: Arc<dyn Links>,
    /// By a symbol's number, whether it was looked up.
    seen: Vec<bool>,
    /// Files add members to one type, as Rust's `impl` blocks do.
    merge: bool,
}

impl Index {
    /// An index over every file's modules, given by path, that looks symbols up in `links`.
    pub fn lazy<'m>(
        modules: impl Iterator<Item = &'m (String, Vec<String>)>,
        links: Arc<dyn Links>,
        strings: &mut Strings,
        merge: bool,
    ) -> Index {
        let mut ix = Index::default();
        for (name, stars) in modules {
            let m = strings.get(name);
            let stars = stars.iter().map(|s| strings.get(s)).collect();
            ix.register_module(m, stars, strings);
        }
        ix.lazy = Some(Lazy {
            links,
            seen: vec![],
            merge,
        });
        ix
    }

    /// Have all that files say about `s` before it is read.
    pub fn need(&mut self, s: Id, strings: &mut Strings) {
        let Some(lazy) = &mut self.lazy else { return };
        let at = s.0 as usize;
        if at >= lazy.seen.len() {
            lazy.seen.resize(at + 1, false);
        }
        if std::mem::replace(&mut lazy.seen[at], true) {
            return;
        }
        let merge = lazy.merge;
        let mut found: Vec<Found> = vec![];
        let links = lazy.links.clone();
        links.entries(strings.hash(s), &mut |bytes| {
            found.extend(unpack_with::<Found>(bytes, strings).filter(|e| e.name == s));
        });
        for e in found {
            self.add(s, e, merge);
        }
    }

    fn add(&mut self, s: Id, e: Found, merge: bool) {
        if let Some(scope) = e.scope {
            let scope = match self.scopes.get(&s) {
                Some(old) if merge => join(old, &scope, e.defines),
                _ => scope,
            };
            self.scopes.insert(s, Rc::new(scope));
        }
        if let Some(f) = e.func {
            self.funcs.insert(s, Rc::new(f));
        }
        if !e.bases.is_empty() {
            let new = e.bases.into_iter().map(Rc::new);
            let list = self.bases.entry(s).or_default();
            if !merge {
                list.clear();
            }
            list.extend(new);
        }
    }
}

/// Hashes of the inputs that differ between two states of the program, given the entries of
/// the files that changed, before and after.
pub fn changed<'e>(
    merge: bool,
    old: (&Modules, Arc<dyn Links>),
    new: (&Modules, Arc<dyn Links>),
    entries: impl Iterator<Item = &'e [u8]>,
) -> FxHashSet<u64> {
    let mut strings = Strings::default();
    let mut names: FxHashSet<Id> = entries
        .filter_map(|bytes| Some(strings.get(first_text(bytes)?)))
        .collect();
    let [a, b] = [old, new].map(|(modules, links)| {
        let mut ix = Index::lazy(modules.iter(), links, &mut strings, merge);
        for &s in &names {
            ix.need(s, &mut strings);
        }
        ix
    });
    // Modules are always known; only what is said about them has to be looked up.
    names.extend(a.mods.union(&b.mods));
    changed_inputs(&names, &a, &b)
        .into_iter()
        .map(|k| input_hash(k, &strings))
        .collect()
}
