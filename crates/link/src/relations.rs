//! Optional semantic facts emitted on demand: returns, field_type, generated, reexports,
//! dynamic, discarded, async, awaited, catches, propagates, skipped, flow, route, request, binding, dispatch.

use crate::emit::Out;
use crate::emit_calls::{arg_key, expr_path};
use crate::memo::Kind;
use crate::{A, Expr, FileIr, Id, Linker};
use grasp_ir::{ArgKey, Call};

fn type_facts(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    if o.w("returns") {
        for (f, d) in &ir.funcs {
            if let Some(ret) = &d.ret {
                type_fact(lk, o, "returns", &[*f], ret, d.scope);
            }
        }
    }
    if o.w("field_type") {
        for (owner, name, ty, scope) in &ir.field_types {
            type_fact(lk, o, "field_type", &[*owner, *name], ty, *scope);
        }
    }
}

/// `pred(head.., T)` for each type T that `ty` names: what it resolves to, or else as it is written,
/// such as `usize`.
pub(crate) fn type_fact(
    lk: &mut Linker,
    o: &mut Out,
    pred: &'static str,
    head: &[Id],
    ty: &Expr,
    scope: Id,
) {
    if let Expr::Union(all) | Expr::List(all) = ty {
        for one in all {
            type_fact(lk, o, pred, head, one, scope);
        }
        return;
    }
    let resolved = lk.ann(Some(ty), scope, 0);
    let mut types: Vec<Id> = resolved.iter().map(|&(_, t)| t).collect();
    if types.is_empty() {
        let written = match ty {
            Expr::Sub(of, _) => expr_path(lk, of),
            _ => expr_path(lk, ty),
        };
        types.extend(written.map(|t| lk.sym(&t)));
    }
    for t in types {
        let args: Vec<A> = head.iter().chain([&t]).map(|&id| lk.arg(id)).collect();
        o.push(pred, &args);
    }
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
            let sym = match (ir.lang, &c.expr) {
                // `Err` is itself, whatever the file imports.
                ("rust", Expr::Name(name)) => Some(*name),
                _ => lk.ev(&c.expr, c.scope).named(),
            };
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
pub(crate) fn call(lk: &mut Linker, o: &mut Out, c: &Call<Id>, at: &str, known: &[Id]) {
    if o.w("dispatch") && !known.is_empty() {
        let kind = if known.len() > 1 { "virtual" } else { "static" };
        o.push("dispatch", &[A::R(at), A::R(kind)]);
    }
    if o.w("flow") {
        for &t in known {
            let (entered, params) = entry(lk, c, t);
            let to = lk.arg(entered).render();
            for (key, _) in &c.args {
                let from = format!("input({at},{})", arg_key(lk, key).render());
                for place in params.of(lk, key) {
                    let to = format!("param({to},{place})");
                    o.push("flow", &[A::R(&from), A::R(&to), A::R("copy")]);
                }
            }
            let t = lk.arg(t).render();
            let (from, to) = (format!("ret({t})"), format!("result({at})"));
            o.push("flow", &[A::R(&from), A::R(&to), A::R("copy")]);
        }
    }
}

/// What a function takes, as those who call it see that.
#[derive(Default)]
struct Taken {
    /// Each name, and `*` or `**` if it takes more than one argument. None for a function that is
    /// not read.
    params: Option<Vec<(Id, Option<&'static str>)>>,
    /// In `Class.method(x, 1)`, `x` is the receiver.
    receiver: bool,
}

/// The function that a call of `t` enters, a class's being what makes one of it.
fn entry(lk: &mut Linker, c: &Call<Id>, t: Id) -> (Id, Taken) {
    let mut entered = t;
    if !lk.is_func(t) {
        let maker = match lk.lang() {
            "python" => "__init__",
            "typescript" => "constructor",
            _ => return (t, Taken::default()),
        };
        let maker = lk.sym(maker);
        entered = lk.class_attr(t, maker).sym.unwrap_or(t);
    }
    let Some(func) = lk.func(Some(entered)) else {
        return (t, Taken::default());
    };
    let first = func.params.first().and_then(|p| p.role);
    // In Go the receiver is no parameter.
    let has_receiver = first == Some("self") || lk.lang() == "go" && func.cls.is_some();
    let through_class = match &c.func {
        Expr::Attr(of, _) if entered == t && has_receiver => {
            let types = lk.ev(of, c.scope).types;
            !types.is_empty() && types.iter().all(|(kind, _)| *kind == Kind::Cls)
        }
        _ => false,
    };
    let passed = func.params.iter().filter(|p| !p.is_receiver());
    let taken = Taken {
        params: Some(passed.map(|p| (p.name, p.role)).collect()),
        receiver: through_class,
    };
    (entered, taken)
}

impl Taken {
    /// Where the argument under `key` arrives. `**x` may arrive anywhere.
    fn of(&self, lk: &Linker, key: &ArgKey<Id>) -> Vec<String> {
        let Some(params) = &self.params else {
            return vec![arg_key(lk, key).render()];
        };
        let takes = |what: &str| params.iter().position(|(_, role)| *role == Some(what));
        let place = match key {
            ArgKey::Pos(0) if self.receiver => None,
            ArgKey::Pos(i) => {
                let i = i - usize::from(self.receiver);
                match takes("*") {
                    Some(rest) if rest <= i => Some(rest),
                    _ => Some(i).filter(|&i| i < params.len()),
                }
            }
            ArgKey::Kw(k) if lk.name(*k) == "**" => {
                return (0..params.len()).map(|i| i.to_string()).collect();
            }
            ArgKey::Kw(k) => {
                let named = params.iter().position(|(name, _)| name == k);
                named.or(takes("**"))
            }
        };
        place.iter().map(usize::to_string).collect()
    }
}
