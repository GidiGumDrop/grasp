//! Name resolution: every evaluator returns a `Res`, a symbol when there is one and the types
//! of the value. Reads of the IRs go through `bound`, `scope`, `func`, `is_module` and
//! `stars`, so what a result depends on is recorded. Names are interned before they are looked
//! up, so lookups hash addresses, not text.

use crate::memo::{Key, Kind, Res, Types, Val};
use crate::tables::BUILTINS;
use crate::{EMPTY, Id, Linker};
use grasp_ir::{Binding, Expr, Func, ScopeKind, VarKind};
use std::rc::Rc;

const YIELDS: [&str; 10] = [
    "AsyncGenerator",
    "Generator",
    "AsyncIterator",
    "Iterator",
    "AsyncIterable",
    "Iterable",
    "AbstractAsyncContextManager",
    "AbstractContextManager",
    "AsyncContextManager",
    "ContextManager",
];

fn last(s: &str) -> &str {
    s.rsplit('.').next().unwrap_or(s)
}

pub(crate) fn none() -> Types {
    Rc::from([])
}

impl Linker {
    // -- inputs -------------------------------------------------------------

    /// A name's bindings in `scope`, if it has any.
    pub(crate) fn bound(&mut self, scope: Id, name: Id) -> Option<Rc<[Binding]>> {
        self.read(Key::B(scope, name));
        let b = self.index.scopes.get(&scope)?.names.get(&name)?;
        (!b.is_empty()).then(|| b.clone())
    }

    pub(crate) fn scope(&mut self, s: Id) -> Option<(ScopeKind, Option<Id>)> {
        self.read(Key::S(s));
        let sc = self.index.scopes.get(&s)?;
        Some((sc.kind, sc.parent))
    }

    /// Function `sym`, if it is one.
    pub(crate) fn func(&mut self, sym: Option<Id>) -> Option<Rc<Func>> {
        let sym = sym?;
        self.read(Key::F(sym));
        self.index.funcs.get(&sym).cloned()
    }

    fn is_module(&mut self, m: Id) -> bool {
        self.read(Key::M(m));
        self.index.mods.contains(&m)
    }

    /// The glob imports of module `m`, when it has any.
    fn stars(&mut self, m: Id) -> Option<Rc<[String]>> {
        self.read(Key::Star(m));
        self.index.stars.get(&m).cloned()
    }

    pub(crate) fn is_func(&self, sym: Id) -> bool {
        self.index.funcs.contains_key(&sym)
    }

    /// Each element of `sets`, once.
    pub(crate) fn union(&self, sets: impl IntoIterator<Item = Types>) -> Types {
        let all: Vec<(Kind, Id)> = sets.into_iter().flat_map(|t| t.to_vec()).collect();
        self.types(all)
    }

    // -- names ------------------------------------------------------------------

    /// Follow imports and re-exports to the defining symbol.
    pub(crate) fn canon(&mut self, dotted: Id) -> Res {
        self.memo(Key::Canon(dotted), || Val::Res(Res::nothing()))
            .res()
    }

    pub(crate) fn canon_now(&mut self, dotted: Id) -> Res {
        let text: String = self.name(dotted).to_string();
        let mut end = text.len();
        loop {
            let prefix = &text[..end];
            if let Some(&m) = self.strings.ids.get(prefix)
                && self.is_module(m)
            {
                let rest = &text[end..];
                if rest.is_empty() {
                    return Res::of(m, Kind::Mod);
                }
                let mut parts = rest.trim_start_matches('.').split('.');
                let first = self.sym(parts.next().unwrap_or(""));
                let mut r = self.module_attr(m, first);
                for a in parts {
                    let a = self.sym(a);
                    r = self.attr(&r, a);
                }
                return r;
            }
            let Some(pos) = prefix.rfind('.') else {
                break;
            };
            end = pos;
        }
        let kind = if self.index.pkgs.contains(&dotted) {
            Kind::Mod
        } else {
            Kind::Ext
        };
        Res::of(dotted, kind)
    }

    fn module_attr(&mut self, m: Id, name: Id) -> Res {
        self.memo(Key::Member(m, name), || Val::Res(Res::nothing()))
            .res()
    }

    fn dotted_existing(&self, a: Id, b: Id) -> Option<Id> {
        let mut s =
            String::with_capacity(self.strings.name(a).len() + 1 + self.strings.name(b).len());
        s.push_str(self.strings.name(a));
        s.push('.');
        s.push_str(self.strings.name(b));
        self.strings.ids.get(s.as_str()).copied()
    }

    fn dotted(&mut self, a: Id, b: Id) -> Id {
        let s = format!("{}.{}", self.strings.name(a), self.strings.name(b));
        self.sym(&s)
    }

    pub(crate) fn module_attr_now(&mut self, m: Id, name: Id) -> Res {
        let mut ext_fallback: Option<Id> = None;
        if self.is_module(m) {
            if self.bound(m, name).is_some() {
                return self.bindings(m, name);
            }
            if let Some(stars) = self.stars(m) {
                for star in stars.iter() {
                    let star = self.sym(star);
                    if self.is_module(star) {
                        let r = self.module_attr(star, name);
                        if r.found() {
                            return r;
                        }
                    } else if ext_fallback.is_none() {
                        ext_fallback = Some(star);
                    }
                }
            }
        }
        if let Some(sub) = self.dotted_existing(m, name)
            && (self.is_module(sub) || self.index.pkgs.contains(&sub))
        {
            return self.canon(sub);
        }
        if let Some(star) = ext_fallback {
            let d = self.dotted(star, name);
            return self.canon(d);
        }
        Res::nothing()
    }

    pub(crate) fn lookup(&mut self, name: Id, scope: Id) -> Res {
        let mut s = Some(scope);
        while let Some(cur) = s.filter(|&s| s != EMPTY) {
            let Some((kind, parent)) = self.scope(cur) else {
                break;
            };
            if self.bound(cur, name).is_some() && (kind != ScopeKind::Class || cur == scope) {
                return self.bindings(cur, name);
            }
            if kind == ScopeKind::Module {
                let r = if self.stars(cur).is_some() {
                    self.module_attr(cur, name)
                } else {
                    Res::nothing()
                };
                if r.found() {
                    return r;
                }
            }
            s = parent;
        }
        let text = self.name(name);
        if self.lang == "python" && BUILTINS.binary_search(&&*text).is_ok() {
            let b = self.sym(&format!("builtins.{text}"));
            return Res::of(b, Kind::Ext);
        }
        Res::nothing()
    }

    /// What a name bound in `scope` resolves to; the caller has seen it bound.
    fn bindings(&mut self, scope: Id, name: Id) -> Res {
        self.memo(Key::Names(scope, name), || Val::Res(Res::nothing()))
            .res()
    }

    pub(crate) fn bindings_now(&mut self, scope: Id, name: Id) -> Res {
        self.read(Key::B(scope, name));
        let Some(bs) = self
            .index
            .scopes
            .get(&scope)
            .and_then(|s| s.names.get(&name))
            .cloned()
        else {
            return Res::nothing();
        };
        let rs: Vec<Res> = bs.iter().map(|b| self.binding(b)).collect();
        let sym = rs.first().and_then(|r| r.sym);
        Res {
            sym,
            types: self.union(rs.into_iter().map(|r| r.types)),
        }
    }

    fn binding(&mut self, b: &Binding) -> Res {
        match b {
            Binding::Def(sym) => {
                let s = self.sym(sym);
                self.read(Key::C(s));
                if self.index.bases.contains_key(&s) {
                    Res::of(s, Kind::Cls)
                } else {
                    Res {
                        sym: Some(s),
                        types: none(),
                    }
                }
            }
            Binding::Import(dotted) => {
                let d = self.sym(dotted);
                self.canon(d)
            }
            Binding::Param {
                sym,
                ann,
                outer,
                role,
            } => {
                let s = self.sym(sym);
                if let Some(role) = role.filter(|r| !r.is_empty()) {
                    let cls = self.sym(sym.rsplitn(3, '.').last().unwrap_or(sym));
                    let kind = if role == "self" {
                        Kind::Inst
                    } else {
                        Kind::Cls
                    };
                    return Res {
                        sym: Some(s),
                        types: Rc::from([(kind, cls)]),
                    };
                }
                let outer = self.sym(outer);
                let types = self.ann(ann.as_ref(), outer, 0);
                Res {
                    sym: Some(s),
                    types,
                }
            }
            Binding::Var {
                kind: VarKind::Ctx,
                sym,
                value,
                scope,
                ..
            } => {
                let scope = self.sym(scope);
                let types = self.entered(value, scope);
                Res {
                    sym: Some(self.sym(sym)),
                    types,
                }
            }
            Binding::Var {
                sym,
                value,
                ann,
                scope,
                ..
            } => {
                let scope = self.sym(scope);
                let types = match ann {
                    Some(a) => self.ann(Some(a), scope, 0),
                    None => self.ev(value, scope).types,
                };
                Res {
                    sym: Some(self.sym(sym)),
                    types,
                }
            }
        }
    }

    /// The type bound by `with x as name`.
    fn entered(&mut self, x: &Expr, scope: Id) -> Types {
        if let Expr::Call(f, ..) = x {
            let callee = self.ev(f, scope).sym;
            if let Some(fd) = self.func(callee)
                && let Some(Expr::Sub(inner, index)) = &fd.ret
            {
                let fscope = self.sym(&fd.scope);
                let base = self.ev(inner, fscope).sym.map(|b| self.name(b));
                if YIELDS.contains(&last(base.as_deref().unwrap_or(""))) {
                    let first = match &**index {
                        Expr::List(xs) => xs.first(),
                        other => Some(other),
                    };
                    return self.ann(first, fscope, 0);
                }
            }
        }
        self.ev(x, scope).types
    }

    fn mro(&mut self, cls: Id) -> Rc<[Id]> {
        self.memo(Key::Mro(cls), move || Val::Mro(Rc::from([cls])))
            .mro()
    }

    pub(crate) fn mro_now(&mut self, cls: Id) -> Rc<[Id]> {
        self.read(Key::C(cls));
        let mut out = vec![cls];
        for b in self.index.bases.get(&cls).cloned().unwrap_or_default() {
            let scope = self.sym(&b.0);
            for x in &b.1 {
                for &(kind, sym) in self.ev(x, scope).types.iter() {
                    if matches!(kind, Kind::Cls | Kind::Ext) {
                        for &c in self.mro(sym).iter() {
                            if !out.contains(&c) {
                                out.push(c);
                            }
                        }
                    }
                }
            }
        }
        out.into()
    }

    pub(crate) fn attr(&mut self, r: &Res, name: Id) -> Res {
        let mut out: Option<Id> = None;
        let mut found = vec![];
        for &(kind, t) in r.types.iter() {
            let x = match kind {
                Kind::Mod => self.module_attr(t, name),
                Kind::Ext => Res::of(self.dotted(t, name), Kind::Ext),
                _ => self.class_attr(t, name),
            };
            if !out.is_some_and(|s| s != EMPTY) {
                out = x.sym;
            }
            found.extend(x.types.iter().copied());
        }
        Res {
            sym: out,
            types: self.types(found),
        }
    }

    fn class_attr(&mut self, cls: Id, name: Id) -> Res {
        self.memo(Key::Attr(cls, name), || Val::Res(Res::nothing()))
            .res()
    }

    pub(crate) fn class_attr_now(&mut self, cls: Id, name: Id) -> Res {
        let mut external: Option<Id> = None;
        for &c in self.mro(cls).iter() {
            if self.scope(c).is_some() {
                if self.bound(c, name).is_some() {
                    let r = self.bindings(c, name);
                    if let Some(fd) = self.func(r.sym)
                        && fd.prop
                        && fd.ret.is_some()
                    {
                        let fscope = self.sym(&fd.scope);
                        let types = self.ann(fd.ret.as_ref(), fscope, 0);
                        return Res { sym: r.sym, types };
                    }
                    return r;
                }
            } else if external.is_none() && !self.strings.name(c).starts_with("typing.") {
                external = Some(c);
            }
        }
        match external {
            Some(e) => Res {
                sym: Some(self.dotted(e, name)),
                types: none(),
            },
            None => Res::nothing(),
        }
    }

    pub(crate) fn ev(&mut self, x: &Expr, scope: Id) -> Res {
        match x {
            Expr::Name(n) => {
                let n = self.sym(n);
                self.lookup(n, scope)
            }
            Expr::Attr(inner, n) => {
                let r = self.ev(inner, scope);
                let n = self.sym(n);
                self.attr(&r, n)
            }
            Expr::Call(f, ..) => Res {
                sym: None,
                types: self.returned(f, scope),
            },
            Expr::Sub(inner, _) => {
                let r = self.ev(inner, scope);
                let kept = r
                    .types
                    .iter()
                    .filter(|(k, _)| matches!(k, Kind::Cls | Kind::Ext))
                    .copied();
                Res {
                    sym: r.sym,
                    types: kept.collect::<Vec<_>>().into(),
                }
            }
            Expr::Union(xs) => {
                let all: Vec<Types> = xs.iter().map(|i| self.ev(i, scope).types).collect();
                Res {
                    sym: None,
                    types: self.union(all),
                }
            }
            _ => Res::nothing(),
        }
    }

    fn returned(&mut self, func: &Expr, scope: Id) -> Types {
        let r = self.ev(func, scope);
        if let Some(fd) = self.func(r.sym) {
            let Some(ret) = &fd.ret else { return none() };
            let is_self = matches!(ret, Expr::Name(n) if n == "Self" || n == "Self ");
            if let (true, Expr::Attr(recv, _)) = (is_self, func) {
                let t = self.ev(recv, scope).types;
                let insts = t
                    .iter()
                    .filter(|(k, _)| matches!(k, Kind::Inst | Kind::Cls));
                return self.types(insts.map(|&(_, t)| (Kind::Inst, t)).collect());
            }
            let fscope = self.sym(&fd.scope);
            return self.ann(Some(ret), fscope, 0);
        }
        let mut out = vec![];
        let call = self.sym("__call__");
        for &(kind, t) in r.types.iter() {
            let upper = last(self.strings.name(t))
                .chars()
                .next()
                .is_some_and(char::is_uppercase);
            if kind == Kind::Cls || (kind == Kind::Ext && upper) {
                out.push((Kind::Inst, t));
            } else if kind == Kind::Inst {
                let c = self.class_attr(t, call).sym;
                if let Some(g) = self.func(c)
                    && g.ret.is_some()
                {
                    let gscope = self.sym(&g.scope);
                    out.extend(self.ann(g.ret.as_ref(), gscope, 0).iter().copied());
                }
            }
        }
        self.types(out)
    }
}
