//! Classes and functions.

use super::*;

impl<'a> Parser<'a> {
    pub(super) fn classdef(&mut self, n: &ast::Class, s: &Stmt) {
        let sym = format!("{}.{}", self.scope, n.name);
        self.def(&sym, "class", s.pos.line);
        self.bind(&n.name, Binding::Def(sym.clone()), None);
        if self.want.has(ir::Want::LINK) || self.want.has(ir::Want::BASES) {
            let bases = n.bases.iter().map(|b| self.conv(b, false)).collect();
            self.ir
                .bases
                .insert(sym.clone(), (self.scope.clone(), bases));
        }
        self.decorate(&sym, &n.decorators);
        for b in n.bases.iter().chain(n.keywords.iter().map(|k| &k.value)) {
            self.within_expr(b, &sym, "header", None);
        }
        self.type_params(&n.type_params, &sym);
        let scope = self.scope.clone();
        self.new_scope(&sym, ScopeKind::Class, &scope);
        let old = self.save();
        (self.owner, self.scope, self.ctx) = (sym.clone(), sym, "body");
        self.body(&n.body);
        self.restore(old);
    }

    pub(super) fn type_params(&mut self, ps: &[ast::TypeParam], sym: &str) {
        for t in ps {
            for e in t.bound.iter().chain(&t.default) {
                let e = self.unquote(e);
                self.within_expr(&e, sym, "header", None);
            }
        }
    }

    pub(super) fn decorate(&mut self, sym: &str, decorators: &[Expr]) {
        for d in decorators {
            if self.want.has(ir::Want::DECORATORS) {
                let f = match &d.kind {
                    E::Call(f, ..) => &**f,
                    _ => d,
                };
                let deco = (sym.to_string(), self.conv(f, false), self.scope.clone());
                self.ir.decorators.push(deco);
            }
            self.within_expr(d, sym, "decorator", None);
        }
    }

    pub(super) fn function(&mut self, n: &ast::Def, s: &Stmt) {
        let in_class = self.scope_kind() == ScopeKind::Class;
        let sym = format!("{}.{}", self.scope, n.name);
        // Overloads/conditional redefinitions share a symbol; the last one wins.
        self.def(
            &sym,
            if in_class { "method" } else { "function" },
            s.pos.line,
        );
        self.bind(&n.name, Binding::Def(sym.clone()), None);
        self.decorate(&sym, &n.decorators);
        let outer = self.scope.clone();
        let deco: Vec<&str> = n
            .decorators
            .iter()
            .map(|d| match &d.kind {
                E::Name(id) => id.as_str(),
                E::Attribute(_, a) => a.as_str(),
                _ => "",
            })
            .collect();
        self.new_scope(&sym, ScopeKind::Function, &outer);
        let params = self.params(n, &sym, &outer, in_class, &deco);
        self.type_params(&n.type_params, &sym);
        if let Some(r) = &n.returns {
            let r = self.unquote(r);
            self.within_expr(&r, &sym, "header", None);
        }
        if self.want.has(ir::Want::LINK) || self.want.has(ir::Want::PARAMS) {
            let prop = deco
                .iter()
                .any(|d| matches!(*d, "property" | "cached_property" | "hybrid_property"));
            let func = ir::Func {
                params,
                scope: outer.clone(),
                cls: in_class.then(|| outer.clone()),
                ret: n.returns.as_ref().map(|r| self.conv(r, true)),
                prop,
            };
            self.ir.funcs.insert(sym.clone(), func);
        }
        let old = self.save();
        (self.owner, self.scope, self.ctx, self.param, self.handler) =
            (sym.clone(), sym.clone(), "body", None, false);
        self.body(&n.body);
        self.restore(old);
        self.test_facts(n, &sym, in_class);
    }

    /// The parameters, each bound in the function's scope; annotations and defaults are refs.
    fn params(
        &mut self,
        n: &ast::Def,
        sym: &str,
        outer: &str,
        in_class: bool,
        deco: &[&str],
    ) -> Vec<ir::Param> {
        let a = &n.args;
        let pos: Vec<&ast::Arg> = a.posonly.iter().chain(&a.args).collect();
        let mut defaults: HashMap<&str, &Expr> = HashMap::new();
        let skip = pos.len() - a.defaults.len();
        for (p, d) in pos[skip..].iter().zip(&a.defaults) {
            defaults.insert(&p.name, d);
        }
        for (p, d) in a.kwonly.iter().zip(&a.kw_defaults) {
            if let Some(d) = d {
                defaults.insert(&p.name, d);
            }
        }
        let mut params = vec![];
        let all: Vec<(&ast::Arg, bool)> = pos
            .iter()
            .copied()
            .chain(&a.kwonly)
            .map(|p| (p, false))
            .chain(a.vararg.iter().chain(&a.kwarg).map(|p| (p, true)))
            .collect();
        let keep_params = self.want.has(ir::Want::LINK) || self.want.has(ir::Want::PARAMS);
        for (i, (p, star)) in all.into_iter().enumerate() {
            if keep_params {
                let bound = in_class && i == 0 && !deco.contains(&"staticmethod");
                let mut role = None;
                if bound {
                    role = Some(if deco.contains(&"classmethod") || n.name == "__new__" {
                        "cls"
                    } else {
                        "self"
                    });
                }
                let ann = p.annotation.as_ref().map(|x| self.conv(x, true));
                let ann_bind = if star {
                    role = None;
                    None
                } else {
                    ann.clone()
                };
                if self.want.has(ir::Want::LINK) {
                    let b = Binding::Param {
                        sym: format!("{sym}.{}", p.name),
                        ann: ann_bind,
                        outer: outer.to_string(),
                        role,
                    };
                    self.bind(&p.name, b, Some(sym));
                }
                params.push(ir::Param {
                    name: p.name.clone(),
                    ann,
                    role,
                    has_default: defaults.contains_key(p.name.as_str()) || star,
                });
            }
            for e in p
                .annotation
                .iter()
                .chain(defaults.get(p.name.as_str()).copied())
            {
                let e = self.unquote(e);
                self.within_expr(&e, sym, "param", Some(p.name.clone()));
            }
        }
        params
    }
}
