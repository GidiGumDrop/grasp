//! Walking a body in source order.

use super::*;

impl Walk {
    /// Everything inside a function body or a value.
    pub(super) fn walk(&mut self, n: Node) {
        grasp_syntax::deep(|| self.walk_now(n))
    }

    pub(super) fn walk_now(&mut self, n: Node) {
        match n.kind() {
            "let_declaration" | "closure_expression" | "for_expression" | "let_condition"
            | "match_arm" => self.binder(n),
            "call_expression" => self.call(n),
            "macro_invocation" => self.macro_call(n),
            "struct_expression" => self.struct_literal(n),
            "field_expression" | "scoped_identifier" | "identifier" => {
                self.reference(n);
                if n.kind() == "field_expression" {
                    let mut v = n;
                    while let Some(inner) = v.child_by_field_name("value") {
                        v = inner;
                        if v.kind() != "field_expression" {
                            break;
                        }
                    }
                    if !matches!(v.kind(), "identifier" | "self" | "field_expression") {
                        self.walk(v);
                    }
                }
            }
            "binary_expression" => {
                if n.child_by_field_name("operator")
                    .is_some_and(|o| COMPARE.contains(&self.text(o)))
                {
                    self.compares(n);
                }
                for c in named(n) {
                    self.walk(c);
                }
            }
            "string_literal" | "raw_string_literal" => self.string_mentions(n),
            "function_item" | "struct_item" | "enum_item" | "trait_item" | "impl_item"
            | "const_item" | "static_item" | "use_declaration" | "type_item" | "mod_item" => {
                self.item(n, &[])
            }
            "attribute_item" | "line_comment" | "block_comment" | "macro_definition" => {}
            "type_cast_expression" => {
                if let Some(v) = n.child_by_field_name("value") {
                    self.walk(v);
                }
                if let Some(t) = n.child_by_field_name("type") {
                    self.ty(t);
                }
            }
            "generic_function" => {
                if let Some(f) = n.child_by_field_name("function") {
                    self.walk(f);
                }
                if let Some(a) = n.child_by_field_name("type_arguments") {
                    self.walk_types(a);
                }
            }
            _ => {
                for c in named(n) {
                    self.walk(c);
                }
            }
        }
    }

    /// What binds names: `let`, closures, `for`, `if let` and match arms.
    fn binder(&mut self, n: Node) {
        match n.kind() {
            "let_declaration" => {
                let value = n.child_by_field_name("value");
                if let Some(v) = value {
                    self.walk(v);
                }
                if let Some(e) = n.child_by_field_name("alternative") {
                    self.walk(e);
                }
                let v = value.map_or(Expr::Absent, |v| self.conv(v));
                let ann = n.child_by_field_name("type").map(|t| self.ty(t));
                if let Some(p) = n.child_by_field_name("pattern") {
                    self.bind_pattern(p, v, ann);
                }
            }
            "closure_expression" => {
                if let Some(ps) = n.child_by_field_name("parameters") {
                    for p in named(ps) {
                        let pat = p.child_by_field_name("pattern").unwrap_or(p);
                        if let Some(t) = p.child_by_field_name("type") {
                            self.ty(t);
                        }
                        self.bind_pattern(pat, Expr::Unknown, None);
                    }
                }
                if let Some(b) = n.child_by_field_name("body") {
                    self.walk(b);
                }
            }
            "for_expression" => {
                if let Some(p) = n.child_by_field_name("pattern") {
                    self.bind_pattern(p, Expr::Unknown, None);
                }
                for f in ["value", "body"] {
                    if let Some(x) = n.child_by_field_name(f) {
                        self.walk(x);
                    }
                }
            }
            "let_condition" => {
                if let Some(v) = n.child_by_field_name("value") {
                    self.walk(v);
                }
                if let Some(p) = n.child_by_field_name("pattern") {
                    self.bind_pattern(p, Expr::Unknown, None);
                }
            }
            "match_arm" => {
                if let Some(p) = n.child_by_field_name("pattern") {
                    for c in named(p) {
                        if c.kind() == "condition" || p.child_by_field_name("condition") == Some(c)
                        {
                            self.walk(c);
                        } else {
                            self.bind_pattern(c, Expr::Unknown, None);
                        }
                    }
                }
                if let Some(v) = n.child_by_field_name("value") {
                    self.walk(v);
                }
            }
            _ => {}
        }
    }

    /// `f(a, b)`: the call, its arguments, and a panic if it is `.unwrap()` or `.expect()`.
    fn call(&mut self, n: Node) {
        let func = n.child_by_field_name("function");
        let f = func.map_or(Expr::Unknown, |f| self.conv(f));
        let args: Vec<Node> = n
            .child_by_field_name("arguments")
            .map(|a| {
                named(a)
                    .into_iter()
                    .filter(|x| x.kind() != "attribute_item")
                    .collect()
            })
            .unwrap_or_default();
        let conv: Vec<(ArgKey, Expr)> = args
            .iter()
            .enumerate()
            .map(|(i, a)| (ArgKey::Pos(i), self.conv(*a)))
            .collect();
        if matches!(&f, Expr::Attr(_, m) if m == "unwrap" || m == "expect") {
            self.raise(n);
        }
        self.record(n, f, conv);
        if let Some(f) = func {
            self.walk(f);
        }
        for a in args {
            self.walk(a);
        }
    }

    /// `S { a: x, b, ..base }`: a call of S with keyword arguments.
    fn struct_literal(&mut self, n: Node) {
        let f = n
            .child_by_field_name("name")
            .map_or(Expr::Unknown, |f| self.path(f));
        let mut args = vec![];
        let fields = n.child_by_field_name("body").map(named).unwrap_or_default();
        for x in &fields {
            match x.kind() {
                "field_initializer" => {
                    let k = self.field(*x, "field").unwrap_or_default();
                    self.ir.names.insert(k.clone());
                    self.mention(&k);
                    let v = x
                        .child_by_field_name("value")
                        .map_or(Expr::Unknown, |v| self.conv(v));
                    args.push((ArgKey::Kw(k), v));
                }
                "shorthand_field_initializer" => {
                    let k = self.text(*x).to_string();
                    self.ir.names.insert(k.clone());
                    args.push((ArgKey::Kw(k.clone()), Expr::Name(k)));
                }
                "base_field_initializer" => {
                    let v = named(*x)
                        .into_iter()
                        .next()
                        .map_or(Expr::Unknown, |v| self.conv(v));
                    args.push((ArgKey::Kw("**".into()), v));
                }
                _ => {}
            }
        }
        self.record(n, f, args);
        for x in fields {
            for v in named(x) {
                if x.kind() != "field_initializer" || Some(v) == x.child_by_field_name("value") {
                    self.walk(v);
                }
            }
        }
    }

    /// A string that reads as a name or path mentions each part.
    fn string_mentions(&mut self, n: Node) {
        if let Expr::Str(s) = self.conv(n)
            && let Some(s) = s.as_str()
            && s.len() < 200
            && !s.is_empty()
            && s.split("::").all(|p| {
                let mut cs = p.chars();
                cs.next().is_some_and(|c| c.is_alphabetic() || c == '_')
                    && cs.all(|c| c.is_alphanumeric() || c == '_')
            })
        {
            for p in s.split("::").map(String::from).collect::<Vec<_>>() {
                self.mention(&p);
            }
        }
    }
}
