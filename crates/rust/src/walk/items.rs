//! What each module declares, `use`, and the items: functions, constants and the rest.

use super::*;

impl Walk {
    /// A module's items: declared names first, then each item with the attributes before it.
    pub(super) fn items(&mut self, list: Node) {
        let kids = named(list);
        self.declare(&kids);
        let mut attrs: Vec<Node> = vec![];
        for n in kids {
            match n.kind() {
                "attribute_item" => attrs.push(n),
                "inner_attribute_item" => {}
                _ => {
                    self.item(n, &attrs);
                    attrs.clear();
                }
            }
        }
    }

    pub(super) fn declare(&mut self, kids: &[Node]) {
        let m = self.module.clone();
        let mut names = BTreeMap::new();
        for n in kids {
            let name = match n.kind() {
                "function_item" | "struct_item" | "enum_item" | "union_item" | "trait_item"
                | "type_item" | "const_item" | "static_item" | "mod_item" => self.field(*n, "name"),
                "macro_definition" => self.field(*n, "name").map(|s| format!("{s}!")),
                _ => None,
            };
            if let Some(name) = name {
                let sym = format!("{m}.{}", name.trim_end_matches('!'));
                names.insert(name, sym);
            }
            if n.kind() == "extern_crate_declaration" {
                let krate = self.field(*n, "name").unwrap_or_default();
                let local = self.field(*n, "alias").unwrap_or_else(|| krate.clone());
                names.insert(local, krate);
            }
        }
        self.declared.insert(m.clone(), names);
        for n in kids.iter().filter(|n| n.kind() == "use_declaration") {
            for (local, path, star) in self.use_paths(*n) {
                if !star {
                    self.declared
                        .get_mut(&m)
                        .expect("declared")
                        .insert(local, path);
                }
            }
        }
    }

    /// A `use` path as a dotted name, from the file alone: `crate`, `self` and `super` are this
    /// crate's modules, a name the module declares is that, anything else is another crate.
    pub(super) fn resolve(&self, segs: &[String]) -> String {
        let mut module = self.module.clone();
        let mut rest = segs;
        match segs.first().map(String::as_str) {
            Some("crate") => {
                module = self.root.clone();
                rest = &segs[1..];
            }
            Some("self") => rest = &segs[1..],
            Some("super") => {
                while rest.first().map(String::as_str) == Some("super") {
                    module = parent_of(&module).to_string();
                    rest = &rest[1..];
                }
            }
            Some(first) => {
                let local = self.declared.get(&self.module).and_then(|d| d.get(first));
                match local {
                    Some(target) => {
                        module = target.clone();
                        rest = &segs[1..];
                    }
                    None => return segs.join("."),
                }
            }
            None => return module,
        }
        std::iter::once(module.as_str())
            .filter(|m| !m.is_empty())
            .chain(rest.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(".")
    }

    /// What a `use` declaration brings in: (local name, dotted path, whether it is `*`).
    pub(super) fn use_paths(&self, n: Node) -> Vec<(String, String, bool)> {
        let mut out = vec![];
        if let Some(arg) = n.child_by_field_name("argument") {
            self.use_tree(arg, &[], &mut out);
        }
        out
    }

    pub(super) fn use_tree(
        &self,
        n: Node,
        prefix: &[String],
        out: &mut Vec<(String, String, bool)>,
    ) {
        let segs = |n: Node| -> Vec<String> {
            let t = self.text(n).replace(char::is_whitespace, "");
            prefix
                .iter()
                .cloned()
                .chain(t.split("::").filter(|s| !s.is_empty()).map(String::from))
                .collect()
        };
        match n.kind() {
            "identifier" | "scoped_identifier" | "crate" | "super" => {
                let s = segs(n);
                let local = s.last().cloned().unwrap_or_default();
                out.push((local, self.resolve(&s), false));
            }
            "self" => {
                let local = prefix.last().cloned().unwrap_or_default();
                out.push((local, self.resolve(prefix), false));
            }
            "use_as_clause" => {
                if let (Some(p), Some(a)) = (
                    n.child_by_field_name("path"),
                    n.child_by_field_name("alias"),
                ) {
                    out.push((self.text(a).into(), self.resolve(&segs(p)), false));
                }
            }
            "use_wildcard" => {
                let inner = named(n).into_iter().next();
                let s = inner.map_or(prefix.to_vec(), segs);
                out.push((String::new(), self.resolve(&s), true));
            }
            "scoped_use_list" => {
                let p = n.child_by_field_name("path").map_or(prefix.to_vec(), segs);
                if let Some(list) = n.child_by_field_name("list") {
                    self.use_tree(list, &p, out);
                }
            }
            "use_list" => {
                for c in named(n) {
                    self.use_tree(c, prefix, out);
                }
            }
            _ => {}
        }
    }

    pub(super) fn item(&mut self, n: Node, attrs: &[Node]) {
        let m = self.module.clone();
        match n.kind() {
            "function_item" | "function_signature_item" => {
                let name = self.field(n, "name").unwrap_or_default();
                let sym = format!("{}.{name}", self.scope);
                let scope = self.scope.clone();
                let vis = self.visibility(n);
                self.function(
                    n,
                    FnSpec {
                        sym: &sym,
                        kind: "function",
                        cls: None,
                        member: &scope,
                        attrs,
                        vis,
                    },
                );
            }
            "struct_item" | "union_item" => self.structure(n, attrs),
            "enum_item" => self.enumeration(n, attrs),
            "trait_item" => self.trait_(n, attrs),
            "impl_item" => self.implementation(n),
            "mod_item" => self.module_item(n, attrs),
            "use_declaration" => self.use_declaration(n),
            "const_item" | "static_item" => {
                let name = self.field(n, "name").unwrap_or_default();
                let sym = format!("{}.{name}", self.scope);
                let kind = if n.kind() == "const_item" {
                    "constant"
                } else {
                    "variable"
                };
                let scope = self.scope.clone();
                self.variable(n, &sym, kind, &scope);
            }
            "type_item" => self.type_alias(n),
            "macro_definition" => {
                let name = self.field(n, "name").unwrap_or_default();
                let sym = format!("{m}.{name}");
                self.def(n, &sym, "macro", &m);
                self.bind(&m, &format!("{name}!"), Binding::Def(sym));
            }
            "extern_crate_declaration" => {
                let krate = self.field(n, "name").unwrap_or_default();
                let local = self.field(n, "alias").unwrap_or_else(|| krate.clone());
                self.bind(&m, &local, Binding::Import(krate));
            }
            "macro_invocation" => self.walk(n),
            _ => {}
        }
    }

    /// `mod x;` names a file's module; `mod x { .. }` is a module of its own, here.
    fn module_item(&mut self, n: Node, attrs: &[Node]) {
        let m = self.module.clone();
        let name = self.field(n, "name").unwrap_or_default();
        let sym = format!("{m}.{name}");
        self.bind(&m, &name, Binding::Import(sym.clone()));
        let Some(body) = n.child_by_field_name("body") else {
            return;
        };
        let tests = attrs
            .iter()
            .any(|a| self.text(*a).replace(' ', "").contains("cfg(test)"));
        let saved = (
            std::mem::replace(&mut self.module, sym.clone()),
            std::mem::replace(&mut self.scope, sym.clone()),
            std::mem::replace(&mut self.owner, sym.clone()),
            self.in_tests,
        );
        self.in_tests |= tests;
        self.ir.inline.insert(sym.clone(), vec![]);
        self.new_scope(&sym, ScopeKind::Module, None);
        self.items(body);
        (self.module, self.scope, self.owner, self.in_tests) = saved;
    }

    /// `type X = Y;`: a variable whose value is the type.
    fn type_alias(&mut self, n: Node) {
        let m = self.module.clone();
        let name = self.field(n, "name").unwrap_or_default();
        let sym = format!("{m}.{name}");
        self.def(n, &sym, "type", &m);
        let value = n
            .child_by_field_name("type")
            .map_or(Expr::Unknown, |t| self.ty(t));
        self.bind(
            &m,
            &name,
            Binding::Var {
                kind: VarKind::Var,
                sym: sym.clone(),
                value,
                ann: None,
                scope: m.clone(),
            },
        );
        let vis = self.visibility(n);
        self.ir.visibility.push((sym, vis));
    }

    pub(super) fn def(&mut self, n: Node, sym: &str, kind: &'static str, scope: &str) {
        let line = self.line(n);
        self.ir.defs.push(Def {
            sym: sym.into(),
            kind,
            line,
            scope: scope.into(),
        });
    }

    pub(super) fn decorate(&mut self, sym: &str, attrs: &[Node]) {
        for a in attrs {
            let Some(attr) = named(*a).into_iter().find(|c| c.kind() == "attribute") else {
                continue;
            };
            let Some(path) = named(attr).into_iter().next() else {
                continue;
            };
            let name = self.text(path).to_string();
            let x = if path.kind() == "identifier"
                && ATTRIBUTES.binary_search(&name.as_str()).is_ok()
            {
                self.uses(&format!("#{name}"), false);
                Expr::Name(format!("#{name}"))
            } else {
                self.path(path)
            };
            self.ir
                .decorators
                .push((sym.into(), x, self.module.clone()));
        }
    }

    pub(super) fn use_declaration(&mut self, n: Node) {
        let line = self.line(n);
        let nested = self.scope != self.module && !self.ir.inline.contains_key(&self.scope);
        let scope = self.scope.clone();
        for (local, path, star) in self.use_paths(n) {
            if star {
                match self.ir.inline.get_mut(&self.module) {
                    Some(stars) => stars.push(path),
                    None => self.ir.stars.push(path),
                }
                continue;
            }
            self.mention(
                path.rsplit('.')
                    .next()
                    .unwrap_or(&path)
                    .to_string()
                    .as_str(),
            );
            self.ir.names.insert(local.clone());
            self.bind(&scope, &local, Binding::Import(path.clone()));
            self.ir.imports.push(Import {
                source: parent_of(&path).into(),
                target: path,
                line,
                nested,
                local,
                module: (self.module != self.ir.module).then(|| self.module.clone()),
            });
        }
    }

    pub(super) fn variable(&mut self, n: Node, sym: &str, kind: &'static str, scope: &str) {
        let name = sym.rsplit('.').next().unwrap_or(sym).to_string();
        self.def(n, sym, kind, scope);
        let ann = n.child_by_field_name("type").map(|t| self.ty(t));
        let value = n.child_by_field_name("value");
        let saved = (
            std::mem::replace(&mut self.owner, sym.into()),
            std::mem::replace(&mut self.ctx, "header"),
        );
        let v = value.map_or(Expr::Absent, |v| self.conv(v));
        if let Some(v) = value {
            self.walk(v);
        }
        (self.owner, self.ctx) = saved;
        let m = self.module.clone();
        self.bind(
            scope,
            &name,
            Binding::Var {
                kind: VarKind::Var,
                sym: sym.into(),
                value: v,
                ann,
                scope: m,
            },
        );
        let vis = self.visibility(n);
        self.ir.visibility.push((sym.into(), vis));
    }
}
