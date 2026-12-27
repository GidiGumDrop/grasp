//! The fact schema, and how one file's IR becomes facts once the linker can resolve names.
//! Every function reads the linker only through its resolving methods, so what a file's facts
//! depend on is recorded.

use crate::emit_calls::{body_facts, call_facts, test_facts};
use crate::memo::Kind;
use crate::names::q;
use crate::package::package;
use crate::relations::type_fact;
use crate::schema::CALL_FACTS;
use crate::values::values;
use crate::{A, Binding, Expr, FileIr, Id, Linker};
use grasp_ir::VarKind;
use rustc_hash::FxHashSet;
use std::collections::BTreeSet;

/// Whether some rule can match a fact of this predicate with this argument at this position.
pub type May<'f> = dyn Fn(&str, usize, &A) -> bool + 'f;

/// Which calls' arguments rules look at, in ways that are the bits of a number.
pub trait Args {
    /// The ways that have use for a call in this context, of this name and with these targets.
    fn of_call(&self, ctx: &str, name: A, targets: &[A]) -> u64;
    /// Those of them that look under this key.
    fn with_key(&self, among: u64, key: A) -> u64;
    /// Whether none of them has use for a value that is not a string.
    fn strings_only(&self, among: u64) -> bool;
    /// Whether one of them has use for this value.
    fn with_value(&self, among: u64, value: &A) -> bool;
}

/// What is known of the facts rules can match before any is made, to skip resolving names for
/// those they cannot.
#[derive(Clone, Copy, Default)]
pub struct EmitFilter<'f> {
    /// Without it any argument may match.
    pub may: Option<&'f May<'f>>,
    /// Without it every argument may match.
    pub args: Option<&'f dyn Args>,
}

/// One file's facts and what they need: the predicates wanted, the file's quoted path, and sink.
pub(crate) struct Out<'w> {
    wanted: &'w FxHashSet<&'w str>,
    filter: EmitFilter<'w>,
    path: String,
    sink: &'w mut dyn FnMut(&'static str, &[A]),
}

impl<'w> Out<'w> {
    pub(crate) fn args(&self) -> Option<&'w dyn Args> {
        self.filter.args
    }

    pub(crate) fn w(&self, pred: &str) -> bool {
        self.wanted.contains(pred)
    }

    pub(crate) fn any(&self, preds: &[&str]) -> bool {
        preds.iter().any(|p| self.wanted.contains(p))
    }

    /// Whether a fact of `pred` with this argument at `i` can be of use.
    pub(crate) fn may(&self, pred: &str, i: usize, arg: A) -> bool {
        self.filter.may.is_none_or(|may| may(pred, i, &arg))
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
pub(crate) fn file_facts_filtered(
    lk: &mut Linker,
    ir: &FileIr,
    wanted: &FxHashSet<&str>,
    filter: EmitFilter,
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
    module_facts(lk, &mut o, ir);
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
    if o.any(&["imports", "import_source", "imports_package", "alias"]) {
        import_facts(lk, &mut o, ir);
    }
    if o.any(&["raises", "compares", "access", "body", "ref", "param_ref"]) {
        body_facts(lk, &mut o, ir);
    }
    if o.any(&["test", "asserts"]) {
        test_facts(lk, &mut o, ir);
    }
    crate::relations::emit(lk, &mut o, ir);
    crate::shell::emit(lk, &mut o, ir);
    crate::elements::emit(lk, &mut o, ir);
    if o.any(&CALL_FACTS) {
        call_facts(lk, &mut o, ir);
    }
}

fn module_facts(lk: &Linker, o: &mut Out, ir: &FileIr) {
    let p = o.path.clone();
    if o.w("lines") {
        o.push("lines", &[lk.arg(ir.module), A::N(ir.lines)]);
    }
    if o.w("file") {
        let kind = match ir.generated {
            true => "generated",
            false => grasp_ir::file_kind(&ir.path),
        };
        o.push("file", &[A::R(&p), A::R(kind), A::N(ir.lines)]);
    }
    let need_within = o.w("within");
    let need_segment = o.w("segment");
    for m in std::iter::once(ir.module).chain(ir.inline.keys()) {
        let (m, text) = (lk.arg(m), lk.name(m));
        o.push("module", &[m, A::R(&p), A::R(ir.lang)]);
        if !need_within && !need_segment {
            continue;
        }
        let sep = if matches!(ir.lang, "typescript" | "go" | "bash") {
            '/'
        } else {
            '.'
        };
        let parts: Vec<&str> = text.split(sep).collect();
        if need_within {
            let mut prefix = String::new();
            for (i, part) in parts.iter().enumerate() {
                if i > 0 {
                    prefix.push(sep);
                }
                prefix.push_str(part);
                o.push("within", &[m, A::Q(&prefix)]);
            }
        }
        if need_segment {
            for s in parts.iter().collect::<BTreeSet<_>>() {
                o.push("segment", &[m, A::Q(s)]);
            }
        }
    }
}

/// The module a scope is in: the file's, or one written inside it.
fn module_of(ir: &FileIr, mut scope: Id) -> Id {
    if ir.inline.is_empty() {
        return ir.module;
    }
    while let Some(s) = ir.scopes.get(scope) {
        match (s.kind, s.parent) {
            (grasp_ir::ScopeKind::Module, _) => return scope,
            (_, Some(p)) => scope = p,
            (_, None) => break,
        }
    }
    ir.module
}

/// Definitions, with the types and values of variables, and class bases.
fn def_facts(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    let p = o.path.clone();
    if o.w("visibility") {
        for (sym, v) in &ir.visibility {
            o.push("visibility", &[lk.arg(*sym), A::R(v)]);
        }
    }
    let need_def = o.w("def");
    let need_named = o.w("named");
    let need_member = o.w("member");
    let need_var_type = o.w("var_type");
    let need_value = o.w("value");
    if need_def || need_named || need_member || need_var_type || need_value {
        // A variable is one, however often it is set.
        let mut variables: FxHashSet<Id> = FxHashSet::default();
        for d in &ir.defs {
            if need_def {
                let m = module_of(ir, d.scope);
                o.push(
                    "def",
                    &[lk.arg(d.sym), A::R(d.kind), lk.arg(m), A::At(&p, d.line, 0)],
                );
            }
            if need_named {
                let (_, name) = lk.cut(d.sym);
                o.push("named", &[lk.arg(d.sym), lk.arg(name)]);
            }
            if need_member {
                o.push("member", &[lk.arg(d.sym), lk.arg(d.scope)]);
            }
            let variable = matches!(d.kind, "variable" | "constant") && variables.insert(d.sym);
            if variable && need_var_type {
                emit_var_type(lk, o, d.sym);
            }
            if variable && need_value {
                emit_var_value(lk, o, ir.lang, d.sym, d.scope);
            }
        }
    }
    if o.w("implements") {
        for (ty, scope, trait_) in &ir.implements {
            if let Some(s) = lk.ev(trait_, *scope).named() {
                o.push("implements", &[lk.arg(*ty), lk.arg(s)]);
            }
        }
    }
    if o.w("base") {
        for (cls, (scope, bases)) in &ir.bases {
            for b in bases {
                if let Some(s) = lk.ev(b, *scope).named().or(global(ir.lang, b)) {
                    o.push("base", &[lk.arg(*cls), lk.arg(s)]);
                }
            }
        }
    }
}

/// A name that nothing in the project defines, where that is the language's own, such as `Error`.
fn global(lang: &str, x: &Expr) -> Option<Id> {
    match x {
        Expr::Name(n) if matches!(lang, "go" | "typescript") => Some(*n),
        _ => None,
    }
}

fn emit_var_type(lk: &mut Linker, o: &mut Out, sym: Id) {
    let (scope, name) = lk.cut(sym);
    let types = lk.lookup(name, scope).types;
    for &(k, t) in types.iter() {
        if k == Kind::Inst {
            o.push("var_type", &[lk.arg(sym), lk.arg(t)]);
        }
    }
}

fn emit_var_value(lk: &mut Linker, o: &mut Out, lang: &str, sym: Id, scope: Id) {
    let (_, mut name) = lk.cut(sym);
    // There a function can have the same name, so variables are kept with their `$`.
    if lang == "bash" {
        name = lk.sym(&format!("${}", lk.name(name)));
    }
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
            && *bsym == sym
            && *value != Expr::Absent
        {
            let path = o.path().to_string();
            for v in values(lk, value, *scope) {
                o.push("value", &[lk.arg(sym), lk.value(&path, &v)]);
            }
        }
    }
}

/// Parameters and decorators.
fn function_facts(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    let need_opt = o.w("optional");
    let need_param = o.w("param");
    let need_ptype = o.w("param_type");
    if need_opt || need_param || need_ptype {
        for (f, d) in &ir.funcs {
            for (i, p) in d.params.iter().enumerate() {
                if need_opt && p.has_default {
                    o.push("optional", &[lk.arg(*f), lk.arg(p.name)]);
                }
                if need_param {
                    o.push("param", &[lk.arg(*f), A::N(i as u32), lk.arg(p.name)]);
                }
                if p.ann.is_some() && !p.is_receiver() && need_ptype {
                    let ann = p.ann.as_ref().unwrap_or(&Expr::Unknown);
                    type_fact(lk, o, "param_type", &[*f, p.name], ann, d.scope);
                }
            }
        }
    }
    if o.w("decorated") {
        for (sym, x, scope) in &ir.decorators {
            if let Some(s) = lk.ev(x, *scope).named() {
                o.push("decorated", &[lk.arg(*sym), lk.arg(s)]);
            }
        }
    }
}

fn import_facts(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    let p = o.path.clone();
    for i in &ir.imports {
        if ir.lang == "bash" && crate::shell::is_other_place(lk, ir, i) {
            continue;
        }
        let m = i.module.unwrap_or(ir.module);
        let at = A::At(&p, i.line, 0);
        let where_ = if i.nested { "nested" } else { "top" };
        o.push("imports", &[lk.arg(m), lk.arg(i.target), at, A::R(where_)]);
        if o.w("import_source") {
            o.push("import_source", &[lk.arg(m), lk.arg(i.source), at]);
        }
        if o.w("imports_package")
            && let Some(name) = package(ir.lang, lk.name(m), lk.name(i.source))
        {
            o.push("imports_package", &[lk.arg(m), A::Q(name), at]);
        }
        if o.w("alias") {
            let to = lk.canon(i.target).named().unwrap_or(i.target);
            o.push("alias", &[lk.arg(m), lk.arg(i.local), lk.arg(to), at]);
        }
    }
}

/// Non-comparison, non-ref body facts: raises, access, and body.
pub(crate) fn body_facts_rest(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    let p = o.path.clone();
    if o.w("raises") {
        for r in &ir.raises {
            let raised = lk.ev(&r.expr, r.scope).named();
            if let Some(s) = raised.or(global(ir.lang, &r.expr)) {
                let how = if r.in_handler { "handler" } else { "plain" };
                let at = A::At(&p, r.line, 0);
                o.push("raises", &[lk.arg(r.owner), lk.arg(s), at, A::R(how)]);
            }
        }
    }
    if o.w("access") {
        for a in &ir.access {
            let [x, y, z] = a.names.map(|n| lk.arg(n));
            o.push("access", &[lk.arg(a.owner), x, y, z, A::At(&p, a.line, 0)]);
        }
    }
    if o.w("body") {
        for b in &ir.bodies {
            o.push("body", &[lk.arg(b.sym), A::Q(&b.hash), A::N(b.size)]);
        }
    }
}
