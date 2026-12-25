//! Go tree -> grasp IR.

use crate::parse::{Kind, Node};
use grasp_ir::{
    ArgKey, Binding, Body, Call, Catch, Def, Flow, Func, Import, Ir, Names, Numbered, Param, Raise,
    ScopeKind, Sym, Test, Want, canonical_path, is_generated,
};
use grasp_syntax::tree::{Field, Sites};
use grasp_syntax::{hex8, quote};
use sha2::{Digest, Sha256};

mod calls;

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
    owner: Sym,
    sites: Sites,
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
            owner: module,
            sites: Sites::default(),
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

    fn expr(&mut self, n: Node) -> Expr {
        match n.kind() {
            Kind::Identifier | Kind::TypeIdentifier | Kind::FieldIdentifier => {
                Expr::Name(self.names.get(n.text()))
            }
            Kind::Selector => match (n.get(Field::Value), n.get(Field::Field)) {
                (Some(o), Some(f)) => Expr::Attr(Box::new(self.expr(o)), self.names.get(f.text())),
                _ => Expr::Unknown,
            },
            Kind::Str => Expr::Str(grasp_ir::PyStr::from_utf8(unquote(n.text()))),
            Kind::Int => parse_int(n.text()).map_or(Expr::Unknown, Expr::Int),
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
            _ => self.children(n),
        }
    }

    fn import_spec(&mut self, n: Node) {
        let Some(p) = n.get(Field::Path) else {
            return;
        };
        let path = unquote(p.text());
        let last = path.rsplit('/').next().unwrap_or(path);
        let local = n.get(Field::Name).map_or(last, Node::text);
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

    fn type_spec(&mut self, n: Node) {
        let Some(name) = n.get(Field::Name).map(Node::text) else {
            return;
        };
        let ty = n.get(Field::Type);
        let kind = match ty.map(|t| t.kind()) {
            Some(Kind::Struct) => "struct",
            Some(Kind::Interface) => "interface",
            _ => "type",
        };
        let sym = self.declare(n, name, kind, self.module);
        if kind == "struct"
            && let Some(st) = ty
        {
            self.struct_fields(st, sym);
        }
    }

    fn struct_fields(&mut self, st: Node, sym: Sym) {
        self.ir.new_scope(sym, ScopeKind::Class, Some(self.file));
        for x in st.children() {
            let Some(ty) = x.get(Field::Type) else {
                continue;
            };
            let ty = self.names.get(ty.text());
            for name in x.children().filter(|c| c.is(Field::Name)) {
                self.def(x, name.text(), "field", sym);
                let field = (sym, self.names.get(name.text()), Expr::Name(ty), self.file);
                self.ir.field_types.push(field);
            }
        }
    }

    fn val_spec(&mut self, n: Node, kind: &'static str) {
        if self.scope == self.file {
            for name in n.children().filter(|c| c.is(Field::Name)) {
                self.declare(n, name.text(), kind, self.module);
            }
        }
        if let Some(val) = n.get(Field::Value) {
            self.visit(val);
        }
    }

    fn method_decl(&mut self, n: Node) {
        let recv = n
            .get(Field::Left)
            .and_then(Node::first)
            .and_then(|p| p.get(Field::Type))
            .and_then(recv_type_name);
        self.func_decl(n, recv);
    }

    fn params(&mut self, n: Node, sym: Sym) -> Vec<Param<Sym>> {
        let mut params = vec![];
        for p in n
            .get(Field::Parameters)
            .into_iter()
            .flat_map(Node::children)
        {
            let ann = p.get(Field::Type).map(|t| self.names.get(t.text()));
            for x in p.children().filter(|c| c.is(Field::Name)) {
                if self.want.has(Want::FLOW) {
                    let (of, i) = (quote(&self.names[sym]), params.len());
                    self.ir.flows.push(Flow {
                        from: format!("param({of},{i})"),
                        to: format!("local({of},{})", quote(x.text())),
                        kind: "copy",
                    });
                }
                params.push(Param {
                    name: self.names.get(x.text()),
                    ann: ann.map(Expr::Name),
                    role: None,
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
        let params = self.params(n, sym);
        let ret = n.get(Field::Result);
        let func = Func {
            params,
            scope: self.file,
            cls,
            ret: ret.map(|t| Expr::Name(self.names.get(t.text()))),
            prop: false,
        };
        self.ir.funcs.insert(sym, func);
        self.func_body(n, sym, name, recv.is_none());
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
                | Want::SKIPPED;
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
