//! Expressions to IR expressions.

use super::*;

impl<'a> Parser<'a> {
    pub(super) fn conv(&self, n: &Expr, ann: bool) -> ir::Expr {
        grasp_syntax::deep(|| self.conv_at(n, ann))
    }

    pub(super) fn conv_at(&self, n: &Expr, ann: bool) -> ir::Expr {
        let c = |x: &Expr| self.conv(x, ann);
        match &n.kind {
            E::Name(id) => ir::Expr::Name(id.clone()),
            E::Attribute(v, attr) => ir::Expr::Attr(Box::new(c(v)), attr.clone()),
            E::Call(f, ..) => {
                ir::Expr::Call(Box::new(self.conv(f, false)), self.site(n), n.pos.line)
            }
            E::Await(v) | E::Starred(v) | E::NamedExpr(_, v) => c(v),
            E::Subscript(v, s) => ir::Expr::Sub(Box::new(c(v)), Box::new(c(s))),
            E::Tuple(xs) | E::List(xs) | E::Set(xs) => ir::Expr::List(xs.iter().map(c).collect()),
            E::JoinedStr(vs) => ir::Expr::FStr(
                vs.iter()
                    .filter_map(|v| match &v.kind {
                        E::FormattedValue(x, ..) => Some(c(x)),
                        _ => None,
                    })
                    .collect(),
            ),
            E::Dict(keys, values) => ir::Expr::Dict(
                keys.iter()
                    .zip(values)
                    .map(|(k, v)| (k.as_ref().map(c), c(v)))
                    .collect(),
            ),
            E::BinOp(l, op, r) if op == "|" => ir::Expr::Union(vec![c(l), c(r)]),
            E::IfExp(_, b, o) => ir::Expr::Union(vec![c(b), c(o)]),
            E::BoolOp(_, vs) => ir::Expr::Union(vs.iter().map(c).collect()),
            E::Constant(Const::Ellipsis) => ir::Expr::Ellipsis,
            E::Constant(Const::None) => ir::Expr::None,
            E::Constant(Const::Str(v)) => {
                if ann {
                    // Python cannot parse a str with a surrogate, which it cannot encode.
                    return match v.as_str().and_then(self.snippet) {
                        Some(e) => c(&e),
                        None => ir::Expr::Unknown,
                    };
                }
                ir::Expr::Str(v.prefix(200))
            }
            E::Constant(Const::Int(v)) => ir::Expr::Int(*v),
            E::Constant(Const::BigInt(v)) => ir::Expr::BigInt(v.clone()),
            E::Constant(Const::Bool(b)) => ir::Expr::Int(*b as i128),
            _ => ir::Expr::Unknown,
        }
    }
}
