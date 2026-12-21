//! Import and export declarations for TypeScript/JavaScript.

use super::*;

impl Walk<'_> {
    pub(super) fn class_heritage(&mut self, n: Node, sym: &str) -> Vec<Expr> {
        let mut bases = vec![];
        let mut c = n.walk();
        for k in n.named_children(&mut c) {
            if k.kind() == "class_heritage" {
                let mut hc = k.walk();
                for clause in k.named_children(&mut hc) {
                    if clause.kind() == "extends_clause" {
                        if let Some(v) = clause.child_by_field_name("value") {
                            bases.push(self.expr(v));
                        } else {
                            let mut cc = clause.walk();
                            for t in clause.named_children(&mut cc) {
                                if t.kind() != "type_arguments" && t.kind() != "comment" {
                                    bases.push(self.expr(t));
                                }
                            }
                        }
                    } else if clause.kind() == "implements_clause" {
                        let mut cc = clause.walk();
                        for t in clause.named_children(&mut cc) {
                            if t.kind() != "comment" {
                                self.ir.implements.push((
                                    sym.to_string(),
                                    self.scope.clone(),
                                    self.expr(t),
                                ));
                            }
                        }
                    }
                }
            } else if k.kind() == "extends_type_clause" {
                let mut cc = k.walk();
                for t in k.named_children(&mut cc) {
                    if t.kind() != "comment" {
                        bases.push(self.expr(t));
                    }
                }
            }
        }
        bases
    }

    pub(super) fn export(&mut self, n: Node) {
        if let Some(src_node) = n.child_by_field_name("source") {
            let src = resolve_module(&self.ir.path, unquote(self.text(src_node)));
            let mut found = false;
            let mut c = n.walk();
            for k in n.named_children(&mut c) {
                match k.kind() {
                    "export_clause" => {
                        let mut ec = k.walk();
                        for sp in k.named_children(&mut ec) {
                            if sp.kind() != "export_specifier" {
                                continue;
                            }
                            let Some(nm) = sp.child_by_field_name("name") else {
                                continue;
                            };
                            let orig = self.text(nm);
                            let alias = sp
                                .child_by_field_name("alias")
                                .map_or(orig, |a| self.text(a));
                            self.ir.reexports.push((
                                self.module.clone(),
                                format!("{src}.{orig}"),
                                alias.into(),
                            ));
                            found = true;
                        }
                    }
                    "namespace_export" => {
                        if let Some(id) = first_non_comment(k) {
                            self.ir.reexports.push((
                                self.module.clone(),
                                src.clone(),
                                self.text(id).into(),
                            ));
                            found = true;
                        }
                    }
                    _ => {}
                }
            }
            if !found {
                self.ir
                    .reexports
                    .push((self.module.clone(), src, "*".into()));
            }
        }
        let prev = std::mem::replace(&mut self.exported, true);
        self.children(n);
        self.exported = prev;
    }

    pub(super) fn import(&mut self, n: Node) {
        let Some(src_node) = n.child_by_field_name("source") else {
            return;
        };
        let source = resolve_module(&self.ir.path, unquote(self.text(src_node)));
        let line = self.line(n);
        let mut names = vec![];
        let mut c = n.walk();
        for k in n.named_children(&mut c) {
            if k.kind() != "import_clause" {
                continue;
            }
            let mut ic = k.walk();
            for item in k.named_children(&mut ic) {
                match item.kind() {
                    "identifier" => {
                        let nm = self.text(item);
                        names.push((nm.to_string(), format!("{source}.{nm}")));
                    }
                    "namespace_import" => {
                        if let Some(id) = first_non_comment(item) {
                            names.push((self.text(id).to_string(), source.clone()));
                        }
                    }
                    "named_imports" => {
                        let mut nc = item.walk();
                        for sp in item.named_children(&mut nc) {
                            if sp.kind() != "import_specifier" {
                                continue;
                            }
                            let Some(nm) = sp.child_by_field_name("name") else {
                                continue;
                            };
                            let orig = self.text(nm);
                            let local = sp
                                .child_by_field_name("alias")
                                .map_or(orig, |a| self.text(a));
                            names.push((local.to_string(), format!("{source}.{orig}")));
                        }
                    }
                    _ => {}
                }
            }
        }
        if names.is_empty() {
            names.push((source.clone(), source.clone()));
        }
        for (local, target) in names {
            if self.want.has(Want::NAMES) {
                self.ir.mentioned.insert(local.clone());
                self.ir.names.insert(local.clone());
            }
            grasp_syntax::bind(
                &mut self.ir,
                &self.scope,
                &local,
                Binding::Import(target.clone()),
            );
            self.ir.imports.push(Import {
                target,
                line,
                nested: self.scope != self.module,
                local,
                source: source.clone(),
                module: None,
            });
        }
    }
}
