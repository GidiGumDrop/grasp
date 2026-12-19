//! Optional semantic facts emitted on demand: returns, field_type, generated, reexports,
//! dynamic, discarded, catches, propagates, skipped, flow, route, request, binding, dispatch.

use crate::emit::Out;
use crate::names::q;
use crate::{A, Linker};
use grasp_ir::{ArgKey, Call, Expr, Ir};
use std::collections::BTreeSet;

fn type_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    if o.w("returns") {
        for (f, d) in &ir.funcs {
            if let Some(ret) = &d.ret {
                emit_type(lk, o, "returns", &[A::Q(f)], ret, &d.scope);
            }
        }
    }
    if o.w("field_type") {
        for (owner, name, ty, scope) in &ir.field_types {
            emit_type(lk, o, "field_type", &[A::Q(owner), A::Q(name)], ty, scope);
        }
    }
}

fn emit_type(lk: &mut Linker, o: &mut Out, pred: &'static str, head: &[A], ty: &Expr, scope: &str) {
    let scope = lk.sym(scope);
    let resolved = lk.ann(Some(ty), scope, 0);
    if resolved.is_empty() {
        if let Expr::Name(name) = ty {
            let mut args = head.to_vec();
            args.push(A::Q(name));
            o.push(pred, &args);
        }
    } else {
        for &(_, t) in resolved.iter() {
            let nm = lk.name(t);
            let mut args = head.to_vec();
            args.push(A::Q(&nm));
            o.push(pred, &args);
        }
    }
}

fn error_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    let p = o.path().to_string();
    if o.w("dynamic") {
        for &(line, site, kind) in &ir.dynamic {
            o.push("dynamic", &[A::At(&p, line, site), A::R(kind)]);
        }
    }
    if o.w("discarded") {
        for &(line, site) in &ir.discarded {
            o.push("discarded", &[A::At(&p, line, site)]);
        }
    }
    if o.w("catches") {
        for c in &ir.catches {
            let scope = lk.sym(&c.scope);
            let sym = {
                let r = lk.ev(&c.expr, scope);
                lk.text(r.sym)
            };
            let err = sym.as_deref().unwrap_or("any");
            o.push(
                "catches",
                &[A::Q(&c.owner), A::Q(err), A::At(&p, c.line, 0), A::R(c.how)],
            );
        }
    }
    if o.w("propagates") {
        for (owner, line) in &ir.propagates {
            o.push("propagates", &[A::Q(owner), A::At(&p, *line, 0)]);
        }
    }
}

fn boundary_facts(o: &mut Out, ir: &Ir) {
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
            o.push("binding", &[A::Q(from), A::Q(to), A::R(kind)]);
        }
    }
}

pub(crate) fn emit(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    if o.w("generated") && ir.generated {
        o.push("generated", &[A::Q(&ir.module)]);
    }
    if o.w("reexports") {
        for (m, target, name) in &ir.reexports {
            o.push("reexports", &[A::Q(m), A::Q(target), A::Q(name)]);
        }
    }
    if o.w("skipped") {
        for (sym, how) in &ir.skipped {
            o.push("skipped", &[A::Q(sym), A::R(how)]);
        }
    }
    type_facts(lk, o, ir);
    error_facts(lk, o, ir);
    boundary_facts(o, ir);
}

/// Emit `dispatch/2` and inter-procedural `flow/3` edges for a resolved call.
pub(crate) fn call(o: &mut Out, c: &Call, at: &str, known: &BTreeSet<String>) {
    if o.w("dispatch") && !known.is_empty() {
        let kind = if known.len() > 1 { "virtual" } else { "static" };
        o.push("dispatch", &[A::R(at), A::R(kind)]);
    }
    if o.w("flow") {
        for t in known {
            let tq = q(t);
            for (key, _) in &c.args {
                let k = match key {
                    ArgKey::Pos(i) => i.to_string(),
                    ArgKey::Kw(k) => q(k),
                };
                o.push(
                    "flow",
                    &[
                        A::R(&format!("input({at},{k})")),
                        A::R(&format!("param({tq},{k})")),
                        A::R("copy"),
                    ],
                );
            }
            o.push(
                "flow",
                &[
                    A::R(&format!("ret({tq})")),
                    A::R(&format!("result({at})")),
                    A::R("copy"),
                ],
            );
        }
    }
}
