//! What evaluation reads, and evaluating each result once.

use crate::{Id, Linker};
use grasp_ir::ScopeKind;
use rustc_hash::FxHashSet;
use std::rc::Rc;

/// What evaluation reads. Inputs come straight from the IRs; results are computed and shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

/// Sorted by kind, then name, and without repeats.
pub(crate) type Types = Rc<[(Kind, Id)]>;

/// A symbol, when the expression names one, and the types of its value.
#[derive(Clone, Debug)]
pub(crate) struct Res {
    pub sym: Option<Id>,
    pub types: Types,
}

impl Res {
    pub fn nothing() -> Res {
        Res {
            sym: None,
            types: Rc::from([]),
        }
    }

    pub fn of(sym: Id, kind: Kind) -> Res {
        Res {
            types: Rc::from([(kind, sym)]),
            sym: Some(sym),
        }
    }

    /// Python's truth of the symbol: present and not empty.
    pub fn found(&self) -> bool {
        self.sym.is_some_and(|s| s != crate::EMPTY)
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

/// What the evaluation in progress has read.
#[derive(Default)]
pub(crate) struct Frame {
    pub reads: FxHashSet<Key>,
    pub circular: bool,
    pub open: FxHashSet<Key>,
}

impl Linker {
    pub(crate) fn read(&mut self, k: Key) {
        if self.track {
            self.cur.reads.insert(k);
        }
    }

    /// Sorted as Python sorts `(kind, name)` pairs, without repeats.
    pub(crate) fn types(&self, mut v: Vec<(Kind, Id)>) -> Types {
        if v.len() > 1 {
            let s = &self.strings;
            v.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| s.name(a.1).cmp(s.name(b.1))));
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
        if let Some(v) = self.shared.get(&node) {
            let v = v.clone();
            if self.track {
                self.cur.reads.insert(node);
            }
            return v;
        }
        if let Some((v, reads, circular)) = self.local.get(&node) {
            if self.track {
                self.cur.reads.extend(reads.iter().copied());
            }
            self.cur.circular |= *circular;
            return v.clone();
        }
        if self.busy.contains(&node) {
            self.cur.circular = true;
            self.cur.open.insert(node);
            return fallback();
        }
        let outer = std::mem::take(&mut self.cur);
        self.busy.insert(node);
        let r = self.compute(node);
        self.busy.remove(&node);
        let Frame {
            reads,
            circular,
            mut open,
        } = std::mem::replace(&mut self.cur, outer);
        open.remove(&node);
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
                self.cur.reads.extend(reads.iter().copied());
            }
            if open.is_empty() {
                // else it saw a stand-in for something still being evaluated
                let saved = if self.track {
                    reads.into_iter().collect()
                } else {
                    Rc::from([])
                };
                self.local.insert(node, (r.clone(), saved, circular));
            }
            self.cur.circular |= circular;
            self.cur.open.extend(open);
        } else {
            self.shared.insert(node, r.clone());
            if self.track {
                for x in reads {
                    self.readers
                        .entry(x)
                        .or_default()
                        .insert(Reader::Result(node));
                }
                self.cur.reads.insert(node);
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
