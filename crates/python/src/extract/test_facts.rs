//! Function bodies (hash and size) and tests (how strongly they assert).

use super::*;

impl<'a> Parser<'a> {
    pub(super) fn test_facts(&mut self, n: &ast::Def, sym: &str, in_class: bool) {
        if self.want.has(ir::Want::BODIES) {
            let mut body: &[Stmt] = &n.body;
            if let Some(Stmt {
                kind:
                    S::Expr(Expr {
                        kind: E::Constant(_),
                        ..
                    }),
                ..
            }) = body.first()
            {
                body = &body[1..]; // a docstring, or a lone `...`
            }
            let size = body
                .iter()
                .flat_map(|s| Node::Stmt(s).walk())
                .filter(|x| {
                    matches!(
                        x,
                        Node::Stmt(_)
                            | Node::Expr(Expr {
                                kind: E::Call(..),
                                ..
                            })
                    )
                })
                .count();
            let hash = self.text.digest(body);
            self.ir.bodies.push(ir::Body {
                sym: sym.into(),
                hash,
                size: size as u32,
            });
        }
        if !self.want.has(ir::Want::TESTS)
            || !(self.path.split('/').any(|p| p == "tests") || is_test_file(self.path))
        {
            return;
        }
        let collected = n.name.starts_with("test")
            && is_test_file(self.path)
            && !(in_class && !last(&self.scope).starts_with("Test"));
        let (mut strong, mut weak) = (0, 0);
        // Assertions after an unconditional return never run.
        let end = n
            .body
            .iter()
            .position(|s| matches!(s.kind, S::Return(_)))
            .unwrap_or(n.body.len());
        for x in n.body[..end].iter().flat_map(|s| Node::Stmt(s).walk()) {
            match x {
                Node::Stmt(Stmt {
                    kind: S::Assert(t, _),
                    ..
                }) => match strength(t) {
                    2 => strong += 1,
                    1 => weak += 1,
                    _ => {}
                },
                Node::Expr(Expr {
                    kind: E::Call(f, ..),
                    ..
                }) => {
                    let name = match &f.kind {
                        E::Attribute(_, a) => a.as_str(),
                        E::Name(id) => id.as_str(),
                        _ => "",
                    };
                    if matches!(name, "raises" | "warns" | "fail") || name.starts_with("assert_") {
                        strong += 1;
                    }
                }
                _ => {}
            }
        }
        self.ir.tests.push(ir::Test {
            sym: sym.into(),
            collected,
            strong,
            weak,
        });
    }
}

/// 2: pins a value. 1: shape only (truthy, not None, isinstance). 0: always true.
fn strength(t: &Expr) -> u8 {
    match &t.kind {
        E::Constant(_) => 0,
        E::BoolOp(op, vs) => {
            let s = vs.iter().map(strength);
            match op {
                ast::BoolOp::And => s.max().unwrap_or(1),
                ast::BoolOp::Or => s.min().unwrap_or(1),
            }
        }
        E::Compare(left, ops, cs) => {
            if left.same(&cs[0]) {
                return 0;
            }
            let none = matches!(cs[0].kind, E::Constant(Const::None));
            if ops[0] == ast::CmpOp::IsNot && none {
                return 1;
            }
            use ast::CmpOp::*;
            if matches!(ops[0], Eq | Is | In | NotIn | NotEq) {
                2
            } else {
                1
            }
        }
        E::UnaryOp(_, operand) => strength(operand),
        _ => 1,
    }
}
