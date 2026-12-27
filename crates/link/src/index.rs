//! Where each module, scope, function and class is defined, and which of those an edit changed.

use crate::memo::Key;
use crate::{Binding, Expr, FileIr, Func, Id, Path, Strings};
use grasp_ir::pack::{Unpack, Unpacker, pack, unpack_with};
use grasp_ir::{Ir, ScopeKind};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeMap;
use std::rc::Rc;

/// A scope as the linker reads it.
#[derive(Debug, PartialEq)]
pub(crate) struct Scope {
    pub kind: ScopeKind,
    pub parent: Option<Id>,
    /// Each name with where its bindings are in `all`, sorted.
    names: Vec<(Id, u32, u32)>,
    all: Vec<Binding>,
}

impl Scope {
    fn new(kind: ScopeKind, parent: Option<Id>) -> Scope {
        Scope {
            kind,
            parent,
            names: vec![],
            all: vec![],
        }
    }

    /// Add a name that is not there yet; `done` once all are.
    fn add(&mut self, name: Id, bindings: impl IntoIterator<Item = Binding>) {
        let from = self.all.len() as u32;
        self.all.extend(bindings);
        self.names.push((name, from, self.all.len() as u32));
    }

    fn done(mut self) -> Scope {
        self.names.sort_unstable();
        self
    }

    fn of(s: &grasp_ir::Scope<Id>) -> Scope {
        let mut out = Scope::new(s.kind, s.parent);
        for (name, bindings) in &s.names {
            out.add(*name, bindings.iter().cloned());
        }
        out.done()
    }

    fn at(&self, name: Id) -> Option<(u32, u32)> {
        let i = self.names.binary_search_by_key(&name, |n| n.0).ok()?;
        Some((self.names[i].1, self.names[i].2))
    }

    fn slice(&self, (from, to): (u32, u32)) -> &[Binding] {
        &self.all[from as usize..to as usize]
    }

    pub fn get(&self, name: Id) -> Option<&[Binding]> {
        self.at(name).map(|at| self.slice(at))
    }
}

/// Read as a scope of the IR was written.
impl Unpack for Scope {
    fn get(u: &mut Unpacker) -> Option<Self> {
        let mut s = Scope::new(Unpack::get(u)?, Unpack::get(u)?);
        for _ in 0..u.count()? {
            let (name, from) = (Unpack::get(u)?, s.all.len() as u32);
            for _ in 0..u.count()? {
                s.all.push(Unpack::get(u)?);
            }
            s.names.push((name, from, s.all.len() as u32));
        }
        Some(s.done())
    }
}

/// A name's bindings, holding on to the scope they are in.
pub(crate) struct Bound {
    scope: Rc<Scope>,
    at: (u32, u32),
}

impl Bound {
    /// Those of `name`, if it has any.
    pub fn of(scope: &Rc<Scope>, name: Id) -> Option<Bound> {
        let at = scope.at(name).filter(|(from, to)| from < to)?;
        Some(Bound {
            scope: scope.clone(),
            at,
        })
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Binding> {
        self.scope.slice(self.at).iter()
    }
}

/// A class's scope and its base expressions.
pub(crate) type Bases = Rc<(Id, Vec<Expr>)>;

/// One file's definitions, interned once when the file is first seen.
pub(crate) struct Prep {
    pub ir: FileIr,
    scopes: Vec<(Id, Rc<Scope>)>,
    funcs: Vec<(Id, Rc<Func>)>,
    /// Class bases, and the interfaces of `impl Trait for Type`, which are looked through alike.
    bases: Vec<(Id, Bases)>,
    /// Symbols the file defines, whose scope it decides when several files add to one.
    defines: FxHashSet<Id>,
}

impl Prep {
    pub fn new(ir: &Ir, strings: &mut Strings) -> Prep {
        let ir: FileIr = unpack_with(&pack(ir), strings).expect("a pack reads back");
        let bases = ir.bases.iter().map(|(c, b)| (*c, Rc::new(b.clone())));
        let traits = ir.implements.iter();
        let traits = traits.map(|(ty, scope, x)| (*ty, Rc::new((*scope, vec![x.clone()]))));
        Prep {
            scopes: ir
                .scopes
                .iter()
                .map(|(n, s)| (*n, Rc::new(Scope::of(s))))
                .collect(),
            funcs: ir
                .funcs
                .iter()
                .map(|(n, f)| (*n, Rc::new(f.clone())))
                .collect(),
            bases: bases.chain(traits).collect(),
            defines: ir.defs.iter().map(|d| d.sym).collect(),
            ir,
        }
    }

    /// The scopes it says something about.
    pub fn scopes(&self) -> impl Iterator<Item = Id> {
        self.scopes.iter().map(|(s, _)| *s)
    }

    /// The modules it holds, with their glob imports.
    fn modules(&self) -> impl Iterator<Item = (Id, &[Id])> {
        let own = (self.ir.module, &self.ir.stars[..]);
        std::iter::once(own).chain(self.ir.inline.iter().map(|(m, s)| (*m, &s[..])))
    }
}

/// Each name maps to the file that defines it. `src/m.py` and `m.py` share a module name:
/// the later path wins, but both stay linkable. With `merge`, which `merges` decides,
/// the scopes and bases of one symbol are joined instead.
#[derive(Default)]
pub(crate) struct Index {
    pub mods: FxHashSet<Id>,
    /// A directory without `__init__.py` is still an importable namespace package.
    pub pkgs: FxHashSet<Id>,
    pub scopes: FxHashMap<Id, Rc<Scope>>,
    pub funcs: FxHashMap<Id, Rc<Func>>,
    pub bases: FxHashMap<Id, Vec<Bases>>,
    /// Module -> its glob imports, where it has any.
    pub stars: FxHashMap<Id, Rc<[Id]>>,
    /// Set when symbols are looked up as they are asked for.
    pub lazy: Option<crate::links::Lazy>,
    /// Scope -> every file that defines it.
    defined_in: FxHashMap<Id, Vec<Path>>,
}

/// True when any predicate in `wanted` requires cross-file name/type resolution.
pub fn needs_link(wanted: &FxHashSet<&str>) -> bool {
    const LINK_PREDS: [&str; 25] = [
        "var_type",
        "value",
        "implements",
        "base",
        "param_type",
        "decorated",
        "alias",
        "raises",
        "compares",
        "ref",
        "param_ref",
        "target",
        "unresolved",
        "chain",
        "on",
        "receiver",
        "arg",
        "returns",
        "field_type",
        "catches",
        "dispatch",
        "flow",
        "redirect",
        "element",
        "attribute",
    ];
    LINK_PREDS.iter().any(|p| wanted.contains(p))
}

impl Index {
    pub fn build(
        files: &BTreeMap<Path, (Rc<Ir>, Rc<Prep>)>,
        strings: &mut Strings,
        merge: bool,
    ) -> Index {
        let mut ix = Index::default();
        for (path, (_, prep)) in files.iter().filter(|(_, (ir, _))| ir.error.is_none()) {
            for (m, stars) in prep.modules() {
                ix.register_module(m, stars.into(), strings);
            }
            for (s, scope) in &prep.scopes {
                ix.defined_in.entry(*s).or_default().push(path.clone());
                let joined = match ix.scopes.get(s) {
                    Some(old) if merge => Rc::new(join(old, scope, prep.defines.contains(s))),
                    _ => scope.clone(),
                };
                ix.scopes.insert(*s, joined);
            }
            ix.funcs.extend(prep.funcs.iter().cloned());
            for (c, b) in &prep.bases {
                let list = ix.bases.entry(*c).or_default();
                if !merge {
                    list.clear();
                }
                list.push(b.clone());
            }
        }
        ix
    }

    pub fn register_module(&mut self, m: Id, stars: Rc<[Id]>, strings: &mut Strings) {
        self.mods.insert(m);
        let mut below = m;
        while let Some((package, _)) = strings.parts(below, '.')
            && self.pkgs.insert(package)
        {
            below = package;
        }
        if stars.is_empty() {
            self.stars.remove(&m);
        } else {
            self.stars.insert(m, stars);
        }
    }

    pub fn scope_files(&self, s: Id) -> &[Path] {
        self.defined_in.get(&s).map_or(&[], |v| v.as_slice())
    }
}

/// One scope with the names of another added; `defines`: the other's file defines it, so its
/// kind and parent are the scope's.
pub(crate) fn join(old: &Scope, new: &Scope, defines: bool) -> Scope {
    let (first, second) = if defines { (new, old) } else { (old, new) };
    let mut out = Scope::new(first.kind, first.parent);
    for &(n, from, to) in &first.names {
        let more = second.get(n).unwrap_or_default();
        out.add(n, first.slice((from, to)).iter().chain(more).cloned());
    }
    for &(n, from, to) in &second.names {
        if first.at(n).is_none() {
            out.add(n, second.slice((from, to)).iter().cloned());
        }
    }
    out.done()
}

/// Every name one of `parts` says something about.
pub(crate) fn part_names(parts: &[Rc<Prep>]) -> FxHashSet<Id> {
    let mut out = FxHashSet::default();
    for p in parts {
        out.extend(p.modules().map(|(m, _)| m));
        out.extend(p.scopes.iter().map(|(s, _)| *s));
        out.extend(p.funcs.iter().map(|(f, _)| *f));
        out.extend(p.bases.iter().map(|(c, _)| *c));
    }
    out
}

/// Inputs that differ between two indexes, which can only be about `names` or which modules
/// there are.
pub(crate) fn changed_inputs(names: &FxHashSet<Id>, a: &Index, b: &Index) -> Vec<Key> {
    let mut out: FxHashSet<Key> = FxHashSet::default();
    out.extend(a.mods.symmetric_difference(&b.mods).map(|m| Key::M(*m)));
    out.extend(a.pkgs.symmetric_difference(&b.pkgs).map(|m| Key::M(*m)));
    for s in names {
        if a.stars.get(s) != b.stars.get(s) {
            out.insert(Key::Star(*s));
        }
        let (x, y) = (a.scopes.get(s), b.scopes.get(s));
        if x.map(|x| (x.kind, x.parent)) != y.map(|y| (y.kind, y.parent)) {
            out.insert(Key::S(*s));
        }
        for (n, ..) in x.into_iter().chain(y).flat_map(|s| &s.names) {
            let (v, w) = (x.and_then(|x| x.get(*n)), y.and_then(|y| y.get(*n)));
            if !same_list(v, w, same_binding) {
                out.insert(Key::B(*s, *n));
            }
        }
        let same_func = match (a.funcs.get(s), b.funcs.get(s)) {
            (Some(x), Some(y)) => {
                same_opt(&x.ret, &y.ret) && x.scope == y.scope && x.prop == y.prop
            }
            (None, None) => true,
            _ => false,
        };
        if !same_func {
            out.insert(Key::F(*s));
        }
        let same_bases = same_list(
            a.bases.get(s).map(|v| &v[..]),
            b.bases.get(s).map(|v| &v[..]),
            |x, y| x.0 == y.0 && same_list(Some(&x.1), Some(&y.1), same),
        );
        if !same_bases {
            out.insert(Key::C(*s));
        }
    }
    out.into_iter().collect()
}

fn same_list<T>(a: Option<&[T]>, b: Option<&[T]>, eq: fn(&T, &T) -> bool) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| eq(x, y)),
        (None, None) => true,
        _ => false,
    }
}

fn same_opt(a: &Option<Expr>, b: &Option<Expr>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn same_binding(a: &Binding, b: &Binding) -> bool {
    use grasp_ir::Binding::*;
    match (a, b) {
        (
            Var {
                kind,
                sym,
                value,
                ann,
                scope,
            },
            Var {
                kind: k2,
                sym: s2,
                value: v2,
                ann: a2,
                scope: sc2,
            },
        ) => kind == k2 && sym == s2 && same(value, v2) && same_opt(ann, a2) && scope == sc2,
        (
            Param {
                sym,
                ann,
                outer,
                role,
            },
            Param {
                sym: s2,
                ann: a2,
                outer: o2,
                role: r2,
            },
        ) => sym == s2 && same_opt(ann, a2) && outer == o2 && role == r2,
        _ => a == b,
    }
}

/// Equal but for call positions: other files never see them, so moving a line changes nothing
/// for them.
pub(crate) fn same(a: &Expr, b: &Expr) -> bool {
    use grasp_ir::Expr::*;
    let all =
        |x: &[Expr], y: &[Expr]| x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q));
    match (a, b) {
        (Call(f, ..), Call(g, ..)) => same(f, g),
        (Attr(x, n), Attr(y, m)) => n == m && same(x, y),
        (Sub(x, i), Sub(y, j)) => same(x, y) && same(i, j),
        (Union(x), Union(y)) | (List(x), List(y)) | (FStr(x), FStr(y)) => all(x, y),
        (Dict(x), Dict(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|((k1, v1), (k2, v2))| same(v1, v2) && same_opt(k1, k2))
        }
        _ => a == b,
    }
}
