//! Name resolution: every evaluator returns a `Res`, a symbol when there is one and the types
//! of the value. Reads of the IRs go through `bound`, `scope`, `func`, `is_module` and
//! `stars`, so what a result depends on is recorded. Names are interned before they are looked
//! up, so lookups hash addresses, not text.

use crate::index::Bound;
use crate::memo::{Key, Kind, Res, Types, Val};
use crate::tables::BUILTINS;
use crate::{Binding, EMPTY, Expr, Func, Id, Linker};
use grasp_ir::{ScopeKind, VarKind};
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

impl Linker {
    // -- inputs -------------------------------------------------------------

    /// A name's bindings in `scope`, if it has any.
    pub(crate) fn bound(&mut self, scope: Id, name: Id) -> Option<Bound> {
        self.read(Key::B(scope, name));
        self.index.need(scope, &mut self.strings);
        Bound::of(self.index.scopes.get(&scope)?, name)
    }

    pub(crate) fn scope(&mut self, s: Id) -> Option<(ScopeKind, Option<Id>)> {
        self.read(Key::S(s));
        self.index.need(s, &mut self.strings);
        let sc = self.index.scopes.get(&s)?;
        Some((sc.kind, sc.parent))
    }

    /// Function `sym`, if it is one.
    pub(crate) fn func(&mut self, sym: Option<Id>) -> Option<Rc<Func>> {
        let sym = sym?;
        self.read(Key::F(sym));
        self.index.need(sym, &mut self.strings);
        self.index.funcs.get(&sym).cloned()
    }

    pub(crate) fn is_module(&mut self, m: Id) -> bool {
        self.read(Key::M(m));
        self.index.mods.contains(&m)
    }

    /// The glob imports of module `m`, when it has any.
    fn stars(&mut self, m: Id) -> Option<Rc<[Id]>> {
        self.read(Key::Star(m));
        self.index.stars.get(&m).cloned()
    }

    pub(crate) fn is_func(&mut self, sym: Id) -> bool {
        self.index.need(sym, &mut self.strings);
        self.index.funcs.contains_key(&sym)
    }

    /// Each element of `sets`, once.
    pub(crate) fn union(&self, sets: impl IntoIterator<Item = Types>) -> Types {
        let mut sets = sets.into_iter().filter(|t| !t.is_empty());
        let Some(first) = sets.next() else {
            return Types::None;
        };
        let Some(second) = sets.next() else {
            return first;
        };
        let mut all = [&first[..], &second[..]].concat();
        sets.for_each(|t| all.extend_from_slice(&t));
        self.types(all)
    }

    // -- names ------------------------------------------------------------------

    /// Follow imports and re-exports to the defining symbol.
    pub(crate) fn canon(&mut self, dotted: Id) -> Res {
        self.memo(Key::Canon(dotted), || Val::Res(Res::nothing()))
            .res()
    }

    pub(crate) fn canon_now(&mut self, dotted: Id) -> Res {
        // The longest prefix that is a module, and the names after it, last first.
        let (mut m, mut rest) = (dotted, vec![]);
        while !self.is_module(m) {
            let Some((prefix, name)) = self.strings.parts(m, '.') else {
                let known = self.index.pkgs.contains(&dotted);
                return Res::of(dotted, if known { Kind::Mod } else { Kind::Ext });
            };
            rest.push(name);
            m = prefix;
        }
        if rest.is_empty() {
            return Res::of(m, Kind::Mod);
        }
        while rest.last() == Some(&EMPTY) {
            rest.pop();
        }
        let first = rest.pop().unwrap_or(EMPTY);
        let mut r = self.module_attr(m, first);
        while let Some(name) = rest.pop() {
            r = self.attr(&r, name);
        }
        r
    }

    fn module_attr(&mut self, m: Id, name: Id) -> Res {
        self.memo(Key::Member(m, name), || Val::Res(Res::nothing()))
            .res()
    }

    fn dotted(&mut self, a: Id, b: Id) -> Id {
        self.strings.joined(a, '.', b)
    }

    pub(crate) fn module_attr_now(&mut self, m: Id, name: Id) -> Res {
        let mut ext_fallback: Option<Id> = None;
        if self.is_module(m) {
            if self.bound(m, name).is_some() {
                return self.bindings(m, name);
            }
            if let Some(stars) = self.stars(m) {
                for &star in stars.iter() {
                    if self.is_module(star) {
                        let r = self.module_attr(star, name);
                        if r.named().is_some() {
                            return r;
                        }
                    } else if ext_fallback.is_none() && self.lang != "bash" {
                        ext_fallback = Some(star);
                    }
                }
            }
        }
        let sub = self.dotted(m, name);
        if self.is_module(sub) || self.index.pkgs.contains(&sub) {
            return self.canon(sub);
        }
        if let Some(star) = ext_fallback {
            let d = self.dotted(star, name);
            return self.canon(d);
        }
        Res::nothing()
    }

    /// What a name means in `scope`.
    pub(crate) fn lookup(&mut self, name: Id, scope: Id) -> Res {
        // A file asks for few names many times. While no result is being computed, what it
        // read the first time is recorded for the file already.
        if !self.busy.is_empty() {
            return self.lookup_now(name, scope);
        }
        if let Some(r) = self.looked_up.get(&(scope, name)) {
            return r.clone();
        }
        let r = self.lookup_now(name, scope);
        self.looked_up.insert((scope, name), r.clone());
        r
    }

    fn lookup_now(&mut self, name: Id, scope: Id) -> Res {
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
                if r.named().is_some() {
                    return r;
                }
            }
            s = parent;
        }
        if self.lang == "python"
            && let Some(b) = self.builtin(name)
        {
            return Res::of(b, Kind::Ext);
        }
        if self.lang == "bash" {
            return self.outside(name);
        }
        Res::nothing()
    }

    /// `builtins.x` for a name `x` Python has without an import.
    fn builtin(&mut self, name: Id) -> Option<Id> {
        if let Some(&b) = self.builtins.get(&name) {
            return b;
        }
        let known = BUILTINS.binary_search(&self.name(name)).is_ok();
        let b = known.then(|| {
            let module = self.sym("builtins");
            self.dotted(module, name)
        });
        self.builtins.insert(name, b);
        b
    }

    /// What a name bound in `scope` resolves to; the caller has seen it bound.
    fn bindings(&mut self, scope: Id, name: Id) -> Res {
        self.memo(Key::Names(scope, name), || Val::Res(Res::nothing()))
            .res()
    }

    pub(crate) fn bindings_now(&mut self, scope: Id, name: Id) -> Res {
        self.read(Key::B(scope, name));
        let scope = self.index.scopes.get(&scope);
        let Some(bs) = scope.and_then(|s| Bound::of(s, name)) else {
            return Res::nothing();
        };
        let mut rs: Vec<Res> = bs.iter().map(|b| self.binding(b)).collect();
        if rs.len() == 1 {
            return rs.remove(0);
        }
        let sym = rs.first().and_then(|r| r.sym);
        Res {
            sym,
            types: self.union(rs.into_iter().map(|r| r.types)),
        }
    }

    fn binding(&mut self, b: &Binding) -> Res {
        match b {
            Binding::Def(s) => {
                let s = *s;
                self.read(Key::C(s));
                self.index.need(s, &mut self.strings);
                if self.index.bases.contains_key(&s) {
                    Res::of(s, Kind::Cls)
                } else {
                    Res {
                        sym: Some(s),
                        types: Types::None,
                    }
                }
            }
            Binding::Import(dotted) => self.canon(*dotted),
            Binding::Param {
                sym,
                ann,
                outer,
                role,
            } => {
                let s = *sym;
                if let Some(role) = role.filter(|r| !r.is_empty()) {
                    // A method's parameter is `Class.method.name`.
                    let method = self.strings.parts(s, '.').map_or(s, |x| x.0);
                    let cls = self.strings.parts(method, '.').map_or(method, |x| x.0);
                    let kind = if role == "self" {
                        Kind::Inst
                    } else {
                        Kind::Cls
                    };
                    return Res {
                        sym: Some(s),
                        types: Types::One((kind, cls)),
                    };
                }
                let types = self.ann(ann.as_ref(), *outer, 0);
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
                let types = self.entered(value, *scope);
                Res {
                    sym: Some(*sym),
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
                let types = match ann {
                    Some(a) => self.ann(Some(a), *scope, 0),
                    None => self.ev(value, *scope).types,
                };
                Res {
                    sym: Some(*sym),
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
                let fscope = fd.scope;
                let base = self.ev(inner, fscope).sym.unwrap_or(EMPTY);
                if YIELDS.contains(&last(self.name(base))) {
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
        self.index.need(cls, &mut self.strings);
        let mut out = vec![cls];
        for b in self.index.bases.get(&cls).cloned().unwrap_or_default() {
            let scope = b.0;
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
        if let [(kind, t)] = r.types[..] {
            return self.attr_of(kind, t, name);
        }
        let mut out: Option<Id> = None;
        let mut found = vec![];
        for &(kind, t) in r.types.iter() {
            let x = self.attr_of(kind, t, name);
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

    fn attr_of(&mut self, kind: Kind, t: Id, name: Id) -> Res {
        match kind {
            Kind::Mod => self.module_attr(t, name),
            Kind::Ext => Res::of(self.dotted(t, name), Kind::Ext),
            _ => self.class_attr(t, name),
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
                        let fscope = fd.scope;
                        let types = self.ann(fd.ret.as_ref(), fscope, 0);
                        return Res { sym: r.sym, types };
                    }
                    return r;
                }
            } else if external.is_none() && !self.name(c).starts_with("typing.") {
                external = Some(c);
            }
        }
        match external {
            Some(e) => Res {
                sym: Some(self.dotted(e, name)),
                types: Types::None,
            },
            None => Res::nothing(),
        }
    }

    pub(crate) fn ev(&mut self, x: &Expr, scope: Id) -> Res {
        match x {
            Expr::Name(n) => self.lookup(*n, scope),
            Expr::Attr(inner, n) => {
                let r = self.ev(inner, scope);
                self.attr(&r, *n)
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
            let Some(ret) = &fd.ret else {
                return Types::None;
            };
            let is_self = matches!(ret, Expr::Name(n) if matches!(self.name(*n), "Self" | "Self "));
            if let (true, Expr::Attr(recv, _)) = (is_self, func) {
                let t = self.ev(recv, scope).types;
                let insts = t
                    .iter()
                    .filter(|(k, _)| matches!(k, Kind::Inst | Kind::Cls));
                return self.types(insts.map(|&(_, t)| (Kind::Inst, t)).collect());
            }
            let fscope = fd.scope;
            return self.ann(Some(ret), fscope, 0);
        }
        let mut out = vec![];
        let call = self.sym("__call__");
        for &(kind, t) in r.types.iter() {
            let upper = last(self.name(t))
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
                    let gscope = g.scope;
                    out.extend(self.ann(g.ret.as_ref(), gscope, 0).iter().copied());
                }
            }
        }
        self.types(out)
    }
}
