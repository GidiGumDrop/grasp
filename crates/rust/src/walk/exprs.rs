//! Expressions: paths, calls, macros and their arguments, references and comparisons.

use super::*;

impl Walk {
    /// A path: `a::b::c` is `c` of `b` of `a`; `crate`, `self` and `super` begin at the module
    /// they name.
    pub(super) fn path(&mut self, n: Node) -> Expr {
        match n.kind() {
            "identifier" | "type_identifier" => {
                let name = self.text(n).to_string();
                self.mention(&name);
                if name == "Self" {
                    return self.self_ty.clone().unwrap_or(Expr::Name(name));
                }
                self.uses(&name, false);
                Expr::Name(name)
            }
            "self" => Expr::Name("self".into()),
            "crate" | "super" => {
                let k = format!("{}::", self.text(n));
                self.uses(&k, false);
                Expr::Name(k)
            }
            "scoped_identifier" | "scoped_type_identifier" => {
                let name = n
                    .child_by_field_name("name")
                    .map_or(String::new(), |x| self.text(x).to_string());
                self.mention(&name);
                let base = match n.child_by_field_name("path") {
                    None => {
                        self.uses(&name, true);
                        return Expr::Name(name);
                    }
                    Some(p) => match p.kind() {
                        "self" => {
                            self.uses("self::", false);
                            Expr::Name("self::".into())
                        }
                        "identifier" => {
                            let root = self.text(p).to_string();
                            self.mention(&root);
                            if root == "Self" {
                                self.self_ty.clone().unwrap_or(Expr::Name(root))
                            } else {
                                self.uses(&root, true);
                                Expr::Name(root)
                            }
                        }
                        _ => self.path(p),
                    },
                };
                Expr::Attr(Box::new(base), name)
            }
            "generic_type" | "generic_type_with_turbofish" => n
                .child_by_field_name("type")
                .map_or(Expr::Unknown, |x| self.path(x)),
            "generic_function" => n
                .child_by_field_name("function")
                .map_or(Expr::Unknown, |x| self.conv(x)),
            _ => self.conv(n),
        }
    }

    /// An expression's value, as the linker evaluates it.
    pub(super) fn conv(&mut self, n: Node) -> Expr {
        match n.kind() {
            "identifier" | "scoped_identifier" | "self" | "crate" | "super"
            | "generic_function" => self.path(n),
            "field_expression" => {
                let v = n
                    .child_by_field_name("value")
                    .map_or(Expr::Unknown, |v| self.conv(v));
                let f = self.field(n, "field").unwrap_or_default();
                self.mention(&f);
                Expr::Attr(Box::new(v), f)
            }
            "call_expression" | "macro_invocation" | "struct_expression" => {
                let f = match n.kind() {
                    "call_expression" => n
                        .child_by_field_name("function")
                        .map_or(Expr::Unknown, |f| self.conv(f)),
                    "macro_invocation" => self.macro_name(n),
                    _ => n
                        .child_by_field_name("name")
                        .map_or(Expr::Unknown, |f| self.path(f)),
                };
                let (site, line) = (self.site(n), self.line(n));
                Expr::Call(Box::new(f), site, line)
            }
            "parenthesized_expression" | "reference_expression" => named(n)
                .into_iter()
                .last()
                .map_or(Expr::Unknown, |x| self.conv(x)),
            "string_literal" | "raw_string_literal" | "integer_literal" | "boolean_literal"
            | "unit_expression" => self.literal(n),
            "array_expression" | "tuple_expression" => {
                let xs = named(n)
                    .into_iter()
                    .filter(|x| x.kind() != "attribute_item")
                    .map(|x| self.conv(x))
                    .collect();
                Expr::List(xs)
            }
            "index_expression" => {
                let kids = named(n);
                match kids.as_slice() {
                    [a, b] => Expr::Sub(Box::new(self.conv(*a)), Box::new(self.conv(*b))),
                    _ => Expr::Unknown,
                }
            }
            "block" => match named(n).last() {
                Some(t)
                    if !matches!(t.kind(), "expression_statement" | "let_declaration")
                        && !t.kind().ends_with("_item") =>
                {
                    self.conv(*t)
                }
                _ => Expr::Unknown,
            },
            "if_expression" => {
                let a = n
                    .child_by_field_name("consequence")
                    .map_or(Expr::Unknown, |x| self.conv(x));
                let b = n
                    .child_by_field_name("alternative")
                    .and_then(|e| named(e).into_iter().next())
                    .map_or(Expr::Unknown, |x| self.conv(x));
                Expr::Union(vec![a, b])
            }
            _ => Expr::Unknown,
        }
    }

    /// A string, integer, boolean or `()`.
    fn literal(&self, n: Node) -> Expr {
        match n.kind() {
            "string_literal" | "raw_string_literal" => {
                let s: String = named(n)
                    .into_iter()
                    .filter(|c| c.kind() == "string_content")
                    .map(|c| self.text(c))
                    .collect();
                Expr::Str(PyStr::from(s).prefix(200))
            }
            "integer_literal" => {
                let t: String = self.text(n).chars().filter(|c| *c != '_').collect();
                let (digits, radix) = match t.get(..2) {
                    Some("0x") => (&t[2..], 16),
                    Some("0o") => (&t[2..], 8),
                    Some("0b") => (&t[2..], 2),
                    _ => (t.as_str(), 10),
                };
                // Without a type suffix: `7u8` is 7.
                let end = digits
                    .find(|c: char| !c.is_digit(radix))
                    .unwrap_or(digits.len());
                i128::from_str_radix(&digits[..end], radix).map_or(Expr::Unknown, Expr::Int)
            }
            "boolean_literal" => Expr::Int(i128::from(self.text(n) == "true")),
            _ => Expr::None, // ()
        }
    }

    pub(super) fn macro_name(&mut self, n: Node) -> Expr {
        let Some(m) = n.child_by_field_name("macro") else {
            return Expr::Unknown;
        };
        match m.kind() {
            "scoped_identifier" => {
                let name = self.field(m, "name").unwrap_or_default();
                self.mention(&name);
                let base = m
                    .child_by_field_name("path")
                    .map_or(Expr::Unknown, |p| self.path(p));
                Expr::Attr(Box::new(base), format!("{name}!"))
            }
            _ => {
                let name = self.text(m).to_string();
                self.mention(&name);
                self.uses(&format!("{name}!"), false);
                Expr::Name(format!("{name}!"))
            }
        }
    }

    pub(super) fn call_name(f: &Expr) -> String {
        match f {
            Expr::Attr(_, a) | Expr::Name(a) => a.clone(),
            _ => "?".into(),
        }
    }

    pub(super) fn record(&mut self, n: Node, func: Expr, args: Vec<(ArgKey, Expr)>) {
        let (site, line) = (self.site(n), self.line(n));
        self.ir.calls.push(Call {
            site,
            line,
            owner: self.owner.clone(),
            ctx: self.ctx,
            param: self.param.clone(),
            name: Self::call_name(&func),
            func,
            args,
            scope: self.scope.clone(),
        });
    }

    pub(super) fn raise(&mut self, n: Node) {
        self.uses("panic!", false);
        let line = self.line(n);
        self.ir.raises.push(Raise {
            owner: self.owner.clone(),
            line,
            in_handler: false,
            expr: Expr::Name("panic!".into()),
            scope: self.scope.clone(),
        });
    }

    /// A macro's arguments, read as expressions when they parse as such: (the source they were
    /// parsed from, its tree, and where the source sits in the file).
    pub(super) fn macro_args(&self, tt: Node) -> Option<(Vec<u8>, tree_sitter::Tree, isize)> {
        let t = self.text(tt);
        if t.len() < 2 {
            return None;
        }
        let inner = &t[1..t.len() - 1];
        if inner.trim().is_empty() {
            return None;
        }
        for (open, close) in [("fn f(){(", ",);}"), ("fn f(){[", "];}")] {
            let mut src = open.as_bytes().to_vec();
            src.extend_from_slice(inner.as_bytes());
            src.extend_from_slice(close.as_bytes());
            if let Ok(tree) = crate::tree(&src)
                && !tree.root_node().has_error()
            {
                let base = self.base + tt.start_byte() as isize + 1 - open.len() as isize;
                return Some((src, tree, base));
            }
        }
        None
    }

    pub(super) fn macro_call(&mut self, n: Node) {
        let func = self.macro_name(n);
        let name = Self::call_name(&func);
        let name = name.trim_end_matches('!');
        let parsed = n
            .child_by_field_name("token_tree")
            .or_else(|| named(n).into_iter().find(|c| c.kind() == "token_tree"))
            .and_then(|tt| self.macro_args(tt).map(|p| (p, tt)));
        let Some(((src, tree, base), tt)) = parsed else {
            self.record(n, func, vec![]);
            if matches!(name, "panic" | "todo" | "unimplemented" | "unreachable") {
                self.raise(n);
            }
            return;
        };
        let row = self.row + tt.start_position().row;
        let saved = (
            std::mem::replace(&mut self.src, src),
            std::mem::replace(&mut self.base, base),
            std::mem::replace(&mut self.row, row),
        );
        // source_file > function_item > body > expression_statement > ( .. ) or [ .. ]
        let list = tree
            .root_node()
            .named_child(0)
            .and_then(|f| f.child_by_field_name("body"))
            .and_then(|b| b.named_child(0))
            .and_then(|s| s.named_child(0))
            .filter(|l| matches!(l.kind(), "tuple_expression" | "array_expression"));
        let mut elems = list.map(named).unwrap_or_default();
        if name == "matches" {
            elems.truncate(1);
        }
        let args: Vec<(ArgKey, Expr)> = elems
            .iter()
            .enumerate()
            .map(|(i, x)| (ArgKey::Pos(i), self.conv(*x)))
            .collect();
        let strength = match name {
            "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => Some(true),
            "assert" | "debug_assert" => Some(elems.first().is_some_and(|c| {
                (c.kind() == "binary_expression"
                    && c.child_by_field_name("operator")
                        .is_some_and(|o| matches!(self.text(o), "==" | "!=")))
                    || (c.kind() == "macro_invocation"
                        && c.child_by_field_name("macro")
                            .is_some_and(|m| self.text(m) == "matches"))
            })),
            _ => None,
        };
        for x in &elems {
            self.walk(*x);
        }
        let (src, base, row) = saved;
        self.src = src;
        self.base = base;
        self.row = row;
        self.record(n, func, args);
        match strength {
            Some(true) => self.asserts.0 += 1,
            Some(false) => self.asserts.1 += 1,
            None => {}
        }
        if matches!(name, "panic" | "todo" | "unimplemented" | "unreachable") {
            self.raise(n);
        }
    }

    /// Names, attributes and paths read in an expression: a reference, the names mentioned,
    /// and every three consecutive names of a field chain.
    pub(super) fn reference(&mut self, n: Node) {
        let expr = self.conv(n);
        let line = self.line(n);
        self.ir.refs.push(Ref {
            owner: self.owner.clone(),
            line,
            ctx: self.ctx,
            param: self.param.clone(),
            expr: expr.clone(),
            scope: self.scope.clone(),
        });
        let mut chain = vec![];
        let mut x = &expr;
        while let Expr::Attr(v, a) = x {
            chain.push(a.clone());
            x = v;
        }
        if n.kind() == "field_expression" {
            chain.push(match x {
                Expr::Name(r) => r.clone(),
                _ => "?".into(),
            });
            for w in chain.windows(3) {
                self.ir.access.push(grasp_ir::Access {
                    owner: self.owner.clone(),
                    line,
                    names: [w[0].clone(), w[1].clone(), w[2].clone()],
                });
            }
        }
    }

    pub(super) fn compares(&mut self, n: Node) {
        let (Some(l), Some(r)) = (
            n.child_by_field_name("left"),
            n.child_by_field_name("right"),
        ) else {
            return;
        };
        let sides = [self.names_in(l), self.names_in(r)];
        let line = self.line(n);
        for i in 0..2 {
            if !sides[i].is_empty() && !sides[1 - i].is_empty() {
                self.ir.compares.push(Compare {
                    owner: self.owner.clone(),
                    line,
                    left: sides[i].clone(),
                    right: sides[1 - i].clone(),
                    scope: self.scope.clone(),
                });
            }
        }
    }

    pub(super) fn names_in(&mut self, n: Node) -> Vec<Expr> {
        let mut out = vec![];
        let mut todo = vec![n];
        while let Some(x) = todo.pop() {
            if matches!(
                x.kind(),
                "identifier" | "scoped_identifier" | "field_expression"
            ) {
                out.push(self.conv(x));
            }
            if !matches!(x.kind(), "call_expression" | "macro_invocation") {
                todo.extend(named(x).into_iter().rev());
            }
        }
        out
    }
}
