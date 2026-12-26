//! Structs, enums, traits and impls, and type expressions.

use super::*;

/// A type just declared.
struct Class {
    name: Sym,
    sym: Sym,
    vis: &'static str,
}

impl Walk {
    /// What every kind of type has; gives its name and symbol.
    fn class(&mut self, n: Node, kind: &'static str, attrs: &[Node], bases: Vec<Expr>) -> Class {
        let (m, name) = (self.module, self.name_of(n));
        let (sym, vis) = (self.within(m, name), self.visibility(n));
        self.def(n, sym, kind, m);
        self.bind(m, name, Binding::Def(sym));
        self.ir.visibility.push((sym, vis));
        self.decorate(sym, attrs);
        self.ir.bases.insert(sym, (m, bases));
        self.ir.new_scope(sym, ScopeKind::Class, Some(m));
        self.symbols.insert(n.start(), sym);
        Class { name, sym, vis }
    }

    pub(super) fn structure(&mut self, n: Node, attrs: &[Node]) {
        let kind = match n.kind() {
            Kind::Union => "union",
            _ => "struct",
        };
        let sym = self.class(n, kind, attrs, vec![]).sym;
        let Some(body) = n.get(Field::Body) else {
            return;
        };
        if body.kind() != Kind::FieldList {
            let of = |t: &Node| !matches!(t.kind(), Kind::Visibility | Kind::AttributeItem);
            for (i, t) in body.children().filter(of).enumerate() {
                let name = self.names.get(&i.to_string());
                self.member(sym, name, t);
            }
            return;
        }
        for f in body.children() {
            if f.kind() == Kind::FieldDeclaration
                && let (Some(name), Some(t)) = (self.field(f, Field::Name), f.get(Field::Type))
            {
                let field = self.member(sym, name, t);
                self.def(f, field, "field", sym);
                self.ir.visibility.push((field, self.visibility(f)));
            }
        }
    }

    /// A struct's field `name`, of type `t`.
    fn member(&mut self, class: Sym, name: Sym, t: Node) -> Sym {
        let sym = self.within(class, name);
        let ann = self.ty(t);
        let of = (class, name, ann.clone(), self.module);
        self.ir.field_types.push(of);
        self.bind_var(class, name, sym, Expr::Absent, Some(ann));
        sym
    }

    pub(super) fn enumeration(&mut self, n: Node, attrs: &[Node]) {
        let Class { name, sym, vis } = self.class(n, "enum", attrs, vec![]);
        let Some(body) = n.get(Field::Body) else {
            return;
        };
        for v in body.children().filter(|v| v.kind() == Kind::EnumVariant) {
            let vname = self.name_of(v);
            let vsym = self.within(sym, vname);
            self.def(v, vsym, "variant", sym);
            self.ir.visibility.push((vsym, vis));
            let me = Some(Expr::Name(name));
            if v.get(Field::Body).is_none() {
                self.bind_var(sym, vname, vsym, Expr::Absent, me);
                continue;
            }
            self.bind(sym, vname, Binding::Def(vsym));
            let make = Func {
                params: vec![],
                scope: self.module,
                cls: None,
                ret: me,
                prop: false,
            };
            self.ir.funcs.insert(vsym, make);
        }
    }

    pub(super) fn trait_(&mut self, n: Node, attrs: &[Node]) {
        let bounds = n.get(Field::Bounds).into_iter().flat_map(Node::children);
        let bounds = bounds.filter(|t| t.kind() != Kind::Lifetime);
        let supers = bounds.map(|t| self.ty(t)).collect();
        let Class { name, sym, vis } = self.class(n, "interface", attrs, supers);
        if let Some(body) = n.get(Field::Body) {
            let saved = self.self_ty.replace(Expr::Name(name));
            self.members(body, sym, vis);
            self.self_ty = saved;
        }
    }

    /// The symbol of the type an `impl` is for, from the file alone, or None for a generic
    /// parameter (`impl<T: X> Y for T`).
    fn impl_target(&mut self, t: Node, generics: &[&str]) -> Option<Sym> {
        let t = match t.kind() {
            Kind::GenericType => t.get(Field::Type)?,
            Kind::Reference => return self.impl_target(t.get(Field::Type)?, generics),
            _ => t,
        };
        let text = compact(t.text());
        match t.kind() {
            Kind::TypeIdentifier | Kind::PrimitiveType => {
                if generics.contains(&&*text) {
                    return None;
                }
                let name = self.names.get(&text);
                let local = self.declared.get(self.module).and_then(|d| d.get(name));
                Some(match (local, prelude(&text)) {
                    (Some(target), _) => *target,
                    (None, Some(p)) => self.names.get(p),
                    (None, None) => self.within(self.module, name),
                })
            }
            Kind::ScopedTypeIdentifier => {
                let segs: Vec<_> = text.split("::").map(|s| self.names.get(s)).collect();
                Some(self.resolve(&segs))
            }
            _ => None,
        }
    }

    pub(super) fn implementation(&mut self, n: Node) {
        let m = self.module;
        let params = n.get(Field::TypeParameters).into_iter();
        let generics: Vec<&str> = params
            .flat_map(Node::children)
            .filter_map(|p| p.get(Field::Name).or_else(|| p.first()).map(Node::text))
            .collect();
        let Some(t) = n.get(Field::Type) else {
            return;
        };
        let trait_ = n.get(Field::Trait);
        let target = self
            .impl_target(t, &generics)
            .or_else(|| self.impl_target(trait_?, &generics));
        let Some(target) = target else { return };
        if let Some(tr) = trait_ {
            let x = self.ty(tr);
            self.ir.implements.push((target, m, x));
        }
        self.ir.new_scope(target, ScopeKind::Class, Some(m));
        self.symbols.insert(n.start(), target);
        let me = self.ty(t);
        let vis = trait_.map_or("private", |_| "public");
        if let Some(body) = n.get(Field::Body) {
            let saved = self.self_ty.replace(me);
            self.members(body, target, vis);
            self.self_ty = saved;
        }
    }

    /// The methods and constants of a trait or `impl`; `vis` for those that declare none.
    fn members(&mut self, body: Node, cls: Sym, vis: &'static str) {
        let mut attrs: Vec<Node> = vec![];
        for item in body.children() {
            match item.kind() {
                Kind::AttributeItem => {
                    attrs.push(item);
                    continue;
                }
                Kind::Function | Kind::FunctionSignature => {
                    let name = self.name_of(item);
                    let own = self.visibility(item);
                    let spec = FnSpec {
                        sym: self.within(cls, name),
                        name,
                        kind: "method",
                        cls: Some(cls),
                        member: cls,
                        attrs: &attrs,
                        vis: if own == "private" { vis } else { own },
                    };
                    self.function(item, spec);
                }
                Kind::Const => {
                    let own = self.visibility(item);
                    let vis = if own == "private" { vis } else { own };
                    self.variable(item, "constant", cls, vis);
                }
                Kind::MacroCall => self.walk(item),
                _ => {}
            }
            attrs.clear();
        }
    }

    /// Types as the linker reads annotations: references, `Box`, `Rc` and `Arc` are the type
    /// they hold, since methods are called through them.
    pub(super) fn ty(&mut self, t: Node) -> Expr {
        match t.kind() {
            Kind::TypeIdentifier | Kind::Identifier => self.plain(t, false),
            Kind::PrimitiveType => Expr::Name(self.names.get(t.text())),
            Kind::ScopedTypeIdentifier | Kind::ScopedIdentifier => self.path(t),
            Kind::GenericType => {
                let Some(inner) = t.get(Field::Type) else {
                    return Expr::Unknown;
                };
                let base = self.ty(inner);
                let args: Vec<Node> = t
                    .get(Field::TypeArguments)
                    .map(|a| {
                        a.children()
                            .filter(|x| !matches!(x.kind(), Kind::Lifetime | Kind::TypeBinding))
                            .collect()
                    })
                    .unwrap_or_default();
                let held = |n: &Sym| matches!(&self.names[*n], "Box" | "Rc" | "Arc");
                let held = matches!(&base, Expr::Name(n) if held(n));
                if held && let Some(first) = args.first() {
                    return self.ty(*first);
                }
                let args = args.into_iter().map(|a| self.ty(a)).collect();
                Expr::Sub(Box::new(base), Box::new(Expr::List(args)))
            }
            Kind::Reference | Kind::Pointer => {
                t.get(Field::Type).map_or(Expr::Unknown, |x| self.ty(x))
            }
            Kind::TraitObject => t.get(Field::Trait).map_or(Expr::Unknown, |x| self.ty(x)),
            Kind::Bounded => t
                .children()
                .find(|x| x.kind() != Kind::Lifetime)
                .map_or(Expr::Unknown, |x| self.ty(x)),
            _ => {
                self.walk_types(t);
                Expr::Unknown
            }
        }
    }

    /// The names inside a type that is not one the linker reads (a tuple, an array, a closure's).
    pub(super) fn walk_types(&mut self, t: Node) {
        for c in t.children() {
            match c.kind() {
                Kind::TypeIdentifier | Kind::ScopedTypeIdentifier | Kind::GenericType => {
                    self.ty(c);
                }
                _ => self.walk_types(c),
            }
        }
    }
}
