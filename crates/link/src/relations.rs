//! Optional semantic facts emitted on demand: returns, field_type, generated, reexports,
//! dynamic, discarded, async, awaited, catches, propagates, skipped, flow, route, request, binding, dispatch.

use crate::emit::Out;
use crate::emit_calls::arg_key;
use crate::{A, Expr, FileIr, Id, Linker};
use grasp_ir::Call;

fn type_facts(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    if o.w("returns") {
        for (f, d) in &ir.funcs {
            if let Some(ret) = &d.ret {
                emit_type(lk, o, "returns", &[*f], ret, d.scope);
            }
        }
    }
    if o.w("field_type") {
        for (owner, name, ty, scope) in &ir.field_types {
            emit_type(lk, o, "field_type", &[*owner, *name], ty, *scope);
        }
    }
}

fn emit_type(lk: &mut Linker, o: &mut Out, pred: &'static str, head: &[Id], ty: &Expr, scope: Id) {
    let resolved = lk.ann(Some(ty), scope, 0);
    let mut push = |t: Id| {
        let args: Vec<A> = head.iter().chain([&t]).map(|&id| lk.arg(id)).collect();
        o.push(pred, &args);
    };
    if let (true, Expr::Name(name)) = (resolved.is_empty(), ty) {
        push(*name);
    }
    resolved.iter().for_each(|&(_, t)| push(t));
}

fn error_facts(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    let p = o.path().to_string();
    if o.w("dynamic") {
        for &(line, site, kind) in &ir.dynamic {
            o.push("dynamic", &[A::At(&p, line, site), A::R(kind)]);
        }
    }
    for (pred, sites) in [("discarded", &ir.discarded), ("awaited", &ir.awaited)] {
        if o.w(pred) {
            for &(line, site) in sites {
                o.push(pred, &[A::At(&p, line, site)]);
            }
        }
    }
    if o.w("catches") {
        for c in &ir.catches {
            let sym = lk.ev(&c.expr, c.scope).named();
            let err = sym.map_or(A::Q("any"), |s| lk.arg(s));
            let at = A::At(&p, c.line, 0);
            o.push("catches", &[lk.arg(c.owner), err, at, A::R(c.how)]);
        }
    }
    if o.w("propagates") {
        for (owner, line) in &ir.propagates {
            o.push("propagates", &[lk.arg(*owner), A::At(&p, *line, 0)]);
        }
    }
}

fn boundary_facts(lk: &Linker, o: &mut Out, ir: &FileIr) {
    if o.w("flow") {
        for f in &ir.flows {
            o.push("flow", &[A::R(&f.from), A::R(&f.to), A::R(f.kind)]);
        }
    }
    if o.w("route") {
        for (f, method, path) in &ir.routes {
            o.push("route", &[A::Q(f), A::R(method), A::Q(path)]);
        }
    }
    if o.w("request") {
        let p = o.path().to_string();
        for (line, site, method, path) in &ir.requests {
            o.push(
                "request",
                &[A::At(&p, *line, *site), A::R(method), A::Q(path)],
            );
        }
    }
    if o.w("binding") {
        for (from, to, kind) in &ir.bindings {
            o.push("binding", &[lk.arg(*from), lk.arg(*to), A::R(kind)]);
        }
    }
}

pub(crate) fn emit(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    if o.w("generated") && ir.generated {
        o.push("generated", &[lk.arg(ir.module)]);
    }
    if o.w("reexports") {
        for (m, target, name) in &ir.reexports {
            o.push("reexports", &[lk.arg(*m), lk.arg(*target), lk.arg(*name)]);
        }
    }
    if o.w("skipped") {
        for (sym, how) in &ir.skipped {
            o.push("skipped", &[lk.arg(*sym), A::R(how)]);
        }
    }
    if o.w("async") {
        for f in &ir.asyncs {
            o.push("async", &[lk.arg(*f)]);
        }
    }
    type_facts(lk, o, ir);
    error_facts(lk, o, ir);
    boundary_facts(lk, o, ir);
}

/// Emit `dispatch/2` and inter-procedural `flow/3` edges for a resolved call.
pub(crate) fn call(lk: &Linker, o: &mut Out, c: &Call<Id>, at: &str, known: &[Id]) {
    if o.w("dispatch") && !known.is_empty() {
        let kind = if known.len() > 1 { "virtual" } else { "static" };
        o.push("dispatch", &[A::R(at), A::R(kind)]);
    }
    if o.w("flow") {
        for &t in known {
            let t = lk.arg(t).render();
            for (key, _) in &c.args {
                let k = arg_key(lk, key).render();
                let from = format!("input({at},{k})");
                let to = format!("param({t},{k})");
                o.push("flow", &[A::R(&from), A::R(&to), A::R("copy")]);
            }
            let (from, to) = (format!("ret({t})"), format!("result({at})"));
            o.push("flow", &[A::R(&from), A::R(&to), A::R("copy")]);
        }
    }
}
