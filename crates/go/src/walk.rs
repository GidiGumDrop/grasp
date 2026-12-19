//! Tree-sitter Go AST -> grasp IR.

use grasp_ir::{
    ArgKey, Binding, Body, Call, Catch, Def, Expr, Flow, Func, Import, Ir, Param, Raise, ScopeKind,
    Test, canonical_path, is_generated,
};
use grasp_syntax::{for_each_child, quote};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use tree_sitter::Node;

mod calls;

fn unquote(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .or_else(|| s.strip_prefix('`').and_then(|r| r.strip_suffix('`')))
        .unwrap_or(s)
}

fn go_vis(name: &str) -> &'static str {
    if name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        "public"
    } else {
        "package"
    }
}

pub(crate) struct Walk<'a> {
    src: &'a [u8],
    ir: Ir,
    module: String,
    scope: String,
    owner: String,
    sites: HashMap<(usize, usize), u32>,
    asserts: (u32, u32),
    skipped: bool,
}

impl<'a> Walk<'a> {
    pub fn run(path: &str, module: &str, src: &'a [u8], root: Node) -> Ir {
        let mut w = Walk {
            src,
            ir: Ir {
                path: path.into(),
                module: module.into(),
                lang: "go",
                generated: is_generated(src),
                ..Default::default()
            },
            module: module.into(),
            scope: module.into(),
            owner: module.into(),
            sites: HashMap::new(),
            asserts: (0, 0),
            skipped: false,
        };
        grasp_syntax::new_scope(&mut w.ir, module, ScopeKind::Module, None);
        w.visit(root);
        w.ir
    }

    fn text(&self, n: Node) -> &str {
        n.utf8_text(self.src).unwrap_or("")
    }

    fn line(&self, n: Node) -> u32 {
        (n.start_position().row + 1) as u32
    }

    fn at(&self, line: u32, site: u32) -> String {
        format!("at({},{line},{site})", quote(&self.ir.path))
    }

    fn def(&mut self, n: Node, sym: &str, short: &str, kind: &'static str, scope: &str) {
        self.ir.defs.push(Def {
            sym: sym.into(),
            kind,
            line: self.line(n),
            scope: scope.into(),
        });
        self.ir.visibility.push((sym.into(), go_vis(short)));
    }

    fn expr(&self, n: Node) -> Expr {
        match n.kind() {
            "identifier" | "type_identifier" | "field_identifier" => {
                Expr::Name(self.text(n).into())
            }
            "selector_expression" => match (
                n.child_by_field_name("operand"),
                n.child_by_field_name("field"),
            ) {
                (Some(o), Some(f)) => Expr::Attr(Box::new(self.expr(o)), self.text(f).into()),
                _ => Expr::Unknown,
            },
            "interpreted_string_literal" | "raw_string_literal" => {
                Expr::Str(grasp_ir::PyStr::from_utf8(unquote(self.text(n))))
            }
            "int_literal" => self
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
            "import_spec" => self.import_spec(n),
            "type_spec" => self.type_spec(n),
            "function_declaration" => self.func_decl(n, None),
            "method_declaration" => self.method_decl(n),
            "const_spec" => self.val_spec(n, "constant"),
            "var_spec" => self.val_spec(n, "variable"),
            "if_statement" => self.if_stmt(n),
            "return_statement" => self.ret_stmt(n),
            "expression_statement" => self.expr_stmt(n),
            "call_expression" => self.call(n),
            "short_var_declaration" | "assignment_statement" => self.assign(n),
            _ => self.children(n),
        }
    }

    fn import_spec(&mut self, n: Node) {
        let Some(p) = n.child_by_field_name("path") else {
            return;
        };
        let target = unquote(self.text(p)).to_string();
        let local = n
            .child_by_field_name("name")
            .map(|x| self.text(x).to_string())
            .unwrap_or_else(|| target.rsplit('/').next().unwrap_or(&target).to_string());
        self.ir.mentioned.insert(local.clone());
        self.ir.names.insert(local.clone());
        grasp_syntax::bind(
            &mut self.ir,
            &self.module,
            &local,
            Binding::Import(target.clone()),
        );
        self.ir.imports.push(Import {
            target: target.clone(),
            line: self.line(n),
            nested: false,
            local,
            source: target,
            module: None,
        });
    }

    fn type_spec(&mut self, n: Node) {
        let Some(nm) = n
            .child_by_field_name("name")
            .map(|x| self.text(x).to_string())
        else {
            return;
        };
        let sym = format!("{}.{nm}", self.module);
        let ty = n.child_by_field_name("type");
        let kind = match ty.map(|t| t.kind()) {
            Some("struct_type") => "struct",
            Some("interface_type") => "interface",
            _ => "type",
        };
        self.def(n, &sym, &nm, kind, &self.module.clone());
        grasp_syntax::bind(&mut self.ir, &self.module, &nm, Binding::Def(sym.clone()));
        if kind == "struct"
            && let Some(st) = ty
        {
            self.struct_fields(st, &sym);
        }
    }

    fn struct_fields(&mut self, st: Node, sym: &str) {
        grasp_syntax::new_scope(&mut self.ir, sym, ScopeKind::Class, Some(&self.module));
        let mut stack = vec![st];
        let mut c = st.walk();
        while let Some(x) = stack.pop() {
            if x.kind() == "field_declaration"
                && let (Some(fnm), Some(ft)) =
                    (x.child_by_field_name("name"), x.child_by_field_name("type"))
            {
                let fname = self.text(fnm).to_string();
                self.def(x, &format!("{sym}.{fname}"), &fname, "field", sym);
                self.ir.field_types.push((
                    sym.to_string(),
                    fname,
                    Expr::Name(self.text(ft).trim().to_string()),
                    self.module.clone(),
                ));
            }
            for k in x.named_children(&mut c) {
                stack.push(k);
            }
        }
    }

    fn val_spec(&mut self, n: Node, kind: &'static str) {
        if self.scope != self.module {
            return;
        }
        if let Some(nm) = n.child_by_field_name("name") {
            let name = self.text(nm).to_string();
            let sym = format!("{}.{name}", self.module);
            self.def(n, &sym, &name, kind, &self.module.clone());
            grasp_syntax::bind(&mut self.ir, &self.module, &name, Binding::Def(sym));
        }
    }

    fn method_decl(&mut self, n: Node) {
        let recv = n.child_by_field_name("receiver").and_then(|r| {
            let t = self.text(r);
            t.split_whitespace().last().map(|s| {
                s.trim_start_matches('(')
                    .trim_end_matches(')')
                    .trim_start_matches('*')
                    .to_string()
            })
        });
        self.func_decl(n, recv.as_deref());
    }

    fn params(&mut self, n: Node, sym: &str) -> Vec<Param> {
        let mut params = vec![];
        if let Some(ps) = n.child_by_field_name("parameters") {
            let mut c = ps.walk();
            for (i, p) in ps.named_children(&mut c).enumerate() {
                let pname = p
                    .child_by_field_name("name")
                    .map(|x| self.text(x).to_string())
                    .unwrap_or_default();
                if pname.is_empty() {
                    continue;
                }
                let ann = p
                    .child_by_field_name("type")
                    .map(|t| Expr::Name(self.text(t).to_string()));
                params.push(Param {
                    name: pname.clone(),
                    ann,
                    role: None,
                    has_default: false,
                });
                self.ir.flows.push(Flow {
                    from: format!("param({},{i})", quote(sym)),
                    to: format!("local({},{})", quote(sym), quote(&pname)),
                    kind: "copy",
                });
            }
        }
        params
    }

    fn func_decl(&mut self, n: Node, recv: Option<&str>) {
        let Some(nm) = n
            .child_by_field_name("name")
            .map(|x| self.text(x).to_string())
        else {
            return;
        };
        let (parent, kind) = match recv {
            Some(r) => (format!("{}.{r}", self.module), "method"),
            None => (self.module.clone(), "function"),
        };
        let sym = format!("{parent}.{nm}");
        self.def(n, &sym, &nm, kind, &parent);
        grasp_syntax::bind(&mut self.ir, &parent, &nm, Binding::Def(sym.clone()));
        grasp_syntax::new_scope(&mut self.ir, &sym, ScopeKind::Function, Some(&self.module));
        let params = self.params(n, &sym);
        let ret = n
            .child_by_field_name("result")
            .map(|t| Expr::Name(self.text(t).to_string()));
        self.ir.funcs.insert(
            sym.clone(),
            Func {
                params,
                scope: self.module.clone(),
                cls: recv.map(|r| format!("{}.{r}", self.module)),
                ret,
                prop: false,
            },
        );
        self.func_body(n, &sym, &nm);
    }

    fn func_body(&mut self, n: Node, sym: &str, nm: &str) {
        let is_test = self.ir.path.ends_with("_test.go") && nm.starts_with("Test");
        let prev = (
            std::mem::replace(&mut self.scope, sym.to_string()),
            std::mem::replace(&mut self.owner, sym.to_string()),
            std::mem::take(&mut self.asserts),
            std::mem::take(&mut self.skipped),
        );
        if let Some(body) = n.child_by_field_name("body") {
            let digest = Sha256::digest(self.text(body).as_bytes());
            let hash = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
            let size = self.text(body).lines().count() as u32;
            self.ir.bodies.push(Body {
                sym: sym.to_string(),
                hash,
                size,
            });
            self.visit(body);
        }
        let (asserts, skipped) = (self.asserts, self.skipped);
        (self.scope, self.owner, self.asserts, self.skipped) = prev;
        if is_test {
            self.ir.tests.push(Test {
                sym: sym.to_string(),
                collected: true,
                strong: asserts.0,
                weak: asserts.1,
            });
            if skipped {
                self.ir.skipped.push((sym.to_string(), "skip"));
            }
        }
    }
}
