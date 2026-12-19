//! Statements, lowered.

use super::*;

impl<'s> Lower<'s> {
    pub(super) fn stmt(&self, n: Node) -> Res<Stmt> {
        grasp_syntax::deep(|| self.stmt_at(n))
    }

    pub(super) fn stmt_at(&self, n: Node) -> Res<Stmt> {
        let p = self.pos(n);
        let kind = match n.kind() {
            "expression_statement" => self.expression_statement(n, p)?,
            "return_statement" => S::Return(self.opt_child(n)?),
            "delete_statement" => self.delete(n, p)?,
            "raise_statement" => {
                let cause = n.child_by_field_name("cause");
                let exc = named(n).into_iter().find(|c| Some(*c) != cause);
                S::Raise(
                    exc.map(|e| self.expr(e)).transpose()?,
                    cause.map(|c| self.expr(c)).transpose()?,
                )
            }
            "assert_statement" => {
                let cs = self.exprs(&named(n))?;
                let mut it = cs.into_iter();
                S::Assert(it.next().ok_or("empty assert")?, it.next())
            }
            "pass_statement" => S::Pass,
            // Python 3 reads `print >>f, x` as the tuple `(print >> f), x`; other print and
            // exec statements are Python 2.
            "print_statement" if named(n).first().is_some_and(|c| c.kind() == "chevron") => {
                self.print_chevron(n, p)?
            }
            "break_statement" => S::Break,
            "continue_statement" => S::Continue,
            "global_statement" => S::Global,
            "nonlocal_statement" => S::Nonlocal,
            "import_statement" => S::Import(self.aliases(n)?),
            "future_import_statement" => {
                S::ImportFrom(Some("__future__".into()), self.aliases(n)?, 0)
            }
            "import_from_statement" => self.import_from(n)?,
            "if_statement" => self.if_statement(n)?,
            "for_statement" => S::For(
                self.expr(req(n, "left")?)?,
                self.expr(req(n, "right")?)?,
                self.block(req(n, "body")?)?,
                self.else_body(n)?,
            ),
            "while_statement" => S::While(
                self.expr(req(n, "condition")?)?,
                self.block(req(n, "body")?)?,
                self.else_body(n)?,
            ),
            "try_statement" => self.try_statement(n)?,
            "with_statement" => self.with_statement(n)?,
            "function_definition" => S::FunctionDef(Box::new(self.def(n, vec![])?)),
            "class_definition" => S::ClassDef(Box::new(self.class(n, vec![])?)),
            "decorated_definition" => return self.decorated(n),
            "match_statement" => self.match_statement(n)?,
            "type_alias_statement" => self.type_alias(n)?,
            k => return Err(format!("line {}: unsupported statement `{k}`", p.line)),
        };
        Ok(Stmt { kind, pos: p })
    }

    /// An expression, an assignment or an augmented assignment.
    fn expression_statement(&self, n: Node, p: Pos) -> Res<S> {
        let cs = named(n);
        Ok(match cs.as_slice() {
            [c] if c.kind() == "assignment" => self.assignment(*c)?,
            [c] if c.kind() == "augmented_assignment" => {
                let target = self.expr(req(*c, "left")?)?;
                if !matches!(
                    target.kind,
                    E::Name(_) | E::Attribute(..) | E::Subscript(..)
                ) {
                    return Err(format!(
                        "line {}: illegal target for augmented assignment",
                        p.line
                    ));
                }
                S::AugAssign(target, self.expr(req(*c, "right")?)?)
            }
            [c] => S::Expr(self.expr(*c)?),
            cs => S::Expr(Expr {
                kind: E::Tuple(self.exprs(cs)?),
                pos: p,
            }),
        })
    }

    fn delete(&self, n: Node, p: Pos) -> Res<S> {
        let cs = named(n);
        let targets = match cs.as_slice() {
            [c] if c.kind() == "expression_list" => self.exprs(&named(*c))?,
            cs => self.exprs(cs)?,
        };
        fn deletable(e: &Expr) -> bool {
            match &e.kind {
                E::Name(_) | E::Attribute(..) | E::Subscript(..) => true,
                E::Tuple(xs) | E::List(xs) => xs.iter().all(deletable),
                _ => false,
            }
        }
        if !targets.iter().all(deletable) {
            return Err(format!("line {}: cannot delete this", p.line));
        }
        Ok(S::Delete(targets))
    }

    /// Python 3 reads `print >>f, x` as the tuple `(print >> f), x`.
    fn print_chevron(&self, n: Node, p: Pos) -> Res<S> {
        let cs = named(n);
        let print = all(n)[0];
        let target = self.expr(named(cs[0])[0])?;
        let shift = Expr {
            pos: Pos {
                end_line: target.pos.end_line,
                end_col: target.pos.end_col,
                end: target.pos.end,
                ..p
            },
            kind: E::BinOp(
                bx(Expr {
                    kind: E::Name("print".into()),
                    pos: self.pos(print),
                }),
                ">>".into(),
                bx(target),
            ),
        };
        Ok(match cs.len() {
            1 => S::Expr(shift),
            _ => {
                let mut items = vec![shift];
                items.extend(self.exprs(&cs[1..])?);
                S::Expr(Expr {
                    kind: E::Tuple(items),
                    pos: p,
                })
            }
        })
    }

    fn import_from(&self, n: Node) -> Res<S> {
        let m = req(n, "module_name")?;
        let (module, level) = match m.kind() {
            "relative_import" => {
                let dots = named(m)
                    .iter()
                    .find(|c| c.kind() == "import_prefix")
                    .map_or(0, |c| self.text(*c).matches('.').count());
                let name = named(m).into_iter().find(|c| c.kind() == "dotted_name");
                (name.map(|d| self.dotted(d)), dots as u32)
            }
            _ => (Some(self.dotted(m)), 0),
        };
        let mut names = self.aliases(n)?;
        if named(n).iter().any(|c| c.kind() == "wildcard_import") {
            names.push(Alias {
                name: "*".into(),
                asname: None,
            });
        }
        Ok(S::ImportFrom(module, names, level))
    }

    pub(super) fn dotted(&self, n: Node) -> String {
        let parts: Vec<&str> = named(n).iter().map(|c| self.text(*c)).collect();
        parts.join(".")
    }

    pub(super) fn aliases(&self, n: Node) -> Res<Vec<Alias>> {
        let mut c = n.walk();
        let names: Vec<Node> = n.children_by_field_name("name", &mut c).collect();
        Ok(names
            .into_iter()
            .map(|a| match a.kind() {
                "aliased_import" => Alias {
                    name: a
                        .child_by_field_name("name")
                        .map_or(String::new(), |d| self.dotted(d)),
                    asname: a
                        .child_by_field_name("alias")
                        .map(|x| self.text(x).to_string()),
                },
                _ => Alias {
                    name: self.dotted(a),
                    asname: None,
                },
            })
            .collect())
    }

    pub(super) fn assignment(&self, n: Node) -> Res<S> {
        let left = self.expr(req(n, "left")?)?;
        if let Some(t) = n.child_by_field_name("type") {
            if !matches!(left.kind, E::Name(_) | E::Attribute(..) | E::Subscript(..)) {
                return Err(format!(
                    "line {}: only a single target can be annotated",
                    left.pos.line
                ));
            }
            let value = n
                .child_by_field_name("right")
                .map(|r| self.expr(r))
                .transpose()?;
            return Ok(S::AnnAssign(left, self.expr(t)?, value));
        }
        let mut targets = vec![left];
        let mut right = req(n, "right")?;
        while right.kind() == "assignment" && right.child_by_field_name("type").is_none() {
            targets.push(self.expr(req(right, "left")?)?);
            right = req(right, "right")?;
        }
        Ok(S::Assign(targets, self.expr(right)?))
    }

    pub(super) fn def(&self, n: Node, decorators: Vec<Expr>) -> Res<Def> {
        Ok(Def {
            name: self.text(req(n, "name")?).to_string(),
            args: self.arguments(n.child_by_field_name("parameters"))?,
            body: self.block(req(n, "body")?)?,
            decorators,
            returns: n
                .child_by_field_name("return_type")
                .map(|r| self.expr(r))
                .transpose()?,
            type_params: self.type_params(n.child_by_field_name("type_parameters"))?,
        })
    }

    pub(super) fn class(&self, n: Node, decorators: Vec<Expr>) -> Res<Class> {
        let (mut bases, mut keywords) = (vec![], vec![]);
        if let Some(sup) = n.child_by_field_name("superclasses") {
            self.call_args(sup, &mut bases, &mut keywords)?;
        }
        Ok(Class {
            name: self.text(req(n, "name")?).to_string(),
            bases,
            keywords,
            body: self.block(req(n, "body")?)?,
            decorators,
            type_params: self.type_params(n.child_by_field_name("type_parameters"))?,
        })
    }

    /// Whether CPython's grammar takes `d` for a type parameter's default: an expression, but
    /// no bare `:=`, and `*x` only for `*Ts`, with no operator looser than `|` in `x`.
    fn default_ok(&self, d: Node, star: bool) -> bool {
        match d.kind() {
            "named_expression" => false,
            "splat_type" => star && !self.text(d).starts_with("**"),
            "list_splat" => {
                star && named(d).first().is_some_and(|x| {
                    !matches!(
                        x.kind(),
                        "boolean_operator"
                            | "not_operator"
                            | "comparison_operator"
                            | "conditional_expression"
                            | "lambda"
                            | "named_expression"
                    )
                })
            }
            _ => true,
        }
    }

    pub(super) fn type_params(&self, n: Option<Node>) -> Res<Vec<TypeParam>> {
        let Some(n) = n else { return Ok(vec![]) };
        let mut out = vec![];
        for t in named(n) {
            // `T = int` (PEP 696): only `*Ts` takes a starred default.
            let (t, default) = match t.kind() {
                "type_default" => (req(t, "name")?, Some(req(t, "value")?)),
                _ => (t, None),
            };
            let inner = named(t).into_iter().next().unwrap_or(t);
            let bound = match inner.kind() {
                "constrained_type" => named(inner).get(1).map(|b| self.expr(*b)).transpose()?,
                _ => None,
            };
            let star = inner.kind() == "splat_type" && !self.text(inner).starts_with("**");
            if default
                .map(unwrap_type)
                .is_some_and(|d| !self.default_ok(d, star))
            {
                return Err(format!(
                    "line {}: invalid syntax",
                    t.start_position().row + 1
                ));
            }
            out.push(TypeParam {
                bound,
                default: default.map(|d| self.expr(d)).transpose()?,
            });
        }
        Ok(out)
    }
}
