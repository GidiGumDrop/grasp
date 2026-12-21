//! Tree-sitter Go AST -> grasp IR.

use grasp_ir::{
    ArgKey, Binding, Body, Call, Catch, Def, Expr, Flow, Func, Import, Ir, Param, Raise, ScopeKind,
    Test, Want, canonical_path, is_generated,
};
use grasp_syntax::{first_non_comment, for_each_child, hex8, quote};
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
    if name.chars().next().is_some_and(char::is_uppercase) {
        "public"
    } else {
        "package"
    }
}

fn parse_int(raw: &str) -> Option<i128> {
    let s = raw.replace('_', "");
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()
    } else if let Some(b) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        i128::from_str_radix(b, 2).ok()
    } else if let Some(o) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        i128::from_str_radix(o, 8).ok()
    } else {
        s.parse::<i128>().ok()
    }
}

fn recv_type_name(mut n: Node, src: &str) -> Option<String> {
    loop {
        match n.kind() {
            "pointer_type" => {
                n = first_non_comment(n)?;
            }
            "generic_type" => {
                n = n.child_by_field_name("type")?;
            }
            "type_identifier" | "qualified_type" => return Some(src[n.byte_range()].to_string()),
            _ => return first_non_comment(n).and_then(|k| recv_type_name(k, src)),
        }
    }
}

pub(crate) struct Walk<'a> {
    src: &'a str,
    want: Want,
    ir: Ir,
    module: String,
    scope: String,
    owner: String,
    sites: HashMap<(usize, usize), u32>,
    asserts: (u32, u32),
    skipped: bool,
}

impl<'a> Walk<'a> {
    pub fn run(path: &str, module: &str, src: &'a str, root: Node, want: Want) -> Ir {
        let mut w = Walk {
            src,
            want,
            ir: Ir {
                path: path.into(),
                module: module.into(),
                lang: "go",
                generated: want.has(Want::GENERATED) && is_generated(src.as_bytes()),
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
        &self.src[n.byte_range()]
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
            "int_literal" => parse_int(self.text(n)).map_or(Expr::Unknown, Expr::Int),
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
            "type_spec" | "type_alias" => self.type_spec(n),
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
        let mut c = st.walk();
        for list in st.named_children(&mut c) {
            if list.kind() != "field_declaration_list" {
                continue;
            }
            let mut lc = list.walk();
            for x in list.named_children(&mut lc) {
                if x.kind() != "field_declaration" {
                    continue;
                }
                let Some(ft) = x.child_by_field_name("type") else {
                    continue;
                };
                let ft_expr = Expr::Name(self.text(ft).trim().to_string());
                let mut fc = x.walk();
                for fnm in x.children_by_field_name("name", &mut fc) {
                    let fname = self.text(fnm).to_string();
                    self.def(x, &format!("{sym}.{fname}"), &fname, "field", sym);
                    self.ir.field_types.push((
                        sym.to_string(),
                        fname,
                        ft_expr.clone(),
                        self.module.clone(),
                    ));
                }
            }
        }
    }

    fn val_spec(&mut self, n: Node, kind: &'static str) {
        if self.scope == self.module {
            let mut c = n.walk();
            let names: Vec<String> = n
                .children_by_field_name("name", &mut c)
                .map(|nm| self.text(nm).to_string())
                .collect();
            for name in names {
                let sym = format!("{}.{name}", self.module);
                self.def(n, &sym, &name, kind, &self.module.clone());
                grasp_syntax::bind(&mut self.ir, &self.module, &name, Binding::Def(sym));
            }
        }
        if let Some(val) = n.child_by_field_name("value") {
            self.visit(val);
        }
    }

    fn method_decl(&mut self, n: Node) {
        let recv = n
            .child_by_field_name("receiver")
            .and_then(first_non_comment)
            .and_then(|p| p.child_by_field_name("type"))
            .and_then(|t| recv_type_name(t, self.src));
        self.func_decl(n, recv.as_deref());
    }

    fn params(&mut self, n: Node, sym: &str) -> Vec<Param> {
        let mut params = vec![];
        if let Some(ps) = n.child_by_field_name("parameters") {
            let mut c = ps.walk();
            let mut idx = 0usize;
            for p in ps.named_children(&mut c) {
                if p.kind() == "comment" {
                    continue;
                }
                let ann = p
                    .child_by_field_name("type")
                    .map(|t| Expr::Name(self.text(t).to_string()));
                let mut nc = p.walk();
                let pnames: Vec<String> = p
                    .children_by_field_name("name", &mut nc)
                    .map(|x| self.text(x).to_string())
                    .collect();
                for pname in pnames {
                    params.push(Param {
                        name: pname.clone(),
                        ann: ann.clone(),
                        role: None,
                        has_default: false,
                    });
                    if self.want.has(Want::FLOW) {
                        self.ir.flows.push(Flow {
                            from: format!("param({},{idx})", quote(sym)),
                            to: format!("local({},{})", quote(sym), quote(&pname)),
                            kind: "copy",
                        });
                    }
                    idx += 1;
                }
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
        self.func_body(n, &sym, &nm, recv.is_none());
    }

    fn func_body(&mut self, n: Node, sym: &str, nm: &str, no_recv: bool) {
        let is_test = no_recv
            && self.ir.path.ends_with("_test.go")
            && nm.strip_prefix("Test").is_some_and(|rest| {
                rest.is_empty() || rest.chars().next().is_some_and(|c| !c.is_lowercase())
            });
        let prev = (
            std::mem::replace(&mut self.scope, sym.to_string()),
            std::mem::replace(&mut self.owner, sym.to_string()),
            std::mem::take(&mut self.asserts),
            std::mem::take(&mut self.skipped),
        );
        if let Some(body) = n.child_by_field_name("body") {
            let text = &self.src[body.byte_range()];
            if self.want.has(Want::BODIES) {
                let digest = Sha256::digest(text.as_bytes());
                let hash = hex8(&digest);
                let size = text.lines().count() as u32;
                self.ir.bodies.push(Body {
                    sym: sym.to_string(),
                    hash,
                    size,
                });
            }
            let body_want = Want::CALLS
                | Want::ARGS
                | Want::RAISES
                | Want::CATCHES
                | Want::PROPAGATES
                | Want::DYNAMIC
                | Want::DISCARDED
                | Want::FLOW
                | Want::ROUTES
                | Want::REQUESTS
                | Want::TESTS
                | Want::SKIPPED;
            if self.want.0 & body_want != 0 {
                self.visit(body);
            }
        }
        let (asserts, skipped) = (self.asserts, self.skipped);
        (self.scope, self.owner, self.asserts, self.skipped) = prev;
        if is_test && self.want.has(Want::TESTS) {
            self.ir.tests.push(Test {
                sym: sym.to_string(),
                collected: true,
                strong: asserts.0,
                weak: asserts.1,
            });
        }
        if is_test && skipped && self.want.has(Want::SKIPPED) {
            self.ir.skipped.push((sym.to_string(), "skip"));
        }
    }
}
