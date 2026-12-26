//! What types say to the linker, and what is declared of them.

use super::*;

/// The name that a package of this path most likely has: that of `github.com/a/b/v2` is `b`, that
/// of `gopkg.in/yaml.v3` is `yaml`, and `go-` is no part of one.
pub(super) fn package_name(path: &str) -> &str {
    let is_version = |s: &str| {
        let digits = s.strip_prefix('v');
        digits.is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut parts = path.rsplit('/');
    let mut last = parts.next().unwrap_or(path);
    if is_version(last)
        && let Some(before) = parts.next()
    {
        last = before;
    }
    if let Some((name, version)) = last.rsplit_once('.')
        && is_version(version)
    {
        last = name;
    }
    let bare = last.strip_prefix("go-").or(last.strip_suffix("-go"));
    bare.unwrap_or(last)
}

impl Walk {
    /// The names in a type, a pointer's being those of what it points to. One that has none,
    /// such as `[]string`, is its own text.
    pub(super) fn ty(&mut self, n: Node) -> Expr {
        match n.kind() {
            Kind::Pointer => n.first().map_or(Expr::Unknown, |t| self.ty(t)),
            Kind::GenericType => n.get(Field::Type).map_or(Expr::Unknown, |t| self.ty(t)),
            Kind::Selector | Kind::Identifier => self.expr(n),
            Kind::QualifiedType => {
                let (package, name) = n.text().split_once('.').unwrap_or(("", n.text()));
                let package = Expr::Name(self.names.get(package.trim()));
                Expr::Attr(Box::new(package), self.names.get(name.trim()))
            }
            _ => {
                let words: Vec<&str> = n.text().split_whitespace().collect();
                Expr::Name(self.names.get(&words.join(" ")))
            }
        }
    }

    /// The type of what a function gives, or those of what it gives together.
    pub(super) fn result(&mut self, n: Node) -> Expr {
        let mut all = vec![];
        for p in n.children().filter(|p| p.kind() == Kind::Parameter) {
            if let Some(t) = p.get(Field::Type) {
                let ty = self.ty(t);
                let names = p.children().filter(|c| c.is(Field::Name)).count();
                all.extend(std::iter::repeat_n(ty, names.max(1)));
            }
        }
        match all.len() {
            0 => self.ty(n),
            1 => all.remove(0),
            _ => Expr::List(all),
        }
    }

    pub(super) fn type_spec(&mut self, n: Node) {
        let Some(name) = n.get(Field::Name) else {
            return;
        };
        let ty = n.get(Field::Type);
        let kind = match ty.map(|t| t.kind()) {
            Some(Kind::Struct) => "struct",
            Some(Kind::Interface) => "interface",
            _ => "type",
        };
        let between = ty.and_then(|t| {
            let at = (name.end() - n.start()) as usize..(t.start() - n.start()) as usize;
            n.text().get(at)
        });
        if let (Some(ty), true) = (ty, between.is_some_and(|t| t.trim_end().ends_with('='))) {
            // `type A = B` is another name for it.
            let sym = self.def(n, name.text(), "type", self.module);
            let value = self.ty(ty);
            self.bind_var(self.module, name.text(), sym, value, None);
            return;
        }
        let sym = self.declare(n, name.text(), kind, self.module);
        self.ir.new_scope(sym, ScopeKind::Class, Some(self.file));
        let mut embeds = vec![];
        for x in ty
            .into_iter()
            .filter(|_| kind != "type")
            .flat_map(Node::children)
        {
            match x.kind() {
                Kind::Signature => self.asked(x, sym),
                Kind::FieldDeclaration => embeds.extend(self.struct_field(x, sym)),
                // What an interface holds besides: another, or a choice of types.
                _ => {
                    let mut one = x.children();
                    if let (Some(t), None) = (one.next(), one.next())
                        && !x.text().starts_with('~')
                    {
                        embeds.push(self.ty(t));
                    }
                }
            }
        }
        self.ir.bases.insert(sym, (self.file, embeds));
    }

    /// A method that the interface `of` asks for.
    fn asked(&mut self, n: Node, of: Sym) {
        let Some(name) = n.get(Field::Name) else {
            return;
        };
        let sym = self.declare(n, name.text(), "method", of);
        self.ir.new_scope(sym, ScopeKind::Function, Some(self.file));
        let ret = n.get(Field::Result).map(|t| self.result(t));
        let look = std::mem::replace(&mut self.look, sym);
        let params = self.params(n, Some(sym));
        self.look = look;
        let func = Func {
            params,
            scope: self.file,
            cls: Some(of),
            ret,
            prop: false,
        };
        self.ir.funcs.insert(sym, func);
    }

    /// The fields that one line of a struct declares; the type, if it only embeds that.
    fn struct_field(&mut self, x: Node, sym: Sym) -> Option<Expr> {
        let t = x.get(Field::Type)?;
        let ty = self.ty(t);
        let names: Vec<&str> = x
            .children()
            .filter(|c| c.is(Field::Name))
            .map(Node::text)
            .collect();
        for name in &names {
            let field = self.def(x, name, "field", sym);
            let short = self.names.get(name);
            self.ir
                .field_types
                .push((sym, short, ty.clone(), self.file));
            self.bind_var(sym, name, field, Expr::Absent, Some(ty.clone()));
        }
        if !names.is_empty() {
            return None;
        }
        // An embedded type is a field of its own name.
        let own = t.text().trim_start_matches('*');
        let own = own.split('[').next().unwrap_or(own);
        let own = own.rsplit('.').next().unwrap_or(own).trim();
        let field = self.names.join(sym, '.', own);
        self.bind_var(sym, own, field, Expr::Absent, Some(ty.clone()));
        Some(ty)
    }

    /// Bind `name` in `scope` to a variable with this value or of this type.
    pub(super) fn bind_var(
        &mut self,
        scope: Sym,
        name: &str,
        sym: Sym,
        value: Expr,
        ann: Option<Expr>,
    ) {
        let to = Binding::Var {
            kind: VarKind::Var,
            sym,
            value,
            ann,
            scope: if scope == self.look { scope } else { self.file },
        };
        let name = self.names.get(name);
        self.ir.bind(scope, name, to);
    }

    /// The same for one of the function the walk is in.
    pub(super) fn bind_local(&mut self, name: &str, value: Expr, ann: Option<Expr>) {
        if name != "_" {
            let sym = self.names.join(self.owner, '.', name);
            self.bind_var(self.look, name, sym, value, ann);
        }
    }
}
