//! Expressions, visited in the reference's order.

use super::*;

impl<'a> Parser<'a> {
    pub(super) fn expr(&mut self, n: &Expr) {
        grasp_syntax::deep(|| self.expr_at(n))
    }

    pub(super) fn expr_at(&mut self, n: &Expr) {
        match &n.kind {
            E::Call(func, args, keywords) => self.call(n, func, args, keywords),
            E::Compare(left, _, comparators) => self.compare(n, left, comparators),
            E::Constant(c) => {
                if self.want.has(ir::Want::NAMES)
                    && let Some(v) = match c {
                        Const::Str(v) => v.as_str(),
                        _ => None,
                    }
                    && v.chars().count() < 200
                    && ident(v)
                {
                    self.ir.mentioned.extend(v.split('.').map(String::from));
                }
            }
            E::Name(_) | E::Attribute(..) => self.reference(n),
            E::NamedExpr(t, v) => {
                if self.want.has(ir::Want::LINK) {
                    let value = self.conv(v, false);
                    self.bind_target(t, Some(value), None, VarKind::Var);
                }
                self.expr(v);
            }
            E::ListComp(elt, gens) | E::SetComp(elt, gens) | E::GeneratorExp(elt, gens) => {
                // Generators first so comprehension variables are bound.
                gens.iter().for_each(|g| self.comprehension(g));
                self.expr(elt);
            }
            E::DictComp(k, v, gens) => {
                gens.iter().for_each(|g| self.comprehension(g));
                self.expr(k);
                self.expr(v);
            }
            E::Lambda(args, body) => {
                args.defaults
                    .iter()
                    .chain(args.kw_defaults.iter().flatten())
                    .for_each(|d| self.expr(d));
                for p in args
                    .posonly
                    .iter()
                    .chain(&args.args)
                    .chain(&args.kwonly)
                    .chain(&args.vararg)
                    .chain(&args.kwarg)
                {
                    self.bind_unknown(&p.name);
                }
                self.expr(body);
            }
            _ => self.generic(Node::Expr(n)),
        }
    }

    /// A call site, then what its function and arguments contain.
    fn call(&mut self, n: &Expr, func: &Expr, args: &[Expr], keywords: &[ast::Keyword]) {
        if !self.want.has(ir::Want::CALLS) {
            self.expr(func);
            args.iter().for_each(|x| self.expr(x));
            keywords.iter().for_each(|k| self.expr(&k.value));
            return;
        }
        let f = self.conv(func, false);
        let mut a: Vec<(ArgKey, ir::Expr)> =
            if self.want.has(ir::Want::ARGS) || self.want.has(ir::Want::FLOW) {
                let mut v: Vec<_> = args
                    .iter()
                    .enumerate()
                    .map(|(i, x)| (ArgKey::Pos(i), self.conv(x, false)))
                    .collect();
                for k in keywords {
                    let key = ArgKey::Kw(k.arg.clone().unwrap_or_else(|| "**".into()));
                    v.push((key, self.conv(&k.value, false)));
                }
                v
            } else {
                Vec::new()
            };
        let _ = &mut a;
        let name = match &f {
            ir::Expr::Attr(_, attr) => attr.clone(),
            ir::Expr::Name(id) => id.clone(),
            _ => "?".into(),
        };
        let call = ir::Call {
            site: self.site(n),
            line: n.pos.line,
            owner: self.owner.clone(),
            ctx: self.ctx,
            param: self.param.clone(),
            name,
            func: f,
            args: a,
            scope: self.scope.clone(),
        };
        self.ir.calls.push(call);
        if self.want.has(ir::Want::NAMES) {
            for k in keywords.iter().filter_map(|k| k.arg.as_ref()) {
                self.ir.names.insert(k.clone());
                self.ir.mentioned.insert(k.clone());
            }
        }
        self.expr(func);
        args.iter().for_each(|x| self.expr(x));
        keywords.iter().for_each(|k| self.expr(&k.value));
    }

    /// Names on one side of a comparison, against those on the others.
    fn compare(&mut self, n: &Expr, left: &Expr, comparators: &[Expr]) {
        if !self.want.has(ir::Want::COMPARES) {
            self.expr(left);
            comparators.iter().for_each(|e| self.expr(e));
            return;
        }
        let sides: Vec<&Expr> = std::iter::once(left).chain(comparators).collect();
        let names: Vec<Vec<ir::Expr>> = sides
            .iter()
            .map(|e| {
                Node::Expr(e)
                    .walk()
                    .into_iter()
                    .filter_map(|x| match x {
                        Node::Expr(
                            x @ Expr {
                                kind: E::Name(_) | E::Attribute(..),
                                ..
                            },
                        ) => Some(self.conv(x, false)),
                        _ => None,
                    })
                    .collect()
            })
            .collect();
        for (i, left) in names.iter().enumerate() {
            let right: Vec<ir::Expr> = names
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .flat_map(|(_, o)| o.iter().cloned())
                .collect();
            if !left.is_empty() && !right.is_empty() {
                let c = ir::Compare {
                    owner: self.owner.clone(),
                    line: n.pos.line,
                    left: left.clone(),
                    right,
                    scope: self.scope.clone(),
                };
                self.ir.compares.push(c);
            }
        }
        sides.iter().for_each(|e| self.expr(e));
    }

    /// A name or attribute chain: a ref, the names mentioned, and every three in a row.
    fn reference(&mut self, n: &Expr) {
        if self.want.has(ir::Want::REFS) {
            let r = ir::Ref {
                owner: self.owner.clone(),
                line: n.pos.line,
                ctx: self.ctx,
                param: self.param.clone(),
                expr: self.conv(n, false),
                scope: self.scope.clone(),
            };
            self.ir.refs.push(r);
        }
        if !self.want.has(ir::Want::NAMES) && !self.want.has(ir::Want::ACCESS) {
            let mut v = n;
            while let E::Attribute(inner, _) = &v.kind {
                v = inner;
            }
            if !matches!(v.kind, E::Name(_)) {
                self.expr(v);
            }
            return;
        }
        let (mut v, mut chain) = (n, vec![]);
        while let E::Attribute(inner, attr) = &v.kind {
            chain.push(attr.clone());
            v = inner;
        }
        chain.push(match &v.kind {
            E::Name(id) => id.clone(),
            _ => "?".into(),
        });
        if self.want.has(ir::Want::NAMES) {
            self.ir.mentioned.extend(chain.iter().cloned());
        }
        for i in 0..chain.len().saturating_sub(2) {
            let names = [chain[i].clone(), chain[i + 1].clone(), chain[i + 2].clone()];
            let access = ir::Access {
                owner: self.owner.clone(),
                line: n.pos.line,
                names,
            };
            self.ir.access.push(access);
        }
        if !matches!(v.kind, E::Name(_)) {
            self.expr(v);
        }
    }

    /// `ast`'s generic visit: every child, statements as statements.
    pub(super) fn generic(&mut self, n: Node) {
        for c in n.children() {
            match c {
                Node::Stmt(s) => self.stmt(s),
                Node::Expr(e) => self.expr(e),
                Node::Comprehension(g) => self.comprehension(g),
                other => self.generic(other),
            }
        }
    }

    pub(super) fn comprehension(&mut self, g: &ast::Comprehension) {
        self.bind_target(&g.target, None, None, VarKind::Var);
        self.expr(&g.iter);
        g.ifs.iter().for_each(|x| self.expr(x));
    }
}
