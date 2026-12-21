//! Compound statements, lowered: if, try, with, match, decorated definitions and type aliases.

use super::*;

impl<'s> Lower<'s> {
    pub(super) fn if_statement(&self, n: Node) -> Res<S> {
        let alts: Vec<Node> = {
            let mut c = n.walk();
            n.children_by_field_name("alternative", &mut c).collect()
        };
        let mut orelse = vec![];
        for a in alts.iter().rev() {
            orelse = match a.kind() {
                "else_clause" => self.block(req(*a, "body")?)?,
                _ => vec![Stmt {
                    kind: S::If(
                        self.expr(req(*a, "condition")?)?,
                        self.block(req(*a, "consequence")?)?,
                        orelse,
                    ),
                    pos: self.pos(*a),
                }],
            };
        }
        Ok(S::If(
            self.expr(req(n, "condition")?)?,
            self.block(req(n, "consequence")?)?,
            orelse,
        ))
    }

    pub(super) fn try_statement(&self, n: Node) -> Res<S> {
        let (mut handlers, mut orelse, mut finally) = (vec![], vec![], vec![]);
        for c in named(n) {
            match c.kind() {
                "except_clause" | "except_group_clause" => handlers.push(self.handler(c)?),
                "else_clause" => orelse = self.block(req(c, "body")?)?,
                "finally_clause" => {
                    let b = named(c).into_iter().find(|x| x.kind() == "block");
                    finally = self.block(b.ok_or("finally without a block")?)?;
                }
                _ => {}
            }
        }
        Ok(S::Try(
            self.block(req(n, "body")?)?,
            handlers,
            orelse,
            finally,
        ))
    }

    pub(super) fn with_statement(&self, n: Node) -> Res<S> {
        let clause = named(n)
            .into_iter()
            .find(|c| c.kind() == "with_clause")
            .ok_or("with without items")?;
        let mut items = vec![];
        for item in named(clause) {
            self.with_items(req(item, "value")?, &mut items)?;
        }
        // `with (a, b):` is two items.
        if let [
            WithItem {
                context: Expr {
                    kind: E::Tuple(xs), ..
                },
                vars: None,
            },
        ] = items.as_slice()
            && named(clause).len() == 1
            && self.text(clause).trim_start().starts_with('(')
        {
            items = xs
                .iter()
                .map(|x| WithItem {
                    context: x.clone(),
                    vars: None,
                })
                .collect();
        }
        Ok(S::With(items, self.block(req(n, "body")?)?))
    }

    /// A definition with decorators: positioned at the definition, as CPython does.
    pub(super) fn decorated(&self, n: Node) -> Res<Stmt> {
        let mut decorators = vec![];
        for d in named(n).into_iter().filter(|c| c.kind() == "decorator") {
            let e = named(d).into_iter().next().ok_or("empty decorator")?;
            decorators.push(self.expr(e)?);
        }
        let def = req(n, "definition")?;
        let kind = match def.kind() {
            "function_definition" => S::FunctionDef(Box::new(self.def(def, decorators)?)),
            _ => S::ClassDef(Box::new(self.class(def, decorators)?)),
        };
        Ok(Stmt {
            kind,
            pos: self.pos(def),
        })
    }

    pub(super) fn match_statement(&self, n: Node) -> Res<S> {
        let subjects: Vec<Node> = {
            let mut c = n.walk();
            n.children_by_field_name("subject", &mut c).collect()
        };
        let subject = match subjects.as_slice() {
            [s] => self.expr(*s)?,
            ss => Expr {
                kind: E::Tuple(self.exprs(ss)?),
                pos: self.pos(ss[0]),
            },
        };
        let mut cases = vec![];
        for c in named(req(n, "body")?) {
            if c.kind() != "case_clause" {
                continue;
            }
            let pats: Vec<Pattern> = named(c)
                .into_iter()
                .filter(|x| x.kind() == "case_pattern")
                .map(|x| self.pattern(x))
                .collect();
            let pattern = if pats.len() == 1 {
                pats.into_iter().next().expect("checked len == 1")
            } else {
                Pattern::Other(pats)
            };
            let guard = match c.child_by_field_name("guard") {
                Some(g) => self.opt_child(g)?,
                None => None,
            };
            cases.push(MatchCase {
                pattern,
                guard,
                body: self.block(req(c, "consequence")?)?,
            });
        }
        Ok(S::Match(subject, cases))
    }

    /// `type X[T] = ...`, or an assignment through `type(x)` that tree-sitter took for one.
    pub(super) fn type_alias(&self, n: Node) -> Res<S> {
        let left = req(n, "left")?;
        let inner = named(left).into_iter().next().unwrap_or(left);
        let (name, params) = match inner.kind() {
            "generic_type" => {
                let cs = named(inner);
                (self.expr(cs[0])?, self.type_params(Some(cs[1]))?)
            }
            "identifier" => (self.expr(inner)?, vec![]),
            _ => {
                // `type(x).a = v` is no type alias: tree-sitter takes `type` for the
                // keyword and `(x).a` for the name. It assigns through a call of type().
                let keyword = all(n)[0];
                let head = chain_head(inner);
                self.retype
                    .set(Some((self.base + head.start_byte(), self.pos(keyword))));
                let target = self.expr(inner);
                self.retype.set(None);
                return Ok(S::Assign(vec![target?], self.expr(req(n, "right")?)?));
            }
        };
        Ok(S::TypeAlias(name, params, self.expr(req(n, "right")?)?))
    }

    pub(super) fn handler(&self, n: Node) -> Res<Handler> {
        let body = named(n)
            .into_iter()
            .find(|c| c.kind() == "block")
            .ok_or("except without a block")?;
        let (mut kind, mut name) = (None, None);
        let values: Vec<Node> = {
            let mut c = n.walk();
            n.children_by_field_name("value", &mut c).collect()
        };
        if values.len() > 1 {
            // `except A, B:` (Python 3.14) is a tuple.
            let at = self.pos(values[0]);
            let end = self.pos(values[values.len() - 1]);
            kind = Some(Expr {
                kind: E::Tuple(self.exprs(&values)?),
                pos: Pos {
                    end_line: end.end_line,
                    end_col: end.end_col,
                    end: end.end,
                    ..at
                },
            });
        } else if let Some(&v) = values.first() {
            if v.kind() == "as_pattern" {
                let cs = named(v);
                kind = Some(self.expr(cs[0])?);
                let target = req(v, "alias")?;
                name = Some(
                    self.text(named(target).into_iter().next().unwrap_or(target))
                        .to_string(),
                );
            } else {
                kind = Some(self.expr(v)?);
            }
        }
        Ok(Handler {
            kind,
            name,
            body: self.block(body)?,
        })
    }

    pub(super) fn with_items(&self, v: Node, out: &mut Vec<WithItem>) -> Res<()> {
        match v.kind() {
            "as_pattern" => {
                let cs = named(v);
                let target = req(v, "alias")?;
                let target = named(target).into_iter().next().unwrap_or(target);
                let vars = self.expr(target)?;
                if !assignable(&vars) {
                    return Err(format!("line {}: cannot assign to this", vars.pos.line));
                }
                out.push(WithItem {
                    context: self.expr(cs[0])?,
                    vars: Some(vars),
                });
            }
            "parenthesized_expression"
                if named(v).first().is_some_and(|c| c.kind() == "as_pattern") =>
            {
                self.with_items(named(v)[0], out)?
            }
            _ => out.push(WithItem {
                context: self.expr(v)?,
                vars: None,
            }),
        }
        Ok(())
    }
}
