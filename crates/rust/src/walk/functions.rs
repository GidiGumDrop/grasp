//! Functions: parameters, bodies, tests, and the patterns that bind names.

use super::*;

pub(super) struct FnSpec<'a, 't> {
    pub sym: &'a str,
    pub kind: &'static str,
    pub cls: Option<&'a str>,
    pub member: &'a str,
    pub attrs: &'a [Node<'t>],
    pub vis: &'static str,
}

impl Walk {
    pub(super) fn function(&mut self, n: Node, spec: FnSpec<'_, '_>) {
        let FnSpec {
            sym,
            kind,
            cls,
            member,
            attrs,
            vis,
        } = spec;
        let m = self.module.clone();
        let name = sym.rsplit('.').next().unwrap_or(sym).to_string();
        self.def(n, sym, kind, member);
        self.bind(member, &name, Binding::Def(sym.into()));
        self.ir.visibility.push((sym.into(), vis));
        self.decorate(sym, attrs);
        self.new_scope(sym, ScopeKind::Function, Some(&m));
        let params = self.params(n, sym);
        let ret = self.returns(n, sym);
        self.ir.funcs.insert(
            sym.into(),
            Func {
                params,
                scope: m,
                cls: cls.map(String::from),
                ret,
                prop: false,
            },
        );
        if let Some(body) = n.child_by_field_name("body") {
            self.function_body(body, sym, attrs);
        }
    }

    /// The parameters of function `sym`, each bound in its scope; their types are refs.
    fn params(&mut self, n: Node, sym: &str) -> Vec<Param> {
        let (m, line) = (self.module.clone(), self.line(n));
        let mut params = vec![];
        for p in n
            .child_by_field_name("parameters")
            .map(named)
            .unwrap_or_default()
        {
            let (names, ann, role) = match p.kind() {
                "self_parameter" => (vec!["self".to_string()], None, Some("self")),
                "parameter" => {
                    let ann = p.child_by_field_name("type").map(|t| self.ty(t));
                    let names = p
                        .child_by_field_name("pattern")
                        .map(|x| self.pattern_names(x))
                        .unwrap_or_default();
                    (names, ann, None)
                }
                _ => continue,
            };
            let single = names.len() == 1;
            for pname in names {
                let a = if single { ann.clone() } else { None };
                if let Some(x) = a.as_ref().filter(|_| role.is_none()) {
                    self.ir.refs.push(Ref {
                        owner: sym.into(),
                        line,
                        ctx: "param",
                        param: Some(pname.clone()),
                        expr: x.clone(),
                        scope: m.clone(),
                    });
                }
                params.push(Param {
                    name: pname.clone(),
                    ann: a.clone(),
                    role,
                    has_default: false,
                });
                self.bind(
                    sym,
                    &pname,
                    Binding::Param {
                        sym: format!("{sym}.{pname}"),
                        ann: a,
                        outer: m.clone(),
                        role,
                    },
                );
            }
        }
        params
    }

    /// The return type, a ref of the header. `Self` stays a name: the linker reads it as the
    /// receiver's type.
    fn returns(&mut self, n: Node, sym: &str) -> Option<Expr> {
        let ret = n.child_by_field_name("return_type").map(|r| {
            if self.text(r) == "Self" {
                Expr::Name("Self".into())
            } else {
                self.ty(r)
            }
        });
        if let Some(r) = &ret {
            self.ir.refs.push(Ref {
                owner: sym.into(),
                line: self.line(n),
                ctx: "header",
                param: None,
                expr: r.clone(),
                scope: self.module.clone(),
            });
        }
        ret
    }

    /// The body: what it does, its digest and size, and the test it may be.
    fn function_body(&mut self, body: Node, sym: &str, attrs: &[Node]) {
        let saved = (
            std::mem::replace(&mut self.owner, sym.into()),
            std::mem::replace(&mut self.scope, sym.into()),
            std::mem::replace(&mut self.ctx, "body"),
            std::mem::take(&mut self.asserts),
            self.param.take(),
        );
        self.walk(body);
        let (strong, weak) = self.asserts;
        (self.owner, self.scope, self.ctx, self.asserts, self.param) = saved;
        let hash = self.digest(body);
        let size = self.size(body);
        self.ir.bodies.push(Body {
            sym: sym.into(),
            hash,
            size,
        });
        let last = |a: &Node| {
            let t = self.text(*a);
            let path = t
                .trim_start_matches("#[")
                .split(['(', ']'])
                .next()
                .unwrap_or("");
            path.rsplit("::").next().unwrap_or("").trim().to_string()
        };
        let collected = attrs.iter().any(|a| last(a) == "test");
        let panics = attrs.iter().any(|a| last(a) == "should_panic");
        if collected || self.in_tests {
            self.ir.tests.push(Test {
                sym: sym.into(),
                collected,
                strong: strong + u32::from(panics),
                weak,
            });
        }
    }

    /// The names a pattern binds.
    pub(super) fn pattern_names(&self, p: Node) -> Vec<String> {
        let mut out = vec![];
        let mut todo = vec![p];
        while let Some(n) = todo.pop() {
            match n.kind() {
                "identifier" | "shorthand_field_identifier" => {
                    let t = self.text(n);
                    // `None` or `Red` in a pattern is a variant, not a new name.
                    if t.chars()
                        .next()
                        .is_some_and(|c| c.is_lowercase() || c == '_')
                    {
                        out.push(t.to_string());
                    }
                }
                "scoped_identifier" | "scoped_type_identifier" | "type_identifier" => {}
                "tuple_struct_pattern" | "struct_pattern" => {
                    let kids = named(n);
                    todo.extend(kids.into_iter().skip(1).rev());
                }
                "field_pattern" => match n.child_by_field_name("pattern") {
                    Some(x) => todo.push(x),
                    None => todo.extend(named(n)),
                },
                _ => todo.extend(named(n).into_iter().rev()),
            }
        }
        out
    }

    pub(super) fn bind_pattern(&mut self, p: Node, value: Expr, ann: Option<Expr>) {
        let names = self.pattern_names(p);
        let simple = names.len() == 1
            && matches!(
                p.kind(),
                "identifier" | "mut_pattern" | "ref_pattern" | "captured_pattern"
            );
        let scope = self.scope.clone();
        for name in names {
            let (v, a) = if simple {
                (value.clone(), ann.clone())
            } else {
                (Expr::Unknown, None)
            };
            self.bind(
                &scope,
                &name,
                Binding::Var {
                    kind: VarKind::Var,
                    sym: format!("{scope}.{name}"),
                    value: v,
                    ann: a,
                    scope: scope.clone(),
                },
            );
        }
    }

    /// A body's text without comments, every run of whitespace one space, hashed.
    pub(super) fn digest(&self, block: Node) -> String {
        let (start, end) = (
            block.start_byte() + 1,
            block
                .end_byte()
                .saturating_sub(1)
                .max(block.start_byte() + 1),
        );
        let mut cuts = vec![];
        let mut todo = vec![block];
        while let Some(n) = todo.pop() {
            if matches!(n.kind(), "line_comment" | "block_comment") {
                cuts.push((n.start_byte(), n.end_byte()));
                continue;
            }
            let mut c = n.walk();
            todo.extend(n.children(&mut c));
        }
        cuts.sort();
        let mut text = Vec::new();
        let mut at = start;
        for (a, b) in cuts {
            if a >= at && b <= end {
                text.extend_from_slice(&self.src[at..a]);
                at = b;
            }
        }
        text.extend_from_slice(&self.src[at..end]);
        let words: Vec<&[u8]> = text
            .split(|c| c.is_ascii_whitespace())
            .filter(|w| !w.is_empty())
            .collect();
        let joined = words.join(&b' ');
        let h = Sha256::digest(&joined);
        h.iter().take(8).map(|b| format!("{b:02x}")).collect()
    }

    /// Statements and calls, as a body's size is counted in every language.
    pub(super) fn size(&self, block: Node) -> u32 {
        let mut n = 0;
        let mut todo = vec![block];
        while let Some(x) = todo.pop() {
            match x.kind() {
                "let_declaration"
                | "expression_statement"
                | "call_expression"
                | "macro_invocation"
                | "function_item" => n += 1,
                _ => {}
            }
            let kids = named(x);
            if x.kind() == "block"
                && let Some(tail) = kids.last()
                && !matches!(
                    tail.kind(),
                    "let_declaration"
                        | "expression_statement"
                        | "empty_statement"
                        | "attribute_item"
                )
                && !tail.kind().ends_with("_item")
            {
                n += 1;
            }
            todo.extend(kids);
        }
        n
    }
}
