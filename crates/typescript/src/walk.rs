//! Tree-sitter TypeScript/JavaScript AST -> grasp IR.

use grasp_ir::{
    ArgKey, Binding, Body, Call, Catch, Compare, Def, Expr, Flow, Func, Import, Ir, Param, Raise,
    ScopeKind, Test, canonical_path, is_generated,
};
use grasp_syntax::{for_each_child, quote};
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
    src: &'a [u8],
    ir: Ir,
    module: String,
    scope: String,
    owner: String,
    exported: bool,
    sites: HashMap<(usize, usize), u32>,
    asserts: (u32, u32),
}

impl<'a> Walk<'a> {
    pub fn run(path: &str, module: &str, src: &'a [u8], root: Node) -> Ir {
        let mut w = Walk {
            src,
            ir: Ir {
                path: path.into(),
                module: module.into(),
                lang: "typescript",
                generated: is_generated(src),
                ..Default::default()
            },
            module: module.into(),
            scope: module.into(),
            owner: module.into(),
            exported: false,
            sites: HashMap::new(),
            asserts: (0, 0),
        };
        w.new_scope(module, ScopeKind::Module, None);
        w.visit(root);
        w.ir
    }

    fn text(&self, n: Node) -> &str {
        n.utf8_text(self.src).unwrap_or("")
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
        if raw == "any" || raw.contains(": any") {
            let line = self.line(n);
            self.ir.dynamic.push((line, 0, "any"));
        }
        Expr::Name(raw)
    }

    fn expr(&self, n: Node) -> Expr {
        match n.kind() {
            "identifier" | "type_identifier" => Expr::Name(self.text(n).into()),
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
            "number" => self
                .text(n)
                .parse::<i128>()
                .map_or(Expr::Unknown, Expr::Int),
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
            "function_declaration" => self.function(n, "function"),
            "method_definition" => self.function(n, "method"),
            "class_declaration" | "abstract_class_declaration" => self.class(n, "class"),
            "interface_declaration" => self.class(n, "interface"),
            "type_alias_declaration" => self.simple_def(n, "type"),
            "enum_declaration" => self.enum_decl(n),
            "variable_declarator" => self.var_decl(n),
            "throw_statement" => self.throw_stmt(n),
            "catch_clause" => self.catch_clause(n),
            "expression_statement" => self.expr_stmt(n),
            "call_expression" => self.call(n),
            "binary_expression" => self.binary_expr(n),
            "return_statement" => self.ret_stmt(n),
            "type_annotation" => {
                let _ = self.ty_expr(n);
                self.children(n);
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
        if let Some(body) = n.child_by_field_name("body") {
            let mut c = body.walk();
            for k in body.named_children(&mut c) {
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
        let mut bases = vec![];
        let mut c = n.walk();
        for k in n.named_children(&mut c) {
            if k.kind() == "class_heritage" {
                let mut hc = k.walk();
                for clause in k.named_children(&mut hc) {
                    let mut cc = clause.walk();
                    for t in clause.named_children(&mut cc) {
                        let e = self.expr(t);
                        if clause.kind() == "implements_clause" {
                            self.ir
                                .implements
                                .push((sym.clone(), self.scope.clone(), e));
                        } else {
                            bases.push(e);
                        }
                    }
                }
            }
        }
        if !bases.is_empty() {
            self.ir
                .bases
                .insert(sym.clone(), (self.scope.clone(), bases));
        }
        let scope_now = self.scope.clone();
        let prev = (
            std::mem::replace(&mut self.scope, sym.clone()),
            std::mem::replace(&mut self.owner, sym.clone()),
            std::mem::replace(&mut self.exported, false),
        );
        let _ = scope_now;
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
                self.ir.flows.push(Flow {
                    from: format!("param({},{i})", quote(&sym)),
                    to: format!("local({},{})", quote(&sym), quote(&pname)),
                    kind: "copy",
                });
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
            std::mem::take(&mut self.asserts),
        );
        if let Some(body) = n.child_by_field_name("body") {
            let digest = Sha256::digest(self.text(body).as_bytes());
            let hash = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
            let size = self.text(body).lines().count() as u32;
            self.ir.bodies.push(Body {
                sym: sym.clone(),
                hash,
                size,
            });
            self.visit(body);
        }
        (self.scope, self.owner, self.asserts) = prev;
    }

    fn var_decl(&mut self, n: Node) {
        if let (Some(nm), Some(val)) = (
            n.child_by_field_name("name"),
            n.child_by_field_name("value"),
        ) {
            let name = self.text(nm).to_string();
            if nm.kind() == "identifier" {
                if self.scope == self.module {
                    self.def(
                        n,
                        &format!("{}.{name}", self.scope),
                        "variable",
                        &self.scope.clone(),
                    );
                }
                if val.kind() == "identifier" {
                    self.ir.flows.push(Flow {
                        from: format!("local({},{})", quote(&self.owner), quote(self.text(val))),
                        to: format!("local({},{})", quote(&self.owner), quote(&name)),
                        kind: "copy",
                    });
                }
            }
            self.visit(val);
        }
    }

    fn ret_stmt(&mut self, n: Node) {
        if let Some(v) = n.named_child(0) {
            if v.kind() == "identifier" {
                self.ir.flows.push(Flow {
                    from: format!("local({},{})", quote(&self.owner), quote(self.text(v))),
                    to: format!("ret({})", quote(&self.owner)),
                    kind: "copy",
                });
            }
            self.visit(v);
        }
    }

    fn throw_stmt(&mut self, n: Node) {
        let e = n.named_child(0).map_or(Expr::Unknown, |x| self.expr(x));
        self.ir.raises.push(Raise {
            owner: self.owner.clone(),
            line: self.line(n),
            in_handler: false,
            expr: e,
            scope: self.scope.clone(),
        });
        self.children(n);
    }

    fn catch_clause(&mut self, n: Node) {
        let body = n
            .child_by_field_name("body")
            .map(|b| self.text(b).trim())
            .unwrap_or("");
        let how = if body.contains("throw") {
            "reraises"
        } else if body == "{}" {
            "swallows"
        } else {
            "handles"
        };
        self.ir.catches.push(Catch {
            owner: self.owner.clone(),
            line: self.line(n),
            expr: Expr::Name("Error".into()),
            scope: self.scope.clone(),
            how,
        });
        self.children(n);
    }

    fn expr_stmt(&mut self, n: Node) {
        grasp_syntax::record_discarded(&mut self.ir, &mut self.sites, n, "call_expression");
        self.children(n);
    }
}
