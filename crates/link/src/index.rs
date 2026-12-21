//! Where each module, scope, function and class is defined, and which of those an edit changed.

use crate::memo::Key;
use crate::{Id, Path, Strings};
use grasp_ir::{Binding, Expr, Func, Ir, ScopeKind};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeMap;
use std::rc::Rc;

/// A scope as the linker reads it: names interned, bindings shared.
#[derive(Debug, PartialEq)]
pub(crate) struct Scope {
    pub kind: ScopeKind,
    pub parent: Option<Id>,
    pub names: FxHashMap<Id, Rc<[Binding]>>,
}

/// A class's scope and its base expressions.
pub(crate) type Bases = Rc<(String, Vec<Expr>)>;

/// One file's definitions, interned once when the file is first seen.
pub(crate) struct Prep {
    module: Id,
    /// Modules written inside the file, with their glob imports.
    inline: Vec<(Id, Rc<[String]>)>,
    scopes: Vec<(Id, Rc<Scope>)>,
    funcs: Vec<(Id, Rc<Func>)>,
    /// Class bases, and the interfaces of `impl Trait for Type`, which are looked through alike.
    bases: Vec<(Id, Bases)>,
    /// Symbols the file defines, whose scope it decides when several files add to one.
    defines: FxHashSet<Id>,
}

impl Prep {
    pub fn new(ir: &Ir, strings: &mut Strings) -> Prep {
        let mut n = |s: &str| strings.get(s);
        let scopes = ir
            .scopes
            .iter()
            .map(|(name, s)| {
                let names = s
                    .names
                    .iter()
                    .map(|(k, v)| (n(k), Rc::from(v.as_slice())))
                    .collect();
                let parent = s.parent.as_deref().map(&mut n);
                (
                    n(name),
                    Rc::new(Scope {
                        kind: s.kind,
                        parent,
                        names,
                    }),
                )
            })
            .collect();
        let mut bases: Vec<(Id, Bases)> = ir
            .bases
            .iter()
            .map(|(k, b)| (n(k), Rc::new(b.clone())))
            .collect();
        for (ty, scope, trait_) in &ir.implements {
            bases.push((n(ty), Rc::new((scope.clone(), vec![trait_.clone()]))));
        }
        Prep {
            module: n(&ir.module),
            inline: ir
                .inline
                .iter()
                .map(|(m, stars)| (n(m), Rc::from(stars.as_slice())))
                .collect(),
            scopes,
            funcs: ir
                .funcs
                .iter()
                .map(|(k, f)| (n(k), Rc::new(f.clone())))
                .collect(),
            bases,
            defines: ir.defs.iter().map(|d| n(&d.sym)).collect(),
        }
    }
}

/// Each name maps to the file that defines it. `src/m.py` and `m.py` share a module name:
/// the later path wins, but both stay linkable. With `merge` (Rust, whose `impl` blocks add
/// members to a type from other files), the scopes and bases of one symbol are joined instead.
#[derive(Default)]
pub(crate) struct Index {
    pub mods: FxHashSet<Id>,
    /// A directory without `__init__.py` is still an importable namespace package.
    pub pkgs: FxHashSet<Id>,
    pub scopes: FxHashMap<Id, Rc<Scope>>,
    pub funcs: FxHashMap<Id, Rc<Func>>,
    pub bases: FxHashMap<Id, Vec<Bases>>,
    /// Module -> its glob imports, where it has any.
    pub stars: FxHashMap<Id, Rc<[String]>>,
    /// Scope -> every file that defines it.
    defined_in: FxHashMap<Id, Vec<Path>>,
}

/// True when any predicate in `wanted` requires cross-file name/type resolution.
pub fn needs_link(wanted: &FxHashSet<&str>) -> bool {
    const LINK_PREDS: [&str; 22] = [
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
        for (path, (ir, prep)) in files.iter().filter(|(_, (ir, _))| ir.error.is_none()) {
            let mut modules: Vec<(Id, String, Rc<[String]>)> = vec![(
                prep.module,
                ir.module.clone(),
                Rc::from(ir.stars.as_slice()),
            )];
            for (m, s) in &prep.inline {
                modules.push((*m, strings.name(*m).to_string(), s.clone()));
            }
            for (m, name, stars) in modules {
                ix.mods.insert(m);
                for (i, _) in name.match_indices('.') {
                    ix.pkgs.insert(strings.get(&name[..i]));
                }
                if stars.is_empty() {
                    ix.stars.remove(&m);
                } else {
                    ix.stars.insert(m, stars);
                }
            }
            for (s, scope) in &prep.scopes {
                ix.defined_in.entry(*s).or_default().push(path.clone());
                let joined = match ix.scopes.get(s) {
                    Some(old) if merge => join(old, scope, prep.defines.contains(s)),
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

    /// Move link-time maps out of `ir` straight into `self` with no `Prep` copy. Only maps
    /// that `emit` still reads for predicates in `wanted` stay in `ir`.
    pub fn insert_owned(
        &mut self,
        ir: &mut Ir,
        wanted: &FxHashSet<&str>,
        strings: &mut Strings,
        merge: bool,
    ) {
        if ir.error.is_some() {
            return;
        }
        let m = strings.get(&ir.module);
        let stars: Rc<[String]> = std::mem::take(&mut ir.stars).into();
        self.register_module(m, &ir.module, stars, strings);
        for (im, istars) in &ir.inline {
            let im_id = strings.get(im);
            self.register_module(im_id, im, Rc::from(istars.as_slice()), strings);
        }
        let defines: FxHashSet<Id> = if merge {
            ir.defs.iter().map(|d| strings.get(&d.sym)).collect()
        } else {
            FxHashSet::default()
        };
        let scopes = if ir.inline.is_empty() {
            std::mem::take(&mut ir.scopes)
        } else {
            ir.scopes.clone()
        };
        for (name, s) in scopes {
            let id = strings.get(&name);
            let names = s
                .names
                .into_iter()
                .map(|(k, v)| (strings.get(&k), Rc::from(v)))
                .collect();
            let parent = s.parent.as_deref().map(|p| strings.get(p));
            let scope = Rc::new(Scope {
                kind: s.kind,
                parent,
                names,
            });
            let joined = match self.scopes.get(&id) {
                Some(old) if merge => join(old, &scope, defines.contains(&id)),
                _ => scope,
            };
            self.scopes.insert(id, joined);
        }
        self.insert_owned_types(ir, wanted, strings, merge);
    }

    fn insert_owned_types(
        &mut self,
        ir: &mut Ir,
        wanted: &FxHashSet<&str>,
        strings: &mut Strings,
        merge: bool,
    ) {
        let keep_funcs = wanted.contains("param")
            || wanted.contains("optional")
            || wanted.contains("param_type")
            || wanted.contains("returns");
        let funcs = if keep_funcs {
            ir.funcs.clone()
        } else {
            std::mem::take(&mut ir.funcs)
        };
        for (k, f) in funcs {
            self.funcs.insert(strings.get(&k), Rc::new(f));
        }
        let mut cleared: FxHashSet<Id> = FxHashSet::default();
        let bases = if wanted.contains("base") {
            ir.bases.clone()
        } else {
            std::mem::take(&mut ir.bases)
        };
        for (k, b) in bases {
            let id = strings.get(&k);
            let list = self.bases.entry(id).or_default();
            if !merge && cleared.insert(id) {
                list.clear();
            }
            list.push(Rc::new(b));
        }
        let impls = if wanted.contains("implements") {
            ir.implements.clone()
        } else {
            std::mem::take(&mut ir.implements)
        };
        for (ty, scope, trait_) in impls {
            let id = strings.get(&ty);
            let list = self.bases.entry(id).or_default();
            if !merge && cleared.insert(id) {
                list.clear();
            }
            list.push(Rc::new((scope, vec![trait_])));
        }
    }

    fn register_module(&mut self, m: Id, name: &str, stars: Rc<[String]>, strings: &mut Strings) {
        self.mods.insert(m);
        for (i, _) in name.match_indices('.') {
            self.pkgs.insert(strings.get(&name[..i]));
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
fn join(old: &Scope, new: &Scope, defines: bool) -> Rc<Scope> {
    let (first, second) = if defines { (new, old) } else { (old, new) };
    let mut names = first.names.clone();
    for (n, bs) in &second.names {
        names
            .entry(*n)
            .and_modify(|v| *v = v.iter().chain(bs.iter()).cloned().collect())
            .or_insert_with(|| bs.clone());
    }
    Rc::new(Scope {
        kind: first.kind,
        parent: first.parent,
        names,
    })
}

/// Inputs that differ between two indexes, looking only at the parts of the changed files.
pub(crate) fn changed_inputs(parts: &[Rc<Prep>], a: &Index, b: &Index) -> Vec<Key> {
    let mut out: FxHashSet<Key> = FxHashSet::default();
    for m in a.mods.iter().filter(|m| !b.mods.contains(*m)) {
        out.insert(Key::M(*m));
    }
    for m in b.mods.iter().filter(|m| !a.mods.contains(*m)) {
        out.insert(Key::M(*m));
    }
    for m in a.pkgs.symmetric_difference(&b.pkgs) {
        out.insert(Key::M(*m));
    }
    for p in parts {
        for m in std::iter::once(&p.module).chain(p.inline.iter().map(|(m, _)| m)) {
            if a.stars.get(m) != b.stars.get(m) {
                out.insert(Key::Star(*m));
            }
        }
        for (s, _) in &p.scopes {
            let (x, y) = (a.scopes.get(s), b.scopes.get(s));
            if x.map(|x| (x.kind, &x.parent)) != y.map(|y| (y.kind, &y.parent)) {
                out.insert(Key::S(*s));
            }
            let empty = FxHashMap::default();
            let (xn, yn) = (
                x.map_or(&empty, |x| &x.names),
                y.map_or(&empty, |y| &y.names),
            );
            for n in xn.keys().chain(yn.keys()) {
                if !same_list(
                    xn.get(n).map(|v| &v[..]),
                    yn.get(n).map(|v| &v[..]),
                    same_binding,
                ) {
                    out.insert(Key::B(*s, *n));
                }
            }
        }
        for (f, _) in &p.funcs {
            let same = match (a.funcs.get(f), b.funcs.get(f)) {
                (Some(x), Some(y)) => {
                    same_opt(&x.ret, &y.ret) && x.scope == y.scope && x.prop == y.prop
                }
                _ => false,
            };
            if !same {
                out.insert(Key::F(*f));
            }
        }
        for (c, _) in &p.bases {
            let same = same_list(
                a.bases.get(c).map(|v| &v[..]),
                b.bases.get(c).map(|v| &v[..]),
                |x, y| x.0 == y.0 && same_list(Some(&x.1), Some(&y.1), same),
            );
            if !same {
                out.insert(Key::C(*c));
            }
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
    use Binding::*;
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
    use Expr::*;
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
