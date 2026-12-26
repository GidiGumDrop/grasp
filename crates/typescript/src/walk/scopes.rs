//! What names mean where: functions, their parameters, variables, and what `this` is.

use super::*;

/// The names that a pattern, or a name, binds.
pub(super) fn names_in<'t>(n: Node<'t>, out: &mut Vec<Node<'t>>) {
    match n.kind() {
        Kind::Identifier => out.push(n),
        Kind::Property => {}
        _ => {
            for k in n.children().filter(|k| !k.is(Field::Value)) {
                names_in(k, out);
            }
        }
    }
}

/// Whether one of the words before the name of `n`, such as `static`, is `word`.
pub(super) fn says(n: Node, word: &str) -> bool {
    let named = n.get(Field::Name);
    let end = named.map_or(0, |name| name.start().saturating_sub(n.start()));
    let head = n.text().get(..end as usize).unwrap_or("");
    head.split(|c: char| !c.is_alphanumeric())
        .any(|w| w == word)
}

/// Where the walk is: the parts of it that a function or a class changes.
#[derive(Clone, Copy)]
pub(super) struct Place {
    /// What a definition here is a member of.
    pub scope: Sym,
    /// Where names are looked up: also a function without a name has a scope of its own.
    pub look: Sym,
    /// What a call here is made by.
    pub owner: Sym,
    /// Whether what is defined here can be named from outside.
    pub top: bool,
    pub exported: bool,
    pub ctx: &'static str,
    pub param: Option<Sym>,
}

impl Walk {
    /// Runs `f` elsewhere.
    pub(super) fn within<R>(&mut self, at: Place, f: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.at, at);
        let r = f(self);
        self.at = before;
        r
    }

    /// Bind `name` here to a variable with this value or of this type.
    pub(super) fn bind_var(&mut self, name: &str, value: Expr, ann: Option<Expr>) {
        let scope = self.at.look;
        let to = Binding::Var {
            kind: VarKind::Var,
            sym: self.names.join(self.at.scope, '.', name),
            value,
            ann,
            scope,
        };
        let name = self.names.get(name);
        self.ir.bind(scope, name, to);
    }

    pub(super) fn bind_param(&mut self, of: Sym, name: &str, ann: Option<Expr>) {
        let look = self.at.look;
        let outer = self.ir.scopes.get(look).and_then(|s| s.parent);
        let to = Binding::Param {
            sym: self.names.join(of, '.', name),
            ann,
            outer: outer.unwrap_or(look),
            role: None,
        };
        let name = self.names.get(name);
        self.ir.bind(look, name, to);
    }

    /// The function `n`, declared as `sym`: what it takes, gives and does.
    pub(super) fn function_as(&mut self, sym: Sym, n: Node, kind: &'static str) {
        let (outer, parent) = (self.at.look, self.at.scope);
        if calls::is_async(n) {
            self.ir.asyncs.push(sym);
        }
        self.ir.new_scope(sym, ScopeKind::Function, Some(outer));
        let inside = Place {
            scope: sym,
            look: sym,
            owner: sym,
            top: false,
            exported: false,
            ctx: "body",
            param: None,
        };
        let of_class = kind == "method" && self.ir.bases.has(parent);
        self.within(inside, |w| {
            let role = match says(n, "static") {
                true => "cls",
                false => "self",
            };
            match of_class {
                true => w.bind_this(parent, role),
                false if n.kind() != Kind::Arrow => w.bind_var("this", Expr::Unknown, None),
                false => {}
            }
            if let Some(base) = w.base_of(parent).filter(|_| of_class) {
                w.bind_var("super", Expr::Unknown, Some(base));
            }
            let params = w.params(n, Some(sym));
            let ret = n.get(Field::Result).map(|t| w.ty_expr(t));
            if let Some(ret) = &ret {
                w.refer_as(n, "header", None, ret.clone());
            }
            let func = Func {
                params,
                scope: outer,
                cls: (kind == "method").then_some(parent),
                ret,
                prop: says(n, "get"),
            };
            w.ir.funcs.insert(sym, func);
            w.body(n, sym);
        });
    }

    fn base_of(&self, class: Sym) -> Option<Expr> {
        let (_, bases) = self.ir.bases.get(class)?;
        bases.first().cloned()
    }

    /// The parameters of `n`, bound here; those of the function `of`, if it has a name.
    fn params(&mut self, n: Node, of: Option<Sym>) -> Vec<Param<Sym>> {
        let mut params = vec![];
        let list = n.get(Field::Parameters).into_iter();
        for p in list.flat_map(Node::children) {
            let Some(name) = p.get(Field::Name) else {
                self.visit(p);
                continue;
            };
            let ann = p.get(Field::Type).map(|t| self.ty_expr(t));
            // Says what `this` is, and is not passed.
            if name.text() == "this" {
                self.bind_var("this", Expr::Unknown, ann);
                continue;
            }
            // `...a` is a node around the name.
            let rest = name.text().starts_with("...");
            let inner = name.first().filter(|_| rest).unwrap_or(name);
            let has_default = p.kind() == Kind::OptionalParameter || p.get(Field::Value).is_some();
            let sym = of.unwrap_or(self.at.scope);
            let short = self.names.get(inner.text());
            if inner.kind() == Kind::Identifier {
                let ann = ann.clone().filter(|_| !rest);
                self.bind_param(sym, inner.text(), ann);
            } else {
                self.bind_names(inner);
            }
            if let Some(ann) = ann.clone().filter(|_| of.is_some()) {
                self.refer_as(p, "param", Some(short), ann);
            }
            if let (Some(of), true) = (of, self.want.has(Want::FLOW)) {
                let from = format!("param({},{})", quote(&self.names[of]), params.len());
                self.flow_into(inner, vec![(from, "copy")]);
            }
            params.push(Param {
                name: short,
                ann,
                role: rest.then_some("*"),
                has_default,
            });
            let at = Place {
                ctx: if of.is_some() { "param" } else { self.at.ctx },
                param: of.map(|_| short).or(self.at.param),
                ..self.at
            };
            self.within(at, |w| {
                for k in p.children() {
                    match k.is(Field::Type) {
                        true => {}
                        // The values in a pattern.
                        false if k.is(Field::Name) => w.pattern(k),
                        false => w.visit(k),
                    }
                }
            });
            if let Some(v) = p.get(Field::Value) {
                self.flow_from(inner, v);
            }
        }
        params.extend(self.bare_param(n, of));
        params
    }

    /// The `x` of `x => ..`.
    fn bare_param(&mut self, n: Node, of: Option<Sym>) -> Option<Param<Sym>> {
        let p = n.first().filter(|p| {
            let alone = n.kind() == Kind::Arrow && n.get(Field::Parameters).is_none();
            alone && p.kind() == Kind::Identifier && !p.is(Field::Body)
        })?;
        self.bind_param(of.unwrap_or(self.at.scope), p.text(), None);
        if let (Some(of), true) = (of, self.want.has(Want::FLOW)) {
            let from = format!("param({},0)", quote(&self.names[of]));
            self.flow_into(p, vec![(from, "copy")]);
        }
        Some(Param {
            name: self.names.get(p.text()),
            ann: None,
            role: None,
            has_default: false,
        })
    }

    fn body(&mut self, n: Node, sym: Sym) {
        let Some(body) = n.get(Field::Body) else {
            return;
        };
        let text = body.text();
        if self.want.has(Want::BODIES) {
            self.ir.bodies.push(calls::body_of(sym, text));
        }
        if self.want.has(Want::TESTS) {
            let (strong, weak) = calls::count_asserts(text);
            if strong + weak > 0 {
                self.ir.tests.push(Test {
                    sym,
                    collected: false,
                    strong,
                    weak,
                });
            }
        }
        if self.want.0
            & (Want::AST_MASK & !(Want::DEFS | Want::IMPORTS | Want::BASES | Want::PARAMS))
            != 0
        {
            self.gives(body);
            self.visit(body);
        }
    }

    /// What `x => body` gives, where that is a value.
    fn gives(&mut self, body: Node) {
        if self.want.has(Want::FLOW) && body.kind() != Kind::Block {
            let dst = format!("ret({})", quote(&self.names[self.at.owner]));
            let srcs = self.flow_sources(body);
            grasp_syntax::flow::push_flows(&mut self.ir, &dst, srcs);
        }
    }

    /// A function that is a value. What it does its owner does, but its names are its own.
    pub(super) fn closure(&mut self, n: Node) {
        let look = self.own_scope(n);
        let at = Place {
            look,
            top: false,
            ..self.at
        };
        self.within(at, |w| {
            if n.kind() == Kind::FunctionExpression {
                w.bind_var("this", Expr::Unknown, None);
            }
            w.params(n, None);
            if let Some(t) = n.get(Field::Result) {
                w.visit(t);
            }
            if let Some(body) = n.get(Field::Body) {
                w.visit(body);
            }
        });
    }

    /// A scope for what `n` binds, in the one here.
    pub(super) fn own_scope(&mut self, n: Node) -> Sym {
        let outer = self.at.look;
        let look = self.names.join(outer, ':', &n.start().to_string());
        self.ir.new_scope(look, ScopeKind::Function, Some(outer));
        look
    }

    /// Binds every name of a pattern, of whose values nothing is known.
    pub(super) fn bind_names(&mut self, pattern: Node) {
        let mut names = vec![];
        names_in(pattern, &mut names);
        for name in names {
            self.bind_var(name.text(), Expr::Unknown, None);
        }
    }

    /// Visits the values in a pattern: `b` in `{a = b}`.
    pub(super) fn pattern(&mut self, n: Node) {
        for k in n.children() {
            match k.kind() {
                Kind::Property => self.children(k),
                _ if k.is(Field::Value) => self.visit(k),
                _ => self.pattern(k),
            }
        }
    }

    pub(super) fn var_decl(&mut self, n: Node) {
        let Some(name) = n.get(Field::Name) else {
            return;
        };
        let value = n.get(Field::Value);
        if let Some(value) = value
            && self.required(n, name, value)
        {
            return;
        }
        if name.kind() != Kind::Identifier {
            self.pattern_decl(n, name, value);
            return;
        }
        let function = value.filter(|v| matches!(v.kind(), Kind::Arrow | Kind::FunctionExpression));
        // One in what `describe` runs is a function of the module too.
        if (self.at.top || self.at.scope == self.module)
            && let Some(function) = function
        {
            // `const f = () => ..` declares a function as much as `function f` does.
            let sym = self.declare(n, name.text(), "function");
            if let Some(ty) = n.get(Field::Type) {
                self.visit(ty);
            }
            return self.function_as(sym, function, "function");
        }
        if self.at.top
            && let Some(class) = value.filter(|v| v.kind() == Kind::ClassExpression)
        {
            return self.class_as(class, name.text(), "class");
        }
        let cast = value.filter(|v| v.kind() == Kind::As);
        let ty = n.get(Field::Type).or(cast.and_then(|c| c.get(Field::Type)));
        let ann = ty.map(|t| self.ty(t.text()));
        let is = value.map_or(Expr::Absent, |v| self.expr(v));
        let object = value.filter(|v| v.kind() == Kind::Object && self.at.top);
        if self.at.top {
            let sym = self.names.join(self.at.scope, '.', name.text());
            self.define(n, name.text(), "variable", self.at.scope);
            if object.is_some() {
                self.ir.bases.insert(sym, (self.at.look, vec![]));
                self.ir.new_scope(sym, ScopeKind::Class, Some(self.at.look));
                let short = self.names.get(name.text());
                self.ir.bind(self.at.look, short, Binding::Def(sym));
            }
        }
        self.bind_var(name.text(), is, ann);
        if let Some(value) = value {
            self.flow_from(name, value);
        }
        if let Some(ty) = n.get(Field::Type) {
            self.visit(ty);
        }
        if let Some(object) = object {
            let scope = self.names.join(self.at.scope, '.', name.text());
            let at = Place { scope, ..self.at };
            self.within(at, |w| w.object(object));
        } else if let Some(value) = value {
            self.visit(value);
        }
    }

    /// `const {a, b} = c`
    fn pattern_decl(&mut self, n: Node, pattern: Node, value: Option<Node>) {
        if self.at.top {
            let mut names = vec![];
            names_in(pattern, &mut names);
            for name in names {
                self.define(name, name.text(), "variable", self.at.scope);
            }
        }
        self.bind_names(pattern);
        self.pattern(pattern);
        if let Some(ty) = n.get(Field::Type) {
            self.visit(ty);
        }
        if let Some(value) = value {
            self.flow_from(pattern, value);
            self.visit(value);
        }
    }
}
