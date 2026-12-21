//! Semantic extraction for Python: reexports, field_type, generated, dynamic, catches,
//! skipped, routes, requests, and intra-procedural data flow. Runs on demand only for the
//! predicates rules read.

use grasp_ir::{Catch, Expr, Flow, Ir, Want, canonical_path, is_generated};
use tree_sitter::Node;

fn text<'a>(n: Node, src: &'a [u8]) -> &'a str {
    n.utf8_text(src).unwrap_or("")
}

fn unquote(s: &str) -> Option<&str> {
    let s = s.trim_start_matches(['b', 'B', 'r', 'R', 'u', 'U', 'f', 'F', 't', 'T']);
    if let Some(inner) = s.strip_prefix('"').and_then(|r| r.strip_suffix('"'))
        && !inner.contains('"')
    {
        return Some(inner);
    }
    if let Some(inner) = s.strip_prefix('\'').and_then(|r| r.strip_suffix('\''))
        && !inner.contains('\'')
    {
        return Some(inner);
    }
    None
}

fn has_raise_stmt(n: Node) -> bool {
    let mut c = n.walk();
    for k in n.named_children(&mut c) {
        match k.kind() {
            "raise_statement" => return true,
            "comment" | "string" | "function_definition" | "class_definition" | "lambda" => {}
            _ => {
                if has_raise_stmt(k) {
                    return true;
                }
            }
        }
    }
    false
}

fn http_method(name: &str) -> Option<&'static str> {
    match name {
        "get" => Some("get"),
        "post" => Some("post"),
        "put" => Some("put"),
        "patch" => Some("patch"),
        "delete" => Some("delete"),
        "head" => Some("head"),
        "options" => Some("options"),
        _ => None,
    }
}

fn skip_kind(dec: &str) -> Option<&'static str> {
    if dec.contains("skipif") {
        Some("skipif")
    } else if dec.contains("xfail") {
        Some("xfail")
    } else if dec.ends_with(".skip") || dec == "skip" {
        Some("skip")
    } else {
        None
    }
}

use grasp_syntax::{for_each_child, quote};

struct Semantics<'a> {
    src: &'a [u8],
    ir: &'a mut Ir,
    want: Want,
    owner: String,
    scope: String,
    sites: std::collections::HashMap<(usize, usize), u32>,
}

fn collect_sites(root: Node) -> std::collections::HashMap<(usize, usize), u32> {
    let mut calls = vec![];
    let mut stack = vec![root];
    let mut c = root.walk();
    while let Some(n) = stack.pop() {
        if n.kind() == "call" {
            let s = n.start_position();
            let e = n.end_position();
            calls.push((
                s.row,
                s.column,
                e.row,
                e.column,
                n.start_byte(),
                n.end_byte(),
            ));
        }
        let kids: Vec<Node> = n.children(&mut c).collect();
        stack.extend(kids.into_iter().rev());
    }
    calls.sort();
    calls
        .into_iter()
        .enumerate()
        .map(|(i, k)| ((k.4, k.5), i as u32 + 1))
        .collect()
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
            "decorated_definition" => self.decorated(n),
            "class_definition" => self.class(n, &[]),
            "function_definition" => self.function(n, &[]),
            "assignment" => self.assignment(n),
            "return_statement" => self.ret_stmt(n),
            "except_clause" | "except_group_clause" => self.except_clause(n),
            "call" => self.call(n),
            "import_from_statement" if self.ir.path.ends_with("__init__.py") => {
                self.reexport(n);
            }
            _ => self.children(n),
        }
    }

    fn children(&mut self, n: Node) {
        for_each_child(n, |k| self.walk(k));
    }

    fn decorated(&mut self, n: Node) {
        let mut c = n.walk();
        let mut decs = vec![];
        for k in n.named_children(&mut c) {
            if k.kind() == "decorator" {
                decs.push(k);
                self.walk(k);
            } else if k.kind() == "function_definition" {
                self.function(k, &decs);
            } else if k.kind() == "class_definition" {
                self.class(k, &decs);
            } else {
                self.walk(k);
            }
        }
    }

    fn class(&mut self, n: Node, _decs: &[Node]) {
        let name = n
            .child_by_field_name("name")
            .map(|x| text(x, self.src).to_string())
            .unwrap_or_default();
        if name.is_empty() {
            return;
        }
        let next_owner = format!("{}.{}", self.owner, name);
        let next_scope = format!("{}.{}", self.scope, name);
        let prev = (
            std::mem::replace(&mut self.owner, next_owner),
            std::mem::replace(&mut self.scope, next_scope),
        );
        if let Some(body) = n.child_by_field_name("body") {
            let mut c = body.walk();
            for stmt in body.named_children(&mut c) {
                let inner = if stmt.kind() == "expression_statement" {
                    stmt.named_child(0)
                } else {
                    Some(stmt)
                };
                if let Some(a) = inner.filter(|x| x.kind() == "assignment")
                    && let (Some(l), Some(ty)) =
                        (a.child_by_field_name("left"), a.child_by_field_name("type"))
                    && l.kind() == "identifier"
                {
                    let fname = text(l, self.src).to_string();
                    let tname = text(ty, self.src).trim().to_string();
                    self.ir.field_types.push((
                        self.owner.clone(),
                        fname,
                        Expr::Name(tname),
                        self.scope.clone(),
                    ));
                }
                self.walk(stmt);
            }
        }
        (self.owner, self.scope) = prev;
    }

    fn function(&mut self, n: Node, decs: &[Node]) {
        let name = n
            .child_by_field_name("name")
            .map(|x| text(x, self.src).to_string())
            .unwrap_or_default();
        if name.is_empty() {
            return;
        }
        let sym = format!("{}.{}", self.owner, name);
        for d in decs {
            let dt = text(*d, self.src).trim_start_matches('@');
            let head = dt.split('(').next().unwrap_or(dt).trim();
            if let Some(k) = skip_kind(head) {
                self.ir.skipped.push((sym.clone(), k));
            }
            if let Some(inner) = d.named_child(0).filter(|x| x.kind() == "call")
                && let Some(func) = inner.child_by_field_name("function")
                && let Some(attr) = func.child_by_field_name("attribute")
                && let Some(method) = http_method(text(attr, self.src))
                && let Some(args) = inner.child_by_field_name("arguments")
                && let Some(first) = args.named_child(0)
                && let Some(raw) = unquote(text(first, self.src))
            {
                self.ir
                    .routes
                    .push((sym.clone(), method.into(), canonical_path(raw)));
            }
        }
        let prev = (
            std::mem::replace(&mut self.owner, sym.clone()),
            std::mem::replace(&mut self.scope, sym.clone()),
        );
        if let Some(params) = n.child_by_field_name("parameters") {
            let mut c = params.walk();
            let mut idx = 0usize;
            for p in params.named_children(&mut c) {
                let pname = match p.kind() {
                    "identifier" => text(p, self.src),
                    "typed_parameter" | "default_parameter" | "typed_default_parameter" => p
                        .child_by_field_name("name")
                        .or_else(|| grasp_syntax::first_non_comment(p))
                        .map(|x| text(x, self.src))
                        .unwrap_or(""),
                    _ => continue,
                };
                if !pname.is_empty() && pname != "self" && pname != "cls" {
                    let from = format!("param({},{idx})", quote(&self.owner));
                    let to = self.local(pname);
                    self.flow(from, to, "copy");
                }
                idx += 1;
            }
        }
        if let Some(body) = n.child_by_field_name("body") {
            self.walk(body);
        }
        (self.owner, self.scope) = prev;
    }

    fn sources(&mut self, n: Node) -> Vec<(String, &'static str)> {
        match n.kind() {
            "identifier" => vec![(self.local(text(n, self.src)), "copy")],
            "call" => {
                let s = self.next_site(n);
                vec![(format!("result({})", self.at(self.line(n), s)), "copy")]
            }
            "binary_operator" | "concatenated_string" | "string" | "subscript" => {
                let mut out = vec![];
                let mut c = n.walk();
                for k in n.named_children(&mut c) {
                    for (src, _) in self.sources(k) {
                        out.push((src, "derived"));
                    }
                }
                out
            }
            "attribute" => {
                let name = n
                    .child_by_field_name("attribute")
                    .map(|x| text(x, self.src))
                    .unwrap_or("");
                vec![(format!("field(\"any\",{})", quote(name)), "copy")]
            }
            "assignment" => n
                .child_by_field_name("right")
                .map_or_else(Vec::new, |r| self.sources(r)),
            "keyword_argument" => n
                .child_by_field_name("value")
                .map_or_else(Vec::new, |v| self.sources(v)),
            _ => vec![],
        }
    }

    fn next_site(&mut self, n: Node) -> u32 {
        self.sites
            .get(&(n.start_byte(), n.end_byte()))
            .copied()
            .unwrap_or(0)
    }

    fn assignment(&mut self, n: Node) {
        if let (Some(l), Some(r)) = (
            n.child_by_field_name("left"),
            n.child_by_field_name("right"),
        ) {
            let rhs = self.sources(r);
            if l.kind() == "identifier" {
                let dst = self.local(text(l, self.src));
                for (src, kind) in rhs {
                    self.flow(src, dst.clone(), kind);
                }
            } else {
                self.walk(l);
            }
            self.walk(r);
        }
    }

    fn ret_stmt(&mut self, n: Node) {
        if let Some(expr) = n.named_child(0) {
            let to = format!("ret({})", quote(&self.owner));
            for (src, kind) in self.sources(expr) {
                self.flow(src, to.clone(), kind);
            }
            self.walk(expr);
        }
    }

    fn except_clause(&mut self, n: Node) {
        let mut c = n.walk();
        let mut exc = Expr::Name("BaseException".into());
        let mut how = "handles";
        for k in n.named_children(&mut c) {
            if k.kind() == "block" {
                if has_raise_stmt(k) {
                    how = "reraises";
                } else {
                    let mut bc = k.walk();
                    let empty = k
                        .named_children(&mut bc)
                        .filter(|s| s.kind() != "comment")
                        .all(|s| {
                            matches!(s.kind(), "pass_statement" | "expression_statement")
                                && matches!(text(s, self.src).trim(), "pass" | "...")
                        });
                    if empty {
                        how = "swallows";
                    }
                }
                self.walk(k);
            } else if k.kind() == "comment" {
                continue;
            } else if k.kind() == "as_pattern" {
                if let Some(t) = grasp_syntax::first_non_comment(k) {
                    exc = Expr::Name(text(t, self.src).to_string());
                }
            } else {
                exc = Expr::Name(text(k, self.src).to_string());
            }
        }
        self.ir.catches.push(Catch {
            owner: self.owner.clone(),
            line: self.line(n),
            expr: exc,
            scope: self.scope.clone(),
            how,
        });
    }

    fn call(&mut self, n: Node) {
        let site = self.next_site(n);
        let line = self.line(n);
        if let Some(f) = n.child_by_field_name("function") {
            let ft = text(f, self.src);
            let dyn_kind = match ft {
                "eval" | "exec" => Some("eval"),
                "getattr" => Some("getattr"),
                "__import__" | "importlib.import_module" => Some("dynamic_import"),
                _ => None,
            };
            if let Some(k) = dyn_kind {
                self.ir.dynamic.push((line, site, k));
            }
            if let Some(attr) = f.child_by_field_name("attribute")
                && let Some(method) = http_method(text(attr, self.src))
                && let Some(obj) = f.child_by_field_name("object")
                && matches!(
                    text(obj, self.src),
                    "requests" | "httpx" | "client" | "session" | "async_client"
                )
                && let Some(args) = n.child_by_field_name("arguments")
                && let Some(first) = args.named_child(0)
                && let Some(raw) = unquote(text(first, self.src))
            {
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

    fn reexport(&mut self, n: Node) {
        let from = n
            .child_by_field_name("module_name")
            .map(|m| text(m, self.src).trim_start_matches('.').to_string())
            .unwrap_or_default();
        let mut c = n.walk();
        for k in n.children_by_field_name("name", &mut c) {
            let (target_name, alias) = match k.kind() {
                "aliased_import" => (
                    k.child_by_field_name("name")
                        .map(|x| text(x, self.src))
                        .unwrap_or(""),
                    k.child_by_field_name("alias")
                        .map(|x| text(x, self.src))
                        .unwrap_or(""),
                ),
                _ => (text(k, self.src), text(k, self.src)),
            };
            if !target_name.is_empty() && !alias.is_empty() {
                let full = if from.is_empty() {
                    target_name.to_string()
                } else {
                    format!("{from}.{target_name}")
                };
                self.ir
                    .reexports
                    .push((self.ir.module.clone(), full, alias.to_string()));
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
    let needs_walk = want.0 & !Want::GENERATED != 0;
    if !needs_walk {
        return;
    }
    let m = ir.module.clone();
    let sites = if want.has(Want::FLOW) || want.has(Want::DYNAMIC) || want.has(Want::REQUESTS) {
        collect_sites(root)
    } else {
        std::collections::HashMap::new()
    };
    let mut v = Semantics {
        src: source,
        ir,
        want,
        owner: m.clone(),
        scope: m,
        sites,
    };
    v.walk(root);
}
