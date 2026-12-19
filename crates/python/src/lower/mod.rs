//! tree-sitter's Python tree lowered to `ast`'s: the same nodes, fields and positions.

mod compound;
mod expr;
mod params;
mod stmt;
mod string;

use crate::ast::*;
use crate::strings::{self, Prefix};
use grasp_ir::PyStr;
use std::cell::Cell;
use tree_sitter::Node;

pub type Res<T> = Result<T, String>;

fn named(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.named_children(&mut c)
        .filter(|x| !matches!(x.kind(), "comment" | "line_continuation"))
        .collect()
}

fn all(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.children(&mut c).collect()
}

fn req<'t>(n: Node<'t>, f: &str) -> Res<Node<'t>> {
    n.child_by_field_name(f).ok_or_else(|| {
        format!(
            "line {}: `{}` without {f}",
            n.start_position().row + 1,
            n.kind()
        )
    })
}

fn bx(e: Expr) -> Box<Expr> {
    Box::new(e)
}

/// A piece of a string literal: text, or an f-string's formatted value.
enum Piece {
    Text(grasp_ir::PyStr),
    Value(Expr),
}

pub struct Lower<'s> {
    src: &'s [u8],
    /// Added to every offset: a string annotation parsed apart is placed past the file.
    base: usize,
    /// While lowering `*a.b` that tree-sitter read as `(*a).b`: where the star is, and where
    /// what it applies to starts. Nodes starting at the star start after it instead.
    unstar: Cell<Option<(usize, Pos)>>,
    /// While lowering `type(x).a` that tree-sitter read as the keyword `type` and `(x).a`:
    /// where `(x)` starts, and where `type` is. Nodes starting at `(x)` start at `type` instead.
    retype: Cell<Option<(usize, Pos)>>,
}

/// The node at the head of an attribute, call or subscript chain.
fn chain_head(mut n: Node) -> Node {
    loop {
        let next = match n.kind() {
            "attribute" => n.child_by_field_name("object"),
            "call" => n.child_by_field_name("function"),
            "subscript" => n.child_by_field_name("value"),
            _ => None,
        };
        match next {
            Some(m) => n = m,
            None => return n,
        }
    }
}

/// Whether an expression can be assigned to.
fn assignable(e: &Expr) -> bool {
    match &e.kind {
        E::Name(_) | E::Attribute(..) | E::Subscript(..) => true,
        E::Tuple(xs) | E::List(xs) => xs.iter().all(|x| match &x.kind {
            E::Starred(v) => assignable(v),
            _ => assignable(x),
        }),
        _ => false,
    }
}

/// `*x`, however tree-sitter nests it, with or without a `type` around it.
fn starred(n: Node) -> bool {
    let n = unwrap_type(n);
    matches!(n.kind(), "list_splat" | "splat_type") || star_head(n).is_some()
}

fn unwrap_type(n: Node) -> Node {
    match (n.kind(), named(n).as_slice()) {
        ("type", [c]) => *c,
        _ => n,
    }
}

/// The `*x` at the head of an attribute, call or subscript chain, if any.
fn star_head(mut n: Node) -> Option<Node> {
    loop {
        n = match n.kind() {
            "attribute" => n.child_by_field_name("object")?,
            "call" => n.child_by_field_name("function")?,
            "subscript" => n.child_by_field_name("value")?,
            "list_splat" => return Some(n),
            _ => return None,
        };
    }
}

impl<'s> Lower<'s> {
    pub fn new(src: &'s [u8], base: usize) -> Self {
        Lower {
            src,
            base,
            unstar: Cell::new(None),
            retype: Cell::new(None),
        }
    }

    fn pos(&self, n: Node) -> Pos {
        let (s, e) = (n.start_position(), n.end_position());
        let p = Pos {
            line: s.row as u32 + 1,
            col: s.column as u32,
            end_line: e.row as u32 + 1,
            end_col: e.column as u32,
            start: self.base + n.start_byte(),
            end: self.base + n.end_byte(),
        };
        match (self.unstar.get(), self.retype.get()) {
            (Some((at, from)), _) | (_, Some((at, from))) if at == p.start => Pos {
                line: from.line,
                col: from.col,
                start: from.start,
                ..p
            },
            _ => p,
        }
    }

    pub fn statement(&self, n: Node) -> Res<Stmt> {
        self.stmt(n)
    }

    fn text(&self, n: Node) -> &'s str {
        std::str::from_utf8(&self.src[n.byte_range()]).unwrap_or("")
    }

    fn at(&self, a: usize, b: usize) -> &'s str {
        std::str::from_utf8(&self.src[a..b]).unwrap_or("")
    }

    pub fn block(&self, n: Node) -> Res<Vec<Stmt>> {
        let mut out = vec![];
        for c in named(n) {
            out.push(self.stmt(c)?);
        }
        Ok(out)
    }

    fn exprs(&self, ns: &[Node]) -> Res<Vec<Expr>> {
        ns.iter().map(|&n| self.expr(n)).collect()
    }

    fn opt_child(&self, n: Node) -> Res<Option<Expr>> {
        named(n).first().map(|&c| self.expr(c)).transpose()
    }

    fn else_body(&self, n: Node) -> Res<Vec<Stmt>> {
        match n.child_by_field_name("alternative") {
            Some(e) => self.block(req(e, "body")?),
            None => Ok(vec![]),
        }
    }
}
