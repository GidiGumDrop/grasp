//! Structs, enums, traits and impls, and type expressions.

use super::*;

impl Walk {
    pub(super) fn class(
        &mut self,
        n: Node,
        sym: &str,
        kind: &'static str,
        attrs: &[Node],
        bases: Vec<Expr>,
    ) {
        let m = self.module.clone();
        let name = sym.rsplit('.').next().unwrap_or(sym).to_string();
        self.def(n, sym, kind, &m);
        self.bind(&m, &name, Binding::Def(sym.into()));
        let vis = self.visibility(n);
        self.ir.visibility.push((sym.into(), vis));
        self.decorate(sym, attrs);
        self.ir.bases.insert(sym.into(), (m.clone(), bases));
        self.new_scope(sym, ScopeKind::Class, Some(&m));
    }

    pub(super) fn structure(&mut self, n: Node, attrs: &[Node]) {
        let m = self.module.clone();
        let sym = format!("{m}.{}", self.field(n, "name").unwrap_or_default());
        let kind = if n.kind() == "union_item" {
            "union"
        } else {
            "struct"
        };
        self.class(n, &sym, kind, attrs, vec![]);
        let Some(body) = n.child_by_field_name("body") else {
            return;
        };
        let fields: Vec<(String, Node, Node)> = match body.kind() {
            "field_declaration_list" => named(body)
                .into_iter()
                .filter(|f| f.kind() == "field_declaration")
                .filter_map(|f| {
                    let name = self.field(f, "name")?;
                    Some((name, f.child_by_field_name("type")?, f))
                })
                .collect(),
            _ => named(body)
                .into_iter()
                .filter(|t| !matches!(t.kind(), "visibility_modifier" | "attribute_item"))
                .enumerate()
                .map(|(i, t)| (i.to_string(), t, t))
                .collect(),
        };
        for (name, t, f) in fields {
            let fsym = format!("{sym}.{name}");
            let ann = self.ty(t);
            if f.kind() == "field_declaration" {
                self.def(f, &fsym, "field", &sym);
                let vis = self.visibility(f);
                self.ir.visibility.push((fsym.clone(), vis));
            }
            self.bind(
                &sym,
                &name,
                Binding::Var {
                    kind: VarKind::Var,
                    sym: fsym,
                    value: Expr::Absent,
                    ann: Some(ann),
                    scope: m.clone(),
                },
            );
        }
    }

    pub(super) fn enumeration(&mut self, n: Node, attrs: &[Node]) {
        let m = self.module.clone();
        let name = self.field(n, "name").unwrap_or_default();
        let sym = format!("{m}.{name}");
        self.class(n, &sym, "enum", attrs, vec![]);
        let vis = self.visibility(n);
        let Some(body) = n.child_by_field_name("body") else {
            return;
        };
        for v in named(body)
            .into_iter()
            .filter(|v| v.kind() == "enum_variant")
        {
            let vname = self.field(v, "name").unwrap_or_default();
            let vsym = format!("{sym}.{vname}");
            self.def(v, &vsym, "variant", &sym);
            self.ir.visibility.push((vsym.clone(), vis));
            let me = Expr::Name(name.clone());
            if v.child_by_field_name("body").is_some() {
                self.bind(&sym, &vname, Binding::Def(vsym.clone()));
                self.ir.funcs.insert(
                    vsym,
                    Func {
                        params: vec![],
                        scope: m.clone(),
                        cls: None,
                        ret: Some(me),
                        prop: false,
                    },
                );
            } else {
                self.bind(
                    &sym,
                    &vname,
                    Binding::Var {
                        kind: VarKind::Var,
                        sym: vsym,
                        value: Expr::Absent,
                        ann: Some(me),
                        scope: m.clone(),
                    },
                );
            }
        }
    }

    pub(super) fn trait_(&mut self, n: Node, attrs: &[Node]) {
        let m = self.module.clone();
        let name = self.field(n, "name").unwrap_or_default();
        let sym = format!("{m}.{name}");
        let supers: Vec<Expr> = n
            .child_by_field_name("bounds")
            .map(|b| {
                named(b)
                    .into_iter()
                    .filter(|t| t.kind() != "lifetime")
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
            .into_iter()
            .map(|t| self.ty(t))
            .collect();
        self.class(n, &sym, "interface", attrs, supers);
        let vis = self.visibility(n);
        if let Some(body) = n.child_by_field_name("body") {
            let saved = self.self_ty.replace(Expr::Name(name));
            self.members(body, &sym, vis);
            self.self_ty = saved;
        }
    }

    /// The symbol of the type an `impl` is for, from the file alone, or None for a generic
    /// parameter (`impl<T: X> Y for T`).
    pub(super) fn impl_target(&self, t: Node, generics: &BTreeSet<String>) -> Option<String> {
        let t = match t.kind() {
            "generic_type" => t.child_by_field_name("type")?,
            "reference_type" => return self.impl_target(t.child_by_field_name("type")?, generics),
            _ => t,
        };
        let segs: Vec<String> = self
            .text(t)
            .replace(char::is_whitespace, "")
            .split("::")
            .map(String::from)
            .collect();
        match t.kind() {
            "type_identifier" | "primitive_type" => {
                let name = &segs[0];
                if generics.contains(name) {
                    return None;
                }
                let local = self.declared.get(&self.module).and_then(|d| d.get(name));
                Some(match local {
                    Some(target) => target.clone(),
                    None => match prelude(name) {
                        Some(p) => p.to_string(),
                        None => format!("{}.{name}", self.module),
                    },
                })
            }
            "scoped_type_identifier" => Some(self.resolve(&segs)),
            _ => None,
        }
    }

    pub(super) fn implementation(&mut self, n: Node) {
        let m = self.module.clone();
        let generics: BTreeSet<String> = n
            .child_by_field_name("type_parameters")
            .map(|tp| {
                named(tp)
                    .into_iter()
                    .filter_map(|p| {
                        p.child_by_field_name("name")
                            .or_else(|| named(p).into_iter().next())
                            .map(|x| self.text(x).to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let Some(t) = n.child_by_field_name("type") else {
            return;
        };
        let trait_ = n.child_by_field_name("trait");
        let target = self
            .impl_target(t, &generics)
            .or_else(|| self.impl_target(trait_?, &generics));
        let Some(target) = target else { return };
        if let Some(tr) = trait_ {
            let x = self.ty(tr);
            self.ir.implements.push((target.clone(), m.clone(), x));
        }
        self.new_scope(&target, ScopeKind::Class, Some(&m));
        let me = self.ty(t);
        let vis = if trait_.is_some() {
            Some("public")
        } else {
            None
        };
        if let Some(body) = n.child_by_field_name("body") {
            let saved = self.self_ty.replace(me);
            self.members(body, &target, vis.unwrap_or("private"));
            self.self_ty = saved;
        }
    }

    /// The methods and constants of a trait or `impl`; `vis` for those that declare none.
    pub(super) fn members(&mut self, body: Node, cls: &str, vis: &'static str) {
        let m = self.module.clone();
        let mut attrs: Vec<Node> = vec![];
        for item in named(body) {
            match item.kind() {
                "attribute_item" => {
                    attrs.push(item);
                    continue;
                }
                "function_item" | "function_signature_item" => {
                    let name = self.field(item, "name").unwrap_or_default();
                    let sym = format!("{cls}.{name}");
                    let own = self.visibility(item);
                    let v = if own == "private" { vis } else { own };
                    self.function(
                        item,
                        FnSpec {
                            sym: &sym,
                            kind: "method",
                            cls: Some(cls),
                            member: cls,
                            attrs: &attrs,
                            vis: v,
                        },
                    );
                }
                "const_item" => {
                    let name = self.field(item, "name").unwrap_or_default();
                    let sym = format!("{cls}.{name}");
                    self.variable(item, &sym, "constant", cls);
                }
                "macro_invocation" => self.walk(item),
                _ => {}
            }
            attrs.clear();
        }
        let _ = m;
    }

    /// Types as the linker reads annotations: references, `Box`, `Rc` and `Arc` are the type
    /// they hold, since methods are called through them.
    pub(super) fn ty(&mut self, t: Node) -> Expr {
        match t.kind() {
            "type_identifier" | "identifier" => {
                let name = self.text(t).to_string();
                self.mention(&name);
                if name == "Self" {
                    return self.self_ty.clone().unwrap_or(Expr::Name(name));
                }
                self.uses(&name, false);
                Expr::Name(name)
            }
            "primitive_type" => Expr::Name(self.text(t).into()),
            "scoped_type_identifier" | "scoped_identifier" => self.path(t),
            "generic_type" => {
                let Some(inner) = t.child_by_field_name("type") else {
                    return Expr::Unknown;
                };
                let base = self.ty(inner);
                let args: Vec<Node> = t
                    .child_by_field_name("type_arguments")
                    .map(|a| {
                        named(a)
                            .into_iter()
                            .filter(|x| !matches!(x.kind(), "lifetime" | "type_binding"))
                            .collect()
                    })
                    .unwrap_or_default();
                let held =
                    matches!(&base, Expr::Name(n) if matches!(n.as_str(), "Box" | "Rc" | "Arc"));
                if held && let Some(first) = args.first() {
                    return self.ty(*first);
                }
                let args = args.into_iter().map(|a| self.ty(a)).collect();
                Expr::Sub(Box::new(base), Box::new(Expr::List(args)))
            }
            "reference_type" | "pointer_type" => t
                .child_by_field_name("type")
                .map_or(Expr::Unknown, |x| self.ty(x)),
            "dynamic_type" | "abstract_type" => t
                .child_by_field_name("trait")
                .map_or(Expr::Unknown, |x| self.ty(x)),
            "bounded_type" => named(t)
                .into_iter()
                .find(|x| x.kind() != "lifetime")
                .map_or(Expr::Unknown, |x| self.ty(x)),
            "generic_type_with_turbofish" => self.path(t),
            _ => {
                self.walk_types(t);
                Expr::Unknown
            }
        }
    }

    /// The names inside a type that is not one the linker reads (a tuple, an array, a closure's).
    pub(super) fn walk_types(&mut self, t: Node) {
        for c in named(t) {
            match c.kind() {
                "type_identifier" | "scoped_type_identifier" | "generic_type" => {
                    self.ty(c);
                }
                _ => self.walk_types(c),
            }
        }
    }
}
