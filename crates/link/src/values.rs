//! What a call's arguments and a variable are set to, as `arg` and `value` facts read them,
//! and the calls a value came from.

use crate::fact::Value;
use crate::{Binding, EMPTY, Expr, Id, Linker};
use grasp_ir::{PyStr, VarKind};
use std::borrow::Cow;
use std::rc::Rc;

/// The calls that produced x, as (site, line): itself, or whatever was assigned to the local
/// variable.
pub(crate) fn origins(lk: &mut Linker, x: &Expr, scope: Id) -> Vec<(u32, u32)> {
    match x {
        Expr::Name(n) => {
            let Some(bs) = lk.bound(scope, *n) else {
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
fn opaque(lk: &mut Linker, sym: Id) -> bool {
    let (scope, name) = lk.cut(sym);
    let Some(bs) = lk.bound(scope, name) else {
        return false;
    };
    bs.iter().any(|b| matches!(b, Binding::Param { .. }))
}

pub(crate) fn text(s: &PyStr) -> Value<'_> {
    // A surrogate is not printable, so quoting would mark it the same way.
    Value::Str(match s.as_str() {
        Some(s) => Cow::Borrowed(s),
        None => Cow::Owned(s.to_marked()),
    })
}

pub(crate) fn values<'x>(lk: &mut Linker, x: &'x Expr, scope: Id) -> Vec<Value<'x>> {
    let mut out = vec![];
    value_into(lk, x, scope, &mut out);
    out
}

fn value_into<'x>(lk: &mut Linker, x: &'x Expr, scope: Id, out: &mut Vec<Value<'x>>) {
    match x {
        Expr::List(xs) | Expr::Union(xs) => {
            for i in xs {
                value_into(lk, i, scope, out);
            }
        }
        Expr::Str(v) => out.push(text(v)),
        Expr::Int(v) if v.unsigned_abs() < 1 << 31 => out.push(Value::Int(*v as i64)),
        Expr::None => out.push(Value::Word("none")),
        Expr::FStr(xs) => {
            for i in xs {
                if let Expr::Attr(_, n) = i {
                    out.push(Value::Attr(*n));
                }
            }
            out.push(Value::Word("other"));
        }
        Expr::Ellipsis => out.push(Value::Word("ellipsis")),
        Expr::Call(_, site, line) => out.push(Value::Result(*line, *site)),
        Expr::Dict(pairs) => dict_values(lk, pairs, scope, out),
        Expr::Sub(inner, index) => {
            value_into(lk, inner, scope, out);
            value_into(lk, index, scope, out);
        }
        Expr::Name(_) | Expr::Attr(..) => {
            if let Expr::Attr(_, n) = x {
                out.push(Value::Attr(*n));
            }
            out.push(match lk.ev(x, scope).sym.filter(|&s| s != EMPTY) {
                Some(s) if !opaque(lk, s) => Value::Ref(s),
                _ => Value::Word("unknown"),
            });
        }
        _ => out.push(Value::Word("other")),
    }
}

/// Keys one and two levels deep, then the values themselves.
fn dict_values<'x>(
    lk: &mut Linker,
    pairs: &'x [(Option<Expr>, Expr)],
    scope: Id,
    out: &mut Vec<Value<'x>>,
) {
    for (key, v) in pairs {
        if let Some(key) = key {
            for k in values(lk, key, scope) {
                let k = Rc::new(k);
                out.push(Value::Key(k.clone(), None));
                if let Expr::Dict(inner) = v {
                    for k2 in inner.iter().filter_map(|(k2, _)| k2.as_ref()) {
                        for k2 in values(lk, k2, scope) {
                            out.push(Value::Key(k.clone(), Some(Rc::new(k2))));
                        }
                    }
                }
            }
        }
        value_into(lk, v, scope, out);
    }
}
