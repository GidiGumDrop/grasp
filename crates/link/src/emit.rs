//! The fact schema, and how one file's IR becomes facts once the linker can resolve names.
//! Every function reads the linker only through its resolving methods, so what a file's facts
//! depend on is recorded.

use crate::memo::Kind;
use crate::names::q;
use crate::schema::CALL_FACTS;
use crate::values::{origins, values};
use crate::{A, Id, Linker};
use grasp_ir::{ArgKey, Binding, Expr, Ir, VarKind};
use rustc_hash::FxHashSet;
use std::collections::BTreeSet;

/// One file's facts and what they need: the predicates wanted, the file's quoted path, and sink.
pub(crate) struct Out<'w> {
    wanted: &'w FxHashSet<&'w str>,
    path: String,
    sink: &'w mut dyn FnMut(&'static str, &[A]),
}

impl Out<'_> {
    pub(crate) fn w(&self, pred: &str) -> bool {
        self.wanted.contains(pred)
    }

    pub(crate) fn any(&self, preds: &[&str]) -> bool {
        preds.iter().any(|p| self.wanted.contains(p))
    }

    pub(crate) fn at(&self, line: u32, n: u32) -> String {
        format!("at({},{line},{n})", self.path)
    }

    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    pub(crate) fn push(&mut self, pred: &'static str, args: &[A]) {
        if self.wanted.contains(pred) {
            (self.sink)(pred, args);
        }
    }
}

/// Stream every wanted fact one file gives directly to `sink`.
pub(crate) fn file_facts(
    lk: &mut Linker,
    ir: &Ir,
    wanted: &FxHashSet<&str>,
    sink: &mut dyn FnMut(&'static str, &[A]),
) {
    let mut o = Out {
        wanted,
        path: q(&ir.path),
        sink,
    };
    if ir.error.is_some() {
        let p = o.path.clone();
        o.push("parse_error", &[A::R(&p)]);
        return;
    }
    module_facts(&mut o, ir);
    if o.any(&[
        "def",
        "named",
        "member",
        "visibility",
        "var_type",
        "value",
        "implements",
        "base",
    ]) {
        def_facts(lk, &mut o, ir);
    }
    if o.any(&["optional", "param", "param_type", "decorated"]) {
        function_facts(lk, &mut o, ir);
    }
    if o.any(&["imports", "import_source", "alias"]) {
        import_facts(lk, &mut o, ir);
    }
    if o.any(&["raises", "compares", "access", "body", "ref", "param_ref"]) {
        body_facts(lk, &mut o, ir);
    }
    if o.any(&["test", "asserts"]) {
        test_facts(&mut o, ir);
    }
    crate::relations::emit(lk, &mut o, ir);
    if o.any(&CALL_FACTS) {
        call_facts(lk, &mut o, ir);
    }
}

fn module_facts(o: &mut Out, ir: &Ir) {
    let p = o.path.clone();
    if o.w("lines") {
        o.push("lines", &[A::Q(&ir.module), A::R(&ir.lines.to_string())]);
    }
    for m in std::iter::once(&ir.module).chain(ir.inline.keys()) {
        o.push("module", &[A::Q(m), A::R(&p), A::R(ir.lang)]);
        let parts: Vec<&str> = m.split('.').collect();
        if o.w("within") {
            for i in 1..=parts.len() {
                o.push("within", &[A::Q(m), A::Q(&parts[..i].join("."))]);
            }
        }
        if o.w("segment") {
            for s in parts.iter().collect::<BTreeSet<_>>() {
                o.push("segment", &[A::Q(m), A::Q(s)]);
            }
        }
    }
}

/// The module a scope is in: the file's, or one written inside it.
fn module_of<'a>(ir: &'a Ir, mut scope: &'a str) -> &'a str {
    if ir.inline.is_empty() {
        return &ir.module;
    }
    while let Some(s) = ir.scopes.get(scope) {
        match (s.kind, &s.parent) {
            (grasp_ir::ScopeKind::Module, _) => return scope,
            (_, Some(p)) => scope = p,
            (_, None) => break,
        }
    }
    &ir.module
}

fn last(s: &str) -> &str {
    s.rsplit('.').next().unwrap_or(s)
}

/// Definitions, with the types and values of variables, and class bases.
fn def_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    let p = o.path.clone();
    for (sym, v) in &ir.visibility {
        o.push("visibility", &[A::Q(sym), A::R(v)]);
    }
    for d in &ir.defs {
        let m = module_of(ir, &d.scope);
        let sym = d.sym.as_str();
        o.push(
            "def",
            &[A::Q(sym), A::R(d.kind), A::Q(m), A::At(&p, d.line, 0)],
        );
        o.push("named", &[A::Q(sym), A::Q(last(sym))]);
        o.push("member", &[A::Q(sym), A::Q(&d.scope)]);
        let variable = matches!(d.kind, "variable" | "constant");
        if variable && o.w("var_type") {
            let (scope, name) = d.sym.rsplit_once('.').unwrap_or(("", &d.sym));
            let (scope, name) = (lk.sym(scope), lk.sym(name));
            let types = lk.lookup(name, scope).types;
            for &(k, t) in types.iter() {
                if k == Kind::Inst {
                    o.push("var_type", &[A::Q(sym), A::Q(&lk.name(t))]);
                }
            }
        }
        if variable
            && o.w("value")
            && let Some(bs) = {
                let (scope, name) = (lk.sym(&d.scope), lk.sym(last(&d.sym)));
                lk.bound(scope, name)
            }
        {
            for b in bs.iter() {
                if let Binding::Var {
                    kind: VarKind::Var,
                    value,
                    scope,
                    ..
                } = b
                    && *value != Expr::Absent
                {
                    let scope = lk.sym(scope);
                    for v in values(lk, o, value, scope) {
                        o.push("value", &[A::Q(sym), A::R(&v)]);
                    }
                }
            }
        }
    }
    if o.w("implements") {
        for (ty, scope, trait_) in &ir.implements {
            let scope = lk.sym(scope);
            if let Some(s) = {
                let r = lk.ev(trait_, scope);
                lk.text(r.sym)
            } {
                o.push("implements", &[A::Q(ty), A::Q(&s)]);
            }
        }
    }
    if o.w("base") {
        for (cls, (scope, bases)) in &ir.bases {
            let scope = lk.sym(scope);
            for b in bases {
                if let Some(s) = {
                    let r = lk.ev(b, scope);
                    lk.text(r.sym)
                } {
                    o.push("base", &[A::Q(cls), A::Q(&s)]);
                }
            }
        }
    }
}

/// Parameters and decorators.
fn function_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    for (f, d) in &ir.funcs {
        for (i, p) in d.params.iter().enumerate() {
            if p.has_default {
                o.push("optional", &[A::Q(f), A::Q(&p.name)]);
            }
            o.push("param", &[A::Q(f), A::R(&i.to_string()), A::Q(&p.name)]);
            if p.ann.is_some() && p.role.is_none_or(|r| r.is_empty()) && o.w("param_type") {
                let scope = lk.sym(&d.scope);
                for &(_, t) in lk.ann(p.ann.as_ref(), scope, 0).iter() {
                    o.push("param_type", &[A::Q(f), A::Q(&p.name), A::Q(&lk.name(t))]);
                }
            }
        }
    }
    if o.w("decorated") {
        for (sym, x, scope) in &ir.decorators {
            let scope = lk.sym(scope);
            if let Some(s) = {
                let r = lk.ev(x, scope);
                lk.text(r.sym)
            } {
                o.push("decorated", &[A::Q(sym), A::Q(&s)]);
            }
        }
    }
}

fn import_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    let p = o.path.clone();
    for i in &ir.imports {
        let m = i.module.as_deref().unwrap_or(&ir.module);
        let at = A::At(&p, i.line, 0);
        let where_ = if i.nested { "nested" } else { "top" };
        o.push("imports", &[A::Q(m), A::Q(&i.target), at, A::R(where_)]);
        if o.w("import_source") {
            o.push(
                "import_source",
                &[A::Q(m), A::Q(&i.source), A::At(&p, i.line, 0)],
            );
        }
        if o.w("alias") {
            let target = lk.sym(&i.target);
            let to = {
                let r = lk.canon(target);
                lk.text(r.sym)
            };
            let to = to.as_deref().unwrap_or(&i.target);
            o.push(
                "alias",
                &[A::Q(m), A::Q(&i.local), A::Q(to), A::At(&p, i.line, 0)],
            );
        }
    }
}

/// What function bodies do, other than calls: raise, compare, reach into attributes, mention.
fn body_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    let p = o.path.clone();
    for r in &ir.raises {
        let scope = lk.sym(&r.scope);
        if let Some(s) = {
            let r = lk.ev(&r.expr, scope);
            lk.text(r.sym)
        }
        .or_else(|| match (ir.lang, &r.expr) {
            ("go", Expr::Name(n)) => Some(n.as_str().into()),
            _ => None,
        }) {
            let how = if r.in_handler { "handler" } else { "plain" };
            o.push(
                "raises",
                &[A::Q(&r.owner), A::Q(&s), A::At(&p, r.line, 0), A::R(how)],
            );
        }
    }
    if o.w("compares") {
        let is_ts = ir.lang == "typescript";
        for c in &ir.compares {
            let scope = lk.sym(&c.scope);
            let left = if is_ts {
                ts_mentions(lk, &c.left, scope)
            } else {
                mentions(lk, &c.left, scope)
            };
            let right = if is_ts {
                ts_mentions(lk, &c.right, scope)
            } else {
                mentions(lk, &c.right, scope)
            };
            for a in &left {
                for b in &right {
                    o.push(
                        "compares",
                        &[A::Q(&c.owner), A::Q(a), A::Q(b), A::At(&p, c.line, 0)],
                    );
                }
            }
        }
    }
    for a in &ir.access {
        let [x, y, z] = &a.names;
        o.push(
            "access",
            &[
                A::Q(&a.owner),
                A::Q(x),
                A::Q(y),
                A::Q(z),
                A::At(&p, a.line, 0),
            ],
        );
    }
    for b in &ir.bodies {
        o.push(
            "body",
            &[A::Q(&b.sym), A::Q(&b.hash), A::R(&b.size.to_string())],
        );
    }
    if o.w("ref") || o.w("param_ref") {
        for r in &ir.refs {
            let scope = lk.sym(&r.scope);
            if let Some(s) = {
                let r = lk.ev(&r.expr, scope);
                lk.text(r.sym)
            } {
                o.push("ref", &[A::Q(&r.owner), A::Q(&s), A::R(r.ctx)]);
                if r.ctx == "param" {
                    let param = r.param.as_deref().unwrap_or("None");
                    o.push("param_ref", &[A::Q(&r.owner), A::Q(param), A::Q(&s)]);
                }
            }
        }
    }
}

fn test_facts(o: &mut Out, ir: &Ir) {
    for t in &ir.tests {
        if t.collected {
            o.push("test", &[A::Q(&t.sym)]);
        }
        o.push(
            "asserts",
            &[A::Q(&t.sym), A::R("strong"), A::R(&t.strong.to_string())],
        );
        o.push(
            "asserts",
            &[A::Q(&t.sym), A::R("weak"), A::R(&t.weak.to_string())],
        );
    }
}

/// Every symbol and type the expressions involve.
fn mentions(lk: &mut Linker, xs: &[Expr], scope: Id) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for x in xs {
        let r = lk.ev(x, scope);
        out.extend(r.types.iter().map(|&(_, t)| lk.name(t).to_string()));
        out.extend(lk.text(r.sym).map(|s| s.to_string()));
    }
    out
}

fn expr_path(x: &Expr) -> Option<String> {
    match x {
        Expr::Name(n) => Some(n.clone()),
        Expr::Attr(o, attr) => Some(format!("{}.{attr}", expr_path(o)?)),
        _ => None,
    }
}

fn ts_mentions(lk: &mut Linker, xs: &[Expr], scope: Id) -> BTreeSet<String> {
    let mut out = mentions(lk, xs, scope);
    for x in xs {
        match x {
            Expr::Str(s) => {
                if let Some(t) = s.as_str() {
                    out.insert(t.to_string());
                }
            }
            Expr::Attr(..) if out.is_empty() => {
                if let Some(p) = expr_path(x) {
                    out.insert(p);
                }
            }
            _ => {}
        }
    }
    out
}

fn call_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    let need_resolve = o.w("target") || o.w("unresolved") || o.w("dispatch") || o.w("flow");
    let need_chain = o.w("chain");
    let need_recv = o.w("on") || o.w("receiver");
    let need_arg = o.w("arg");
    let p = o.path.clone();
    for c in &ir.calls {
        let site = A::At(&p, c.line, c.site);
        if o.w("call") {
            o.push("call", &[site, A::Q(&c.owner), A::R(c.ctx), A::Q(&c.name)]);
        }
        if !need_resolve && !need_chain && !need_recv && !need_arg {
            continue;
        }
        let scope = lk.sym(&c.scope);
        if need_resolve {
            let r = lk.ev(&c.func, scope);
            let mut known: BTreeSet<String> = r
                .types
                .iter()
                .filter(|(k, _)| *k == Kind::Cls)
                .map(|&(_, t)| lk.name(t).to_string())
                .collect();
            if let Some(sym) = r.sym.filter(|&s| s != crate::EMPTY) {
                let text = lk.name(sym);
                let local = text.starts_with(&format!("{}.", c.scope))
                    && r.types.is_empty()
                    && !lk.is_func(sym);
                if !local {
                    known.insert(text.to_string());
                }
            }
            for t in &known {
                o.push("target", &[site, A::Q(t)]);
            }
            if known.is_empty() {
                o.push("unresolved", &[site]);
            }
            if o.w("dispatch") || o.w("flow") {
                let s = o.at(c.line, c.site);
                crate::relations::call(o, c, &s, &known);
            }
        }
        if let Expr::Attr(recv, _) = &c.func {
            if need_chain {
                for (osite, oline) in origins(lk, recv, scope) {
                    o.push("chain", &[site, A::At(&p, oline, osite)]);
                }
            }
            if need_recv {
                let rr = lk.ev(recv, scope);
                if let Some(rs) = lk.text(rr.sym) {
                    o.push("on", &[site, A::Q(&rs)]);
                } else if ir.lang == "typescript"
                    && let Expr::Name(n) = recv.as_ref()
                    && !matches!(n.as_str(), "this" | "super")
                {
                    o.push("on", &[site, A::Q(n)]);
                }
                for &(k, t) in rr.types.iter() {
                    if matches!(k, Kind::Inst | Kind::Cls) {
                        o.push("receiver", &[site, A::Q(&lk.name(t))]);
                    }
                }
            }
        }
        if need_arg {
            for (key, x) in &c.args {
                let k = match key {
                    ArgKey::Pos(i) => i.to_string(),
                    ArgKey::Kw(k) => q(k),
                };
                for v in values(lk, o, x, scope) {
                    o.push("arg", &[site, A::R(&k), A::R(&v)]);
                }
            }
        }
    }
}
