//! Function-body, test, and call fact emission.

use crate::emit::{Out, body_facts_rest};
use crate::memo::Kind;
use crate::names::q;
use crate::values::{origins, values};
use crate::{A, Id, Linker};
use grasp_ir::{ArgKey, Expr, Ir};
use std::collections::BTreeSet;

pub(crate) fn body_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    body_facts_rest(lk, o, ir);
    if o.w("compares") {
        let p = o.path().to_string();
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

pub(crate) fn test_facts(o: &mut Out, ir: &Ir) {
    let need_test = o.w("test");
    let need_asserts = o.w("asserts");
    for t in &ir.tests {
        if need_test && t.collected {
            o.push("test", &[A::Q(&t.sym)]);
        }
        if need_asserts {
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
    let mut out = BTreeSet::new();
    for x in xs {
        let before = out.len();
        let r = lk.ev(x, scope);
        out.extend(r.types.iter().map(|&(_, t)| lk.name(t).to_string()));
        out.extend(lk.text(r.sym).map(|s| s.to_string()));
        match x {
            Expr::Str(s) => {
                if let Some(t) = s.as_str() {
                    out.insert(t.to_string());
                }
            }
            Expr::Attr(..) if out.len() == before => {
                if let Some(p) = expr_path(x) {
                    out.insert(p);
                }
            }
            _ => {}
        }
    }
    out
}

fn can_yield_str(x: &Expr) -> bool {
    matches!(
        x,
        Expr::Str(_) | Expr::List(_) | Expr::Union(_) | Expr::Dict(_) | Expr::Sub(_, _)
    )
}

pub(crate) fn call_facts(lk: &mut Linker, o: &mut Out, ir: &Ir) {
    let need_resolve = o.w("target") || o.w("unresolved") || o.w("dispatch") || o.w("flow");
    let need_chain = o.w("chain");
    let need_recv = o.w("on") || o.w("receiver");
    let need_arg = o.w("arg");
    let p = o.path().to_string();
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
            resolve_call(lk, o, c, scope, site);
        }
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
            let str_only = o.filter().arg_str_only;
            for (key, x) in &c.args {
                if str_only && !can_yield_str(x) {
                    continue;
                }
                let k = match key {
                    ArgKey::Pos(i) => i.to_string(),
                    ArgKey::Kw(k) => q(k),
                };
                if !o.allow_arg_key(&k) {
                    continue;
                }
                if let Expr::Str(v) = x {
                    let s = format!("str({})", q(&v.to_marked()));
                    o.push("arg", &[site, A::R(&k), A::R(&s)]);
                    continue;
                }
                for v in values(lk, o, x, scope) {
                    o.push("arg", &[site, A::R(&k), A::R(&v)]);
                }
            }
        }
    }
}

fn resolve_call(lk: &mut Linker, o: &mut Out, c: &grasp_ir::Call, scope: Id, site: A<'_>) {
    let r = lk.ev(&c.func, scope);
    let mut single: Option<String> = None;
    let mut multi: Option<BTreeSet<String>> = None;
    let mut add = |s: String| {
        if let Some(set) = &mut multi {
            set.insert(s);
        } else if let Some(prev) = &single {
            if *prev != s {
                let mut set = BTreeSet::new();
                if let Some(first) = single.take() {
                    set.insert(first);
                }
                set.insert(s);
                multi = Some(set);
            }
        } else {
            single = Some(s);
        }
    };
    for &(k, t) in r.types.iter() {
        if k == Kind::Cls {
            add(lk.name(t).to_string());
        }
    }
    if let Some(sym) = r.sym.filter(|&s| s != crate::EMPTY) {
        let text = lk.name(sym);
        let local = text.starts_with(&c.scope)
            && text.as_bytes().get(c.scope.len()) == Some(&b'.')
            && r.types.is_empty()
            && !lk.is_func(sym);
        if !local {
            add(text.to_string());
        }
    }
    let need_target = o.w("target");
    let need_rel = o.w("dispatch") || o.w("flow");
    if let Some(set) = &multi {
        if need_target {
            for t in set {
                o.push("target", &[site, A::Q(t)]);
            }
        }
        if need_rel {
            let s = o.at(c.line, c.site);
            crate::relations::call(o, c, &s, set);
        }
    } else if let Some(t) = single {
        if need_target {
            o.push("target", &[site, A::Q(&t)]);
        }
        if need_rel {
            let mut set = BTreeSet::new();
            set.insert(t);
            let s = o.at(c.line, c.site);
            crate::relations::call(o, c, &s, &set);
        }
    } else {
        o.push("unresolved", &[site]);
        if need_rel {
            let s = o.at(c.line, c.site);
            crate::relations::call(o, c, &s, &BTreeSet::new());
        }
    }
}

fn emit_recv(lk: &mut Linker, o: &mut Out, lang: &str, recv: &Expr, scope: Id, site: A<'_>) {
    let rr = lk.ev(recv, scope);
    if let Some(rs) = lk.text(rr.sym) {
        o.push("on", &[site, A::Q(&rs)]);
    } else if lang == "typescript"
        && let Expr::Name(n) = recv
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
