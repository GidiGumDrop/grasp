//! Function-body, test, and call fact emission.

use crate::emit::{Out, body_facts_rest};
use crate::memo::Kind;
use crate::values::{origins, text, values};
use crate::{A, Expr, FileIr, Id, Linker, Value};
use grasp_ir::{ArgKey, Call, ScopeKind};

pub(crate) fn body_facts(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    body_facts_rest(lk, o, ir);
    if o.w("compares") {
        let p = o.path().to_string();
        let is_ts = ir.lang == "typescript";
        for c in &ir.compares {
            let mut side = |xs: &[Expr], i: usize| {
                let mut found = match is_ts {
                    true => ts_mentions(lk, xs, c.scope),
                    false => mentions(lk, xs, c.scope),
                };
                found.retain(|&s| o.may("compares", i, lk.arg(s)));
                found
            };
            // Most rules look for something on the right.
            let right = side(&c.right, 2);
            if right.is_empty() {
                continue;
            }
            let left = side(&c.left, 1);
            for a in &left {
                for b in &right {
                    o.push(
                        "compares",
                        &[
                            lk.arg(c.owner),
                            lk.arg(*a),
                            lk.arg(*b),
                            A::At(&p, c.line, 0),
                        ],
                    );
                }
            }
        }
    }
    if o.w("ref") || o.w("param_ref") {
        for r in &ir.refs {
            let of_param = r.ctx == "param" && o.w("param_ref");
            if !of_param && !(o.w("ref") && o.may("ref", 2, A::R(r.ctx))) {
                continue;
            }
            if let Some(s) = lk.ev(&r.expr, r.scope).named() {
                o.push("ref", &[lk.arg(r.owner), lk.arg(s), A::R(r.ctx)]);
                if r.ctx == "param" {
                    let param = r.param.map_or(A::Q("None"), |p| lk.arg(p));
                    o.push("param_ref", &[lk.arg(r.owner), param, lk.arg(s)]);
                }
            }
        }
    }
}

pub(crate) fn test_facts(lk: &Linker, o: &mut Out, ir: &FileIr) {
    let need_test = o.w("test");
    let need_asserts = o.w("asserts");
    for t in &ir.tests {
        if need_test && t.collected {
            o.push("test", &[lk.arg(t.sym)]);
        }
        if need_asserts {
            for (how, n) in [("strong", t.strong), ("weak", t.weak)] {
                o.push("asserts", &[lk.arg(t.sym), A::R(how), A::N(n)]);
            }
        }
    }
}

/// Names, each once. There are few.
#[derive(Default)]
struct Few(Vec<Id>);

impl Few {
    fn add(&mut self, id: Id) {
        if !self.0.contains(&id) {
            self.0.push(id);
        }
    }
}

/// Every symbol and type the expressions involve.
fn mentions(lk: &mut Linker, xs: &[Expr], scope: Id) -> Vec<Id> {
    let mut out = Few::default();
    for x in xs {
        let r = lk.ev(x, scope);
        r.types.iter().for_each(|&(_, t)| out.add(t));
        r.named().into_iter().for_each(|s| out.add(s));
    }
    out.0
}

pub(crate) fn expr_path(lk: &Linker, x: &Expr) -> Option<String> {
    match x {
        Expr::Name(n) => Some(lk.name(*n).to_string()),
        Expr::Attr(o, attr) => Some(format!("{}.{}", expr_path(lk, o)?, lk.name(*attr))),
        _ => None,
    }
}

fn ts_mentions(lk: &mut Linker, xs: &[Expr], scope: Id) -> Vec<Id> {
    let mut out = Few::default();
    for x in xs {
        let before = out.0.len();
        for id in mentions(lk, std::slice::from_ref(x), scope) {
            out.add(id);
        }
        let more = match x {
            Expr::Str(s) => s.as_str().map(String::from),
            Expr::Attr(..) if out.0.len() == before => expr_path(lk, x),
            _ => None,
        };
        if let Some(text) = more {
            out.add(lk.sym(&text));
        }
    }
    out.0
}

fn can_yield_str(x: &Expr) -> bool {
    matches!(
        x,
        Expr::Str(_) | Expr::List(_) | Expr::Union(_) | Expr::Dict(_) | Expr::Sub(_, _)
    )
}

pub(crate) fn call_facts(lk: &mut Linker, o: &mut Out, ir: &FileIr) {
    let need_resolve = o.w("target") || o.w("unresolved") || o.w("dispatch") || o.w("flow");
    let need_chain = o.w("chain");
    let need_recv = o.w("on") || o.w("receiver");
    let need_arg = o.w("arg");
    let p = o.path().to_string();
    for c in &ir.calls {
        let site = A::At(&p, c.line, c.site);
        if o.w("call") {
            o.push(
                "call",
                &[site, lk.arg(c.owner), A::R(c.ctx), lk.arg(c.name)],
            );
        }
        if !need_resolve && !need_chain && !need_recv && !need_arg {
            continue;
        }
        let scope = c.scope;
        let targets = match need_resolve {
            true => resolve_call(lk, o, c, scope, site),
            false => vec![],
        };
        if let Expr::Attr(recv, _) = &c.func {
            if need_chain {
                for (osite, oline) in origins(lk, recv, scope) {
                    o.push("chain", &[site, A::At(&p, oline, osite)]);
                }
            }
            if need_recv {
                emit_recv(lk, o, ir.lang, recv, scope, site);
            }
        }
        if need_arg {
            arg_facts(lk, o, c, &targets, site, &p);
        }
    }
}

fn arg_facts(lk: &mut Linker, o: &mut Out, c: &Call<Id>, targets: &[Id], site: A, path: &str) {
    const ALL: u64 = u64::MAX;
    let reads = o.args();
    let ways = reads.map_or(ALL, |r| {
        let targets: Vec<A> = targets.iter().map(|&t| lk.arg(t)).collect();
        match c.site {
            // Calls in quoted annotations share this one.
            0 => ALL,
            _ => r.of_call(c.ctx, lk.arg(c.name), &targets),
        }
    });
    if ways == 0 {
        return;
    }
    for (key, x) in &c.args {
        let ways = reads.map_or(ALL, |r| r.with_key(ways, arg_key(lk, key)));
        if ways == 0 || reads.is_some_and(|r| r.strings_only(ways)) && !can_yield_str(x) {
            continue;
        }
        let mut push = |lk: &Linker, v: &Value| {
            let value = lk.value(path, v);
            if reads.is_none_or(|r| r.with_value(ways, &value)) {
                o.push("arg", &[site, arg_key(lk, key), value]);
            }
        };
        match x {
            Expr::Str(v) => push(lk, &text(v)),
            _ => values(lk, x, c.scope).iter().for_each(|v| push(lk, v)),
        }
    }
}

pub(crate) fn arg_key<'l>(lk: &'l Linker, key: &ArgKey<Id>) -> A<'l> {
    match key {
        ArgKey::Pos(i) => A::N(*i as u32),
        ArgKey::Kw(k) => lk.arg(*k),
    }
}

/// The targets of a call, after saying what they are.
fn resolve_call(lk: &mut Linker, o: &mut Out, c: &Call<Id>, scope: Id, site: A<'_>) -> Vec<Id> {
    let r = lk.ev(&c.func, scope);
    let mut known = Few::default();
    for &(k, t) in r.types.iter() {
        if k == Kind::Cls {
            known.add(t);
        }
    }
    if let Some(sym) = r.named()
        && (!r.types.is_empty() || lk.is_func(sym) || !is_local(lk, sym))
    {
        known.add(sym);
    }
    let known = known.0;
    if known.is_empty() {
        o.push("unresolved", &[site]);
    }
    for &t in &known {
        o.push("target", &[site, lk.arg(t)]);
    }
    if o.w("dispatch") || o.w("flow") {
        let at = o.at(c.line, c.site);
        crate::relations::call(lk, o, c, &at, &known);
    }
    known
}

/// Whether `sym` is a variable or a parameter of a function.
fn is_local(lk: &mut Linker, sym: Id) -> bool {
    let (scope, _) = lk.cut(sym);
    let kind = lk.scope(scope).map(|(kind, _)| kind);
    kind == Some(ScopeKind::Function)
}

fn emit_recv(lk: &mut Linker, o: &mut Out, lang: &str, recv: &Expr, scope: Id, site: A<'_>) {
    let rr = lk.ev(recv, scope);
    // There a variable of a function goes by its name alone.
    let short = match recv {
        Expr::Name(n) if lang == "typescript" => Some(*n),
        _ => None,
    };
    let sym = rr.named();
    match short.filter(|_| !sym.is_some_and(|s| !is_local(lk, s))) {
        Some(n) if matches!(lk.name(n), "this" | "super") => {}
        Some(n) => o.push("on", &[site, lk.arg(n)]),
        None => sym.iter().for_each(|&s| o.push("on", &[site, lk.arg(s)])),
    }
    for &(k, t) in rr.types.iter() {
        if matches!(k, Kind::Inst | Kind::Cls) {
            o.push("receiver", &[site, lk.arg(t)]);
        }
    }
}
