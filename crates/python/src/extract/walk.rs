//! Statements.

use super::*;
use ruff_python_ast::{Alias, Pattern};

impl Parser<'_> {
    pub(super) fn body(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, n: &Stmt) {
        grasp_syntax::deep(|| self.stmt_at(n))
    }

    fn stmt_at(&mut self, n: &Stmt) {
        match n {
            Stmt::FunctionDef(d) => self.function(d, n),
            Stmt::ClassDef(c) => self.classdef(c, n),
            Stmt::Import(i) => self.import(&i.names, self.src.line(n.start())),
            Stmt::ImportFrom(i) => {
                let module = i.module.as_ref().map(|m| m.as_str());
                self.import_from(module, &i.names, i.level, self.src.line(n.start()));
            }
            Stmt::Assign(a) => {
                let last = a.targets.len().saturating_sub(1);
                for (i, t) in a.targets.iter().enumerate() {
                    self.assign(t, Some(&a.value), None, n, i == last);
                }
            }
            Stmt::AnnAssign(a) => {
                self.assign(&a.target, a.value.as_deref(), Some(&a.annotation), n, true);
            }
            Stmt::TypeAlias(t) => {
                self.type_params(t.type_params.as_deref(), self.at.scope);
                self.assign(&t.name, Some(&t.value), None, n, true);
            }
            Stmt::For(f) => {
                self.bind_target(&f.target, None, None, VarKind::Var);
                if !f.target.is_name_expr() {
                    self.expr(&f.target);
                }
                self.expr(&f.iter);
                self.body(&f.body);
                self.body(&f.orelse);
            }
            Stmt::With(w) => {
                for i in &w.items {
                    self.expr(&i.context_expr);
                    if let Some(v) = &i.optional_vars {
                        let links = self.want.has(ir::Want::LINK);
                        let value = links.then(|| self.conv(&i.context_expr, false));
                        self.bind_target(v, value, None, VarKind::Ctx);
                        if !v.is_name_expr() {
                            self.expr(v);
                        }
                    }
                }
                self.body(&w.body);
            }
            Stmt::Raise(r) => self.raise(n, r.exc.as_deref(), r.cause.as_deref()),
            _ => Node::Stmt(n).children(&mut |c| self.child(c)),
        }
    }

    /// `import a.b` binds `a`; `import a.b as c` binds `c` to `a.b`.
    fn import(&mut self, names: &[Alias], line: u32) {
        for a in names {
            let name = a.name.as_str();
            let first = name.split('.').next().unwrap_or("");
            let (local, bound, target) = match &a.asname {
                Some(n) => (n.as_str(), n.as_str(), name),
                None => (name, first, first),
            };
            let (name, target) = (self.names.get(name), self.names.get(target));
            self.record_import(name, line, local, name);
            self.bind(bound, Binding::Import(target), self.at.scope);
        }
    }

    /// `from m import x`, relative to this module when `level` dots lead.
    fn import_from(&mut self, module: Option<&str>, names: &[Alias], level: u32, line: u32) {
        let mut base = module.unwrap_or_default().to_string();
        if level > 0 {
            let mut parts: Vec<&str> = self.names[self.module].split('.').collect();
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
            parts.extend(module);
            base = parts.join(".");
        }
        let source = self.names.get(&base);
        let gives = self.ir.path.ends_with("__init__.py")
            && base != "__future__"
            && self.at.scope == self.module;
        for a in names {
            let name = a.name.as_str();
            if name == "*" {
                self.record_import(source, line, "*", source);
                self.ir.stars.push(source);
                if gives {
                    let star = self.names.get("*");
                    self.ir.reexports.push((self.module, source, star));
                }
                continue;
            }
            let target = match base.is_empty() {
                true => self.names.get(name),
                false => self.names.join(source, '.', name),
            };
            let local = a.asname.as_ref().map_or(name, |n| n.as_str());
            self.record_import(target, line, local, source);
            self.bind(local, Binding::Import(target), self.at.scope);
            if gives {
                let local = self.names.get(local);
                self.ir.reexports.push((self.module, target, local));
            }
        }
    }

    fn raise(&mut self, n: &Stmt, exc: Option<&Expr>, cause: Option<&Expr>) {
        if self.want.has(ir::Want::RAISES)
            && let Some(e) = exc
        {
            let f = match e {
                Expr::Call(c) => &*c.func,
                _ => e,
            };
            let r = ir::Raise {
                owner: self.at.owner,
                line: self.src.line(n.start()),
                in_handler: self.at.handler,
                expr: self.conv(f, false),
                scope: self.at.scope,
            };
            self.ir.raises.push(r);
        }
        for x in exc.into_iter().chain(cause) {
            self.expr(x);
        }
    }

    /// What a statement or expression with nothing of its own to record holds.
    pub(super) fn child(&mut self, c: Node) {
        match c {
            Node::Stmt(s) => self.stmt(s),
            Node::Expr(e) => self.expr(e),
            Node::Elif(_) => c.children(&mut |g| self.child(g)),
            Node::Handler(h) => {
                if let Some(name) = &h.name {
                    self.bind_unknown(name);
                }
                let handler = std::mem::replace(&mut self.at.handler, true);
                c.children(&mut |g| self.child(g));
                self.at.handler = handler;
            }
            Node::Case(case) => {
                self.bind_pattern(&case.pattern);
                c.children(&mut |g| self.child(g));
            }
        }
    }

    /// The names `x`, `p as x` and `*x` bind.
    fn bind_pattern(&mut self, p: &Pattern) {
        match p {
            Pattern::MatchAs(a) => {
                a.name.iter().for_each(|n| self.bind_unknown(n));
                a.pattern.iter().for_each(|p| self.bind_pattern(p));
            }
            Pattern::MatchStar(s) => s.name.iter().for_each(|n| self.bind_unknown(n)),
            Pattern::MatchSequence(s) => s.patterns.iter().for_each(|p| self.bind_pattern(p)),
            Pattern::MatchOr(o) => o.patterns.iter().for_each(|p| self.bind_pattern(p)),
            Pattern::MatchMapping(m) => {
                m.key_pattern_pairs()
                    .for_each(|(_, p)| self.bind_pattern(p));
            }
            Pattern::MatchClass(c) => {
                let items = c.arguments.items.iter();
                items.for_each(|i| self.bind_pattern(i.pattern()));
            }
            Pattern::MatchValue(_) | Pattern::MatchSingleton(_) => {}
        }
    }

    fn assign(
        &mut self,
        target: &Expr,
        value: Option<&Expr>,
        ann: Option<&Expr>,
        node: &Stmt,
        visit_value: bool,
    ) {
        if let (Some(Expr::Call(c)), Expr::Name(id)) = (value, target)
            && let [_, base] = &*c.arguments.args
            && last_name(&c.func) == "NewType"
        {
            // X = NewType("X", Base) is a distinct type below Base.
            let (sym, scope) = (self.here(&id.id), self.at.scope);
            self.def(sym, "class", node);
            self.bind(&id.id, Binding::Def(sym), scope);
            let base = self.conv(base, true);
            self.ir.bases.insert(sym, (scope, vec![base]));
            self.ir.new_scope(sym, ScopeKind::Class, Some(scope));
            if visit_value {
                self.expr(&c.func);
                c.arguments.args.iter().for_each(|x| self.expr(x));
            }
            ann.into_iter().for_each(|a| self.expr(a));
            return;
        }
        let links = self.want.has(ir::Want::LINK);
        let value_ir = links.then(|| value.map_or(Ex::Absent, |v| self.conv(v, false)));
        let ann_ir = ann.filter(|_| links).map(|a| self.conv(a, true));
        let sym = self.bind_target(target, value_ir, ann_ir, VarKind::Var);
        let parts = value.filter(|_| visit_value).into_iter().chain(ann);
        match sym {
            Some(sym) if self.scope_kind() != ScopeKind::Function => {
                self.def(sym, "variable", node);
                parts.for_each(|x| self.within_expr(x, sym, "header", None));
            }
            _ => parts.for_each(|x| self.expr(x)),
        }
        if !target.is_name_expr() {
            self.expr(target);
        }
    }
}
