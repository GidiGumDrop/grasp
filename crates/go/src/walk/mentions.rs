//! What a function names: mentions, chains of names, comparisons.

use super::*;

impl Walk {
    /// A mention by `owner` of what `expr` names.
    pub(super) fn refer_as(
        &mut self,
        owner: Sym,
        n: Node,
        ctx: &'static str,
        param: Option<Sym>,
        expr: Expr,
    ) {
        if self.want.has(Want::REFS) {
            let exprs = match expr {
                Expr::List(all) => all,
                one => vec![one],
            };
            for expr in exprs {
                self.ir.refs.push(Ref {
                    owner,
                    line: n.line(),
                    ctx,
                    param,
                    expr,
                    scope: self.look,
                });
            }
        }
    }

    /// A name or `a.b.c`: a mention of it, and each three names of it in a row.
    pub(super) fn mention(&mut self, n: Node) {
        let whole = self.expr(n);
        self.refer_as(self.owner, n, "body", None, whole);
        let mut at = n;
        while at.kind() == Kind::Selector {
            let (Some(of), Some(name)) = (at.get(Field::Value), at.get(Field::Field)) else {
                return;
            };
            if self.want.has(Want::ACCESS)
                && let (Some(root), Some(mid)) = (of.get(Field::Value), of.get(Field::Field))
                && root.kind() == Kind::Identifier
            {
                self.ir.access.push(Access {
                    owner: self.owner,
                    line: at.line(),
                    names: [name, mid, root].map(|n| self.names.get(n.text())),
                });
            }
            at = of;
        }
        if at.kind() != Kind::Identifier {
            self.visit(at);
        }
    }

    pub(super) fn comparison(&mut self, n: Node) {
        if self.want.has(Want::COMPARES)
            && let (Some(l), Some(r)) = (n.get(Field::Left), n.get(Field::Right))
        {
            let (l, r) = (vec![self.expr(l)], vec![self.expr(r)]);
            for (left, right) in [(l.clone(), r.clone()), (r, l)] {
                self.ir.compares.push(Compare {
                    owner: self.owner,
                    line: n.line(),
                    left,
                    right,
                    scope: self.look,
                });
            }
        }
        self.children(n);
    }
}
