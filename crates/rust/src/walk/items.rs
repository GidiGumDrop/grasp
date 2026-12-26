//! What each module declares, `use`, and the items: functions, constants and the rest.

use super::*;

/// One name a `use` brings in: what it is called here, or None for all that a path holds.
struct Used {
    local: Option<Sym>,
    path: Sym,
}

impl Walk {
    /// A module's items: declared names first, then each item with the attributes before it.
    pub(super) fn items(&mut self, list: Node) {
        let kids: Vec<Node> = list.children().collect();
        self.declare(&kids);
        let mut attrs: Vec<Node> = vec![];
        for n in kids {
            match n.kind() {
                Kind::AttributeItem => attrs.push(n),
                Kind::InnerAttributeItem => {}
                _ => {
                    self.item(n, &attrs);
                    attrs.clear();
                }
            }
        }
    }

    fn declare(&mut self, kids: &[Node]) {
        let m = self.module;
        let mut names = Named::default();
        for n in kids {
            match n.kind() {
                Kind::Function
                | Kind::Struct
                | Kind::Enum
                | Kind::Union
                | Kind::Trait
                | Kind::TypeAlias
                | Kind::Const
                | Kind::Static
                | Kind::Module => {
                    if let Some(name) = self.field(*n, Field::Name) {
                        names.insert(name, self.within(m, name));
                    }
                }
                Kind::MacroDefinition => {
                    if let Some(name) = n.get(Field::Name) {
                        let sym = self.names.join(m, '.', name.text());
                        names.insert(self.bang(name.text()), sym);
                    }
                }
                Kind::ExternCrate => {
                    let (local, krate) = self.extern_crate(*n);
                    names.insert(local, krate);
                }
                _ => {}
            }
        }
        self.declared.insert(m, names);
        for n in kids.iter().filter(|n| n.kind() == Kind::Use) {
            for u in self.use_paths(*n) {
                if let (Some(local), Some(names)) = (u.local, self.declared.get_mut(m)) {
                    names.insert(local, u.path);
                }
            }
        }
    }

    /// The name an `extern crate` is known by here, and the crate's own.
    fn extern_crate(&mut self, n: Node) -> (Sym, Sym) {
        let krate = self.name_of(n);
        (self.field(n, Field::Alias).unwrap_or(krate), krate)
    }

    /// A `use` path as a dotted name, from the file alone: `crate`, `self` and `super` are this
    /// crate's modules, a name the module declares is that, anything else is another crate.
    pub(super) fn resolve(&mut self, segs: &[Sym]) -> Sym {
        let Some(&first) = segs.first() else {
            return self.module;
        };
        let mut rest = &segs[1..];
        let mut path = match &self.names[first] {
            "crate" => self.root,
            "self" => self.module,
            "super" => {
                let mut path = self.names.cut(self.module, '.').0;
                while rest.first() == Some(&first) {
                    path = self.names.cut(path, '.').0;
                    rest = &rest[1..];
                }
                path
            }
            _ => {
                let here = self.declared.get(self.module);
                *here.and_then(|d| d.get(first)).unwrap_or(&first)
            }
        };
        for &s in rest {
            path = match self.names[path].is_empty() {
                true => s,
                false => self.within(path, s),
            };
        }
        path
    }

    /// What a `use` declaration brings in.
    fn use_paths(&mut self, n: Node) -> Vec<Used> {
        let mut out = vec![];
        if let Some(arg) = n.get(Field::Arguments) {
            self.use_tree(arg, &[], &mut out);
        }
        out
    }

    fn use_tree(&mut self, n: Node, prefix: &[Sym], out: &mut Vec<Used>) {
        match n.kind() {
            Kind::Identifier | Kind::ScopedIdentifier | Kind::Crate | Kind::Super => {
                let s = self.segments(prefix, Some(n));
                self.use_of(&s, out);
            }
            Kind::SelfValue => self.use_of(prefix, out),
            Kind::UseAs => {
                if let (Some(p), Some(a)) = (n.get(Field::Path), n.get(Field::Alias)) {
                    let s = self.segments(prefix, Some(p));
                    let (local, path) = (Some(self.names.get(a.text())), self.resolve(&s));
                    out.push(Used { local, path });
                }
            }
            Kind::UseWildcard => {
                let s = self.segments(prefix, n.first());
                let path = self.resolve(&s);
                out.push(Used { local: None, path });
            }
            Kind::ScopedUseList => {
                let p = self.segments(prefix, n.get(Field::Path));
                if let Some(list) = n.get(Field::List) {
                    self.use_tree(list, &p, out);
                }
            }
            Kind::UseList => {
                for c in n.children() {
                    self.use_tree(c, prefix, out);
                }
            }
            _ => {}
        }
    }

    fn use_of(&mut self, segs: &[Sym], out: &mut Vec<Used>) {
        let last = segs.last().copied();
        let local = Some(last.unwrap_or_else(|| self.names.get("")));
        let path = self.resolve(segs);
        out.push(Used { local, path });
    }

    /// The names of a path, after those of the `prefix` it is under.
    fn segments(&mut self, prefix: &[Sym], path: Option<Node>) -> Vec<Sym> {
        let text = compact(path.map_or("", Node::text));
        let own = text.split("::").filter(|s| !s.is_empty());
        let own = own.map(|s| self.names.get(s));
        prefix.iter().copied().chain(own).collect()
    }

    pub(super) fn item(&mut self, n: Node, attrs: &[Node]) {
        let m = self.module;
        match n.kind() {
            Kind::Function | Kind::FunctionSignature => {
                let name = self.name_of(n);
                let spec = FnSpec {
                    sym: self.within(self.scope, name),
                    name,
                    kind: "function",
                    cls: None,
                    member: self.scope,
                    attrs,
                    vis: self.visibility(n),
                };
                self.function(n, spec);
            }
            Kind::Struct | Kind::Union => self.structure(n, attrs),
            Kind::Enum => self.enumeration(n, attrs),
            Kind::Trait => self.trait_(n, attrs),
            Kind::Impl => self.implementation(n),
            Kind::Module => self.module_item(n, attrs),
            Kind::Use => self.use_declaration(n),
            Kind::Const => self.variable(n, "constant", self.scope, self.visibility(n)),
            Kind::Static => self.variable(n, "variable", self.scope, self.visibility(n)),
            Kind::TypeAlias => self.type_alias(n),
            Kind::MacroDefinition => {
                let name = n.get(Field::Name).map_or("", Node::text);
                let sym = self.names.join(m, '.', name);
                self.def(n, sym, "macro", m);
                let name = self.bang(name);
                self.bind(m, name, Binding::Def(sym));
            }
            Kind::ExternCrate => {
                let (local, krate) = self.extern_crate(n);
                self.bind(m, local, Binding::Import(krate));
            }
            Kind::MacroCall => self.walk(n),
            _ => {}
        }
    }

    /// `mod x;` names a file's module; `mod x { .. }` is a module of its own, here.
    fn module_item(&mut self, n: Node, attrs: &[Node]) {
        let (m, name) = (self.module, self.name_of(n));
        let sym = self.within(m, name);
        self.bind(m, name, Binding::Import(sym));
        let Some(body) = n.get(Field::Body) else {
            return;
        };
        let tests = attrs
            .iter()
            .any(|a| a.text().replace(' ', "").contains("cfg(test)"));
        let saved = (self.module, self.scope, self.owner, self.in_tests);
        (self.module, self.scope, self.owner) = (sym, sym, sym);
        self.in_tests |= tests;
        self.ir.inline.insert(sym, vec![]);
        self.ir.new_scope(sym, ScopeKind::Module, None);
        self.items(body);
        (self.module, self.scope, self.owner, self.in_tests) = saved;
    }

    /// `type X = Y;`: a variable whose value is the type.
    fn type_alias(&mut self, n: Node) {
        let (m, name) = (self.module, self.name_of(n));
        let sym = self.within(m, name);
        self.def(n, sym, "type", m);
        let value = n.get(Field::Type).map_or(Expr::Unknown, |t| self.ty(t));
        self.bind_var(m, name, sym, value, None);
        self.ir.visibility.push((sym, self.visibility(n)));
    }

    /// Bind `name` in `scope` to a variable that is read in this module.
    pub(super) fn bind_var(
        &mut self,
        scope: Sym,
        name: Sym,
        sym: Sym,
        value: Expr,
        ann: Option<Expr>,
    ) {
        let to = Binding::Var {
            kind: VarKind::Var,
            sym,
            value,
            ann,
            scope: self.module,
        };
        self.bind(scope, name, to);
    }

    pub(super) fn def(&mut self, n: Node, sym: Sym, kind: &'static str, scope: Sym) {
        self.ir.defs.push(Def {
            sym,
            kind,
            line: n.line(),
            scope,
        });
    }

    pub(super) fn decorate(&mut self, sym: Sym, attrs: &[Node]) {
        for a in attrs {
            let Some(attr) = a.children().find(|c| c.kind() == Kind::Attribute) else {
                continue;
            };
            let Some(path) = attr.first() else {
                continue;
            };
            let name = path.text();
            let x = if path.kind() == Kind::Identifier && ATTRIBUTES.binary_search(&name).is_ok() {
                let none = self.names.get("");
                let name = self.names.join(none, '#', name);
                self.uses(name, false);
                Expr::Name(name)
            } else {
                self.path(path)
            };
            self.ir.decorators.push((sym, x, self.module));
        }
    }

    fn use_declaration(&mut self, n: Node) {
        let line = n.line();
        let (scope, module) = (self.scope, self.module);
        let nested = scope != module && !self.ir.inline.has(scope);
        let gives = !nested && self.visibility(n) == "public";
        for Used { local, path } in self.use_paths(n) {
            let source = match local {
                Some(local) => {
                    let (source, last) = self.names.cut(path, '.');
                    self.mention(last);
                    self.ir.names.insert(local);
                    self.bind(scope, local, Binding::Import(path));
                    source
                }
                None => {
                    let own = self.ir.inline.get_mut(module);
                    own.unwrap_or(&mut self.ir.stars).push(path);
                    path
                }
            };
            let local = local.unwrap_or_else(|| self.names.get("*"));
            if gives {
                self.ir.reexports.push((module, path, local));
            }
            self.ir.imports.push(Import {
                source,
                target: path,
                line,
                nested,
                local,
                module: (module != self.ir.module).then_some(module),
            });
        }
    }

    /// A constant or a static, in the scope or type it is a member of.
    pub(super) fn variable(&mut self, n: Node, kind: &'static str, scope: Sym, vis: &'static str) {
        let name = self.name_of(n);
        let sym = self.within(scope, name);
        self.def(n, sym, kind, scope);
        let ann = n.get(Field::Type).map(|t| self.ty(t));
        let saved = (self.owner, self.ctx);
        (self.owner, self.ctx) = (sym, "header");
        let mut value = Expr::Absent;
        if let Some(v) = n.get(Field::Value) {
            value = self.conv(v);
            self.walk(v);
        }
        (self.owner, self.ctx) = saved;
        self.bind_var(scope, name, sym, value, ann);
        self.ir.visibility.push((sym, vis));
    }
}
