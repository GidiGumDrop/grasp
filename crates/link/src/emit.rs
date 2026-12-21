//! The fact schema, and how one file's IR becomes facts once the linker can resolve names.
//! Every function reads the linker only through its resolving methods, so what a file's facts
//! depend on is recorded.

use crate::emit_calls::{body_facts, call_facts, test_facts};
use crate::memo::Kind;
use crate::names::q;
use crate::schema::CALL_FACTS;
use crate::values::values;
use crate::{A, Linker};
use grasp_ir::{Binding, Expr, Ir, VarKind};
use rustc_hash::FxHashSet;
use std::collections::BTreeSet;

/// Optional constant-position pre-filters derived from rule patterns to skip unused resolution.
#[derive(Default)]
pub struct EmitFilter {
    /// Allowed rendered `arg` keys (`"0"`, `"\"foo\""`), or `None` when any key may match.
    pub arg_keys: Option<FxHashSet<String>>,
    /// True when every `arg` pattern requires a `str(...)` value.
    pub arg_str_only: bool,
}

impl EmitFilter {
    pub const NONE: EmitFilter = EmitFilter {
        arg_keys: None,
        arg_str_only: false,
    };
}

/// One file's facts and what they need: the predicates wanted, the file's quoted path, and sink.
pub(crate) struct Out<'w> {
    wanted: &'w FxHashSet<&'w str>,
    filter: &'w EmitFilter,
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

    pub(crate) fn filter(&self) -> &EmitFilter {
        self.filter
    }

    pub(crate) fn allow_arg_key(&self, key: &str) -> bool {
        self.filter
            .arg_keys
            .as_ref()
            .is_none_or(|ks| ks.contains(key))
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
    file_facts_filtered(lk, ir, wanted, &EmitFilter::NONE, sink);
}

pub(crate) fn file_facts_filtered(
    lk: &mut Linker,
    ir: &Ir,
    wanted: &FxHashSet<&str>,
    filter: &EmitFilter,
    sink: &mut dyn FnMut(&'static str, &[A]),
) {
    let mut o = Out {
        wanted,
        filter,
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
    let need_within = o.w("within");
    let need_segment = o.w("segment");
    for m in std::iter::once(&ir.module).chain(ir.inline.keys()) {
        o.push("module", &[A::Q(m), A::R(&p), A::R(ir.lang)]);
        if !need_within && !need_segment {
            continue;
        }
        let sep = if matches!(ir.lang, "typescript" | "go") {
            '/'
        } else {
            '.'
        };
        let parts: Vec<&str> = m.split(sep).collect();
        if need_within {
            let mut prefix = String::new();
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    prefix.push(sep);
                }
                prefix.push_str(part);
                o.push("within", &[A::Q(m), A::Q(&prefix)]);
            }
        }
        if need_segment {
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
    if o.w("visibility") {
        for (sym, v) in &ir.visibility {
            o.push("visibility", &[A::Q(sym), A::R(v)]);
        }
    }
    let need_def = o.w("def");
    let need_named = o.w("named");
    let need_member = o.w("member");
    let need_var_type = o.w("var_type");
    let need_value = o.w("value");
    if need_def || need_named || need_member || need_var_type || need_value {
        for d in &ir.defs {
            let sym = d.sym.as_str();
            if need_def {
                let m = module_of(ir, &d.scope);
                o.push(
                    "def",
                    &[A::Q(sym), A::R(d.kind), A::Q(m), A::At(&p, d.line, 0)],
                );
            }
            if need_named {
                o.push("named", &[A::Q(sym), A::Q(last(sym))]);
            }
            if need_member {
                o.push("member", &[A::Q(sym), A::Q(&d.scope)]);
            }
            let variable = matches!(d.kind, "variable" | "constant");
            if variable && need_var_type {
                emit_var_type(lk, o, sym, &d.scope);
            }
            if variable && need_value {
                emit_var_value(lk, o, sym, &d.scope);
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

fn emit_var_type(lk: &mut Linker, o: &mut Out, sym: &str, dscope: &str) {
    let (scope, name) = (lk.sym(dscope), lk.sym(last(sym)));
    let Some(bs) = lk.bound(scope, name) else {
        return;
    };
    for b in bs.iter() {
        if let Binding::Var {
            sym: bsym,
            ann,
            value,
            scope: bscope,
            ..
        } = b
            && bsym == sym
        {
            let sc = lk.sym(bscope);
            let types = lk.ann(ann.as_ref(), sc, 0);
            let types = if types.is_empty() && *value != Expr::Absent {
                lk.ev(value, sc).types
            } else {
                types
            };
            for &(k, t) in types.iter() {
                if k == Kind::Inst {
                    o.push("var_type", &[A::Q(sym), A::Q(&lk.name(t))]);
                }
            }
        }
    }
}

fn emit_var_value(lk: &mut Linker, o: &mut Out, sym: &str, dscope: &str) {
    let (scope, name) = (lk.sym(dscope), lk.sym(last(sym)));
    let Some(bs) = lk.bound(scope, name) else {
        return;
    };
    for b in bs.iter() {
        if let Binding::Var {
            kind: VarKind::Var,
            sym: bsym,
            value,
            scope,
            ..
        } = b
            && bsym == sym
            && *value != Expr::Absent
        {
            let scope = lk.sym(scope);
            for v in values(lk, o, value, scope) {
                o.push("value", &[A::Q(sym), A::R(&v)]);
            }
        }
    }
}

/// Parameters and decorators.
fn function_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    let need_opt = o.w("optional");
    let need_param = o.w("param");
    let need_ptype = o.w("param_type");
    if need_opt || need_param || need_ptype {
        for (f, d) in &ir.funcs {
            for (i, p) in d.params.iter().enumerate() {
                if need_opt && p.has_default {
                    o.push("optional", &[A::Q(f), A::Q(&p.name)]);
                }
                if need_param {
                    o.push("param", &[A::Q(f), A::R(&i.to_string()), A::Q(&p.name)]);
                }
                if p.ann.is_some() && p.role.is_none_or(|r| r.is_empty()) && need_ptype {
                    let scope = lk.sym(&d.scope);
                    for &(_, t) in lk.ann(p.ann.as_ref(), scope, 0).iter() {
                        o.push("param_type", &[A::Q(f), A::Q(&p.name), A::Q(&lk.name(t))]);
                    }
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

/// Non-comparison, non-ref body facts: raises, access, and body.
pub(crate) fn body_facts_rest(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    let p = o.path.clone();
    if o.w("raises") {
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
    }
    if o.w("access") {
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
    }
    if o.w("body") {
        for b in &ir.bodies {
            o.push(
                "body",
                &[A::Q(&b.sym), A::Q(&b.hash), A::R(&b.size.to_string())],
            );
        }
    }
}
