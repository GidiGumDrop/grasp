//! Function bodies (hash and size) and tests (how strongly they assert).

use super::*;
use ruff_python_ast::comparable::ComparableExpr;
use ruff_python_ast::{BoolOp, CmpOp, StmtFunctionDef};

impl Parser<'_> {
    pub(super) fn test_facts(&mut self, n: &StmtFunctionDef, sym: Sym, in_class: bool) {
        if self.want.has(ir::Want::BODIES) {
            self.body_facts(&n.body, sym);
        }
        if !self.want.has(ir::Want::TESTS)
            || !(self.ir.path.split('/').any(|p| p == "tests") || is_test_file(&self.ir.path))
        {
            return;
        }
        let collected = n.name.starts_with("test")
            && is_test_file(&self.ir.path)
            && !(in_class
                && !self.names[self.at.scope]
                    .rsplit('.')
                    .next()
                    .is_some_and(|c| c.starts_with("Test")));
        let (mut strong, mut weak) = (0, 0);
        // Assertions after an unconditional return never run.
        let runs = n.body.iter().take_while(|s| !matches!(s, Stmt::Return(_)));
        for s in runs {
            Node::Stmt(s).walk(|x| match x {
                Node::Stmt(Stmt::Assert(a)) => match strength(&a.test) {
                    2 => strong += 1,
                    1 => weak += 1,
                    _ => {}
                },
                Node::Expr(Expr::Call(c)) => {
                    let name = last_name(&c.func);
                    if matches!(name, "raises" | "warns" | "fail") || name.starts_with("assert_") {
                        strong += 1;
                    }
                }
                _ => {}
            });
        }
        self.ir.tests.push(ir::Test {
            sym,
            collected,
            strong,
            weak,
        });
    }

    fn body_facts(&mut self, body: &[Stmt], sym: Sym) {
        let body = match body {
            // A docstring, or a lone `...`.
            [Stmt::Expr(e), rest @ ..] if e.value.is_literal_expr() => rest,
            _ => body,
        };
        let mut size = 0;
        for s in body {
            Node::Stmt(s).walk(|x| {
                let counts = matches!(x, Node::Stmt(_) | Node::Expr(Expr::Call(_)));
                // `elif` is an `if` in the `else` before it.
                let elif = matches!(x, Node::Elif(c) if c.test.is_some());
                size += u32::from(counts || elif);
            });
        }
        self.ir.bodies.push(ir::Body {
            sym,
            hash: self.src.digest(body, &self.comments),
            size,
        });
    }
}

/// 2: pins a value. 1: shape only (truthy, not None, isinstance). 0: always true.
fn strength(t: &Expr) -> u8 {
    match t {
        Expr::BoolOp(b) => {
            let s = b.values.iter().map(strength);
            match b.op {
                BoolOp::And => s.max().unwrap_or(1),
                BoolOp::Or => s.min().unwrap_or(1),
            }
        }
        Expr::Compare(c) => {
            let ([left, right, ..], [op, ..]) = (&*c.operands, &*c.ops) else {
                return 1;
            };
            if ComparableExpr::from(left) == ComparableExpr::from(right) {
                return 0;
            }
            match op {
                CmpOp::IsNot if right.is_none_literal_expr() => 1,
                CmpOp::Eq | CmpOp::Is | CmpOp::In | CmpOp::NotIn | CmpOp::NotEq => 2,
                _ => 1,
            }
        }
        Expr::UnaryOp(u) => strength(&u.operand),
        t if t.is_literal_expr() => 0,
        _ => 1,
    }
}
