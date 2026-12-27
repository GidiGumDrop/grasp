//! Import and export declarations for TypeScript/JavaScript.

use super::scopes::names_in;
use super::*;

/// The name in `a` or `a as b`, and the one it goes by.
fn renamed<'t>(n: Node<'t>) -> Option<(&'t str, &'t str)> {
    let name = n.get(Field::Name)?.text();
    Some((name, n.get(Field::Alias).map_or(name, Node::text)))
}

/// Node's own module that `source` names, with or without `node:`.
fn of_node(source: &str) -> Option<&str> {
    const MODULES: [&str; 22] = [
        "assert",
        "async_hooks",
        "buffer",
        "child_process",
        "cluster",
        "crypto",
        "dns",
        "events",
        "fs",
        "fs/promises",
        "http",
        "http2",
        "https",
        "net",
        "os",
        "path",
        "process",
        "stream",
        "tls",
        "url",
        "util",
        "vm",
    ];
    let name = source.strip_prefix("node:").unwrap_or(source);
    MODULES.contains(&name).then_some(name)
}

/// The module in `require("a")`, perhaps with `.b` after it.
fn required<'t>(n: Node<'t>) -> Option<(Node<'t>, Option<&'t str>)> {
    if n.kind() == Kind::Access {
        let (path, None) = required(n.get(Field::Value)?)? else {
            return None;
        };
        return Some((path, n.get(Field::Field).map(Node::text)));
    }
    let calls = n.kind() == Kind::Call && n.get(Field::Function)?.text() == "require";
    let path = n.get(Field::Arguments).filter(|_| calls)?.first()?;
    (path.kind() == Kind::Str).then_some((path, None))
}

impl Walk {
    /// What a class or interface extends. What it implements goes to the IR.
    pub(super) fn class_heritage(&mut self, n: Node, sym: Sym) -> Vec<Expr> {
        for t in n.children().filter(|k| k.is(Field::Trait)) {
            let of = self.expr(t);
            self.ir.implements.push((sym, self.at.look, of));
        }
        let bases = n.children().filter(|k| k.is(Field::Bounds));
        bases.map(|b| self.expr(b)).collect()
    }

    /// The module that `path` names from here, by the name it goes by, and whether it is one of
    /// Node's.
    fn source(&mut self, path: Node) -> (Sym, Sym, bool) {
        let path = unquote(path.text());
        let source = self.names.get(&resolve_module(&self.ir.path, path));
        let node = of_node(path).map(|m| self.names.get(m));
        (node.unwrap_or(source), source, node.is_some())
    }

    /// `target` of `source` comes in here as `local`.
    fn bring(&mut self, n: Node, local: Sym, target: Sym, source: Sym) {
        self.ir.imports.push(Import {
            target,
            line: n.line(),
            nested: self.at.look != self.module,
            local,
            source,
            module: None,
        });
    }

    /// The same for a name that the code here uses.
    fn bring_name(&mut self, n: Node, local: &str, target: Sym, source: Sym) {
        let local = self.names.get(local);
        if self.want.has(Want::NAMES) {
            self.ir.mentioned.insert(local);
            self.ir.names.insert(local);
        }
        self.ir.bind(self.at.look, local, Binding::Import(target));
        self.bring(n, local, target, source);
    }

    /// Lets others have `name` of this module as `alias`.
    fn also(&mut self, alias: &str, name: &str) {
        let sym = self.names.join(self.module, '.', name);
        self.exports.push(sym);
        if alias != name {
            let alias = self.names.get(alias);
            self.ir.bind(self.module, alias, Binding::Import(sym));
        }
    }

    fn reexport(&mut self, n: Node, path: Node) {
        let (module, source, _) = self.source(path);
        let mut all = true;
        for k in n.children() {
            let (from, to) = match k.kind() {
                Kind::ExportSpecifier => {
                    let Some((name, alias)) = renamed(k) else {
                        continue;
                    };
                    (self.names.join(module, '.', name), alias)
                }
                Kind::Namespace => (module, k.text()),
                _ => continue,
            };
            all = false;
            let to = self.names.get(to);
            self.ir.reexports.push((self.module, from, to));
            self.ir.bind(self.module, to, Binding::Import(from));
            self.bring(n, to, from, source);
        }
        if all {
            let star = self.names.get("*");
            self.ir.reexports.push((self.module, source, star));
            self.ir.stars.push(module);
            self.bring(n, star, module, source);
        }
    }

    pub(super) fn export(&mut self, n: Node) {
        if let Some(path) = n.get(Field::Path) {
            return self.reexport(n, path);
        }
        for k in n.children().filter(|k| k.kind() == Kind::ExportSpecifier) {
            if let Some((name, alias)) = renamed(k) {
                self.also(alias, name);
            }
        }
        let text = n.text().strip_prefix("export").map_or("", str::trim_start);
        let default = text.starts_with("default") || text.starts_with('=');
        let was = std::mem::replace(&mut self.at.exported, true);
        match n.first() {
            Some(k) if k.kind() == Kind::ExportSpecifier => {}
            Some(k) if default => self.default(n, k),
            _ => self.children(n),
        }
        self.at.exported = was;
    }

    /// `export default` before `k`: whoever imports it uses `default`, whatever name it has here.
    fn default(&mut self, n: Node, k: Node) {
        match k.kind() {
            Kind::Arrow | Kind::FunctionExpression => {
                let sym = self.declare(n, "default", "function");
                self.function_as(sym, k, "function");
                return;
            }
            Kind::ClassExpression => return self.class_as(k, "default", "class"),
            Kind::Identifier => self.also("default", k.text()),
            _ => {
                // The name in `<a />` is of what it uses.
                let named = !matches!(k.kind(), Kind::Access | Kind::Element);
                if let Some(name) = k.get(Field::Name).filter(|_| named) {
                    let short = self.names.get(name.text());
                    self.ir.mentioned.insert(short);
                    self.also("default", name.text());
                }
            }
        }
        self.children(n);
    }

    pub(super) fn import(&mut self, n: Node) {
        let Some(path) = n.get(Field::Path) else {
            return;
        };
        let (module, source, node) = self.source(path);
        let mut named = false;
        for k in n.children() {
            let (local, target) = match k.kind() {
                // What Node's modules export by default is all they export.
                Kind::Identifier if node => (k.text(), module),
                Kind::Identifier => (k.text(), self.names.join(module, '.', k.text())),
                Kind::Namespace => (k.text(), module),
                Kind::ImportSpecifier => match renamed(k) {
                    Some((name, alias)) => (alias, self.names.join(module, '.', name)),
                    None => continue,
                },
                _ => continue,
            };
            named = true;
            self.bring_name(n, local, target, source);
        }
        if !named {
            let source_name = self.names[source].to_string();
            self.bring_name(n, &source_name, source, source);
        }
    }

    /// `import a = require("b")`, `import a = b.c`
    pub(super) fn import_equals(&mut self, n: Node) {
        let (Some(name), Some(value)) = (n.get(Field::Name), n.get(Field::Value)) else {
            return;
        };
        if !self.required(n, name, value) {
            let is = self.expr(value);
            self.bind_var(name.text(), is, None);
            self.visit(value);
        }
    }

    /// Reads `const a = require("b")` as the import it is; whether it is one.
    pub(super) fn required(&mut self, n: Node, pattern: Node, value: Node) -> bool {
        let Some((path, part)) = required(value) else {
            return false;
        };
        let (mut module, source, _) = self.source(path);
        if let Some(part) = part {
            module = self.names.join(module, '.', part);
        }
        self.record_requires(value);
        if pattern.kind() == Kind::Identifier {
            self.bring_name(n, pattern.text(), module, source);
            return true;
        }
        // `{a, b: c}`
        let mut key: Option<Node> = None;
        for k in pattern.children().filter(|k| !k.is(Field::Value)) {
            if k.kind() == Kind::Property {
                key = Some(k);
                continue;
            }
            let from = key.take().map_or(k.text(), |key| unquote(key.text()));
            let target = self.names.join(module, '.', from);
            match k.kind() {
                Kind::Identifier => self.bring_name(n, k.text(), target, source),
                _ => {
                    let mut names = vec![];
                    names_in(k, &mut names);
                    for name in names {
                        self.bring_name(n, name.text(), target, source);
                    }
                }
            }
        }
        true
    }

    /// The call in `require("a")` or `require("a").b`.
    fn record_requires(&mut self, value: Node) {
        match value.kind() {
            Kind::Access => {
                if let Some(call) = value.get(Field::Value) {
                    self.record_requires(call);
                }
            }
            _ => self.visit(value),
        }
    }

    /// `module.exports = a`, `module.exports = {a, b: c}`, `exports.a = b`
    pub(super) fn common_export(&mut self, to: Node, value: Node) {
        if self.at.look != self.module {
            return;
        }
        let name = match to.text() {
            "module.exports" => "default",
            text => {
                let rest = text.strip_prefix("module.exports.");
                match rest.or(text.strip_prefix("exports.")) {
                    Some(name) if !name.contains(['.', '[', '(']) => name,
                    _ => return,
                }
            }
        };
        match value.kind() {
            Kind::Identifier => self.also(name, value.text()),
            Kind::Object if name == "default" => {
                for k in value.children() {
                    match (k.kind(), k.get(Field::Name), k.get(Field::Value)) {
                        (Kind::Identifier, ..) => self.also(k.text(), k.text()),
                        (_, Some(name), Some(v)) if v.kind() == Kind::Identifier => {
                            self.also(unquote(name.text()), v.text());
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}
