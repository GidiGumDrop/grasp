//! Classes and functions.

use super::*;
use crate::tree::type_param_exprs;
use ruff_python_ast::{Decorator, StmtClassDef, StmtFunctionDef, TypeParams};

impl Parser<'_> {
    pub(super) fn classdef(&mut self, n: &StmtClassDef, s: &Stmt) {
        let sym = self.here(&n.name);
        self.def(sym, "class", s);
        self.bind(&n.name, Binding::Def(sym), self.at.scope);
        let bases = n.arguments.iter().flat_map(|a| &a.args);
        if self.want.has(ir::Want::LINK) || self.want.has(ir::Want::BASES) {
            let bases = bases.clone().map(|b| self.conv(b, false)).collect();
            self.ir.bases.insert(sym, (self.at.scope, bases));
        }
        self.decorate(sym, &n.decorator_list);
        let keywords = n.arguments.iter().flat_map(|a| &a.keywords);
        for b in bases.chain(keywords.map(|k| &k.value)) {
            self.within_expr(b, sym, "header", None);
        }
        self.type_params(n.type_params.as_deref(), sym);
        let old = self.at;
        self.ir.new_scope(sym, ScopeKind::Class, Some(old.scope));
        (self.at.owner, self.at.scope, self.at.ctx) = (sym, sym, "body");
        self.body(&n.body);
        self.at = old;
    }

    pub(super) fn type_params(&mut self, ps: Option<&TypeParams>, sym: Sym) {
        for p in ps.iter().flat_map(|ps| &ps.type_params) {
            for e in type_param_exprs(p) {
                self.annotation(e, sym, "header", None);
            }
        }
    }

    fn decorate(&mut self, sym: Sym, decorators: &[Decorator]) {
        for d in decorators.iter().map(|d| &d.expression) {
            if self.want.has(ir::Want::DECORATORS) {
                let f = match d {
                    Expr::Call(c) => &*c.func,
                    _ => d,
                };
                let deco = (sym, self.conv(f, false), self.at.scope);
                self.ir.decorators.push(deco);
            }
            self.within_expr(d, sym, "decorator", None);
        }
    }

    pub(super) fn function(&mut self, n: &StmtFunctionDef, s: &Stmt) {
        let in_class = self.scope_kind() == ScopeKind::Class;
        let sym = self.here(&n.name);
        // Overloads/conditional redefinitions share a symbol; the last one wins.
        self.def(sym, if in_class { "method" } else { "function" }, s);
        self.bind(&n.name, Binding::Def(sym), self.at.scope);
        self.decorate(sym, &n.decorator_list);
        let outer = self.at.scope;
        let decorators = n.decorator_list.iter();
        let deco: Vec<&str> = decorators.map(|d| last_name(&d.expression)).collect();
        self.ir.new_scope(sym, ScopeKind::Function, Some(outer));
        let params = self.params(n, sym, outer, in_class, &deco);
        self.type_params(n.type_params.as_deref(), sym);
        if let Some(r) = &n.returns {
            self.annotation(r, sym, "header", None);
        }
        if self.want.has(ir::Want::LINK) || self.want.has(ir::Want::PARAMS) {
            let prop = deco
                .iter()
                .any(|d| matches!(*d, "property" | "cached_property" | "hybrid_property"));
            let func = ir::Func {
                params,
                scope: outer,
                cls: in_class.then_some(outer),
                ret: n.returns.as_ref().map(|r| self.conv(r, true)),
                prop,
            };
            self.ir.funcs.insert(sym, func);
        }
        let inside = State {
            owner: sym,
            scope: sym,
            ctx: "body",
            param: None,
            handler: false,
        };
        let old = std::mem::replace(&mut self.at, inside);
        self.body(&n.body);
        self.at = old;
        self.test_facts(n, sym, in_class);
    }

    /// The parameters, each bound in the function's scope; annotations and defaults are refs.
    fn params(
        &mut self,
        n: &StmtFunctionDef,
        sym: Sym,
        outer: Sym,
        in_class: bool,
        deco: &[&str],
    ) -> Vec<ir::Param<Sym>> {
        let a = &n.parameters;
        let all = a
            .iter_source_order()
            .map(|p| (p.as_parameter(), p.default(), p.is_variadic()));
        let keep_params = self.want.has(ir::Want::LINK) || self.want.has(ir::Want::PARAMS);
        let mut params = vec![];
        for (i, (p, default, star)) in all.enumerate() {
            let name = p.name.as_str();
            if keep_params {
                let bound = in_class && i == 0 && !star && !deco.contains(&"staticmethod");
                let makes = deco.contains(&"classmethod") || n.name.as_str() == "__new__";
                let role = bound.then_some(if makes { "cls" } else { "self" });
                let ann = p.annotation.as_ref().map(|x| self.conv(x, true));
                if self.want.has(ir::Want::LINK) {
                    let b = Binding::Param {
                        sym: self.names.join(sym, '.', name),
                        ann: ann.clone().filter(|_| !star),
                        outer,
                        role,
                    };
                    self.bind(name, b, sym);
                }
                let takes = match (star, &a.kwarg) {
                    (true, Some(kw)) if kw.name.as_str() == name => Some("**"),
                    (true, _) => Some("*"),
                    _ => None,
                };
                params.push(ir::Param {
                    name: self.names.get(name),
                    ann,
                    role: role.or(takes),
                    has_default: default.is_some() || star,
                });
            }
            for e in p.annotation.as_deref().into_iter().chain(default) {
                let name = self.names.get(name);
                self.annotation(e, sym, "param", Some(name));
            }
        }
        params
    }
}
