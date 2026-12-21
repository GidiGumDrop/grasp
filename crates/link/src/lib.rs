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
mod emit;
mod emit_calls;
mod index;
mod memo;
mod names;
mod relations;
mod resolve;
mod schema;
mod tables;
mod values;

pub use emit::EmitFilter;
pub use index::needs_link;
pub use names::{clean_str, name_facts, name_facts_into, q, q_into};
pub use schema::{CALL_FACTS, SCHEMA};

use grasp_ir::Ir;
use index::{Index, Prep};
use memo::{Frame, Key, Reader, Val};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::rc::Rc;

/// A file's path.
pub type Path = Rc<str>;

/// An interned name.
pub(crate) type Id = u32;

/// The empty name, which Python counts as false.
pub(crate) const EMPTY: Id = 0;

/// An argument of a fact: text to quote, text as it is, or a position `at(path,line,n)` whose
/// path is already quoted.
#[derive(Clone, Copy)]
pub enum A<'a> {
    Q(&'a str),
    R(&'a str),
    At(&'a str, u32, u32),
}

/// A fact as the engine reads it, `pred(a,b)`, knowing where each argument starts.
#[derive(Clone, Debug)]
pub struct Fact {
    pub pred: &'static str,
    text: String,
    cuts: [u32; 6],
    n: u8,
}

impl Fact {
    pub fn new(pred: &'static str, args: &[A]) -> Fact {
        let size = |a: &A| match *a {
            A::Q(s) => s.len() + 2,
            A::R(s) => s.len(),
            A::At(p, ..) => p.len() + 16,
        };
        let mut text =
            String::with_capacity(pred.len() + 2 + args.iter().map(|a| size(a) + 1).sum::<usize>());
        let mut cuts = [0; 6];
        text.push_str(pred);
        for (i, a) in args.iter().enumerate() {
            text.push(if i == 0 { '(' } else { ',' });
            cuts[i] = text.len() as u32;
            match *a {
                A::Q(s) => names::q_into(&mut text, s),
                A::R(s) => text.push_str(s),
                A::At(p, line, n) => {
                    let _ = write!(text, "at({p},{line},{n})");
                }
            }
        }
        cuts[args.len()] = text.len() as u32 + 1;
        text.push(')');
        Fact {
            pred,
            text,
            cuts,
            n: args.len() as u8,
        }
    }

    /// The i-th argument, as rendered.
    pub fn arg(&self, i: usize) -> Option<&str> {
        (i < self.n as usize)
            .then(|| &self.text[self.cuts[i] as usize..self.cuts[i + 1] as usize - 1])
    }

    /// `pred(a,b)`, as the engine reads it.
    pub fn text(&self) -> &str {
        &self.text
    }
}

impl PartialEq for Fact {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for Fact {}

impl std::hash::Hash for Fact {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.text.hash(h)
    }
}

/// Each name once, numbered.
pub(crate) struct Strings {
    ids: FxHashMap<Rc<str>, Id>,
    names: Vec<Rc<str>>,
}

impl Default for Strings {
    fn default() -> Self {
        let mut s = Strings {
            ids: FxHashMap::default(),
            names: vec![],
        };
        s.get("");
        s
    }
}

impl Strings {
    pub(crate) fn get(&mut self, s: &str) -> Id {
        if let Some(&x) = self.ids.get(s) {
            return x;
        }
        let x: Rc<str> = s.into();
        let id = self.names.len() as Id;
        self.names.push(x.clone());
        self.ids.insert(x, id);
        id
    }

    pub(crate) fn name(&self, id: Id) -> &Rc<str> {
        &self.names[id as usize]
    }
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
    shared: FxHashMap<Key, Val>,
    readers: FxHashMap<Key, FxHashSet<Reader>>,
    /// Results valid for the current file only, with what they read and whether they went
    /// around a cycle.
    local: FxHashMap<Key, (Val, Rc<[Key]>, bool)>,
    /// Record cross-file dependency edges for incremental updates. False in one-shot runs.
    track: bool,
    busy: FxHashSet<Key>,
    cur: Frame,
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

    /// A one-shot linker that skips dependency tracking and incremental prep caches.
    pub fn one_shot(lang: &'static str) -> Self {
        Linker {
            lang,
            track: false,
            ..Self::default()
        }
    }

    pub fn lang(&self) -> &'static str {
        self.lang
    }

    pub(crate) fn sym(&mut self, s: &str) -> Id {
        self.strings.get(s)
    }

    /// The text of a name.
    pub(crate) fn name(&self, id: Id) -> Rc<str> {
        self.strings.name(id).clone()
    }

    /// The text of a symbol Python would count as true: present and not empty.
    pub(crate) fn text(&self, id: Option<Id>) -> Option<Rc<str>> {
        id.filter(|&s| s != EMPTY).map(|s| self.name(s))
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
            let id = self.strings.get(&ir.path);
            let p = self.strings.name(id).clone();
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
        self.index = Index::build(&self.files, &mut self.strings, self.lang == "rust");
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
        let inputs = index::changed_inputs(&preps, &before, &self.index);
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
                        files.insert(self.name(p));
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

    /// Load owned IRs directly into `self.index` for a one-shot run, moving maps out of each
    /// `Ir` instead of allocating `Prep` copies. Preserves sorted-path insertion order.
    pub fn load_one_shot(&mut self, irs: &mut [Ir], wanted: &FxHashSet<&str>) {
        let mut order: Vec<usize> = (0..irs.len()).collect();
        order.sort_by(|&a, &b| irs[a].path.cmp(&irs[b].path));
        self.index = Index::default();
        let merge = self.lang == "rust";
        for i in order {
            self.index
                .insert_owned(&mut irs[i], wanted, &mut self.strings, merge);
        }
    }

    /// Incrementally add a sorted batch of owned IRs into `self.index` during a one-shot run.
    pub fn add_one_shot(&mut self, irs: &mut [Ir], wanted: &FxHashSet<&str>) {
        let merge = self.lang == "rust";
        for ir in irs {
            self.index
                .insert_owned(ir, wanted, &mut self.strings, merge);
        }
    }

    /// Stream wanted facts using optional constant-position pre-filters.
    pub fn stream_ir_facts_filtered(
        &mut self,
        ir: &Ir,
        wanted: &FxHashSet<&str>,
        filter: &EmitFilter,
        sink: &mut dyn FnMut(&'static str, &[A]),
    ) {
        self.local.clear();
        self.cur = Frame::default();
        emit::file_facts_filtered(self, ir, wanted, filter, sink);
    }

    /// Stream every wanted fact one file gives directly to `sink`, recording what it depends on
    /// when tracking is enabled.
    pub fn stream_file_facts(
        &mut self,
        path: &str,
        wanted: &FxHashSet<&str>,
        sink: &mut dyn FnMut(&'static str, &[A]),
    ) {
        let Some((ir, _)) = self.files.get(path).cloned() else {
            return;
        };
        self.local.clear();
        self.cur = Frame::default();
        emit::file_facts(self, &ir, wanted, sink);
        if !self.track {
            return;
        }
        let reads = std::mem::take(&mut self.cur.reads);
        let path = self.sym(path);
        for x in reads {
            // A change to the file itself always redoes it, so reads of its own names need no record.
            let own = x.own_input().is_some_and(|s| {
                ir.error.is_none() && ir.scopes.contains_key(&**self.strings.name(s))
            });
            if !own {
                self.readers
                    .entry(x)
                    .or_default()
                    .insert(Reader::File(path));
            }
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

    /// Everything, from scratch.
    pub fn facts(&mut self, wanted: &FxHashSet<&str>) -> Vec<Fact> {
        let paths: Vec<Path> = self.files.keys().cloned().collect();
        let mut out = vec![];
        let mut names = FxHashSet::default();
        for p in paths {
            out.extend(self.file_facts(&p, wanted));
            names.extend(name_facts(&self.files[&p].0));
        }
        out.extend(names);
        out
    }
}
