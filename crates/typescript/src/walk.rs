//! TypeScript/JavaScript tree -> grasp IR.

use grasp_ir::{
    Access, ArgKey, Binding, Body, Call, Catch, Compare, Def, Element, Func, Import, Ir, Names,
    Numbered, Param, Raise, Ref, ScopeKind, Sym, Test, VarKind, Want, canonical_path, is_generated,
};
use grasp_syntax::tree::{Field, Sites};
use grasp_syntax::{Nested, hex8, quote, unescape};
use sha2::{Digest, Sha256};

use crate::parse::{Kind, Node};

mod calls;
mod classes;
mod elements;
mod flows;
mod imports;
mod scopes;
mod types;

use scopes::Place;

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
    at: Place,
    /// In what is assigned to an `only` of one's own.
    defines_only: bool,
    /// What the `describe` around says of the tests in it: `only` or `skip`.
    marked: Option<&'static str>,
    /// What is exported in another place than it is defined.
    exports: Vec<Sym>,
    /// Functions and methods seen without a body, which others may have.
    signatures: Vec<(Sym, u32, Sym, &'static str, &'static str)>,
    sites: Sites,
    nested: Nested,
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
            at: Place {
                scope: module,
                look: module,
                owner: module,
                top: true,
                exported: false,
                ctx: "body",
                param: None,
            },
            defines_only: false,
            marked: None,
            exports: vec![],
            signatures: vec![],
            sites: Sites::default(),
            nested: Default::default(),
        };
        w.ir.generated = want.has(Want::GENERATED) && is_generated(src.as_bytes());
        w.ir.new_scope(module, ScopeKind::Module, None);
        w.number(root);
        w.visit(root);
        w.finish();
        let (ir, names) = (w.ir, w.names);
        Numbered { ir, names }
    }

    /// Numbers what facts tell apart by a number. The walk meets it in an order that depends on
    /// what the rules ask for, and with `--base` they can ask for something else of each revision.
    fn number(&mut self, root: Node) {
        for n in root.all() {
            if matches!(n.kind(), Kind::Call | Kind::New) {
                self.sites.of(n);
            }
        }
        // After all calls, so that one element more changes the number of none.
        if self.want.has(Want::ELEMENTS) {
            for n in root.all().filter(|n| n.kind() == Kind::Element) {
                self.sites.of(n);
            }
        }
    }

    /// What only the whole file says: which names it exports, and which have no body in it.
    fn finish(&mut self) {
        for (sym, line, scope, kind, vis) in std::mem::take(&mut self.signatures) {
            if !self.ir.defs.iter().any(|d| d.sym == sym) {
                self.ir.defs.push(Def {
                    sym,
                    kind,
                    line,
                    scope,
                });
                self.ir.visibility.push((sym, vis));
            }
        }
        for (sym, vis) in &mut self.ir.visibility {
            if self.exports.contains(sym) {
                *vis = "public";
            }
        }
    }

    fn vis(&self) -> &'static str {
        if self.at.exported {
            "public"
        } else {
            "private"
        }
    }

    fn place(&self, line: u32, site: u32) -> String {
        format!("at({},{line},{site})", quote(&self.ir.path))
    }

    fn local(&self, name: &str) -> String {
        format!(
            "local({},{})",
            quote(&self.names[self.at.owner]),
            quote(name)
        )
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
        sym
    }

    /// The same for one that is seen as far as it is exported.
    fn define(&mut self, n: Node, name: &str, kind: &'static str, scope: Sym) -> Sym {
        let sym = self.def(n, name, kind, scope);
        self.ir.visibility.push((sym, self.vis()));
        sym
    }

    /// The same for what other code can name, defined where the walk is.
    fn declare(&mut self, n: Node, name: &str, kind: &'static str) -> Sym {
        let sym = self.define(n, name, kind, self.at.scope);
        let name = self.names.get(name);
        self.ir.bind(self.at.look, name, Binding::Def(sym));
        sym
    }

    /// An expression's value, as the linker evaluates it.
    fn expr(&mut self, n: Node) -> Expr {
        let x = Nested::down(self, |w| &w.nested, |w| w.value(n));
        x.unwrap_or(Expr::Unknown)
    }

    fn all(&mut self, n: Node) -> Vec<Expr> {
        n.children().map(|k| self.expr(k)).collect()
    }

    fn value(&mut self, n: Node) -> Expr {
        match n.kind() {
            Kind::Identifier => Expr::Name(self.names.get(n.text())),
            Kind::Access => match (n.get(Field::Value), n.get(Field::Field)) {
                (Some(o), Some(p)) => Expr::Attr(Box::new(self.expr(o)), self.names.get(p.text())),
                _ => Expr::Unknown,
            },
            Kind::Call | Kind::New => match n.get(Field::Function) {
                Some(f) => {
                    let f = self.expr(f);
                    Expr::Call(Box::new(f), self.sites.of(n), n.line())
                }
                None => Expr::Unknown,
            },
            Kind::Await | Kind::Parenthesized | Kind::As => {
                n.first().map_or(Expr::Unknown, |x| self.expr(x))
            }
            // With a value in it, it is no constant.
            Kind::Template if n.first().is_some() => Expr::FStr(self.all(n)),
            Kind::Str | Kind::Template => {
                let text = unescape(unquote(n.text()));
                Expr::Str(grasp_ir::PyStr::from_utf8(&text))
            }
            Kind::Number => calls::parse_int(n.text()).map_or(Expr::Unknown, Expr::Int),
            Kind::Array => Expr::List(self.all(n)),
            Kind::Object => Expr::Dict(self.pairs(n)),
            Kind::Choice => Expr::Union(n.children().skip(1).map(|k| self.expr(k)).collect()),
            Kind::Binary if flows::either(n) => Expr::Union(self.all(n)),
            Kind::Other => self.word(n),
            _ => Expr::Unknown,
        }
    }

    /// `this`, a constant, or a value with something around it that leaves it as it is.
    fn word(&mut self, n: Node) -> Expr {
        match n.text() {
            word @ ("this" | "super") => Expr::Name(self.names.get(word)),
            "true" => Expr::Int(1),
            "false" => Expr::Int(0),
            "null" | "undefined" => Expr::None,
            text => match n.first() {
                // `a!`, `a satisfies A`
                Some(x) if x.start() == n.start() => {
                    let sole = n.children().skip(1).all(|k| k.is(Field::Type));
                    if sole && !text.ends_with("++") && !text.ends_with("--") {
                        self.expr(x)
                    } else {
                        Expr::Unknown
                    }
                }
                Some(x) if text.starts_with('-') && x.kind() == Kind::Number => {
                    let n = calls::parse_int(x.text());
                    n.map_or(Expr::Unknown, |i| Expr::Int(-i))
                }
                _ => Expr::Unknown,
            },
        }
    }

    /// The keys and values of an object. A key that is a name is as a string.
    fn pairs(&mut self, n: Node) -> Vec<(Option<Expr>, Expr)> {
        let key = |name: &str| Some(Expr::Str(grasp_ir::PyStr::from_utf8(unquote(name))));
        let mut out = vec![];
        for k in n.children() {
            let name = k.get(Field::Name).map_or("", Node::text);
            out.push(match k.kind() {
                Kind::Identifier => (key(k.text()), self.expr(k)),
                Kind::Pair if !name.starts_with('[') => {
                    let v = k.get(Field::Value);
                    (key(name), v.map_or(Expr::Unknown, |v| self.expr(v)))
                }
                Kind::Method if !name.starts_with('[') => (key(name), Expr::Unknown),
                _ => (None, Expr::Unknown),
            });
        }
        out
    }

    /// A mention of what `expr` names, by the function the walk is in.
    fn refer(&mut self, n: Node, expr: Expr) {
        self.refer_as(n, self.at.ctx, self.at.param, expr);
    }

    fn refer_as(&mut self, n: Node, ctx: &'static str, param: Option<Sym>, expr: Expr) {
        if self.want.has(Want::REFS) {
            let exprs = match expr {
                Expr::Union(all) => all,
                one => vec![one],
            };
            for expr in exprs {
                self.ir.refs.push(Ref {
                    owner: self.at.owner,
                    line: n.line(),
                    ctx,
                    param,
                    expr,
                    scope: self.at.look,
                });
            }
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
            Kind::ImportEquals => self.import_equals(n),
            Kind::Function => self.function(n),
            Kind::Method => self.method(n),
            Kind::Signature => self.signature(n),
            Kind::Arrow | Kind::FunctionExpression => self.closure(n),
            Kind::Class => self.class(n, "class"),
            Kind::Interface => self.class(n, "interface"),
            Kind::Member => self.type_field(n),
            Kind::TypeAlias => self.alias(n),
            Kind::Enum => self.enum_decl(n),
            Kind::Space => self.space(n),
            Kind::Variable => self.var_decl(n),
            Kind::Assign | Kind::Update => self.assign_expr(n),
            Kind::ForEach => self.for_each(n),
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
                let mut of = n.first();
                while let Some(inner) = of.filter(|c| c.kind() == Kind::Parenthesized) {
                    of = inner.first();
                }
                if self.want.has(Want::ASYNC)
                    && let Some(call) = of.filter(|c| c.kind() == Kind::Call)
                {
                    let place = (call.line(), self.sites.of(call));
                    self.ir.awaited.push(place);
                }
                self.children(n);
            }
            Kind::Call => self.call(n),
            Kind::New => self.new_expr(n),
            Kind::Access => self.member_expr(n),
            Kind::Identifier => {
                let name = Expr::Name(self.names.get(n.text()));
                self.refer(n, name);
            }
            Kind::Compare => self.comparison(n),
            Kind::Object => self.object(n),
            Kind::Element => self.element(n),
            Kind::Return => self.ret_stmt(n),
            Kind::Any if self.want.has(Want::DYNAMIC) => {
                self.ir.dynamic.push((n.line(), 0, "any"));
            }
            _ => self.children(n),
        }
    }

    fn function(&mut self, n: Node) {
        if let Some(name) = n.get(Field::Name) {
            let sym = self.declare(n, name.text(), "function");
            self.function_as(sym, n, "function");
        }
    }

    /// `declare function f(): A;`, or a method that an interface asks for.
    fn signature(&mut self, n: Node) {
        let Some(name) = n.get(Field::Name) else {
            return self.children(n);
        };
        let scope = self.at.scope;
        let sym = self.names.join(scope, '.', name.text());
        let short = self.names.get(name.text());
        let (kind, vis) = match self.ir.bases.has(scope) && !self.at.top {
            true => ("method", "public"),
            false => ("function", self.vis()),
        };
        self.signatures.push((sym, n.line(), scope, kind, vis));
        // What the function with a body says, or the first signature, is what is read.
        if self.ir.funcs.has(sym) {
            return;
        }
        self.ir.bind(self.at.look, short, Binding::Def(sym));
        self.function_as(sym, n, kind);
    }

    /// A property of an interface.
    fn type_field(&mut self, n: Node) {
        if let Some(name) = n.get(Field::Name) {
            self.field(n, name, self.at.scope, n.get(Field::Type), "public");
        }
    }

    /// `for (const a of b)`: each `a` comes from `b`.
    fn for_each(&mut self, n: Node) {
        let (Some(left), Some(right)) = (n.get(Field::Left), n.get(Field::Right)) else {
            return self.children(n);
        };
        let head = n.text().get(..(left.start() - n.start()) as usize);
        let word = head.unwrap_or("").rsplit('(').next().unwrap_or("");
        if !word.trim().is_empty() {
            self.bind_names(left);
            self.pattern(left);
        } else {
            self.visit(left);
        }
        if self.want.has(Want::FLOW) {
            let from = self.derived(right);
            self.flow_into(left, from);
        }
        self.visit(right);
        for k in n.children() {
            if !k.is(Field::Left) && !k.is(Field::Right) {
                self.visit(k);
            }
        }
    }

    fn ret_stmt(&mut self, n: Node) {
        if let Some(v) = n.first() {
            let to = format!("ret({})", quote(&self.names[self.at.owner]));
            self.flow_to(to, v);
        }
        self.children(n);
    }

    fn throw_stmt(&mut self, n: Node) {
        if self.want.has(Want::RAISES) {
            let e = match n.first().map(|x| self.expr(x)) {
                Some(Expr::Call(made, ..)) => *made,
                other => other.unwrap_or(Expr::Unknown),
            };
            self.ir.raises.push(Raise {
                owner: self.at.owner,
                line: n.line(),
                in_handler: false,
                expr: e,
                scope: self.at.look,
            });
        }
        self.children(n);
    }

    fn catch_clause(&mut self, n: Node) {
        if self.want.has(Want::CATCHES) {
            let how = n.get(Field::Body).map_or("handles", calls::catch_how);
            self.ir.catches.push(Catch {
                owner: self.at.owner,
                line: n.line(),
                expr: Expr::Unknown,
                scope: self.at.look,
                how,
            });
        }
        for k in n.children() {
            match k.is(Field::Body) || k.is(Field::Type) {
                true => self.visit(k),
                false => {
                    self.bind_names(k);
                    self.pattern(k);
                }
            }
        }
    }
}
