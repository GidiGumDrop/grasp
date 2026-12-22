//! What evaluation reads, and evaluating each result once.

use crate::{Id, Linker};
use grasp_ir::ScopeKind;
use rustc_hash::FxHashSet;
use std::rc::Rc;

/// What evaluation reads. Inputs come straight from the IRs; results are computed and shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Key {
    /// A name's bindings in a scope.
    B(Id, Id),
    /// A scope's kind and parent.
    S(Id),
    /// A function's return type.
    F(Id),
    /// A class's bases.
    C(Id),
    /// Whether a module exists.
    M(Id),
    /// A module's star imports.
    Star(Id),
    Canon(Id),
    Names(Id, Id),
    Mro(Id),
    Member(Id, Id),
    Attr(Id, Id),
}

impl Key {
    /// The scope or symbol of an input read from one file's own definitions.
    pub fn own_input(&self) -> Option<Id> {
        match *self {
            Key::B(s, _) | Key::S(s) | Key::F(s) | Key::C(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Reader {
    /// A file, by its interned path.
    File(Id),
    Result(Key),
}

/// What a type set holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Kind {
    Cls,
    Ext,
    Inst,
    Mod,
}

/// Sorted by kind, then name, and without repeats. Most hold one or none.
#[derive(Clone, Debug, Default)]
pub(crate) enum Types {
    #[default]
    None,
    One((Kind, Id)),
    Many(Rc<[(Kind, Id)]>),
}

impl std::ops::Deref for Types {
    type Target = [(Kind, Id)];

    fn deref(&self) -> &Self::Target {
        match self {
            Types::None => &[],
            Types::One(t) => std::slice::from_ref(t),
            Types::Many(ts) => ts,
        }
    }
}

impl From<Vec<(Kind, Id)>> for Types {
    fn from(v: Vec<(Kind, Id)>) -> Types {
        match v[..] {
            [] => Types::None,
            [t] => Types::One(t),
            _ => Types::Many(v.into()),
        }
    }
}

/// A symbol, when the expression names one, and the types of its value.
#[derive(Clone, Debug, Default)]
pub(crate) struct Res {
    pub sym: Option<Id>,
    pub types: Types,
}

impl Res {
    pub fn nothing() -> Res {
        Res::default()
    }

    pub fn of(sym: Id, kind: Kind) -> Res {
        Res {
            types: Types::One((kind, sym)),
            sym: Some(sym),
        }
    }

    /// The symbol, if Python would count it as true: present and not empty.
    pub fn named(&self) -> Option<Id> {
        self.sym.filter(|&s| s != crate::EMPTY)
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Val {
    Res(Res),
    Mro(Rc<[Id]>),
}

impl Val {
    pub fn res(self) -> Res {
        match self {
            Val::Res(r) => r,
            Val::Mro(_) => unreachable!("an mro where a result was expected"),
        }
    }

    pub fn mro(self) -> Rc<[Id]> {
        match self {
            Val::Mro(m) => m,
            Val::Res(_) => unreachable!("a result where an mro was expected"),
        }
    }
}

/// Keys read, with few repeats: looking for one on each read would cost more than it saves.
#[derive(Default)]
pub(crate) struct Reads {
    list: Vec<Key>,
    /// How long the list may get before repeats are dropped from it.
    limit: usize,
}

impl Reads {
    pub fn add(&mut self, k: Key) {
        if self.list.last() == Some(&k) {
            return;
        }
        if self.list.len() >= self.limit.max(64) {
            self.tidy();
            self.limit = 2 * self.list.len();
        }
        self.list.push(k);
    }

    fn tidy(&mut self) {
        self.list.sort_unstable();
        self.list.dedup();
    }

    /// Each once.
    pub fn done(mut self) -> Vec<Key> {
        self.tidy();
        self.list
    }
}

/// What the evaluation in progress has read.
#[derive(Default)]
pub(crate) struct Frame {
    pub reads: Reads,
    pub circular: bool,
    pub open: FxHashSet<Key>,
    /// Which evaluation this is: no two have the same number.
    pub number: u32,
}

/// A value kept for all files, with the last evaluation that recorded reading it.
pub(crate) struct Shared {
    pub val: Val,
    read_by: u32,
}

/// A value kept for the current file, with what was read for it.
pub(crate) struct Local {
    val: Val,
    reads: Rc<[Key]>,
    circular: bool,
    read_by: u32,
}

impl Linker {
    pub(crate) fn read(&mut self, k: Key) {
        if self.track && !(self.busy.is_empty() && k.own_input().is_some_and(|s| self.owns(s))) {
            self.cur.reads.add(k);
        }
    }

    /// Whether the current file has links for `s`: a change to those redoes it anyway.
    fn owns(&mut self, s: Id) -> bool {
        let at = s.0 as usize;
        if at >= self.own.known.len() {
            self.own.known.resize(at + 1, (0, false));
        }
        let (file, own) = &mut self.own.known[at];
        if *file != self.own.file {
            *file = self.own.file;
            *own = self.own.hashes.binary_search(&self.strings.hash(s)).is_ok();
        }
        *own
    }

    /// An evaluation that has read nothing.
    pub(crate) fn frame(&mut self) -> Frame {
        self.frames += 1;
        Frame {
            number: self.frames,
            ..Frame::default()
        }
    }

    /// Sorted as Python sorts `(kind, name)` pairs, without repeats.
    pub(crate) fn types(&self, mut v: Vec<(Kind, Id)>) -> Types {
        if v.len() > 1 {
            let s = &self.strings;
            v.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| s[a.1].cmp(&s[b.1])));
            v.dedup();
        }
        v.into()
    }

    /// Evaluate `node` once.
    ///
    /// A result that went around a cycle depends on where evaluation entered the cycle, so it
    /// is kept for the current file only; each file then sees the same answer whichever files
    /// came before it. Names inside functions stay local too: no other file asks for them.
    pub(crate) fn memo(&mut self, node: Key, fallback: impl FnOnce() -> Val) -> Val {
        if let Some(v) = self.shared.get_mut(&node) {
            if self.track && v.read_by != self.cur.number {
                v.read_by = self.cur.number;
                self.cur.reads.add(node);
            }
            return v.val.clone();
        }
        if let Some(v) = self.local.get_mut(&node) {
            if self.track && v.read_by != self.cur.number {
                v.read_by = self.cur.number;
                v.reads.iter().for_each(|&k| self.cur.reads.add(k));
            }
            self.cur.circular |= v.circular;
            return v.val.clone();
        }
        if self.busy.contains(&node) {
            self.cur.circular = true;
            self.cur.open.insert(node);
            return fallback();
        }
        let inner = self.frame();
        let outer = std::mem::replace(&mut self.cur, inner);
        self.busy.insert(node);
        let r = self.compute(node);
        self.busy.remove(&node);
        let Frame {
            reads,
            circular,
            mut open,
            ..
        } = std::mem::replace(&mut self.cur, outer);
        open.remove(&node);
        let reads = reads.done();
        let in_function = match node {
            Key::Names(s, _) => self
                .index
                .scopes
                .get(&s)
                .is_some_and(|sc| sc.kind == ScopeKind::Function),
            _ => false,
        };
        if circular || in_function {
            if self.track {
                reads.iter().for_each(|&k| self.cur.reads.add(k));
            }
            if open.is_empty() {
                // else it saw a stand-in for something still being evaluated
                let saved = if self.track {
                    reads.into()
                } else {
                    Rc::from([])
                };
                let kept = Local {
                    val: r.clone(),
                    reads: saved,
                    circular,
                    read_by: self.cur.number,
                };
                self.local.insert(node, kept);
            }
            self.cur.circular |= circular;
            self.cur.open.extend(open);
        } else {
            let kept = Shared {
                val: r.clone(),
                read_by: self.cur.number,
            };
            self.shared.insert(node, kept);
            if let Some(g) = &mut self.graph {
                g.result(node, reads, &self.strings);
                self.cur.reads.add(node);
            } else if self.track {
                for x in reads {
                    self.readers
                        .entry(x)
                        .or_default()
                        .insert(Reader::Result(node));
                }
                self.cur.reads.add(node);
            }
        }
        r
    }

    fn compute(&mut self, node: Key) -> Val {
        match node {
            Key::Canon(d) => Val::Res(self.canon_now(d)),
            Key::Member(m, n) => Val::Res(self.module_attr_now(m, n)),
            Key::Attr(c, n) => Val::Res(self.class_attr_now(c, n)),
            Key::Names(s, n) => Val::Res(self.bindings_now(s, n)),
            Key::Mro(c) => Val::Mro(self.mro_now(c)),
            _ => unreachable!("{node:?} is an input, not a result"),
        }
    }
}
