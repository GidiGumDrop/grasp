//! Go tree -> grasp IR.

use crate::parse::{Kind, Node};
use grasp_ir::{
    Access, ArgKey, Binding, Body, Call, Catch, Compare, Def, Flow, Func, Import, Ir, Names,
    Numbered, Param, Raise, Ref, ScopeKind, Sym, Test, VarKind, Want, canonical_path, is_generated,
};
use grasp_syntax::tree::{Field, Sites};
use grasp_syntax::{Nested, hex8, quote, unescape};
use sha2::{Digest, Sha256};

mod calls;
mod flows;
mod mentions;
mod types;

type Expr = grasp_ir::Expr<Sym>;

fn unquote(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .or_else(|| s.strip_prefix('`').and_then(|r| r.strip_suffix('`')))
        .unwrap_or(s)
}

fn go_vis(name: &str) -> &'static str {
    if name.chars().next().is_some_and(char::is_uppercase) {
        "public"
    } else {
        "package"
    }
}

fn parse_int(raw: &str) -> Option<i128> {
    let s = raw.replace('_', "");
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()
    } else if let Some(b) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        i128::from_str_radix(b, 2).ok()
    } else if let Some(o) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        i128::from_str_radix(o, 8).ok()
    } else if s.len() > 1 && s.starts_with('0') {
        // `0644` is octal too.
        i128::from_str_radix(&s, 8).ok()
    } else {
        s.parse::<i128>().ok()
    }
}

fn recv_type_name(mut n: Node<'_>) -> Option<&str> {
    loop {
        match n.kind() {
            Kind::Pointer => {
                n = n.first()?;
            }
            Kind::GenericType => {
                n = n.get(Field::Type)?;
            }
            Kind::TypeIdentifier | Kind::QualifiedType => return Some(n.text()),
            _ => return n.first().and_then(recv_type_name),
        }
    }
}

pub(crate) struct Walk {
    want: Want,
    ir: Ir<Sym>,
    names: Names,
    module: Sym,
    /// The scope of the file, which has its imports: a package has several files.
    file: Sym,
    scope: Sym,
    /// Where names are looked up: also a function without a name has a scope of its own.
    look: Sym,
    owner: Sym,
    sites: Sites,
    nested: Nested,
    /// The names that have a `testing` type here.
    testers: Vec<String>,
    asserts: (u32, u32),
    skipped: bool,
}

impl Walk {
    /// Reads the tree into the empty `file`.
    pub fn run(file: Numbered, src: &str, root: Node, want: Want) -> Numbered {
        let Numbered { ir, mut names } = file;
        let module = ir.module;
        let file = names.join(module, ':', &ir.path);
        let mut w = Walk {
            want,
            ir,
            names,
            module,
            file,
            scope: file,
            look: file,
            owner: module,
            sites: Sites::default(),
            nested: Default::default(),
            testers: vec![],
            asserts: (0, 0),
            skipped: false,
        };
        w.ir.generated = want.has(Want::GENERATED) && is_generated(src.as_bytes());
        w.ir.new_scope(module, ScopeKind::Module, None);
        w.ir.new_scope(file, ScopeKind::Function, Some(module));
        w.visit(root);
        let (ir, names) = (w.ir, w.names);
        Numbered { ir, names }
    }

    fn at(&self, line: u32, site: u32) -> String {
        format!("at({},{line},{site})", quote(&self.ir.path))
    }

    fn local(&self, name: &str) -> String {
        format!("local({},{})", quote(&self.names[self.owner]), quote(name))
    }

    /// Record that `n` defines `name` in a scope, and give its symbol.
    fn def(&mut self, n: Node, name: &str, kind: &'static str, scope: Sym) -> Sym {
        let sym = self.names.join(scope, '.', name);
        self.ir.defs.push(Def {
            sym,
            kind,
            line: n.line(),
            scope,
        });
        self.ir.visibility.push((sym, go_vis(name)));
        sym
    }

    /// The same for what the scope's other code can name.
    fn declare(&mut self, n: Node, name: &str, kind: &'static str, scope: Sym) -> Sym {
        let sym = self.def(n, name, kind, scope);
        let name = self.names.get(name);
        self.ir.bind(scope, name, Binding::Def(sym));
        sym
    }

    /// An expression's value, as the linker evaluates it. One made as `T{}`, `new(T)` or
    /// `x.(T)` is as if a call of the type gave it.
    fn expr(&mut self, n: Node) -> Expr {
        let x = Nested::down(self, |w| &w.nested, |w| w.value(n));
        x.unwrap_or(Expr::Unknown)
    }

    fn made(&mut self, n: Node, ty: Node) -> Expr {
        let ty = self.ty(ty);
        Expr::Call(Box::new(ty), self.sites.of(n), n.line())
    }

    fn value(&mut self, n: Node) -> Expr {
        match n.kind() {
            Kind::Identifier | Kind::TypeIdentifier | Kind::FieldIdentifier => {
                Expr::Name(self.names.get(n.text()))
            }
            Kind::Selector => match (n.get(Field::Value), n.get(Field::Field)) {
                (Some(o), Some(f)) => Expr::Attr(Box::new(self.expr(o)), self.names.get(f.text())),
                _ => Expr::Unknown,
            },
            Kind::Call => {
                let Some(f) = n.get(Field::Function) else {
                    return Expr::Unknown;
                };
                let first = n.get(Field::Arguments).and_then(Node::first);
                if let (Some(ty), "new") = (first, f.text()) {
                    return self.made(n, ty);
                }
                let f = self.expr(f);
                Expr::Call(Box::new(f), self.sites.of(n), n.line())
            }
            Kind::Composite => match n.get(Field::Type) {
                Some(ty) => self.made(n, ty),
                None => Expr::Unknown,
            },
            Kind::TypeAssertion => match n.last() {
                Some(ty) => self.made(n, ty),
                None => Expr::Unknown,
            },
            Kind::Parenthesized => n.first().map_or(Expr::Unknown, |x| self.expr(x)),
            Kind::Str => {
                let text = unquote(n.text());
                let raw = n.text().starts_with('`');
                let text = if raw { text.into() } else { unescape(text) };
                Expr::Str(grasp_ir::PyStr::from_utf8(&text))
            }
            Kind::Int => parse_int(n.text()).map_or(Expr::Unknown, Expr::Int),
            Kind::Other => match (n.text(), n.first()) {
                ("true", _) => Expr::Int(1),
                ("false", _) => Expr::Int(0),
                ("nil", _) => Expr::None,
                (t, Some(x)) if t.starts_with(['&', '*']) => self.expr(x),
                (t, Some(x)) if t.starts_with('-') => match self.expr(x) {
                    Expr::Int(i) => Expr::Int(-i),
                    _ => Expr::Unknown,
                },
                _ => Expr::Unknown,
            },
            _ => Expr::Unknown,
        }
    }

    fn visit(&mut self, n: Node) {
        grasp_syntax::deep(|| self.node(n));
    }

    fn children(&mut self, n: Node) {
        for k in n.children() {
            self.visit(k);
        }
    }

    fn node(&mut self, n: Node) {
        match n.kind() {
            Kind::Import => self.import_spec(n),
            Kind::TypeSpec => self.type_spec(n),
            Kind::Function => self.func_decl(n, None),
            Kind::Method => self.method_decl(n),
            Kind::ConstSpec => self.val_spec(n, "constant"),
            Kind::VarSpec => self.val_spec(n, "variable"),
            Kind::If => self.if_stmt(n),
            Kind::Return => self.ret_stmt(n),
            Kind::ExpressionStatement => self.expr_stmt(n),
            Kind::Call => self.call(n),
            Kind::Assign => self.assign(n),
            Kind::Range => self.range(n),
            Kind::Composite => self.composite(n),
            Kind::FuncLiteral => self.literal(n),
            Kind::NotEqual | Kind::Compare => self.comparison(n),
            Kind::Identifier | Kind::Selector => self.mention(n),
            _ => self.children(n),
        }
    }

    fn import_spec(&mut self, n: Node) {
        let Some(p) = n.get(Field::Path) else {
            return;
        };
        let path = unquote(p.text());
        let own = types::package_name(path);
        let local = n.get(Field::Name).map_or(own, Node::text);
        let (target, local) = (self.names.get(path), self.names.get(local));
        self.ir.mentioned.insert(local);
        self.ir.names.insert(local);
        self.ir.bind(self.file, local, Binding::Import(target));
        self.ir.imports.push(Import {
            target,
            line: n.line(),
            nested: false,
            local,
            source: target,
            module: None,
        });
    }

    fn method_decl(&mut self, n: Node) {
        let recv = n
            .get(Field::Left)
            .and_then(Node::first)
            .and_then(|p| p.get(Field::Type))
            .and_then(recv_type_name);
        self.func_decl(n, recv);
    }

    /// The parameters of `n`, bound where names are looked up; those of `of`, if it has a name.
    fn params(&mut self, n: Node, of: Option<Sym>) -> Vec<Param<Sym>> {
        let mut params = vec![];
        for p in n
            .get(Field::Parameters)
            .into_iter()
            .flat_map(Node::children)
        {
            let ty = p.get(Field::Type);
            let ann = ty.map(|t| self.ty(t));
            let many = ty.is_some_and(|t| {
                let before = p.text().get(..(t.start() - p.start()) as usize);
                before.is_some_and(|b| b.ends_with("..."))
            });
            let tests = ty.is_some_and(|t| t.text().contains("testing."));
            for x in p.children().filter(|c| c.is(Field::Name)) {
                if tests {
                    self.testers.push(x.text().to_string());
                }
                if let (Some(sym), true) = (of, self.want.has(Want::FLOW)) {
                    let (of, i) = (quote(&self.names[sym]), params.len());
                    self.ir.flows.push(Flow {
                        from: format!("param({of},{i})"),
                        to: format!("local({of},{})", quote(x.text())),
                        kind: "copy",
                    });
                }
                let to = Binding::Param {
                    sym: self.names.join(of.unwrap_or(self.owner), '.', x.text()),
                    ann: ann.clone().filter(|_| !many),
                    outer: self.file,
                    role: None,
                };
                let name = self.names.get(x.text());
                self.ir.bind(self.look, name, to);
                if let (Some(of), Some(ann)) = (of, &ann) {
                    self.refer_as(of, x, "param", Some(name), ann.clone());
                }
                params.push(Param {
                    name,
                    ann: ann.clone(),
                    role: many.then_some("*"),
                    has_default: false,
                });
            }
        }
        params
    }

    fn func_decl(&mut self, n: Node, recv: Option<&str>) {
        let Some(name) = n.get(Field::Name).map(Node::text) else {
            return;
        };
        let cls = recv.map(|r| self.names.join(self.module, '.', r));
        if let Some(cls) = cls {
            // The type may be in another file of the package.
            self.ir.new_scope(cls, ScopeKind::Class, Some(self.file));
        }
        let kind = if cls.is_some() { "method" } else { "function" };
        let sym = self.declare(n, name, kind, cls.unwrap_or(self.module));
        self.ir.new_scope(sym, ScopeKind::Function, Some(self.file));
        let look = std::mem::replace(&mut self.look, sym);
        let me = n.get(Field::Left).and_then(Node::first);
        if let Some(me) = me
            && let (Some(name), Some(ty)) = (me.get(Field::Name), me.get(Field::Type))
        {
            let ty = self.ty(ty);
            let own = self.names.join(sym, '.', name.text());
            self.bind_var(sym, name.text(), own, Expr::Absent, Some(ty));
        }
        let params = self.params(n, Some(sym));
        let result = n.get(Field::Result);
        let ret = result.map(|t| self.result(t));
        if let Some(ret) = &ret {
            self.refer_as(sym, n, "header", None, ret.clone());
        }
        for p in result.into_iter().flat_map(Node::children) {
            // `(n int, err error)`: what the body sets them to is given.
            for x in p.children().filter(|c| c.is(Field::Name)) {
                let ty = p.get(Field::Type).map(|t| self.ty(t));
                let own = self.names.join(sym, '.', x.text());
                self.bind_var(sym, x.text(), own, Expr::Absent, ty);
                if self.want.has(Want::FLOW) {
                    let of = quote(&self.names[sym]);
                    self.ir.flows.push(Flow {
                        from: format!("local({of},{})", quote(x.text())),
                        to: format!("ret({of})"),
                        kind: "copy",
                    });
                }
            }
        }
        let func = Func {
            params,
            scope: self.file,
            cls,
            ret,
            prop: false,
        };
        self.ir.funcs.insert(sym, func);
        self.func_body(n, sym, name, recv.is_none());
        self.look = look;
    }

    /// A function that is a value: its names are its own, what it does its owner does.
    fn literal(&mut self, n: Node) {
        let look = self.names.join(self.look, ':', &n.start().to_string());
        self.ir
            .new_scope(look, ScopeKind::Function, Some(self.look));
        let outer = std::mem::replace(&mut self.look, look);
        self.params(n, None);
        if let Some(body) = n.get(Field::Body) {
            self.visit(body);
        }
        self.look = outer;
    }

    fn func_body(&mut self, n: Node, sym: Sym, nm: &str, no_recv: bool) {
        // `TestMain` runs the tests and is none.
        let is_test = no_recv
            && nm != "TestMain"
            && self.ir.path.ends_with("_test.go")
            && nm.strip_prefix("Test").is_some_and(|rest| {
                rest.is_empty() || rest.chars().next().is_some_and(|c| !c.is_lowercase())
            });
        let prev = (
            std::mem::replace(&mut self.scope, sym),
            std::mem::replace(&mut self.owner, sym),
            std::mem::take(&mut self.asserts),
            std::mem::take(&mut self.skipped),
        );
        if let Some(body) = n.get(Field::Body) {
            let text = body.text();
            if self.want.has(Want::BODIES) {
                let digest = Sha256::digest(text.as_bytes());
                let hash = hex8(&digest);
                let size = text.lines().count() as u32;
                self.ir.bodies.push(Body { sym, hash, size });
            }
            let body_want = Want::CALLS
                | Want::ARGS
                | Want::RAISES
                | Want::CATCHES
                | Want::PROPAGATES
                | Want::DYNAMIC
                | Want::DISCARDED
                | Want::FLOW
                | Want::ROUTES
                | Want::REQUESTS
                | Want::TESTS
                | Want::SKIPPED
                | Want::REFS
                | Want::ACCESS
                | Want::COMPARES
                | Want::LINK;
            if self.want.0 & body_want != 0 {
                self.visit(body);
            }
        }
        let (asserts, skipped) = (self.asserts, self.skipped);
        (self.scope, self.owner, self.asserts, self.skipped) = prev;
        // `err.Error()` is an assertion only where there is a test to fail.
        let takes_test = n
            .get(Field::Parameters)
            .is_some_and(|ps| ps.text().contains("testing."));
        let helps = takes_test && asserts.0 + asserts.1 > 0;
        if (is_test || helps) && self.want.has(Want::TESTS) {
            self.ir.tests.push(Test {
                sym,
                collected: is_test,
                strong: asserts.0,
                weak: asserts.1,
            });
        }
        if is_test && skipped && self.want.has(Want::SKIPPED) {
            self.ir.skipped.push((sym, "skip"));
        }
    }
}
