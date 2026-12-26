//! Semantic extraction for Rust: generated, dynamic, discarded, async, awaited, catches, propagates, skipped, routes, PyO3 bindings, and intra-procedural data flow.
//! Runs on demand only for the predicates rules read.

use crate::parse::{Kind, Node};
use crate::walk::Found;
use grasp_ir::{Catch, Expr, Ir, Names, Numbered, Sym, Want, is_generated};
use grasp_syntax::{quote, tree::Field};

#[path = "semantics_err.rs"]
mod err;
use err::{err_arm_how, is_err_pattern};
#[path = "semantics_flow.rs"]
mod flow;
#[path = "semantics_http.rs"]
mod http;

fn attr_name<'t>(a: &Node<'t>) -> &'t str {
    let t = a.text().trim();
    t.strip_prefix("#[")
        .and_then(|r| r.strip_suffix(']'))
        .unwrap_or(t)
        .split(['(', '='])
        .next()
        .unwrap_or("")
        .trim()
}

struct Semantics<'a> {
    ir: &'a mut Ir<Sym>,
    names: &'a mut Names,
    want: Want,
    owner: Sym,
    module: Sym,
    /// Whether a `return` here is a closure's, or an `async` block's.
    apart: bool,
    /// What the walk before this one found out about the nodes.
    found: Found,
}

impl Semantics<'_> {
    fn at(&self, line: u32, site: u32) -> String {
        format!("at({},{line},{site})", quote(&self.ir.path))
    }

    fn local(&self, name: &str) -> String {
        format!("local({},{})", quote(&self.names[self.owner]), quote(name))
    }

    /// Reads on inside what has the symbol `sym`.
    fn inside(&mut self, sym: Sym, read: impl FnOnce(&mut Self)) {
        let owner = std::mem::replace(&mut self.owner, sym);
        read(self);
        self.owner = owner;
    }

    fn walk(&mut self, n: Node) {
        grasp_syntax::deep(|| self.visit(n));
    }

    fn visit(&mut self, n: Node) {
        match n.kind() {
            Kind::SourceFile | Kind::DeclarationList => self.items(n),
            Kind::Module => self.mod_item(n),
            Kind::Trait => self.members(n, |_, _, _| {}),
            Kind::Impl => self.impl_item(n, &[]),
            Kind::Struct => self.struct_item(n, &[]),
            Kind::Function | Kind::FunctionSignature => self.function(n, &[]),
            Kind::UnsafeBlock => {
                let s = self.found.sites.of(n);
                self.ir.dynamic.push((n.line(), s, "unsafe"));
                self.children(n);
            }
            Kind::MacroCall => {
                let s = self.found.sites.of(n);
                self.ir.dynamic.push((n.line(), s, "macro"));
                self.argument_flows(n);
                self.children(n);
            }
            Kind::Try => {
                self.ir.propagates.push((self.owner, n.line()));
                self.children(n);
            }
            Kind::MatchArm => self.match_arm(n),
            Kind::ExpressionStatement => self.expr_stmt(n),
            Kind::Await => self.await_expr(n),
            Kind::Let => self.let_decl(n),
            Kind::LetCondition => self.let_condition(n),
            Kind::If => self.if_expr(n),
            Kind::Match => self.match_expr(n),
            Kind::For => self.for_loop(n),
            Kind::Assign | Kind::Update => self.assignment(n),
            Kind::StructExpression => self.struct_expr(n),
            Kind::Closure => self.apart_from(n),
            // `async { .. }`
            Kind::Other if n.text().starts_with("async") => self.apart_from(n),
            Kind::Return => self.ret_expr(n),
            Kind::Call => self.call_expr(n),
            _ => self.children(n),
        }
    }

    fn children(&mut self, n: Node) {
        for k in n.children() {
            self.walk(k);
        }
    }

    fn items(&mut self, list: Node) {
        let mut attrs = vec![];
        for k in list.children() {
            if k.kind() == Kind::AttributeItem {
                attrs.push(k);
            } else {
                match k.kind() {
                    Kind::Function => self.function(k, &attrs),
                    Kind::Struct => self.struct_item(k, &attrs),
                    Kind::Impl => self.impl_item(k, &attrs),
                    _ => self.walk(k),
                }
                attrs.clear();
            }
        }
    }

    fn mod_item(&mut self, n: Node) {
        if let (Some(name), Some(body)) = (n.get(Field::Name), n.get(Field::Body)) {
            let next = self.names.join(self.module, '.', name.text());
            let module = std::mem::replace(&mut self.module, next);
            self.inside(next, |s| s.items(body));
            self.module = module;
        }
    }

    /// The symbol the walk gave the function or type `n`, or the type of the `impl` `n`.
    fn symbol(&self, n: Node) -> Option<Sym> {
        self.found.symbols.get(&n.start()).copied()
    }

    fn struct_item(&mut self, n: Node, attrs: &[Node]) {
        if let (Some(name), Some(sym)) = (n.get(Field::Name), self.symbol(n))
            && attrs.iter().any(|a| attr_name(a) == "pyclass")
        {
            let name = self.names.get(name.text());
            self.ir.bindings.push((name, sym, "ffi"));
        }
    }

    fn impl_item(&mut self, n: Node, attrs: &[Node]) {
        let is_py = attrs.iter().any(|a| attr_name(a) == "pymethods");
        self.members(n, |s, of, method| {
            if let (true, Some(to)) = (is_py, s.symbol(method)) {
                let class = s.names.cut(of, '.').1;
                let name = s.names.cut(to, '.').1;
                let from = s.names.joined(class, '.', name);
                s.ir.bindings.push((from, to, "ffi"));
            }
        });
    }

    /// The functions of a trait or an `impl`, each shown to `see` with the type it is of.
    fn members(&mut self, n: Node, mut see: impl FnMut(&mut Self, Sym, Node)) {
        let Some(of) = self.symbol(n) else {
            return;
        };
        self.inside(of, |s| {
            let mut attrs = vec![];
            for k in n.get(Field::Body).into_iter().flat_map(Node::children) {
                match k.kind() {
                    Kind::AttributeItem => {
                        attrs.push(k);
                        continue;
                    }
                    Kind::Function | Kind::FunctionSignature => {
                        see(s, of, k);
                        s.function(k, &attrs);
                    }
                    _ => {}
                }
                attrs.clear();
            }
        });
    }

    fn function(&mut self, n: Node, attrs: &[Node]) {
        if let (Some(name), Some(sym)) = (n.get(Field::Name), self.symbol(n)) {
            let apart = std::mem::take(&mut self.apart);
            self.inside(sym, |s| s.function_inside(n, name.text(), attrs));
            self.apart = apart;
        }
    }

    fn function_inside(&mut self, n: Node, name: &str, attrs: &[Node]) {
        let has = |f: &dyn Fn(&str) -> bool| attrs.iter().any(|a| f(attr_name(a)));
        if has(&|a| a == "test" || a.ends_with("::test")) && has(&|a| a == "ignore") {
            self.ir.skipped.push((self.owner, "ignore"));
        }
        if has(&|a| a == "pyfunction" || a == "pymodule") {
            let name = self.names.get(name);
            self.ir.bindings.push((name, self.owner, "ffi"));
        }
        let marked = |word: &str| {
            n.children()
                .any(|k| k.kind() == Kind::Modifiers && k.text().contains(word))
        };
        if marked("async") {
            self.ir.asyncs.push(self.owner);
        }
        if marked("unsafe") {
            let s = self.found.sites.of(n);
            self.ir.dynamic.push((n.line(), s, "unsafe"));
        }
        self.parameter_flows(n);
        if let Some(body) = n.get(Field::Body) {
            self.flow(body, |s| s.ret());
            self.walk(body);
        }
    }

    /// Reads a closure or an `async` block, whose `return` is its own.
    fn apart_from(&mut self, n: Node) {
        let apart = std::mem::replace(&mut self.apart, true);
        self.children(n);
        self.apart = apart;
    }

    fn match_arm(&mut self, n: Node) {
        if n.get(Field::Pattern).is_some_and(is_err_pattern) {
            self.catch(n, n.get(Field::Value));
        }
        self.children(n);
    }

    /// `if let Err(e) = x { .. }`
    fn if_expr(&mut self, n: Node) {
        let let_err = |c: Node| {
            c.kind() == Kind::LetCondition && c.get(Field::Pattern).is_some_and(is_err_pattern)
        };
        let mut conditions: Vec<Node> = n.get(Field::Condition).into_iter().collect();
        while let Some(c) = conditions.pop() {
            if let_err(c) {
                self.catch(n, n.get(Field::Body));
                break;
            }
            if c.kind() == Kind::Binary {
                conditions.extend(c.children());
            }
        }
        self.children(n);
    }

    fn catch(&mut self, n: Node, body: Option<Node>) {
        self.ir.catches.push(Catch {
            owner: self.owner,
            line: n.line(),
            expr: Expr::Name(self.names.get("Err")),
            scope: self.module,
            how: body.map_or("handles", err_arm_how),
        });
    }

    fn await_expr(&mut self, n: Node) {
        if let Some(call) = n.first().filter(|c| c.kind() == Kind::Call) {
            let place = (call.line(), self.found.sites.of(call));
            self.ir.awaited.push(place);
        }
        self.children(n);
    }

    fn expr_stmt(&mut self, n: Node) {
        if let Some(inner) = n.first()
            && inner.kind() == Kind::Call
        {
            let s = self.found.sites.of(inner);
            self.ir.discarded.push((inner.line(), s));
            self.call_expr(inner);
            return;
        }
        self.children(n);
    }

    fn call_expr(&mut self, n: Node) {
        self.http(n);
        self.argument_flows(n);
        self.children(n);
    }
}

pub(crate) fn populate(file: &mut Numbered, found: Found, root: Node, source: &[u8], want: Want) {
    if want.has(Want::GENERATED) {
        file.ir.generated = is_generated(source);
    }
    if want.0 & Want::SEMANTIC_MASK & !Want::GENERATED == 0 {
        return;
    }
    let mut v = Semantics {
        want,
        owner: file.ir.module,
        module: file.ir.module,
        ir: &mut file.ir,
        names: &mut file.names,
        apart: false,
        found,
    };
    v.walk(root);
}
