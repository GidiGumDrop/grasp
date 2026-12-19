//! What a call's arguments and a variable are set to, as `arg` and `value` facts read them,
//! and the calls a value came from.

use crate::emit::Out;
use crate::names::q;
use crate::{Id, Linker};
use grasp_ir::{Binding, Expr, VarKind};

/// The calls that produced x, as (site, line): itself, or whatever was assigned to the local
/// variable.
pub(crate) fn origins(lk: &mut Linker, x: &Expr, scope: Id) -> Vec<(u32, u32)> {
    match x {
        Expr::Name(n) => {
            let n = lk.sym(n);
            let Some(bs) = lk.bound(scope, n) else {
                return vec![];
            };
            let mut out = vec![];
            for b in bs.iter() {
                if let Binding::Var {
                    kind: VarKind::Var,
                    value: Expr::Call(_, site, line),
                    ..
                } = b
                {
                    out.push((*site, *line));
                }
            }
            out
        }
        Expr::Call(_, site, line) => vec![(*site, *line)],
        _ => vec![],
    }
}

/// A parameter's value is chosen by callers, so it is not visible here.
fn opaque(lk: &mut Linker, sym: &str) -> bool {
    let (scope, name) = sym.rsplit_once('.').unwrap_or(("", sym));
    let (scope, name) = (lk.sym(scope), lk.sym(name));
    let Some(bs) = lk.bound(scope, name) else {
        return false;
    };
    bs.iter().any(|b| matches!(b, Binding::Param { .. }))
}

pub(crate) fn values(lk: &mut Linker, o: &Out, x: &Expr, scope: Id) -> Vec<String> {
    let mut out = vec![];
    value_into(lk, o, x, scope, &mut out);
    out
}

fn value_into(lk: &mut Linker, o: &Out, x: &Expr, scope: Id, out: &mut Vec<String>) {
    match x {
        Expr::List(xs) | Expr::Union(xs) => {
            for i in xs {
                value_into(lk, o, i, scope, out);
            }
        }
        // A surrogate is not printable, so q would mark it the same way.
        Expr::Str(v) => out.push(format!("str({})", q(&v.to_marked()))),
        Expr::Int(v) if v.unsigned_abs() < 1 << 31 => out.push(format!("int({v})")),
        Expr::None => out.push("none".into()),
        Expr::FStr(xs) => {
            for i in xs {
                if let Expr::Attr(_, n) = i {
                    out.push(format!("attr({})", q(n)));
                }
            }
            out.push("other".into());
        }
        Expr::Ellipsis => out.push("ellipsis".into()),
        Expr::Call(_, site, line) => out.push(format!("result({})", o.at(*line, *site))),
        Expr::Dict(pairs) => dict_values(lk, o, pairs, scope, out),
        Expr::Sub(inner, index) => {
            value_into(lk, o, inner, scope, out);
            value_into(lk, o, index, scope, out);
        }
        Expr::Name(_) | Expr::Attr(..) => {
            if let Expr::Attr(_, n) = x {
                out.push(format!("attr({})", q(n)));
            }
            let sym = lk.ev(x, scope).sym;
            match lk.text(sym) {
                Some(s) if !opaque(lk, &s) => out.push(format!("ref({})", q(&s))),
                _ => out.push("unknown".into()),
            }
        }
        _ => out.push("other".into()),
    }
}

/// Keys one and two levels deep, then the values themselves.
fn dict_values(
    lk: &mut Linker,
    o: &Out,
    pairs: &[(Option<Expr>, Expr)],
    scope: Id,
    out: &mut Vec<String>,
) {
    for (key, v) in pairs {
        if let Some(key) = key {
            for k in values(lk, o, key, scope) {
                out.push(format!("key({k})"));
                if let Expr::Dict(inner) = v {
                    for (k2, _) in inner {
                        if let Some(k2) = k2 {
                            for k2 in values(lk, o, k2, scope) {
                                out.push(format!("key({k},{k2})"));
                            }
                        }
                    }
                }
            }
        }
        value_into(lk, o, v, scope, out);
    }
}
