//! Classes, interfaces, enums, namespaces and type aliases.

use super::scopes::{Place, says};
use super::*;

/// What can see a member, from the words before its name.
fn member_vis(n: Node) -> &'static str {
    let hidden = n
        .get(Field::Name)
        .is_some_and(|name| name.text().starts_with('#'));
    match hidden || says(n, "private") || says(n, "protected") {
        true => "private",
        false => "public",
    }
}

impl Walk {
    pub(super) fn class(&mut self, n: Node, kind: &'static str) {
        if let Some(name) = n.get(Field::Name) {
            self.class_as(n, name.text(), kind);
        }
    }

    pub(super) fn class_as(&mut self, n: Node, name: &str, kind: &'static str) {
        let sym = self.declare(n, name, kind);
        let look = self.at.look;
        self.ir.new_scope(sym, ScopeKind::Class, Some(look));
        let bases = self.class_heritage(n, sym);
        self.ir.bases.insert(sym, (look, bases));
        let at = Place {
            owner: sym,
            top: false,
            exported: false,
            ctx: "decorator",
            ..self.at
        };
        let body = n.get(Field::Body);
        self.within(at, |w| {
            for k in n.children().filter(|k| !k.is(Field::Body)) {
                match k {
                    _ if k.is(Field::Name) => {}
                    _ if k.is(Field::Bounds) || k.is(Field::Trait) => {
                        w.at.ctx = "header";
                        w.visit(k);
                    }
                    _ => w.visit(k),
                }
            }
            w.at.scope = sym;
            w.at.look = sym;
            w.at.ctx = "body";
            for m in body.into_iter().flat_map(Node::children) {
                match m.kind() {
                    Kind::Member => w.member(m, sym),
                    _ => w.visit(m),
                }
            }
        });
    }

    fn member(&mut self, m: Node, class: Sym) {
        let Some(name) = m.get(Field::Name) else {
            return;
        };
        self.field(m, name, class, m.get(Field::Type), member_vis(m));
        if name.text().starts_with('[') {
            self.children(name);
        }
        let value = m.get(Field::Value);
        // A decorator and the like stand before the name.
        for k in m.children().filter(|k| k.start() < name.start()) {
            self.visit(k);
        }
        if let Some(value) = value {
            let look = self.own_scope(m);
            let at = Place { look, ..self.at };
            self.within(at, |w| {
                w.bind_this(class, "self");
                w.flow_to(format!("field(\"any\",{})", quote(name.text())), value);
                w.visit(value);
            });
        }
    }

    /// `this` is one of `class`, or the class itself.
    pub(super) fn bind_this(&mut self, class: Sym, role: &'static str) {
        let look = self.at.look;
        let this = self.names.get("this");
        // The linker takes the class from the name, as that of a method's parameter.
        let method = self.names.joined(class, '.', this);
        let to = Binding::Param {
            sym: self.names.joined(method, '.', this),
            ann: None,
            outer: look,
            role: Some(role),
        };
        self.ir.bind(look, this, to);
    }

    /// A field of `class`, defined by `n`.
    pub(super) fn field(
        &mut self,
        n: Node,
        name: Node,
        class: Sym,
        ty: Option<Node>,
        vis: &'static str,
    ) {
        let sym = self.def(n, name.text(), "field", class);
        self.ir.visibility.push((sym, vis));
        let look = self.ir.scopes.get(class).and_then(|s| s.parent);
        let look = look.unwrap_or(self.module);
        let value = n.get(Field::Value);
        let made = value.filter(|v| v.kind() == Kind::New);
        let is = made.map_or(Expr::Absent, |v| self.expr(v));
        let ann = ty.map(|t| self.ty_expr(t));
        let short = self.names.get(name.text());
        if let Some(ty) = ann.clone() {
            self.ir.field_types.push((class, short, ty, look));
        }
        let to = Binding::Var {
            kind: VarKind::Var,
            sym,
            value: is,
            ann,
            scope: look,
        };
        self.ir.bind(class, short, to);
    }

    /// `constructor(private a: A)` declares a field too.
    pub(super) fn parameter_fields(&mut self, n: Node, class: Sym) {
        let list = n.get(Field::Parameters);
        for p in list.into_iter().flat_map(Node::children) {
            let words = ["public", "private", "protected", "readonly", "override"];
            let Some(name) = p.get(Field::Name) else {
                continue;
            };
            if name.kind() == Kind::Identifier && words.iter().any(|w| says(p, w)) {
                self.field(p, name, class, p.get(Field::Type), member_vis(p));
                let to = format!("field(\"any\",{})", quote(name.text()));
                self.flow_to(to, name);
            }
        }
    }

    pub(super) fn method(&mut self, n: Node) {
        let Some(name) = n.get(Field::Name) else {
            return;
        };
        self.children(name);
        let class = self.at.scope;
        let sym = self.def(n, name.text(), "method", class);
        let vis = match self.ir.bases.has(class) {
            true => member_vis(n),
            false => self.vis(),
        };
        self.ir.visibility.push((sym, vis));
        let short = self.names.get(name.text());
        self.ir.bind(class, short, Binding::Def(sym));
        self.function_as(sym, n, "method");
        if name.text() == "constructor" {
            let at = Place {
                owner: sym,
                scope: sym,
                look: sym,
                ..self.at
            };
            self.within(at, |w| w.parameter_fields(n, class));
        }
    }

    pub(super) fn enum_decl(&mut self, n: Node) {
        let Some(name) = n.get(Field::Name).map(Node::text) else {
            return;
        };
        let sym = self.declare(n, name, "enum");
        let look = self.at.look;
        self.ir.new_scope(sym, ScopeKind::Class, Some(look));
        self.ir.bases.insert(sym, (look, vec![]));
        let short = self.names.get(name);
        for k in n.children().filter(|k| k.kind() == Kind::EnumMember) {
            let variant = self.def(k, k.text(), "variant", sym);
            self.ir.visibility.push((variant, self.vis()));
            let to = Binding::Var {
                kind: VarKind::Var,
                sym: variant,
                value: Expr::Absent,
                ann: Some(Expr::Name(short)),
                scope: look,
            };
            let name = self.names.get(k.text());
            self.ir.bind(sym, name, to);
        }
    }

    /// `type A = B`: a variable whose value is the type.
    pub(super) fn alias(&mut self, n: Node) {
        let (Some(name), Some(ty)) = (n.get(Field::Name), n.get(Field::Type)) else {
            return;
        };
        self.define(n, name.text(), "type", self.at.scope);
        let is = self.ty_expr(ty);
        self.bind_var(name.text(), is, None);
    }

    /// `namespace a.b { .. }`
    pub(super) fn space(&mut self, n: Node) {
        let mut at = self.at;
        for name in n.children().filter(|k| k.is(Field::Name)) {
            let sym = self.names.join(at.scope, '.', name.text());
            let short = self.names.get(name.text());
            self.ir.bind(at.look, short, Binding::Def(sym));
            self.ir.new_scope(sym, ScopeKind::Function, Some(at.look));
            if !self.ir.bases.has(sym) {
                self.ir.bases.insert(sym, (at.look, vec![]));
            }
            (at.scope, at.look) = (sym, sym);
        }
        at.exported = false;
        if let Some(body) = n.get(Field::Body) {
            self.within(at, |w| w.children(body));
        }
    }
}
