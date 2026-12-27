//! Stage 2: resolve names and types across every file's IR, then turn each file into facts.
//!
//! Incremental: evaluating a name records what it read, so an edit re-links only the files
//! whose facts could differ. Results must not depend on the order files are visited, or an
//! updated linker would disagree with a fresh one; see `memo`.
//!
//! Deliberately modest: flow-insensitive, follows imports, re-exports, aliases, annotations,
//! constructors, singletons, inheritance and `Self`. Whatever it cannot resolve is emitted as
//! `unresolved/1`, never dropped.

mod annotations;
mod elements;
mod emit;
mod emit_calls;
mod fact;
pub mod graph;
mod index;
pub mod links;
mod memo;
mod names;
mod package;
mod relations;
mod resolve;
mod returned;
mod schema;
mod shell;
mod strings;
mod tables;
mod values;

pub use emit::{Args, EmitFilter, May};
pub use fact::{A, Fact, Value};
pub use index::needs_link;
pub use names::{clean_str, q, q_into, words};
pub use schema::{CALL_FACTS, SCHEMA, owners, source};

use grasp_ir::Ir;
use grasp_ir::pack::unpack_with;
use index::{Index, Prep};
use memo::{Frame, Key, Local, Reader, Res, Shared};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use strings::Strings;

/// A file's path.
pub type Path = Rc<str>;

/// An interned name.
pub(crate) use grasp_ir::Sym as Id;

/// The empty name, which Python counts as false.
pub(crate) const EMPTY: Id = Id(0);

/// The IR with its names interned.
pub(crate) type Expr = grasp_ir::Expr<Id>;
pub(crate) type Binding = grasp_ir::Binding<Id>;
pub(crate) type Func = grasp_ir::Func<Id>;
pub(crate) type FileIr = grasp_ir::Ir<Id>;

/// Which symbols the current file has links for.
#[derive(Default)]
struct Own {
    /// Sorted.
    hashes: Arc<[u64]>,
    /// By a name's number, the last file it was asked for and the answer.
    known: Vec<(u32, bool)>,
    file: u32,
}

#[derive(Default)]
pub struct Linker {
    /// The language of every file it links. Each language has its own linker, so a Rust crate
    /// and a Python package of the same name do not overwrite each other.
    lang: &'static str,
    files: BTreeMap<Path, (Rc<Ir>, Rc<Prep>)>,
    index: Index,
    strings: Strings,
    /// result -> value; input or result -> who read it
    shared: FxHashMap<Key, Shared>,
    readers: FxHashMap<Key, FxHashSet<Reader>>,
    /// Results valid for the current file only.
    local: FxHashMap<Key, Local>,
    /// Record cross-file dependency edges for incremental updates. False in one-shot runs.
    track: bool,
    /// Where dependency edges go instead of `readers` when they are to outlive the linker.
    graph: Option<graph::Tracker>,
    /// What names meant to the current file, by scope and name.
    looked_up: FxHashMap<(Id, Id), Res>,
    busy: FxHashSet<Key>,
    cur: Frame,
    /// How many evaluations there have been.
    frames: u32,
    own: Own,
    /// The words of names, and the builtin each name is, if any.
    words: FxHashMap<Id, Rc<names::Words>>,
    builtins: FxHashMap<Id, Option<Id>>,
}

/// Whether several files can add to one scope: a Rust type by its `impl` blocks, a Go package and
/// its types by every file of the package.
pub fn merges(lang: &str) -> bool {
    matches!(lang, "rust" | "go")
}

impl Linker {
    /// A linker for Python.
    pub fn new() -> Self {
        Self::for_lang("python")
    }

    pub fn for_lang(lang: &'static str) -> Self {
        Linker {
            lang,
            track: true,
            ..Self::default()
        }
    }

    /// A one-shot linker over every file's modules and `links`. With `track` it keeps what each
    /// file's facts were made from, for `take_graph`.
    pub fn over<'m>(
        lang: &'static str,
        modules: impl Iterator<Item = &'m (String, Vec<String>)>,
        links: Arc<dyn links::Links>,
        track: bool,
    ) -> Self {
        let mut strings = Strings::default();
        Linker {
            lang,
            track,
            graph: track.then(graph::Tracker::default),
            index: Index::lazy(modules, links, &mut strings, merges(lang)),
            strings,
            ..Self::default()
        }
    }

    /// How much it holds on to, in names and results.
    pub fn size(&self) -> usize {
        self.strings.len() + self.shared.len()
    }

    /// Record what the file just streamed was made from.
    pub fn end_file(&mut self, path: &str) {
        let reads = std::mem::take(&mut self.cur.reads).done();
        if let Some(g) = &mut self.graph {
            g.file(path, reads, &self.strings);
        }
    }

    /// Forget what held for the last file only. `own` are the symbols this one has links for.
    fn start_file(&mut self, own: Arc<[u64]>) {
        self.local.clear();
        self.looked_up.clear();
        self.cur = self.frame();
        self.own.hashes = own;
        self.own.file += 1;
    }

    pub fn lang(&self) -> &'static str {
        self.lang
    }

    pub(crate) fn sym(&mut self, s: &str) -> Id {
        self.strings.get(s)
    }

    /// A name as an argument.
    pub(crate) fn arg(&self, id: Id) -> A<'_> {
        A::S(id, self.name(id))
    }

    /// A value as an argument, in the file with that quoted path.
    pub(crate) fn value<'a>(&'a self, path: &'a str, v: &'a Value) -> A<'a> {
        A::V(path, &self.strings, v)
    }

    /// The text of a name.
    pub(crate) fn name(&self, id: Id) -> &str {
        &self.strings[id]
    }

    /// The scope a symbol is in and its name there.
    pub(crate) fn cut(&mut self, sym: Id) -> (Id, Id) {
        self.strings.cut(sym, '.')
    }

    pub fn files(&self) -> impl Iterator<Item = (&Path, &Rc<Ir>)> {
        self.files.iter().map(|(p, (ir, _))| (p, ir))
    }

    pub fn file(&self, path: &str) -> Option<&Rc<Ir>> {
        self.files.get(path).map(|(ir, _)| ir)
    }

    /// Replace the program. Returns the paths whose facts must be recomputed. A file counts as
    /// changed when its IR is a different object.
    pub fn update(&mut self, irs: impl IntoIterator<Item = Rc<Ir>>) -> FxHashSet<Path> {
        let mut files = BTreeMap::new();
        for ir in irs {
            let p = Path::from(&*ir.path);
            let prep = match self.files.get(&p) {
                Some((old, prep)) if Rc::ptr_eq(old, &ir) => prep.clone(),
                _ => Rc::new(Prep::new(&ir, &mut self.strings)),
            };
            files.insert(p, (ir, prep));
        }
        let old = std::mem::replace(&mut self.files, files);
        let mut changed: FxHashSet<Path> = FxHashSet::default();
        for (p, (ir, _)) in &old {
            if !self.files.get(p).is_some_and(|(n, _)| Rc::ptr_eq(n, ir)) {
                changed.insert(p.clone());
            }
        }
        for p in self.files.keys() {
            if !old.contains_key(p) {
                changed.insert(p.clone());
            }
        }
        if changed.is_empty() {
            return changed;
        }
        let before = std::mem::take(&mut self.index);
        self.index = Index::build(&self.files, &mut self.strings, merges(self.lang));
        if old.is_empty() || !self.track {
            return changed;
        }
        let parts: Vec<(Rc<Ir>, Rc<Prep>)> = changed
            .iter()
            .flat_map(|p| [old.get(p), self.files.get(p)])
            .flatten()
            .filter(|(ir, _)| ir.error.is_none())
            .cloned()
            .collect();
        let preps: Vec<Rc<Prep>> = parts.iter().map(|(_, p)| p.clone()).collect();
        let names = index::part_names(&preps);
        let inputs = index::changed_inputs(&names, &before, &self.index);
        let mut dirty = self.invalidate(inputs);
        dirty.extend(changed);
        // Two files can define one symbol. Files do not track reads of their own names, so redo both.
        for (ir, _) in &parts {
            for s in ir.scopes.keys() {
                let s = self.strings.get(s);
                dirty.extend(self.index.scope_files(s).iter().cloned());
            }
        }
        dirty.retain(|p| self.files.contains_key(p));
        dirty
    }

    fn invalidate(&mut self, todo: Vec<Key>) -> FxHashSet<Path> {
        let (mut files, mut todo) = (FxHashSet::default(), todo);
        while let Some(k) = todo.pop() {
            for r in self.readers.remove(&k).unwrap_or_default() {
                match r {
                    Reader::File(p) => {
                        files.insert(self.name(p).into());
                    }
                    Reader::Result(r) => {
                        if self.shared.remove(&r).is_some() {
                            todo.push(r);
                        }
                    }
                }
            }
        }
        files
    }

    /// Stream the wanted facts of a packed IR, those about its names included, using optional
    /// constant-position pre-filters. None when the pack is damaged. `own` are the hashes of the
    /// symbols the file has links for, sorted.
    pub fn stream_packed_facts(
        &mut self,
        packed: &[u8],
        own: Arc<[u64]>,
        wanted: &FxHashSet<&str>,
        filter: EmitFilter,
        sink: &mut dyn FnMut(&'static str, &[A]),
    ) -> Option<()> {
        self.start_file(own);
        let ir: FileIr = unpack_with(packed, &mut self.strings)?;
        emit::file_facts_filtered(self, &ir, wanted, filter, sink);
        self.name_facts(&ir, wanted, filter, sink);
        Some(())
    }

    /// Stream every wanted fact one file gives directly to `sink`, recording what it depends on
    /// when tracking is enabled.
    pub fn stream_file_facts(
        &mut self,
        path: &str,
        wanted: &FxHashSet<&str>,
        sink: &mut dyn FnMut(&'static str, &[A]),
    ) {
        let Some((ir, prep)) = self.files.get(path).cloned() else {
            return;
        };
        let own = prep.scopes().filter(|_| ir.error.is_none());
        let mut own: Vec<u64> = own.map(|s| self.strings.hash(s)).collect();
        own.sort_unstable();
        self.start_file(own.into());
        emit::file_facts_filtered(self, &prep.ir, wanted, EmitFilter::default(), sink);
        if !self.track {
            return;
        }
        let reads = std::mem::take(&mut self.cur.reads).done();
        let path = self.sym(path);
        for x in reads {
            self.readers
                .entry(x)
                .or_default()
                .insert(Reader::File(path));
        }
    }

    /// Every fact one file gives, limited to the predicates in `wanted` where that saves work,
    /// recording what they depend on.
    pub fn file_facts(&mut self, path: &str, wanted: &FxHashSet<&str>) -> Vec<Fact> {
        let mut out = vec![];
        self.stream_file_facts(path, wanted, &mut |pred, args| {
            out.push(Fact::new(pred, args));
        });
        out
    }

    /// Stream the facts about names of one file. The same name in two files gives the same facts.
    pub fn stream_file_names(
        &mut self,
        path: &str,
        wanted: &FxHashSet<&str>,
        sink: &mut dyn FnMut(&'static str, &[A]),
    ) {
        if let Some((_, prep)) = self.files.get(path).cloned() {
            self.name_facts(&prep.ir, wanted, EmitFilter::default(), sink);
        }
    }

    /// Everything, from scratch.
    pub fn facts(&mut self, wanted: &FxHashSet<&str>) -> Vec<Fact> {
        let paths: Vec<Path> = self.files.keys().cloned().collect();
        let mut out = vec![];
        let mut names = FxHashSet::default();
        for p in paths {
            out.extend(self.file_facts(&p, wanted));
            self.stream_file_names(&p, wanted, &mut |pred, args| {
                names.insert(Fact::new(pred, args));
            });
        }
        out.extend(names);
        out
    }
}
