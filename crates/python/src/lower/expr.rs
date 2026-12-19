//! Expressions, lowered.

use super::*;

impl<'s> Lower<'s> {
    pub fn expr(&self, n: Node) -> Res<Expr> {
        grasp_syntax::deep(|| self.expr_at(n))
    }

    pub(super) fn expr_at(&self, n: Node) -> Res<Expr> {
        let p = self.pos(n);
        if let Some(e) = self.rewritten(n, p)? {
            return Ok(e);
        }
        let kind = match n.kind() {
            "identifier" | "keyword_identifier" => E::Name(self.text(n).into()),
            "attribute" | "call" | "subscript" | "slice" => self.access(n, p)?,
            "parenthesized_expression" | "type" => return self.grouping(n, p),
            // Without a comma, tree-sitter's `(x)` can be a tuple: it is parentheses.
            "tuple" if named(n).len() == 1 && !all(n).iter().any(|c| c.kind() == ",") => {
                return self.grouping(n, p);
            }
            "tuple"
            | "expression_list"
            | "pattern_list"
            | "tuple_pattern"
            | "list"
            | "list_pattern"
            | "set"
            | "dictionary"
            | "list_splat"
            | "list_splat_pattern"
            | "parenthesized_list_splat"
            | "splat_type" => return self.collection(n, p),
            "string" | "concatenated_string" => return self.string(n),
            "integer" | "float" if !strings::valid_number(self.text(n)) => {
                return Err(format!(
                    "line {}: invalid number `{}`",
                    p.line,
                    self.text(n)
                ));
            }
            "integer" | "float" => E::Constant(strings::number(self.text(n))),
            "true" => E::Constant(Const::Bool(true)),
            "false" => E::Constant(Const::Bool(false)),
            "none" => E::Constant(Const::None),
            "ellipsis" => E::Constant(Const::Ellipsis),
            "unary_operator" | "not_operator" | "binary_operator" | "boolean_operator" => {
                self.operator(n)?
            }
            "comparison_operator" => self.comparison(n)?,
            "union_type" | "member_type" | "generic_type" => return self.type_expr(n, p),
            "lambda" | "conditional_expression" | "named_expression" | "await" | "yield" => {
                self.compound(n)?
            }
            "list_comprehension"
            | "set_comprehension"
            | "generator_expression"
            | "dictionary_comprehension" => self.comprehension(n)?,
            k => return Err(format!("line {}: unsupported expression `{k}`", p.line)),
        };
        Ok(Expr { kind, pos: p })
    }

    /// What tree-sitter reads differently from CPython: `type (x)` in a statement's place,
    /// and a star before a chain.
    fn rewritten(&self, n: Node, p: Pos) -> Res<Option<Expr>> {
        if let Some((at, keyword)) = self.retype.get()
            && at == self.base + n.start_byte()
            && matches!(n.kind(), "parenthesized_expression" | "tuple")
        {
            let args = match n.kind() {
                "tuple" => self.exprs(&named(n))?,
                _ => vec![self.expr(named(n)[0])?],
            };
            let name = Expr {
                kind: E::Name("type".into()),
                pos: keyword,
            };
            return Ok(Some(Expr {
                kind: E::Call(bx(name), args, vec![]),
                pos: p,
            }));
        }
        if self.unstar.get().is_none()
            && let Some(star) = star_head(n)
        {
            // tree-sitter reads `[*a.b]` as `[(*a).b]`: the star applies to the whole chain.
            self.unstar.set(Some((p.start, self.pos(named(star)[0]))));
            let inner = self.expr(n);
            self.unstar.set(None);
            return Ok(Some(Expr {
                kind: E::Starred(bx(inner?)),
                pos: p,
            }));
        }
        Ok(None)
    }

    /// `a.b`, `f(x)`, `a[i]` and `i:j:k`.
    fn access(&self, n: Node, p: Pos) -> Res<E> {
        Ok(match n.kind() {
            "attribute" => E::Attribute(
                bx(self.expr(req(n, "object")?)?),
                self.text(req(n, "attribute")?).into(),
            ),
            "call" => {
                let (mut args, mut kws) = (vec![], vec![]);
                let a = req(n, "arguments")?;
                match a.kind() {
                    "generator_expression" => args.push(self.expr(a)?),
                    _ => self.call_args(a, &mut args, &mut kws)?,
                }
                E::Call(bx(self.expr(req(n, "function")?)?), args, kws)
            }
            "subscript" => {
                let subs: Vec<Node> = {
                    let mut c = n.walk();
                    n.children_by_field_name("subscript", &mut c).collect()
                };
                let comma = all(n).iter().any(|c| c.kind() == ",");
                let slice = match subs.as_slice() {
                    [s] if !comma && !starred(*s) => self.expr(*s)?,
                    ss => Expr {
                        kind: E::Tuple(self.exprs(ss)?),
                        pos: ss.first().map_or(p, |s| self.pos(*s)),
                    },
                };
                E::Subscript(bx(self.expr(req(n, "value")?)?), bx(slice))
            }
            "slice" => {
                let mut parts: [Option<Box<Expr>>; 3] = [None, None, None];
                let mut i = 0;
                for c in all(n) {
                    if c.kind() == ":" {
                        i += 1;
                    } else if c.is_named() && c.kind() != "comment" && i < 3 {
                        parts[i] = Some(bx(self.expr(c)?));
                    }
                }
                let [a, b, c] = parts;
                E::Slice(a, b, c)
            }
            k => return Err(format!("line {}: unexpected `{k}`", p.line)),
        })
    }

    /// Parentheses, and a `type` node: the expression inside.
    fn grouping(&self, n: Node, p: Pos) -> Res<Expr> {
        if n.kind() == "tuple" {
            let c = named(n)[0];
            if c.kind() == "list_splat" {
                return Err(format!(
                    "line {}: cannot use starred expression here",
                    p.line
                ));
            }
            return self.expr(c);
        }
        let cs = named(n);
        match (n.kind(), cs.as_slice()) {
            ("parenthesized_expression", [c]) if c.kind() == "list_splat" => Err(format!(
                "line {}: cannot use starred expression here",
                p.line
            )),
            (_, [c]) => self.expr(*c),
            ("type", _) => Err(format!("line {}: unexpected type", p.line)),
            _ => Err(format!("line {}: unexpected parentheses", p.line)),
        }
    }

    /// Tuples, lists, sets, dicts and starred items.
    fn collection(&self, n: Node, p: Pos) -> Res<Expr> {
        let kind = match n.kind() {
            "tuple" | "expression_list" | "pattern_list" | "tuple_pattern" => {
                E::Tuple(self.exprs(&named(n))?)
            }
            "list" | "list_pattern" => E::List(self.exprs(&named(n))?),
            "set" => E::Set(self.exprs(&named(n))?),
            "dictionary" => {
                let (mut keys, mut values) = (vec![], vec![]);
                for c in named(n) {
                    match c.kind() {
                        "pair" => {
                            keys.push(Some(self.expr(req(c, "key")?)?));
                            values.push(self.expr(req(c, "value")?)?);
                        }
                        "dictionary_splat" => {
                            keys.push(None);
                            values.push(self.expr(named(c)[0])?);
                        }
                        k => return Err(format!("line {}: unexpected `{k}` in a dict", p.line)),
                    }
                }
                E::Dict(keys, values)
            }
            "list_splat"
                if self
                    .unstar
                    .get()
                    .is_some_and(|(star, _)| star == self.base + n.start_byte()) =>
            {
                return self.expr(named(n)[0]);
            }
            "list_splat" | "list_splat_pattern" | "parenthesized_list_splat" | "splat_type" => {
                E::Starred(bx(self.expr(named(n)[0])?))
            }
            k => return Err(format!("line {}: unexpected `{k}`", p.line)),
        };
        Ok(Expr { kind, pos: p })
    }

    /// `-x`, `not x`, `a + b`, `a and b`.
    fn operator(&self, n: Node) -> Res<E> {
        Ok(match n.kind() {
            "unary_operator" => E::UnaryOp(
                self.text(req(n, "operator")?).into(),
                bx(self.expr(req(n, "argument")?)?),
            ),
            "not_operator" => E::UnaryOp("not".into(), bx(self.expr(req(n, "argument")?)?)),
            "binary_operator" => E::BinOp(
                bx(self.expr(req(n, "left")?)?),
                self.text(req(n, "operator")?).into(),
                bx(self.expr(req(n, "right")?)?),
            ),
            "boolean_operator" => {
                let op = self.text(req(n, "operator")?);
                let mut values = vec![];
                self.flatten(n, op, &mut values)?;
                E::BoolOp(if op == "and" { BoolOp::And } else { BoolOp::Or }, values)
            }
            k => return Err(format!("unexpected `{k}`")),
        })
    }

    /// `a < b <= c`, `x is not None`, `k not in d`.
    fn comparison(&self, n: Node) -> Res<E> {
        let (mut operands, mut ops) = (vec![], vec![]);
        for (i, c) in all(n).into_iter().enumerate() {
            if matches!(c.kind(), "comment" | "line_continuation") {
                continue;
            }
            if n.field_name_for_child(i as u32) == Some("operators") {
                let op: Vec<&str> = self.text(c).split_whitespace().collect();
                ops.push(match op.join(" ").as_str() {
                    "==" => CmpOp::Eq,
                    "!=" => CmpOp::NotEq,
                    "<" => CmpOp::Lt,
                    "<=" => CmpOp::LtE,
                    ">" => CmpOp::Gt,
                    ">=" => CmpOp::GtE,
                    "is" => CmpOp::Is,
                    "is not" => CmpOp::IsNot,
                    "in" => CmpOp::In,
                    "not in" => CmpOp::NotIn,
                    o => return Err(format!("unknown comparison `{o}`")),
                });
            } else if c.is_named() && c.kind() != "comment" {
                operands.push(self.expr(c)?);
            }
        }
        let mut it = operands.into_iter();
        let left = it.next().ok_or("empty comparison")?;
        Ok(E::Compare(bx(left), ops, it.collect()))
    }

    /// Annotations tree-sitter reads as types: `A | B`, `a.B`, `G[T]`.
    fn type_expr(&self, n: Node, p: Pos) -> Res<Expr> {
        let kind = match n.kind() {
            "union_type" => {
                // `A | B | C` is `(A | B) | C`, however tree-sitter nests it.
                let mut leaves = vec![];
                let mut todo = vec![n];
                while let Some(u) = todo.pop() {
                    let u = unwrap_type(u);
                    let bar = u.kind() == "binary_operator"
                        && u.child_by_field_name("operator")
                            .is_some_and(|o| o.kind() == "|");
                    if u.kind() == "union_type" || bar {
                        todo.extend(named(u).into_iter().rev().filter(|c| c.kind() != "|"));
                    } else {
                        leaves.push(u);
                    }
                }
                let mut acc = self.expr(leaves[0])?;
                for &leaf in &leaves[1..] {
                    let right = self.expr(leaf)?;
                    let at = Pos {
                        end_line: right.pos.end_line,
                        end_col: right.pos.end_col,
                        end: right.pos.end,
                        ..acc.pos
                    };
                    acc = Expr {
                        kind: E::BinOp(bx(acc), "|".into(), bx(right)),
                        pos: at,
                    };
                }
                return Ok(Expr { pos: p, ..acc });
            }
            "member_type" => {
                let cs = named(n);
                E::Attribute(bx(self.expr(cs[0])?), self.text(cs[1]).into())
            }
            "generic_type" => {
                let cs = named(n);
                let params = named(cs[1]);
                if let Some(d) = params.iter().find(|t| t.kind() == "type_default") {
                    return Err(format!(
                        "line {}: invalid syntax",
                        d.start_position().row + 1
                    ));
                }
                let comma = all(cs[1]).iter().any(|c| c.kind() == ",");
                let slice = match params.as_slice() {
                    [t] if !comma && !starred(*t) => self.expr(*t)?,
                    ts => Expr {
                        kind: E::Tuple(self.exprs(ts)?),
                        pos: self.pos(cs[1]),
                    },
                };
                E::Subscript(bx(self.expr(cs[0])?), bx(slice))
            }
            k => return Err(format!("line {}: unexpected `{k}`", p.line)),
        };
        Ok(Expr { kind, pos: p })
    }

    /// `lambda`, `a if c else b`, `x := v`, `await`, `yield`.
    fn compound(&self, n: Node) -> Res<E> {
        Ok(match n.kind() {
            "lambda" => E::Lambda(
                Box::new(self.arguments(n.child_by_field_name("parameters"))?),
                bx(self.expr(req(n, "body")?)?),
            ),
            "conditional_expression" => {
                let cs = self.exprs(&named(n))?;
                let [body, test, orelse]: [Expr; 3] =
                    cs.try_into().map_err(|_| "bad conditional")?;
                E::IfExp(bx(test), bx(body), bx(orelse))
            }
            "named_expression" => E::NamedExpr(
                bx(self.expr(req(n, "name")?)?),
                bx(self.expr(req(n, "value")?)?),
            ),
            "await" => E::Await(bx(self.expr(named(n)[0])?)),
            "yield" => {
                let from = all(n).iter().any(|c| c.kind() == "from");
                let value = self.opt_child(n)?;
                match (from, value) {
                    (true, Some(v)) => E::YieldFrom(bx(v)),
                    (_, v) => E::Yield(v.map(bx)),
                }
            }
            k => return Err(format!("unexpected `{k}`")),
        })
    }

    /// List, set, dict and generator comprehensions.
    fn comprehension(&self, n: Node) -> Res<E> {
        Ok(match n.kind() {
            "list_comprehension" | "set_comprehension" | "generator_expression" => {
                let elt = bx(self.expr(req(n, "body")?)?);
                let gens = self.generators(n)?;
                match n.kind() {
                    "list_comprehension" => E::ListComp(elt, gens),
                    "set_comprehension" => E::SetComp(elt, gens),
                    _ => E::GeneratorExp(elt, gens),
                }
            }
            "dictionary_comprehension" => {
                let pair = req(n, "body")?;
                E::DictComp(
                    bx(self.expr(req(pair, "key")?)?),
                    bx(self.expr(req(pair, "value")?)?),
                    self.generators(n)?,
                )
            }
            k => return Err(format!("unexpected `{k}`")),
        })
    }

    pub(super) fn flatten(&self, n: Node, op: &str, out: &mut Vec<Expr>) -> Res<()> {
        for side in [req(n, "left")?, req(n, "right")?] {
            if side.kind() == "boolean_operator" && self.text(req(side, "operator")?) == op {
                self.flatten(side, op, out)?;
            } else {
                out.push(self.expr(side)?);
            }
        }
        Ok(())
    }

    pub(super) fn generators(&self, n: Node) -> Res<Vec<Comprehension>> {
        let mut out: Vec<Comprehension> = vec![];
        for c in named(n) {
            match c.kind() {
                "for_in_clause"
                    if {
                        let mut w = c.walk();
                        c.children_by_field_name("right", &mut w).count() > 1
                    } =>
                {
                    return Err(format!(
                        "line {}: a comprehension iterates over one expression",
                        c.start_position().row + 1
                    ));
                }
                "for_in_clause" => out.push(Comprehension {
                    target: self.expr(req(c, "left")?)?,
                    iter: self.expr(req(c, "right")?)?,
                    ifs: vec![],
                }),
                "if_clause" => {
                    let e = self.opt_child(c)?.ok_or("empty if clause")?;
                    out.last_mut().ok_or("if before for")?.ifs.push(e);
                }
                _ => {}
            }
        }
        Ok(out)
    }
}
