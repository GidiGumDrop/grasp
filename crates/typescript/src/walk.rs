//! TypeScript/JavaScript tree -> grasp IR.

use grasp_ir::{
    Access, ArgKey, Binding, Body, Call, Catch, Compare, Def, Flow, Func, Import, Ir, Names,
    Numbered, Param, Raise, ScopeKind, Sym, Test, Want, canonical_path, is_generated,
};
use grasp_syntax::tree::{Field, Sites};
use grasp_syntax::{hex8, quote};
use sha2::{Digest, Sha256};

use crate::parse::{Kind, Node};

mod calls;
mod imports;

type Expr = grasp_ir::Expr<Sym>;

fn unquote(s: &str) -> &str {
    s.strip_prefix('"')
        .and_then(|r| r.strip_suffix('"'))
        .or_else(|| s.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')))
        .or_else(|| s.strip_prefix('`').and_then(|r| r.strip_suffix('`')))
        .unwrap_or(s)
}

fn http_method(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "get" => Some("get"),
        "post" => Some("post"),
        "put" => Some("put"),
        "patch" => Some("patch"),
        "delete" => Some("delete"),
        _ => None,
    }
}

fn resolve_module(from_path: &str, spec: &str) -> String {
    if !spec.starts_with('.') {
        return spec.to_string();
    }
    let mut parts: Vec<&str> = from_path.split('/').collect();
    parts.pop();
    for seg in spec.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    crate::module_name(&parts.join("/"))
}

pub(crate) struct Walk {
    want: Want,
    ir: Ir<Sym>,
    names: Names,
    module: Sym,
    scope: Sym,
    owner: Sym,
    exported: bool,
    /// In what is assigned to an `only` of one's own.
    defines_only: bool,
    sites: Sites,
}

impl Walk {
    /// Reads the tree into the empty `file`.
    pub fn run(file: Numbered, src: &str, root: Node, want: Want) -> Numbered {
        let Numbered { ir, names } = file;
        let module = ir.module;
        let mut w = Walk {
            want,
            ir,
            names,
            module,
            scope: module,
            owner: module,
            exported: false,
            defines_only: false,
            sites: Sites::default(),
        };
        w.ir.generated = want.has(Want::GENERATED) && is_generated(src.as_bytes());
        w.ir.new_scope(module, ScopeKind::Module, None);
        w.visit(root);
        let (ir, names) = (w.ir, w.names);
        Numbered { ir, names }
    }

    fn vis(&self) -> &'static str {
        if self.exported { "public" } else { "private" }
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
        self.ir.visibility.push((sym, self.vis()));
        sym
    }

    /// The same for what other code can name, defined where the walk is.
    fn declare(&mut self, n: Node, name: &str, kind: &'static str) -> Sym {
        let sym = self.def(n, name, kind, self.scope);
        let name = self.names.get(name);
        self.ir.bind(self.scope, name, Binding::Def(sym));
        sym
    }

    fn ty_expr(&mut self, n: Node) -> Expr {
        if self.want.has(Want::DYNAMIC) {
            self.scan_any(n);
        }
        Expr::Name(self.names.get(n.text()))
    }

    fn scan_any(&mut self, n: Node) {
        if n.kind() == Kind::Any {
            self.ir.dynamic.push((n.line(), 0, "any"));
        }
        for k in n.children() {
            self.scan_any(k);
        }
    }

    fn expr(&mut self, n: Node) -> Expr {
        match n.kind() {
            Kind::Identifier => Expr::Name(self.names.get(n.text())),
            Kind::Access => match (n.get(Field::Value), n.get(Field::Field)) {
                (Some(o), Some(p)) => Expr::Attr(Box::new(self.expr(o)), self.names.get(p.text())),
                _ => Expr::Unknown,
            },
            // With a value in it, it is no constant.
            Kind::Template if n.first().is_some() => {
                Expr::FStr(n.children().map(|k| self.expr(k)).collect())
            }
            Kind::Str | Kind::Template => Expr::Str(grasp_ir::PyStr::from_utf8(unquote(n.text()))),
            Kind::Number => calls::parse_int(n.text()).map_or(Expr::Unknown, Expr::Int),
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
            Kind::Export => self.export(n),
            Kind::Import => self.import(n),
            Kind::Function => self.function(n, "function"),
            Kind::Method => self.function(n, "method"),
            Kind::Class => self.class(n, "class"),
            Kind::Interface => self.class(n, "interface"),
            Kind::TypeAlias => self.simple_def(n, "type"),
            Kind::Enum => self.enum_decl(n),
            Kind::Variable => self.var_decl(n),
            Kind::Assign => self.assign_expr(n),
            Kind::Throw => self.throw_stmt(n),
            Kind::Catch => self.catch_clause(n),
            Kind::ExpressionStatement => {
                if self.want.has(Want::DISCARDED)
                    && let Some(call) = n.first().filter(|c| c.kind() == Kind::Call)
                {
                    let site = self.sites.of(call);
                    self.ir.discarded.push((call.line(), site));
                }
                self.children(n);
            }
            Kind::Await => {
                if self.want.has(Want::ASYNC)
                    && let Some(call) = n.first().filter(|c| c.kind() == Kind::Call)
                {
                    let place = (call.line(), self.sites.of(call));
                    self.ir.awaited.push(place);
                }
                self.children(n);
            }
            Kind::Call => self.call(n),
            Kind::New => self.new_expr(n),
            Kind::Access => self.member_expr(n),
            Kind::Compare => self.comparison(n),
            Kind::Return => self.ret_stmt(n),
            Kind::Any if self.want.has(Want::DYNAMIC) => {
                self.ir.dynamic.push((n.line(), 0, "any"));
            }
            _ => self.children(n),
        }
    }

    fn simple_def(&mut self, n: Node, kind: &'static str) {
        let Some(name) = n.get(Field::Name).map(Node::text) else {
            return;
        };
        self.declare(n, name, kind);
    }

    fn enum_decl(&mut self, n: Node) {
        let Some(name) = n.get(Field::Name).map(Node::text) else {
            return;
        };
        let sym = self.declare(n, name, "enum");
        for k in n.children().filter(|k| k.kind() == Kind::EnumMember) {
            self.def(k, k.text(), "variant", sym);
        }
    }

    fn class(&mut self, n: Node, kind: &'static str) {
        let Some(name) = n.get(Field::Name).map(Node::text) else {
            return;
        };
        let sym = self.declare(n, name, kind);
        self.ir.new_scope(sym, ScopeKind::Class, Some(self.scope));
        let bases = self.class_heritage(n, sym);
        if !bases.is_empty() {
            self.ir.bases.insert(sym, (self.scope, bases));
        }
        let prev = (
            std::mem::replace(&mut self.scope, sym),
            std::mem::replace(&mut self.owner, sym),
            std::mem::replace(&mut self.exported, false),
        );
        if let Some(body) = n.get(Field::Body) {
            for m in body.children() {
                if m.kind() == Kind::Member
                    && let Some(fnm) = m.get(Field::Name)
                {
                    self.def(m, fnm.text(), "field", sym);
                    if let Some(ty) = m.get(Field::Type) {
                        let te = self.ty_expr(ty);
                        let field = (sym, self.names.get(fnm.text()), te, self.module);
                        self.ir.field_types.push(field);
                    }
                    if let Some(val) = m.get(Field::Value) {
                        self.visit(val);
                    }
                } else {
                    self.visit(m);
                }
            }
        }
        (self.scope, self.owner, self.exported) = prev;
    }

    fn function(&mut self, n: Node, kind: &'static str) {
        let Some(name) = n.get(Field::Name).map(Node::text) else {
            return;
        };
        let sym = self.declare(n, name, kind);
        self.function_as(sym, n, kind);
    }

    /// What the function `n`, declared as `sym`, takes, gives and does.
    fn function_as(&mut self, sym: Sym, n: Node, kind: &'static str) {
        let parent = self.scope;
        if calls::is_async(n) {
            self.ir.asyncs.push(sym);
        }
        self.ir.new_scope(sym, ScopeKind::Function, Some(parent));
        let mut params = vec![];
        if let Some(ps) = n.get(Field::Parameters) {
            for (i, p) in ps.children().enumerate() {
                let Some(pname) = p.get(Field::Name).map(Node::text) else {
                    continue;
                };
                let ann = p.get(Field::Type).map(|t| self.ty_expr(t));
                let has_default =
                    p.kind() == Kind::OptionalParameter || p.get(Field::Value).is_some();
                params.push(Param {
                    name: self.names.get(pname),
                    ann,
                    role: None,
                    has_default,
                });
                if self.want.has(Want::FLOW) {
                    self.ir.flows.push(Flow {
                        from: format!("param({},{i})", quote(&self.names[sym])),
                        to: format!("local({},{})", quote(&self.names[sym]), quote(pname)),
                        kind: "copy",
                    });
                }
            }
        }
        // `x => ..`
        let bare = n.first().filter(|p| {
            let alone = n.kind() == Kind::Arrow && n.get(Field::Parameters).is_none();
            alone && p.kind() == Kind::Identifier && !p.is(Field::Body)
        });
        params.extend(bare.map(|p| Param {
            name: self.names.get(p.text()),
            ann: None,
            role: None,
            has_default: false,
        }));
        let ret = n.get(Field::Result).map(|t| self.ty_expr(t));
        let func = Func {
            params,
            scope: parent,
            cls: (kind == "method").then_some(parent),
            ret,
            prop: false,
        };
        self.ir.funcs.insert(sym, func);
        let prev = (
            std::mem::replace(&mut self.scope, sym),
            std::mem::replace(&mut self.owner, sym),
        );
        if let Some(body) = n.get(Field::Body) {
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
            if self.want.has(Want::FLOW) && body.kind() != Kind::Block {
                let dst = format!("ret({})", quote(&self.names[sym]));
                let srcs = self.flow_sources(body);
                grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
            }
            if self.want.0
                & (Want::AST_MASK & !(Want::DEFS | Want::IMPORTS | Want::BASES | Want::PARAMS))
                != 0
            {
                self.visit(body);
            }
        }
        (self.scope, self.owner) = prev;
    }

    fn var_decl(&mut self, n: Node) {
        if let Some(nm) = n.get(Field::Name)
            && nm.kind() == Kind::Identifier
        {
            let function = n
                .get(Field::Value)
                .filter(|v| matches!(v.kind(), Kind::Arrow | Kind::FunctionExpression));
            if self.scope == self.module
                && let Some(function) = function
            {
                // `const f = () => ..` declares a function as much as `function f` does.
                let sym = self.declare(n, nm.text(), "function");
                if let Some(ty) = n.get(Field::Type) {
                    self.visit(ty);
                }
                return self.function_as(sym, function, "function");
            }
            if self.scope == self.module {
                self.declare(n, nm.text(), "variable");
            }
            if let Some(val) = n.get(Field::Value)
                && self.want.has(Want::FLOW)
            {
                let dst = self.local(nm.text());
                let srcs = self.flow_sources(val);
                grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
            }
        }
        if let Some(ty) = n.get(Field::Type) {
            self.visit(ty);
        }
        if let Some(val) = n.get(Field::Value) {
            self.visit(val);
        }
    }

    fn ret_stmt(&mut self, n: Node) {
        if self.want.has(Want::FLOW)
            && let Some(v) = n.first()
        {
            let dst = format!("ret({})", quote(&self.names[self.owner]));
            let srcs = self.flow_sources(v);
            grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
        }
        self.children(n);
    }

    fn throw_stmt(&mut self, n: Node) {
        if self.want.has(Want::RAISES) {
            let e = n.first().map_or(Expr::Unknown, |x| self.expr(x));
            self.ir.raises.push(Raise {
                owner: self.owner,
                line: n.line(),
                in_handler: false,
                expr: e,
                scope: self.scope,
            });
        }
        self.children(n);
    }

    fn catch_clause(&mut self, n: Node) {
        if self.want.has(Want::CATCHES) {
            let how = n.get(Field::Body).map_or("handles", calls::catch_how);
            self.ir.catches.push(Catch {
                owner: self.owner,
                line: n.line(),
                expr: Expr::Name(self.names.get("Error")),
                scope: self.scope,
                how,
            });
        }
        self.children(n);
    }
}
