//! Tree-sitter TypeScript/JavaScript AST -> grasp IR.

use grasp_ir::{
    Access, ArgKey, Binding, Body, Call, Catch, Compare, Def, Expr, Flow, Func, Import, Ir, Param,
    Raise, ScopeKind, Test, Want, canonical_path, is_generated,
};
use grasp_syntax::{first_non_comment, for_each_child, hex8, nth_non_comment, quote};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use tree_sitter::Node;

mod calls;
mod imports;

fn unquote(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .or_else(|| s.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')))
        .or_else(|| s.strip_prefix('`').and_then(|r| r.strip_suffix('`')))
        .unwrap_or(s)
}

fn http_method(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "get" => Some("get"),
        "post" => Some("post"),
        "put" => Some("put"),
        "patch" => Some("patch"),
        "delete" => Some("delete"),
        _ => None,
    }
}

fn resolve_module(from_path: &str, spec: &str) -> String {
    if !spec.starts_with('.') {
        return spec.to_string();
    }
    let mut parts: Vec<&str> = from_path.split('/').collect();
    parts.pop();
    for seg in spec.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    crate::module_name(&parts.join("/"))
}

pub(crate) struct Walk<'a> {
    src: &'a str,
    want: Want,
    ir: Ir,
    module: String,
    scope: String,
    owner: String,
    exported: bool,
    sites: HashMap<(usize, usize), u32>,
}

impl<'a> Walk<'a> {
    pub fn run(path: &str, module: &str, src: &'a str, root: Node, want: Want) -> Ir {
        let mut w = Walk {
            src,
            want,
            ir: Ir {
                path: path.into(),
                module: module.into(),
                lang: "typescript",
                generated: want.has(Want::GENERATED) && is_generated(src.as_bytes()),
                ..Default::default()
            },
            module: module.into(),
            scope: module.into(),
            owner: module.into(),
            exported: false,
            sites: HashMap::new(),
        };
        w.new_scope(module, ScopeKind::Module, None);
        w.visit(root);
        w.ir
    }

    fn text(&self, n: Node) -> &str {
        &self.src[n.byte_range()]
    }

    fn line(&self, n: Node) -> u32 {
        (n.start_position().row + 1) as u32
    }

    fn vis(&self) -> &'static str {
        if self.exported { "public" } else { "private" }
    }

    fn site(&mut self, n: Node) -> u32 {
        grasp_syntax::site(&mut self.sites, n)
    }

    fn at(&self, line: u32, site: u32) -> String {
        format!("at({},{line},{site})", quote(&self.ir.path))
    }

    fn new_scope(&mut self, sym: &str, kind: ScopeKind, parent: Option<&str>) {
        grasp_syntax::new_scope(&mut self.ir, sym, kind, parent);
    }

    fn bind(&mut self, scope: &str, name: &str, b: Binding) {
        grasp_syntax::bind(&mut self.ir, scope, name, b);
    }

    fn def(&mut self, n: Node, sym: &str, kind: &'static str, scope: &str) {
        self.ir.defs.push(Def {
            sym: sym.into(),
            kind,
            line: self.line(n),
            scope: scope.into(),
        });
        self.ir.visibility.push((sym.into(), self.vis()));
    }

    fn ty_expr(&mut self, n: Node) -> Expr {
        let raw = self.text(n).trim_start_matches(':').trim().to_string();
        if self.want.has(Want::DYNAMIC) {
            self.scan_any(n);
        }
        Expr::Name(raw)
    }

    fn scan_any(&mut self, n: Node) {
        if n.kind() == "predefined_type" && self.text(n) == "any" {
            self.ir.dynamic.push((self.line(n), 0, "any"));
        } else {
            for_each_child(n, |k| self.scan_any(k));
        }
    }

    fn expr(&self, n: Node) -> Expr {
        match n.kind() {
            "identifier" | "type_identifier" => Expr::Name(self.text(n).into()),
            "nested_type_identifier" => {
                let mut c = n.walk();
                let mut kids = n.named_children(&mut c).filter(|k| k.kind() != "comment");
                match (kids.next(), kids.next()) {
                    (Some(m), Some(t)) => Expr::Attr(Box::new(self.expr(m)), self.text(t).into()),
                    _ => Expr::Unknown,
                }
            }
            "generic_type" => n
                .child_by_field_name("name")
                .map_or(Expr::Unknown, |x| self.expr(x)),
            "member_expression" => match (
                n.child_by_field_name("object"),
                n.child_by_field_name("property"),
            ) {
                (Some(o), Some(p)) => Expr::Attr(Box::new(self.expr(o)), self.text(p).into()),
                _ => Expr::Unknown,
            },
            "string" | "template_string" => {
                Expr::Str(grasp_ir::PyStr::from_utf8(unquote(self.text(n))))
            }
            "number" => calls::parse_int(self.text(n)).map_or(Expr::Unknown, Expr::Int),
            _ => Expr::Unknown,
        }
    }

    fn visit(&mut self, n: Node) {
        grasp_syntax::deep(|| self.node(n));
    }

    fn children(&mut self, n: Node) {
        for_each_child(n, |k| self.visit(k));
    }

    fn node(&mut self, n: Node) {
        match n.kind() {
            "export_statement" => self.export(n),
            "import_statement" => self.import(n),
            "function_declaration" | "generator_function_declaration" => {
                self.function(n, "function")
            }
            "method_definition" => self.function(n, "method"),
            "class_declaration" | "abstract_class_declaration" => self.class(n, "class"),
            "interface_declaration" => self.class(n, "interface"),
            "type_alias_declaration" => self.simple_def(n, "type"),
            "enum_declaration" => self.enum_decl(n),
            "variable_declarator" => self.var_decl(n),
            "throw_statement" => self.throw_stmt(n),
            "catch_clause" => self.catch_clause(n),
            "expression_statement" => {
                if self.want.has(Want::DISCARDED) {
                    grasp_syntax::record_discarded(
                        &mut self.ir,
                        &mut self.sites,
                        n,
                        "call_expression",
                    );
                }
                self.children(n);
            }
            "call_expression" => self.call(n),
            "new_expression" => self.new_expr(n),
            "member_expression" => self.member_expr(n),
            "binary_expression" => self.binary_expr(n),
            "return_statement" => self.ret_stmt(n),
            "predefined_type" if self.want.has(Want::DYNAMIC) && self.text(n) == "any" => {
                self.ir.dynamic.push((self.line(n), 0, "any"));
            }
            _ => self.children(n),
        }
    }

    fn simple_def(&mut self, n: Node, kind: &'static str) {
        let Some(name) = n
            .child_by_field_name("name")
            .map(|x| self.text(x).to_string())
        else {
            return;
        };
        let sym = format!("{}.{}", self.scope, name);
        self.def(n, &sym, kind, &self.scope.clone());
        self.bind(&self.scope.clone(), &name, Binding::Def(sym));
    }

    fn enum_decl(&mut self, n: Node) {
        let Some(name) = n
            .child_by_field_name("name")
            .map(|x| self.text(x).to_string())
        else {
            return;
        };
        let sym = format!("{}.{}", self.scope, name);
        self.def(n, &sym, "enum", &self.scope.clone());
        self.bind(&self.scope.clone(), &name, Binding::Def(sym.clone()));
        if let Some(body) = n.child_by_field_name("body") {
            let mut c = body.walk();
            for k in body.named_children(&mut c) {
                if !matches!(
                    k.kind(),
                    "enum_assignment" | "property_identifier" | "string"
                ) {
                    continue;
                }
                if let Some(vn) = k.child_by_field_name("name").or(Some(k)) {
                    let vname = self.text(vn).trim();
                    if !vname.is_empty() {
                        self.def(k, &format!("{sym}.{vname}"), "variant", &sym);
                    }
                }
            }
        }
    }

    fn class(&mut self, n: Node, kind: &'static str) {
        let Some(name) = n
            .child_by_field_name("name")
            .map(|x| self.text(x).to_string())
        else {
            return;
        };
        let sym = format!("{}.{}", self.scope, name);
        self.def(n, &sym, kind, &self.scope.clone());
        self.bind(&self.scope.clone(), &name, Binding::Def(sym.clone()));
        self.new_scope(&sym, ScopeKind::Class, Some(&self.scope.clone()));
        let bases = self.class_heritage(n, &sym);
        if !bases.is_empty() {
            self.ir
                .bases
                .insert(sym.clone(), (self.scope.clone(), bases));
        }
        let prev = (
            std::mem::replace(&mut self.scope, sym.clone()),
            std::mem::replace(&mut self.owner, sym.clone()),
            std::mem::replace(&mut self.exported, false),
        );
        if let Some(body) = n.child_by_field_name("body") {
            let mut bc = body.walk();
            for m in body.named_children(&mut bc) {
                if matches!(m.kind(), "public_field_definition" | "property_signature")
                    && let Some(fnm) = m.child_by_field_name("name")
                {
                    let fname = self.text(fnm).to_string();
                    self.def(m, &format!("{sym}.{fname}"), "field", &sym);
                    if let Some(ty) = m.child_by_field_name("type") {
                        let te = self.ty_expr(ty);
                        self.ir
                            .field_types
                            .push((sym.clone(), fname, te, self.module.clone()));
                    }
                    if let Some(val) = m.child_by_field_name("value") {
                        self.visit(val);
                    }
                } else {
                    self.visit(m);
                }
            }
        }
        (self.scope, self.owner, self.exported) = prev;
    }

    fn function(&mut self, n: Node, kind: &'static str) {
        let Some(name) = n
            .child_by_field_name("name")
            .map(|x| self.text(x).to_string())
        else {
            return;
        };
        let parent = self.scope.clone();
        let sym = format!("{parent}.{name}");
        self.def(n, &sym, kind, &parent);
        self.bind(&parent, &name, Binding::Def(sym.clone()));
        self.new_scope(&sym, ScopeKind::Function, Some(&parent));
        let mut params = vec![];
        if let Some(ps) = n.child_by_field_name("parameters") {
            let mut c = ps.walk();
            for (i, p) in ps.named_children(&mut c).enumerate() {
                let pname = p
                    .child_by_field_name("pattern")
                    .or_else(|| p.child_by_field_name("name"))
                    .map(|x| self.text(x).to_string())
                    .unwrap_or_default();
                if pname.is_empty() {
                    continue;
                }
                let ann = p.child_by_field_name("type").map(|t| self.ty_expr(t));
                let has_default =
                    p.kind() == "optional_parameter" || p.child_by_field_name("value").is_some();
                params.push(Param {
                    name: pname.clone(),
                    ann,
                    role: None,
                    has_default,
                });
                if self.want.has(Want::FLOW) {
                    self.ir.flows.push(Flow {
                        from: format!("param({},{i})", quote(&sym)),
                        to: format!("local({},{})", quote(&sym), quote(&pname)),
                        kind: "copy",
                    });
                }
            }
        }
        let ret = n
            .child_by_field_name("return_type")
            .map(|t| self.ty_expr(t));
        self.ir.funcs.insert(
            sym.clone(),
            Func {
                params,
                scope: parent,
                cls: (kind == "method").then(|| self.scope.clone()),
                ret,
                prop: false,
            },
        );
        let prev = (
            std::mem::replace(&mut self.scope, sym.clone()),
            std::mem::replace(&mut self.owner, sym.clone()),
        );
        if let Some(body) = n.child_by_field_name("body") {
            let text = &self.src[body.byte_range()];
            if self.want.has(Want::BODIES) {
                self.ir.bodies.push(calls::body_of(&sym, text));
            }
            if self.want.has(Want::TESTS) {
                let (strong, weak) = calls::count_asserts(text);
                if strong + weak > 0 {
                    self.ir.tests.push(Test {
                        sym: sym.clone(),
                        collected: false,
                        strong,
                        weak,
                    });
                }
            }
            if self.want.0
                & (Want::AST_MASK & !(Want::DEFS | Want::IMPORTS | Want::BASES | Want::PARAMS))
                != 0
            {
                self.visit(body);
            }
        }
        (self.scope, self.owner) = prev;
    }

    fn var_decl(&mut self, n: Node) {
        if let Some(nm) = n.child_by_field_name("name")
            && nm.kind() == "identifier"
        {
            let name = self.text(nm).to_string();
            if self.scope == self.module {
                let sym = format!("{}.{name}", self.scope);
                self.def(n, &sym, "variable", &self.scope.clone());
                self.bind(&self.scope.clone(), &name, Binding::Def(sym));
            }
            if self.want.has(Want::FLOW)
                && let Some(val) = n.child_by_field_name("value")
                && val.kind() == "identifier"
            {
                self.ir.flows.push(Flow {
                    from: format!("local({},{})", quote(&self.owner), quote(self.text(val))),
                    to: format!("local({},{})", quote(&self.owner), quote(&name)),
                    kind: "copy",
                });
            }
        }
        if let Some(ty) = n.child_by_field_name("type") {
            self.visit(ty);
        }
        if let Some(val) = n.child_by_field_name("value") {
            self.visit(val);
        }
    }

    fn ret_stmt(&mut self, n: Node) {
        if self.want.has(Want::FLOW)
            && let Some(v) = first_non_comment(n)
            && v.kind() == "identifier"
        {
            self.ir.flows.push(Flow {
                from: format!("local({},{})", quote(&self.owner), quote(self.text(v))),
                to: format!("ret({})", quote(&self.owner)),
                kind: "copy",
            });
        }
        self.children(n);
    }

    fn throw_stmt(&mut self, n: Node) {
        if self.want.has(Want::RAISES) {
            let e = first_non_comment(n).map_or(Expr::Unknown, |x| self.expr(x));
            self.ir.raises.push(Raise {
                owner: self.owner.clone(),
                line: self.line(n),
                in_handler: false,
                expr: e,
                scope: self.scope.clone(),
            });
        }
        self.children(n);
    }

    fn catch_clause(&mut self, n: Node) {
        if self.want.has(Want::CATCHES) {
            let how = n
                .child_by_field_name("body")
                .map_or("handles", calls::catch_how);
            self.ir.catches.push(Catch {
                owner: self.owner.clone(),
                line: self.line(n),
                expr: Expr::Name("Error".into()),
                scope: self.scope.clone(),
                how,
            });
        }
        self.children(n);
    }
}
