//! Semantic extraction for Rust: reexports, field_type, generated, dynamic, discarded,
//! catches, propagates, skipped, routes, PyO3 bindings, and intra-procedural data flow.
//! Runs on demand only for the predicates rules read.

use grasp_ir::{Catch, Expr, Flow, Ir, Want, canonical_path, is_generated};
use tree_sitter::Node;

fn text<'a>(n: Node, src: &'a [u8]) -> &'a str {
    n.utf8_text(src).unwrap_or("")
}

fn unquote(s: &str) -> Option<&str> {
    s.strip_prefix('"').and_then(|r| r.strip_suffix('"'))
}

fn is_err_pattern(p: Node, src: &[u8]) -> bool {
    match p.kind() {
        "tuple_struct_pattern" => p.child_by_field_name("type").is_some_and(|t| {
            let s = text(t, src);
            s == "Err" || s.ends_with("::Err")
        }),
        _ => false,
    }
}

fn err_arm_how(v: Node, src: &[u8]) -> &'static str {
    let is_empty_block = v.kind() == "block" && {
        let mut c = v.walk();
        !v.named_children(&mut c)
            .any(|k| !matches!(k.kind(), "line_comment" | "block_comment"))
    };
    if is_empty_block || v.kind() == "unit_expression" {
        "swallows"
    } else if has_err_reraise(v, src) {
        "reraises"
    } else {
        "handles"
    }
}

fn has_err_reraise(n: Node, src: &[u8]) -> bool {
    if n.kind() == "return_expression" && text(n, src).contains("Err") {
        return true;
    }
    if n.kind() == "macro_invocation"
        && n.child_by_field_name("macro")
            .is_some_and(|m| text(m, src) == "panic")
    {
        return true;
    }
    if matches!(
        n.kind(),
        "line_comment"
            | "block_comment"
            | "string_literal"
            | "raw_string_literal"
            | "closure_expression"
    ) {
        return false;
    }
    let mut c = n.walk();
    n.named_children(&mut c).any(|k| has_err_reraise(k, src))
}

use grasp_syntax::{for_each_child, quote};

fn attr_name(a: Node, src: &[u8]) -> String {
    let t = text(a, src).trim();
    t.strip_prefix("#[")
        .and_then(|r| r.strip_suffix(']'))
        .unwrap_or(t)
        .split(['(', '='])
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

struct Semantics<'a> {
    src: &'a [u8],
    ir: &'a mut Ir,
    want: Want,
    owner: String,
    module: String,
    site: u32,
}

impl Semantics<'_> {
    fn line(&self, n: Node) -> u32 {
        (n.start_position().row + 1) as u32
    }

    fn at(&self, line: u32, site: u32) -> String {
        format!("at({},{line},{site})", quote(&self.ir.path))
    }

    fn local(&self, name: &str) -> String {
        format!("local({},{})", quote(&self.owner), quote(name))
    }

    fn flow(&mut self, from: String, to: String, kind: &'static str) {
        if self.want.has(Want::FLOW) {
            self.ir.flows.push(Flow { from, to, kind });
        }
    }

    fn walk(&mut self, n: Node) {
        grasp_syntax::deep(|| self.visit(n));
    }

    fn visit(&mut self, n: Node) {
        match n.kind() {
            "source_file" | "declaration_list" => self.items(n),
            "mod_item" => self.mod_item(n),
            "trait_item" => {
                if let Some(nm) = n.child_by_field_name("name") {
                    let prev = std::mem::replace(
                        &mut self.owner,
                        format!("{}.{}", self.module, text(nm, self.src)),
                    );
                    if let Some(body) = n.child_by_field_name("body") {
                        self.items(body);
                    }
                    self.owner = prev;
                }
            }
            "struct_item" => self.struct_item(n, &[]),
            "function_item" => self.function(n, &[]),
            "impl_item" => self.impl_item(n, &[]),
            "use_declaration" => self.use_decl(n),
            "unsafe_block" => {
                self.ir.dynamic.push((self.line(n), 0, "unsafe"));
                self.children(n);
            }
            "macro_invocation" => {
                self.site += 1;
                self.ir.dynamic.push((self.line(n), self.site, "macro"));
                self.children(n);
            }
            "try_expression" => {
                self.ir.propagates.push((self.owner.clone(), self.line(n)));
                self.children(n);
            }
            "match_arm" => self.match_arm(n),
            "expression_statement" => self.expr_stmt(n),
            "let_declaration" => self.let_decl(n),
            "return_expression" => self.ret_expr(n),
            "call_expression" => self.call_expr(n),
            _ => self.children(n),
        }
    }

    fn children(&mut self, n: Node) {
        for_each_child(n, |k| self.walk(k));
    }

    fn items(&mut self, list: Node) {
        let mut c = list.walk();
        let mut attrs = vec![];
        for k in list.named_children(&mut c) {
            if k.kind() == "attribute_item" {
                attrs.push(k);
            } else if matches!(k.kind(), "line_comment" | "block_comment") {
                continue;
            } else {
                match k.kind() {
                    "function_item" => self.function(k, &attrs),
                    "struct_item" => self.struct_item(k, &attrs),
                    "impl_item" => self.impl_item(k, &attrs),
                    _ => self.walk(k),
                }
                attrs.clear();
            }
        }
    }

    fn mod_item(&mut self, n: Node) {
        if let (Some(name), Some(body)) =
            (n.child_by_field_name("name"), n.child_by_field_name("body"))
        {
            let next_mod = format!("{}.{}", self.module, text(name, self.src));
            let next_own = format!("{}.{}", self.owner, text(name, self.src));
            let prev = (
                std::mem::replace(&mut self.module, next_mod),
                std::mem::replace(&mut self.owner, next_own),
            );
            self.items(body);
            (self.module, self.owner) = prev;
        }
    }

    fn struct_item(&mut self, n: Node, attrs: &[Node]) {
        let Some(name) = n
            .child_by_field_name("name")
            .map(|x| text(x, self.src).to_string())
        else {
            return;
        };
        let sym = format!("{}.{}", self.module, name);
        if attrs.iter().any(|a| attr_name(*a, self.src) == "pyclass") {
            self.ir.bindings.push((name.clone(), sym.clone(), "ffi"));
        }
        if let Some(fields) = n.child_by_field_name("body") {
            let mut c = fields.walk();
            for f in fields.named_children(&mut c) {
                if f.kind() == "field_declaration"
                    && let (Some(fnm), Some(ft)) =
                        (f.child_by_field_name("name"), f.child_by_field_name("type"))
                {
                    self.ir.field_types.push((
                        sym.clone(),
                        text(fnm, self.src).to_string(),
                        Expr::Name(text(ft, self.src).trim().to_string()),
                        self.module.clone(),
                    ));
                }
            }
        }
    }

    fn impl_item(&mut self, n: Node, attrs: &[Node]) {
        let ty = n
            .child_by_field_name("type")
            .map(|t| text(t, self.src).trim().to_string())
            .unwrap_or_default();
        if ty.is_empty() {
            return;
        }
        let is_py = attrs.iter().any(|a| attr_name(*a, self.src) == "pymethods");
        let prev = std::mem::replace(&mut self.owner, format!("{}.{}", self.module, ty));
        if let Some(body) = n.child_by_field_name("body") {
            let mut c = body.walk();
            let mut fattrs = vec![];
            for k in body.named_children(&mut c) {
                if k.kind() == "attribute_item" {
                    fattrs.push(k);
                } else if k.kind() == "function_item" {
                    if is_py && let Some(fnm) = k.child_by_field_name("name") {
                        let m = text(fnm, self.src);
                        self.ir.bindings.push((
                            format!("{ty}.{m}"),
                            format!("{}.{ty}.{m}", self.module),
                            "ffi",
                        ));
                    }
                    self.function(k, &fattrs);
                    fattrs.clear();
                } else {
                    fattrs.clear();
                }
            }
        }
        self.owner = prev;
    }

    fn function(&mut self, n: Node, attrs: &[Node]) {
        let Some(name) = n
            .child_by_field_name("name")
            .map(|x| text(x, self.src).to_string())
        else {
            return;
        };
        let sym = format!("{}.{}", self.owner, name);
        let names: Vec<String> = attrs.iter().map(|a| attr_name(*a, self.src)).collect();
        if names.iter().any(|a| a == "test" || a.ends_with("::test"))
            && names.iter().any(|a| a == "ignore")
        {
            self.ir.skipped.push((sym.clone(), "ignore"));
        }
        if names.iter().any(|a| a == "pyfunction" || a == "pymodule") {
            self.ir.bindings.push((name.clone(), sym.clone(), "ffi"));
        }
        let is_unsafe = n
            .children(&mut n.walk())
            .any(|k| k.kind() == "function_modifiers" && text(k, self.src).contains("unsafe"));
        if is_unsafe {
            self.ir.dynamic.push((self.line(n), 0, "unsafe"));
        }
        let prev = std::mem::replace(&mut self.owner, sym);
        if let Some(params) = n.child_by_field_name("parameters") {
            let mut c = params.walk();
            for (i, p) in params.named_children(&mut c).enumerate() {
                if p.kind() == "parameter"
                    && let Some(pat) = p.child_by_field_name("pattern")
                    && pat.kind() == "identifier"
                {
                    let from = format!("param({},{i})", quote(&self.owner));
                    let to = self.local(text(pat, self.src));
                    self.flow(from, to, "copy");
                }
            }
        }
        if let Some(body) = n.child_by_field_name("body") {
            self.walk(body);
        }
        self.owner = prev;
    }

    fn use_decl(&mut self, n: Node) {
        let t = text(n, self.src).trim();
        if !t.starts_with("pub ") {
            return;
        }
        if let Some(arg) = n.child_by_field_name("argument") {
            let raw = text(arg, self.src).replace("::", ".").replace(' ', "");
            let name = raw.rsplit('.').next().unwrap_or(&raw).to_string();
            if !name.is_empty() && name != "*" {
                self.ir.reexports.push((self.module.clone(), raw, name));
            }
        }
    }

    fn match_arm(&mut self, n: Node) {
        let is_err = n
            .child_by_field_name("pattern")
            .is_some_and(|p| is_err_pattern(p, self.src));
        if is_err {
            let how = n
                .child_by_field_name("value")
                .map_or("handles", |v| err_arm_how(v, self.src));
            self.ir.catches.push(Catch {
                owner: self.owner.clone(),
                line: self.line(n),
                expr: Expr::Name("Err".into()),
                scope: self.module.clone(),
                how,
            });
        }
        self.children(n);
    }

    fn expr_stmt(&mut self, n: Node) {
        if let Some(inner) = n.named_child(0)
            && inner.kind() == "call_expression"
        {
            self.site += 1;
            let s = self.site;
            self.ir.discarded.push((self.line(inner), s));
            self.call_expr_with(inner, s);
            return;
        }
        self.children(n);
    }

    fn sources(&mut self, n: Node) -> Vec<(String, &'static str)> {
        match n.kind() {
            "identifier" => vec![(self.local(text(n, self.src)), "copy")],
            "call_expression" => {
                self.site += 1;
                vec![(
                    format!("result({})", self.at(self.line(n), self.site)),
                    "copy",
                )]
            }
            "binary_expression" => {
                let mut out = vec![];
                let mut c = n.walk();
                for k in n.named_children(&mut c) {
                    for (src, _) in self.sources(k) {
                        out.push((src, "derived"));
                    }
                }
                out
            }
            "macro_invocation" => {
                if let Some(tt) = n.child_by_field_name("token_tree") {
                    let mut out = vec![];
                    let mut c = tt.walk();
                    for k in tt.named_children(&mut c) {
                        for (src, _) in self.sources(k) {
                            out.push((src, "derived"));
                        }
                    }
                    out
                } else {
                    vec![]
                }
            }
            _ => vec![],
        }
    }

    fn let_decl(&mut self, n: Node) {
        if let (Some(p), Some(v)) = (
            n.child_by_field_name("pattern"),
            n.child_by_field_name("value"),
        ) {
            let rhs = self.sources(v);
            if p.kind() == "identifier" {
                let dst = self.local(text(p, self.src));
                for (src, kind) in rhs {
                    self.flow(src, dst.clone(), kind);
                }
            }
            self.walk(v);
        }
        if let Some(alt) = n.child_by_field_name("alternative") {
            self.walk(alt);
        }
    }

    fn ret_expr(&mut self, n: Node) {
        if let Some(v) = n.named_child(0) {
            let to = format!("ret({})", quote(&self.owner));
            for (src, kind) in self.sources(v) {
                self.flow(src, to.clone(), kind);
            }
            self.walk(v);
        }
        if let Some(alt) = n.child_by_field_name("alternative") {
            self.walk(alt);
        }
    }

    fn call_expr(&mut self, n: Node) {
        self.site += 1;
        let s = self.site;
        self.call_expr_with(n, s);
    }

    fn call_expr_with(&mut self, n: Node, site: u32) {
        let line = self.line(n);
        if let Some(f) = n.child_by_field_name("function") {
            let ft = text(f, self.src);
            if ft.ends_with(".route")
                && let Some(args) = n.child_by_field_name("arguments")
                && let Some(first) = args.named_child(0)
                && let Some(raw) = unquote(text(first, self.src))
            {
                let handler = args
                    .named_child(1)
                    .map(|h| text(h, self.src).to_string())
                    .unwrap_or_default();
                let method = ["get", "post", "put", "patch", "delete"]
                    .into_iter()
                    .find(|m| handler.starts_with(&format!("{m}(")))
                    .unwrap_or("get");
                self.ir
                    .routes
                    .push((self.owner.clone(), method.into(), canonical_path(raw)));
            }
            if [
                "reqwest::get",
                "client.get",
                "client.post",
                "client.put",
                "client.delete",
            ]
            .iter()
            .any(|p| ft.ends_with(p))
                && let Some(args) = n.child_by_field_name("arguments")
                && let Some(first) = args.named_child(0)
                && let Some(raw) = unquote(text(first, self.src))
            {
                let method = ft.rsplit(['.', ':']).next().unwrap_or("get");
                self.ir
                    .requests
                    .push((line, site, method.into(), canonical_path(raw)));
            }
            self.walk(f);
        }
        if let Some(args) = n.child_by_field_name("arguments") {
            let mut c = args.walk();
            for (i, a) in args.named_children(&mut c).enumerate() {
                let to = format!("input({},{i})", self.at(line, site));
                for (src, kind) in self.sources(a) {
                    self.flow(src, to.clone(), kind);
                }
                self.walk(a);
            }
        }
    }
}

pub(crate) fn populate(ir: &mut Ir, root: Node, source: &[u8], want: Want) {
    if !want.any_semantic() {
        return;
    }
    if want.has(Want::GENERATED) {
        ir.generated = is_generated(source);
    }
    if want.0 & !Want::GENERATED == 0 {
        return;
    }
    let m = ir.module.clone();
    let mut v = Semantics {
        src: source,
        ir,
        want,
        owner: m.clone(),
        module: m,
        site: 0,
    };
    v.walk(root);
}
