//! Import and export declarations for TypeScript/JavaScript.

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

impl Walk {
    /// What a class or interface extends. What it implements goes to the IR.
    pub(super) fn class_heritage(&mut self, n: Node, sym: Sym) -> Vec<Expr> {
        for t in n.children().filter(|k| k.is(Field::Trait)) {
            let of = self.expr(t);
            self.ir.implements.push((sym, self.scope, of));
        }
        let bases = n.children().filter(|k| k.is(Field::Bounds));
        bases.map(|b| self.expr(b)).collect()
    }

    pub(super) fn export(&mut self, n: Node) {
        if let Some(path) = n.get(Field::Path) {
            let src = resolve_module(&self.ir.path, unquote(path.text()));
            let src = self.names.get(&src);
            let before = self.ir.reexports.len();
            for k in n.children() {
                let (from, to) = match k.kind() {
                    Kind::ExportSpecifier => {
                        let Some((name, alias)) = renamed(k) else {
                            continue;
                        };
                        (self.names.join(src, '.', name), alias)
                    }
                    Kind::Namespace => (src, k.text()),
                    _ => continue,
                };
                let to = self.names.get(to);
                self.ir.reexports.push((self.module, from, to));
            }
            if self.ir.reexports.len() == before {
                let all = self.names.get("*");
                self.ir.reexports.push((self.module, src, all));
            }
        }
        // Whoever imports it uses `default`, whatever name it has here.
        let default = n.text().strip_prefix("export");
        if default.is_some_and(|t| t.trim_start().starts_with("default"))
            && let Some(name) = n.first().and_then(|d| d.get(Field::Name))
        {
            let name = self.names.get(name.text());
            self.ir.mentioned.insert(name);
        }
        let prev = std::mem::replace(&mut self.exported, true);
        self.children(n);
        self.exported = prev;
    }

    pub(super) fn import(&mut self, n: Node) {
        let Some(path) = n.get(Field::Path) else {
            return;
        };
        let path = unquote(path.text());
        let source = self.names.get(&resolve_module(&self.ir.path, path));
        let node = of_node(path).map(|m| self.names.get(m));
        let module = node.unwrap_or(source);
        let mut names = vec![];
        for k in n.children() {
            let (local, target) = match k.kind() {
                // What Node's modules export by default is all they export.
                Kind::Identifier if node.is_some() => (k.text(), module),
                Kind::Identifier => (k.text(), self.names.join(module, '.', k.text())),
                Kind::Namespace => (k.text(), module),
                Kind::ImportSpecifier => match renamed(k) {
                    Some((name, alias)) => (alias, self.names.join(module, '.', name)),
                    None => continue,
                },
                _ => continue,
            };
            names.push((self.names.get(local), target));
        }
        if names.is_empty() {
            names.push((source, source));
        }
        for (local, target) in names {
            if self.want.has(Want::NAMES) {
                self.ir.mentioned.insert(local);
                self.ir.names.insert(local);
            }
            self.ir.bind(self.scope, local, Binding::Import(target));
            self.ir.imports.push(Import {
                target,
                line: n.line(),
                nested: self.scope != self.module,
                local,
                source,
                module: None,
            });
        }
    }
}
