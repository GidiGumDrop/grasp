//! Statements, visited in the reference's order.

use super::*;

impl<'a> Parser<'a> {
    pub(super) fn body(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    pub(super) fn stmt(&mut self, n: &Stmt) {
        grasp_syntax::deep(|| self.stmt_at(n))
    }

    pub(super) fn stmt_at(&mut self, n: &Stmt) {
        match &n.kind {
            S::FunctionDef(d) => self.function(d, n),
            S::ClassDef(c) => self.classdef(c, n),
            S::Import(names) => self.import(names, n.pos.line),
            S::ImportFrom(module, names, level) => {
                self.import_from(module.as_deref(), names, *level, n.pos.line)
            }
            S::Assign(targets, value) => {
                let last = targets.len().saturating_sub(1);
                for (i, t) in targets.iter().enumerate() {
                    self.assign(t, Some(value), None, n, i == last);
                }
            }
            S::AnnAssign(t, a, v) => self.assign(t, v.as_ref(), Some(a), n, true),
            S::TypeAlias(name, type_params, value) => {
                self.type_params(type_params, &self.scope.clone());
                self.assign(name, Some(value), None, n, true);
            }
            S::For(t, iter, body, orelse) => {
                self.bind_target(t, None, None, VarKind::Var);
                if !matches!(t.kind, E::Name(_)) {
                    self.expr(t);
                }
                self.expr(iter);
                self.body(body);
                self.body(orelse);
            }
            S::With(items, body) => {
                for i in items {
                    self.expr(&i.context);
                    if let Some(v) = &i.vars {
                        let value = self
                            .want
                            .has(ir::Want::LINK)
                            .then(|| self.conv(&i.context, false));
                        self.bind_target(v, value, None, VarKind::Ctx);
                        if !matches!(v.kind, E::Name(_)) {
                            self.expr(v);
                        }
                    }
                }
                self.body(body);
            }
            S::Raise(exc, cause) => self.raise(n, exc.as_ref(), cause.as_ref()),
            _ => {
                for c in Node::Stmt(n).children() {
                    self.child(c);
                }
            }
        }
    }

    /// `import a.b` binds `a`; `import a.b as c` binds `c` to `a.b`.
    fn import(&mut self, names: &[ast::Alias], line: u32) {
        for a in names {
            let local = a.asname.clone().unwrap_or_else(|| a.name.clone());
            self.record_import(&a.name, line, &local, &a.name);
            let first = a.name.split('.').next().unwrap_or("").to_string();
            let target = if a.asname.is_some() {
                a.name.clone()
            } else {
                first.clone()
            };
            let bound = a.asname.clone().unwrap_or(first);
            self.bind(&bound, Binding::Import(target), None);
        }
    }

    /// `from m import x`, relative to this module when `level` dots lead.
    fn import_from(&mut self, module: Option<&str>, names: &[ast::Alias], level: u32, line: u32) {
        let mut base = module.unwrap_or_default().to_string();
        if level > 0 {
            let mut parts: Vec<String> = self.module.split('.').map(String::from).collect();
            let drop = level as i64 - self.is_pkg as i64;
            if drop != 0 {
                // Python's parts[:len(parts) - drop], negative ends included.
                let len = parts.len() as i64;
                let mut k = len - drop;
                if k < 0 {
                    k = (len + k).max(0);
                }
                parts.truncate(k.min(len) as usize);
            }
            parts.extend(module.map(String::from));
            base = parts.join(".");
        }
        for a in names {
            if a.name == "*" {
                self.ir.stars.push(base.clone());
                self.record_import(&base.clone(), line, "*", &base.clone());
            } else {
                let target = if base.is_empty() {
                    a.name.clone()
                } else {
                    format!("{base}.{}", a.name)
                };
                let local = a.asname.clone().unwrap_or_else(|| a.name.clone());
                self.record_import(&target, line, &local, &base.clone());
                self.bind(&local, Binding::Import(target), None);
            }
        }
    }

    fn raise(&mut self, n: &Stmt, exc: Option<&Expr>, cause: Option<&Expr>) {
        if self.want.has(ir::Want::RAISES)
            && let Some(e) = exc
        {
            let f = match &e.kind {
                E::Call(f, ..) => &**f,
                _ => e,
            };
            let r = ir::Raise {
                owner: self.owner.clone(),
                line: n.pos.line,
                in_handler: self.handler,
                expr: self.conv(f, false),
                scope: self.scope.clone(),
            };
            self.ir.raises.push(r);
        }
        for x in exc.into_iter().chain(cause) {
            self.expr(x);
        }
    }

    pub(super) fn child(&mut self, c: Node) {
        match c {
            Node::Stmt(s) => self.stmt(s),
            Node::Expr(e) => self.expr(e),
            Node::Handler(h) => {
                if let Some(name) = &h.name {
                    self.bind_unknown(name);
                }
                let old = self.save();
                self.handler = true;
                for g in c.children() {
                    self.child(g);
                }
                self.restore(old);
            }
            Node::Case(case) => {
                for name in case.pattern.names() {
                    self.bind_unknown(name);
                }
                for g in c.children() {
                    self.child(g);
                }
            }
            _ => {}
        }
    }

    pub(super) fn assign(
        &mut self,
        target: &Expr,
        value: Option<&Expr>,
        ann: Option<&Expr>,
        node: &Stmt,
        visit_value: bool,
    ) {
        if let (
            Some(Expr {
                kind: E::Call(f, args, _),
                ..
            }),
            E::Name(id),
        ) = (value, &target.kind)
        {
            let fname = match &f.kind {
                E::Attribute(_, a) => a.as_str(),
                E::Name(n) => n.as_str(),
                _ => "",
            };
            if args.len() == 2 && fname == "NewType" {
                // X = NewType("X", Base) is a distinct type below Base.
                let sym = format!("{}.{id}", self.scope);
                self.def(&sym, "class", node.pos.line);
                self.bind(id, Binding::Def(sym.clone()), None);
                let base = self.conv(&args[1], true);
                self.ir
                    .bases
                    .insert(sym.clone(), (self.scope.clone(), vec![base]));
                let scope = self.scope.clone();
                self.new_scope(&sym, ScopeKind::Class, &scope);
                if visit_value {
                    self.expr(f);
                    args.iter().for_each(|x| self.expr(x));
                }
                if let Some(a) = ann {
                    self.expr(a);
                }
                return;
            }
        }
        let value_ir = if self.want.has(ir::Want::LINK) {
            Some(value.map_or(ir::Expr::Absent, |v| self.conv(v, false)))
        } else {
            None
        };
        let ann_ir = if self.want.has(ir::Want::LINK) {
            ann.map(|a| self.conv(a, true))
        } else {
            None
        };
        let sym = self.bind_target(target, value_ir, ann_ir, VarKind::Var);
        let kind = self.scope_kind();
        let parts: Vec<&Expr> = value
            .filter(|_| visit_value)
            .into_iter()
            .chain(ann)
            .collect();
        match sym {
            Some(sym) if kind != ScopeKind::Function => {
                self.def(&sym, "variable", node.pos.line);
                let old = self.save();
                (self.owner, self.ctx) = (sym, "header");
                parts.iter().for_each(|x| self.expr(x));
                self.restore(old);
            }
            _ => parts.iter().for_each(|x| self.expr(x)),
        }
        if !matches!(target.kind, E::Name(_)) {
            self.expr(target);
        }
    }
}
