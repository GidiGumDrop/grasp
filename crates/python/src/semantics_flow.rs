//! Data flow inside a function: where values come from, and where they go.

use super::{Semantics, given};
use crate::tree::Node;
use grasp_ir::Want;
use grasp_syntax::flow::{Sources, derived, distinct, push_flows};
use grasp_syntax::quote;
use ruff_python_ast as ast;
use ruff_python_ast::{ArgOrKeyword, Expr as E, ExprCall, Stmt};

/// What `for a in b` binds, and from what.
fn drawn(from: &[ast::Comprehension]) -> Vec<(&E, &E)> {
    from.iter().map(|g| (&g.target, &g.iter)).collect()
}

impl Semantics<'_> {
    fn push(&mut self, from: Sources, to: &str) {
        push_flows(self.ir, to, from);
    }

    /// What flows from the value `from` to `to`.
    pub(super) fn flow(&mut self, from: &E, to: &str) {
        if self.want.has(Want::FLOW) {
            let from = self.sources(from);
            self.push(from, to);
        }
    }

    /// The parameters of the function being read, by the places callers pass them in.
    pub(super) fn parameter_flows(&mut self) {
        if !self.want.has(Want::FLOW) {
            return;
        }
        let Some(func) = self.ir.funcs.get(self.owner) else {
            return;
        };
        let passed = func.params.iter().filter(|p| !p.is_receiver());
        let names: Vec<_> = passed.map(|p| p.name).collect();
        for (i, name) in names.into_iter().enumerate() {
            let from = format!("param({},{i})", quote(&self.names[self.owner]));
            let to = self.local(&self.names[name]);
            self.push(vec![(from, "copy")], &to);
        }
    }

    /// Each argument of a call, by its place or its name.
    pub(super) fn argument_flows(&mut self, n: &ExprCall) {
        if !self.want.has(Want::FLOW) {
            return;
        }
        let at = self.at(n);
        let mut place = 0;
        for a in given(n) {
            let key = match a {
                ArgOrKeyword::Arg(_) => {
                    place += 1;
                    (place - 1).to_string()
                }
                ArgOrKeyword::Keyword(k) => quote(k.arg.as_ref().map_or("**", |a| a.as_str())),
            };
            let from = self.sources(a.value());
            self.push(from, &format!("input({at},{key})"));
        }
    }

    /// Lets `value` flow to each target of an assignment.
    pub(super) fn assigned(&mut self, target: &E, value: &E) {
        if !self.want.has(Want::FLOW) {
            return;
        }
        let parts = |x: &'_ E| match x {
            E::Tuple(t) => Some(t.elts.clone()),
            E::List(l) => Some(l.elts.clone()),
            _ => None,
        };
        // `a, b = b, a`
        if let (Some(to), Some(from)) = (parts(target), parts(value))
            && to.len() == from.len()
            && !to.iter().chain(&from).any(E::is_starred_expr)
        {
            for (to, from) in to.iter().zip(&from) {
                self.assigned(to, from);
            }
            return;
        }
        let from = self.sources(value);
        self.into(target, from);
    }

    pub(super) fn into(&mut self, target: &E, from: Sources) {
        match target {
            E::Name(x) => {
                let to = self.local(&x.id);
                self.push(from, &to);
            }
            E::Attribute(a) => self.push(from, &format!("field(\"any\",{})", quote(&a.attr))),
            // `a[i] = b` changes `a`.
            E::Subscript(s) => self.into(&s.value, derived(from)),
            E::Starred(s) => self.into(&s.value, from),
            E::Tuple(ast::ExprTuple { elts, .. }) | E::List(ast::ExprList { elts, .. }) => {
                for t in elts {
                    self.into(t, derived(from.clone()));
                }
            }
            _ => {}
        }
    }

    /// The flows of a statement that binds names other than by `=`.
    pub(super) fn binds(&mut self, n: Node) {
        if !self.want.has(Want::FLOW) {
            return;
        }
        let each: Vec<(&E, &E)> = match n {
            Node::Stmt(Stmt::For(l)) => vec![(&l.target, &l.iter)],
            Node::Stmt(Stmt::AugAssign(a)) => vec![(&a.target, &a.value)],
            Node::Stmt(Stmt::With(w)) => {
                for i in &w.items {
                    if let Some(name) = &i.optional_vars {
                        self.assigned(name, &i.context_expr);
                    }
                }
                vec![]
            }
            Node::Expr(E::Named(x)) => {
                self.assigned(&x.target, &x.value);
                vec![]
            }
            Node::Expr(E::Yield(y)) => {
                let to = format!("ret({})", quote(&self.names[self.owner]));
                let from = y.value.as_ref().map_or(vec![], |v| self.sources(v));
                self.push(derived(from), &to);
                vec![]
            }
            Node::Expr(E::ListComp(x)) => drawn(&x.generators),
            Node::Expr(E::SetComp(x)) => drawn(&x.generators),
            Node::Expr(E::DictComp(x)) => drawn(&x.generators),
            Node::Expr(E::Generator(x)) => drawn(&x.generators),
            _ => vec![],
        };
        for (target, value) in each {
            let from = derived(self.sources(value));
            self.into(target, from);
        }
    }

    /// Where a value comes from, and whether as it is.
    fn sources(&self, n: &E) -> Sources {
        distinct(grasp_syntax::deep(|| self.sources_of(n)))
    }

    fn sources_of(&self, n: &E) -> Sources {
        let of = |parts: &[&E]| parts.iter().flat_map(|p| self.sources(p)).collect();
        match n {
            E::Name(x) => vec![(self.local(&x.id), "copy")],
            E::Call(c) => vec![(format!("result({})", self.at(c)), "copy")],
            E::Attribute(a) => {
                let mut out = vec![(format!("field(\"any\",{})", quote(&a.attr)), "copy")];
                out.extend(derived(self.sources(&a.value)));
                out
            }
            E::Named(x) => self.sources(&x.value),
            E::Await(x) => self.sources(&x.value),
            E::Starred(x) => self.sources(&x.value),
            E::If(x) => of(&[&x.body, &x.orelse]),
            E::BoolOp(x) => of(&x.values.iter().collect::<Vec<_>>()),
            // A function is not what it gives.
            E::Lambda(_) => vec![],
            E::ListComp(x) => derived(self.sources(&x.elt)),
            E::SetComp(x) => derived(self.sources(&x.elt)),
            E::Generator(x) => derived(self.sources(&x.elt)),
            _ => {
                let mut out = vec![];
                Node::Expr(n).children(&mut |c| {
                    if let Node::Expr(e) = c {
                        out.extend(derived(self.sources(e)));
                    }
                });
                out
            }
        }
    }
}
