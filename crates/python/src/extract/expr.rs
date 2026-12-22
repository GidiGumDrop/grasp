//! Expressions.

use super::*;
use ruff_python_ast::{
    Comprehension, ExprCall, ExprCompare, InterpolatedStringElement, StringLiteral,
};

impl Parser<'_> {
    pub(super) fn expr(&mut self, n: &Expr) {
        grasp_syntax::deep(|| self.expr_at(n))
    }

    fn expr_at(&mut self, n: &Expr) {
        match n {
            Expr::Call(c) => self.call(c),
            Expr::Compare(c) => self.compare(c),
            Expr::StringLiteral(s) => self.mention(s.value.to_str()),
            Expr::Name(_) | Expr::Attribute(_) => self.reference(n),
            Expr::Named(x) => {
                if self.want.has(ir::Want::LINK) {
                    let value = self.conv(&x.value, false);
                    self.bind_target(&x.target, Some(value), None, VarKind::Var);
                }
                self.expr(&x.value);
            }
            // Generators first so comprehension variables are bound.
            Expr::ListComp(c) => self.comprehension(&c.generators, [Some(&c.elt), None]),
            Expr::SetComp(c) => self.comprehension(&c.generators, [Some(&c.elt), None]),
            Expr::Generator(c) => self.comprehension(&c.generators, [Some(&c.elt), None]),
            Expr::DictComp(c) => {
                self.comprehension(&c.generators, [c.key.as_deref(), Some(&c.value)]);
            }
            Expr::Lambda(l) => {
                for p in l.parameters.iter().flat_map(|p| p.iter()) {
                    p.default().into_iter().for_each(|d| self.expr(d));
                    self.bind_unknown(p.name());
                }
                self.expr(&l.body);
            }
            Expr::FString(f) => {
                let mut text = String::new();
                for part in f.value.iter() {
                    match part {
                        FStringPartRef::Literal(StringLiteral { value, .. }) => {
                            text.push_str(value);
                        }
                        FStringPartRef::FString(f) => {
                            self.interpolated(f.elements.iter(), &mut text)
                        }
                    }
                }
                self.mention(&text);
            }
            Expr::TString(t) => {
                let mut text = String::new();
                self.interpolated(t.value.elements(), &mut text);
                self.mention(&text);
            }
            _ => Node::Expr(n).children(&mut |c| self.child(c)),
        }
    }

    /// The pieces of an f-string: each run of text between two values is a string of its own.
    fn interpolated<'e>(
        &mut self,
        elements: impl Iterator<Item = &'e InterpolatedStringElement>,
        text: &mut String,
    ) {
        for e in elements {
            match e {
                InterpolatedStringElement::Literal(l) => text.push_str(&l.value),
                InterpolatedStringElement::Interpolation(i) => {
                    // `{x=}` shows its own text before the value.
                    text.extend(i.debug_text.iter().map(|d| d.as_str()));
                    self.mention(&std::mem::take(text));
                    self.expr(&i.expression);
                    if let Some(spec) = &i.format_spec {
                        let mut text = String::new();
                        self.interpolated(spec.elements.iter(), &mut text);
                        self.mention(&text);
                    }
                }
            }
        }
    }

    /// The names a string spells, dotted ones in parts.
    fn mention(&mut self, s: &str) {
        if self.want.has(ir::Want::NAMES) && ident(s) && s.chars().count() < 200 {
            let parts = s.split('.').map(|p| self.names.get(p));
            self.ir.mentioned.extend(parts);
        }
    }

    /// A call site, then what its function and arguments contain.
    fn call(&mut self, n: &ExprCall) {
        let (args, keywords) = (&n.arguments.args, &n.arguments.keywords);
        if self.want.has(ir::Want::CALLS) {
            let func = self.conv(&n.func, false);
            let name = match &func {
                Ex::Attr(_, name) | Ex::Name(name) => *name,
                _ => self.names.get("?"),
            };
            let mut converted = vec![];
            if self.want.has(ir::Want::ARGS) || self.want.has(ir::Want::FLOW) {
                let args = args.iter().enumerate();
                converted.extend(args.map(|(i, x)| (ArgKey::Pos(i), self.conv(x, false))));
                converted.extend(keywords.iter().map(|k| {
                    let key = k.arg.as_ref().map_or("**", |a| a.as_str());
                    (ArgKey::Kw(self.names.get(key)), self.conv(&k.value, false))
                }));
            }
            self.ir.calls.push(ir::Call {
                site: self.src.site(n.range()),
                line: self.src.line(n.start()),
                owner: self.at.owner,
                ctx: self.at.ctx,
                param: self.at.param,
                name,
                func,
                args: converted,
                scope: self.at.scope,
            });
            if self.want.has(ir::Want::NAMES) {
                for k in keywords.iter().filter_map(|k| k.arg.as_ref()) {
                    let k = self.names.get(k);
                    self.ir.names.insert(k);
                    self.ir.mentioned.insert(k);
                }
            }
        }
        self.expr(&n.func);
        args.iter().for_each(|x| self.expr(x));
        keywords.iter().for_each(|k| self.expr(&k.value));
    }

    /// Names on one side of a comparison, against those on the others.
    fn compare(&mut self, n: &ExprCompare) {
        if self.want.has(ir::Want::COMPARES) {
            let mut names: Vec<Vec<Ex>> = vec![];
            for side in &*n.operands {
                let mut found = vec![];
                Node::Expr(side).walk(|x| {
                    if let Node::Expr(x @ (Expr::Name(_) | Expr::Attribute(_))) = x {
                        found.push(self.conv(x, false));
                    }
                });
                names.push(found);
            }
            for (i, left) in names.iter().enumerate() {
                let others = names.iter().enumerate().filter(|(j, _)| *j != i);
                let right: Vec<_> = others.flat_map(|(_, o)| o.iter().cloned()).collect();
                if !left.is_empty() && !right.is_empty() {
                    self.ir.compares.push(ir::Compare {
                        owner: self.at.owner,
                        line: self.src.line(n.start()),
                        left: left.clone(),
                        right,
                        scope: self.at.scope,
                    });
                }
            }
        }
        n.operands.iter().for_each(|e| self.expr(e));
    }

    /// A name or attribute chain: a ref, the names mentioned, and every three in a row.
    fn reference(&mut self, n: &Expr) {
        if self.want.has(ir::Want::REFS) {
            let r = ir::Ref {
                owner: self.at.owner,
                line: self.src.line(n.start()),
                ctx: self.at.ctx,
                param: self.at.param,
                expr: self.conv(n, false),
                scope: self.at.scope,
            };
            self.ir.refs.push(r);
        }
        let (mut head, mut chain) = (n, vec![]);
        while let Expr::Attribute(a) = head {
            chain.push(self.names.get(&a.attr));
            head = &a.value;
        }
        chain.push(self.names.get(match head {
            Expr::Name(x) => &x.id,
            _ => "?",
        }));
        if self.want.has(ir::Want::NAMES) {
            self.ir.mentioned.extend(chain.iter().copied());
        }
        if self.want.has(ir::Want::ACCESS) {
            for three in chain.windows(3) {
                self.ir.access.push(ir::Access {
                    owner: self.at.owner,
                    line: self.src.line(n.start()),
                    names: [three[0], three[1], three[2]],
                });
            }
        }
        if !head.is_name_expr() {
            self.expr(head);
        }
    }

    fn comprehension(&mut self, gens: &[Comprehension], elt: [Option<&Expr>; 2]) {
        for g in gens {
            self.bind_target(&g.target, None, None, VarKind::Var);
            self.expr(&g.iter);
            g.ifs.iter().for_each(|x| self.expr(x));
        }
        elt.into_iter().flatten().for_each(|e| self.expr(e));
    }
}
