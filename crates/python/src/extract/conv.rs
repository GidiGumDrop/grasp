//! Expressions to IR expressions.

use super::*;
use grasp_syntax::Nested;
use ruff_python_ast::{InterpolatedStringElement, Operator};

/// An expression of `src` in the IR. In an annotation, strings are the expressions they quote.
pub(crate) fn conv(src: &Source, names: &mut Names, n: &Expr, ann: bool) -> Ex {
    let x = Nested::down(
        &mut (src, names),
        |w| &w.0.nested,
        |w| conv_at(w.0, w.1, n, ann),
    );
    x.unwrap_or(Ex::Unknown)
}

fn conv_at(src: &Source, names: &mut Names, n: &Expr, ann: bool) -> Ex {
    let mut c = |x: &Expr| conv(src, names, x, ann);
    match n {
        Expr::Name(x) => Ex::Name(names.get(&x.id)),
        Expr::Attribute(a) => Ex::Attr(Box::new(c(&a.value)), names.get(&a.attr)),
        Expr::Call(f) => Ex::Call(
            Box::new(conv(src, names, &f.func, false)),
            src.site(f.range()),
            src.line(n.start()),
        ),
        Expr::Await(a) => c(&a.value),
        Expr::Starred(s) => c(&s.value),
        Expr::Named(x) => c(&x.value),
        Expr::Subscript(s) => Ex::Sub(Box::new(c(&s.value)), Box::new(c(&s.slice))),
        Expr::Tuple(t) => Ex::List(t.elts.iter().map(c).collect()),
        Expr::List(l) => Ex::List(l.elts.iter().map(c).collect()),
        Expr::Set(s) => Ex::List(s.elts.iter().map(c).collect()),
        Expr::FString(f) => Ex::FStr(
            f.value
                .elements()
                .filter_map(|e| match e {
                    InterpolatedStringElement::Interpolation(i) => Some(c(&i.expression)),
                    InterpolatedStringElement::Literal(_) => None,
                })
                .collect(),
        ),
        Expr::Dict(d) => Ex::Dict(
            d.items
                .iter()
                .map(|i| (i.key.as_ref().map(&mut c), c(&i.value)))
                .collect(),
        ),
        Expr::BinOp(b) if b.op == Operator::BitOr => Ex::Union(vec![c(&b.left), c(&b.right)]),
        Expr::If(i) => Ex::Union(vec![c(&i.body), c(&i.orelse)]),
        Expr::BoolOp(b) => Ex::Union(b.values.iter().map(c).collect()),
        Expr::EllipsisLiteral(_) => Ex::Ellipsis,
        Expr::NoneLiteral(_) => Ex::None,
        Expr::BooleanLiteral(b) => Ex::Int(b.value.into()),
        Expr::NumberLiteral(n) => match src.integer(n) {
            Some(ir::Expr::Int(i)) => Ex::Int(i),
            Some(ir::Expr::BigInt(i)) => Ex::BigInt(i),
            _ => Ex::Unknown,
        },
        Expr::StringLiteral(s) if ann => match quoted(src.string(s)) {
            Some((inner, tree)) => {
                expression(&tree).map_or(Ex::Unknown, |e| conv(&inner, names, e, true))
            }
            None => Ex::Unknown,
        },
        Expr::StringLiteral(s) => Ex::Str(src.string(s).prefix(200)),
        _ => Ex::Unknown,
    }
}

/// A string annotation as `ast.parse(s, mode="eval")` reads it, or None where that fails: its
/// text, and a tree holding that one expression. Python cannot parse a string with a surrogate.
pub(super) fn quoted(s: ir::PyStr) -> Option<(Rc<Source<'static>>, Tree)> {
    let text = s.as_str()?;
    let tree = Tree::parse(text).ok()?;
    expression(&tree)?;
    // Its calls are not the file's: they get no numbers.
    let source = Source::new(text.to_string().into(), vec![]);
    Some((Rc::new(source), tree))
}

/// The one expression a string annotation holds.
pub(super) fn expression(tree: &Tree) -> Option<&Expr> {
    match tree.body() {
        [Stmt::Expr(e)] => match &*e.value {
            Expr::Starred(_) | Expr::Named(_) | Expr::Yield(_) | Expr::YieldFrom(_) => None,
            e => Some(e),
        },
        _ => None,
    }
}
