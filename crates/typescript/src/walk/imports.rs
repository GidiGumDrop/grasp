//! Import and export declarations for TypeScript/JavaScript.

use super::*;

impl Walk<'_> {
    pub(super) fn export(&mut self, n: Node) {
        let source = n
            .child_by_field_name("source")
            .map(|s| resolve_module(&self.ir.path, unquote(self.text(s))));
        if let Some(src) = &source {
            let text = self.text(n).to_string();
            if let Some(clause) = text.split('{').nth(1).and_then(|r| r.split('}').next()) {
                for part in clause.split(',') {
                    let p = part.trim();
                    if p.is_empty() {
                        continue;
                    }
                    let (orig, alias) = match p.split_once(" as ") {
                        Some((a, b)) => (a.trim(), b.trim()),
                        None => (p, p),
                    };
                    self.ir.reexports.push((
                        self.module.clone(),
                        format!("{src}.{orig}"),
                        alias.into(),
                    ));
                }
            } else {
                self.ir
                    .reexports
                    .push((self.module.clone(), src.clone(), "*".into()));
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
        let raw = self.text(n);
        let mut names = vec![];
        if let Some(brace) = raw.split('{').nth(1).and_then(|r| r.split('}').next()) {
            for part in brace.split(',') {
                let p = part.trim().trim_start_matches("type ").trim();
                if p.is_empty() {
                    continue;
                }
                let (orig, local) = match p.split_once(" as ") {
                    Some((a, b)) => (a.trim(), b.trim()),
                    None => (p, p),
                };
                names.push((local.to_string(), format!("{source}.{orig}")));
            }
        } else if let Some(def) = n
            .child_by_field_name("clause")
            .and_then(|c| c.named_child(0))
            && def.kind() == "identifier"
        {
            let nm = self.text(def);
            names.push((nm.to_string(), format!("{source}.{nm}")));
        }
        if names.is_empty() {
            names.push((source.clone(), source.clone()));
        }
        for (local, target) in names {
            self.ir.mentioned.insert(local.clone());
            self.ir.names.insert(local.clone());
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
