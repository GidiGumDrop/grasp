//! Semantic extraction for Rust: reexports, field_type, generated, dynamic, discarded,
//! async, awaited, catches, propagates, skipped, routes, PyO3 bindings, and intra-procedural data flow.
//! Runs on demand only for the predicates rules read.

use crate::parse::{Kind, Node, macro_names};
use grasp_ir::{Catch, Expr, Flow, Ir, Names, Numbered, Sym, Want, canonical_path, is_generated};
use grasp_syntax::{
    quote,
    tree::{Field, Sites},
};

#[path = "semantics_err.rs"]
mod err;
use err::{err_arm_how, is_err_pattern};

fn unquote(s: &str) -> Option<&str> {
    s.strip_prefix('"').and_then(|r| r.strip_suffix('"'))
}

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
    /// The number of each call, as the walk before this one gave them.
    sites: Sites,
}

impl Semantics<'_> {
    fn at(&self, line: u32, site: u32) -> String {
        format!("at({},{line},{site})", quote(&self.ir.path))
    }

    fn local(&self, name: &str) -> String {
        format!("local({},{})", quote(&self.names[self.owner]), quote(name))
    }

    /// What flows from the value `n` to where `to` says.
    fn flow(&mut self, n: Node, to: impl FnOnce(&Self) -> String) {
        if self.want.has(Want::FLOW) {
            let (sources, to) = (self.sources(n), to(self));
            for (from, kind) in sources {
                let to = to.clone();
                self.ir.flows.push(Flow { from, to, kind });
            }
        }
    }

    /// Reads on inside what is named `name` in the module or type `outer`.
    fn inside(&mut self, outer: Sym, name: &str, read: impl FnOnce(&mut Self)) {
        let sym = self.names.join(outer, '.', name);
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
            Kind::Trait => {
                if let Some(nm) = n.get(Field::Name)
                    && let Some(body) = n.get(Field::Body)
                {
                    self.inside(self.module, nm.text(), |s| s.items(body));
                }
            }
            Kind::Struct => self.struct_item(n, &[]),
            Kind::Function => self.function(n, &[]),
            Kind::Impl => self.impl_item(n, &[]),
            Kind::Use => self.use_decl(n),
            Kind::UnsafeBlock => {
                let s = self.sites.of(n);
                self.ir.dynamic.push((n.line(), s, "unsafe"));
                self.children(n);
            }
            Kind::MacroCall => {
                let s = self.sites.of(n);
                self.ir.dynamic.push((n.line(), s, "macro"));
            }
            Kind::Try => {
                self.ir.propagates.push((self.owner, n.line()));
                self.children(n);
            }
            Kind::MatchArm => self.match_arm(n),
            Kind::ExpressionStatement => self.expr_stmt(n),
            Kind::Await => self.await_expr(n),
            Kind::Let => self.let_decl(n),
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
            self.inside(self.owner, name.text(), |s| s.items(body));
            self.module = module;
        }
    }

    fn struct_item(&mut self, n: Node, attrs: &[Node]) {
        let Some(name) = n.get(Field::Name).map(|x| self.names.get(x.text())) else {
            return;
        };
        let sym = self.names.joined(self.module, '.', name);
        if attrs.iter().any(|a| attr_name(a) == "pyclass") {
            self.ir.bindings.push((name, sym, "ffi"));
        }
        for f in n.get(Field::Body).into_iter().flat_map(Node::children) {
            if f.kind() == Kind::FieldDeclaration
                && let (Some(name), Some(ty)) = (f.get(Field::Name), f.get(Field::Type))
            {
                let name = self.names.get(name.text());
                let ty = Expr::Name(self.names.get(ty.text().trim()));
                self.ir.field_types.push((sym, name, ty, self.module));
            }
        }
    }

    fn impl_item(&mut self, n: Node, attrs: &[Node]) {
        let ty = n.get(Field::Type).map_or("", |t| t.text().trim());
        if ty.is_empty() {
            return;
        }
        let is_py = attrs.iter().any(|a| attr_name(a) == "pymethods");
        self.inside(self.module, ty, |s| {
            let mut attrs = vec![];
            for k in n.get(Field::Body).into_iter().flat_map(Node::children) {
                match k.kind() {
                    Kind::AttributeItem => {
                        attrs.push(k);
                        continue;
                    }
                    Kind::Function => {
                        if is_py && let Some(name) = k.get(Field::Name) {
                            let to = s.names.join(s.owner, '.', name.text());
                            let from = s.names.get(ty);
                            let from = s.names.join(from, '.', name.text());
                            s.ir.bindings.push((from, to, "ffi"));
                        }
                        s.function(k, &attrs);
                    }
                    _ => {}
                }
                attrs.clear();
            }
        });
    }

    fn function(&mut self, n: Node, attrs: &[Node]) {
        let Some(name) = n.get(Field::Name).map(Node::text) else {
            return;
        };
        self.inside(self.owner, name, |s| s.function_inside(n, name, attrs));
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
            let s = self.sites.of(n);
            self.ir.dynamic.push((n.line(), s, "unsafe"));
        }
        let params = n.get(Field::Parameters).into_iter();
        for (i, p) in params.flat_map(Node::children).enumerate() {
            if self.want.has(Want::FLOW)
                && p.kind() == Kind::Parameter
                && let Some(pat) = p.get(Field::Pattern)
                && pat.kind() == Kind::Identifier
            {
                self.ir.flows.push(Flow {
                    from: format!("param({},{i})", quote(&self.names[self.owner])),
                    to: self.local(pat.text()),
                    kind: "copy",
                });
            }
        }
        if let Some(body) = n.get(Field::Body) {
            self.walk(body);
        }
    }

    fn use_decl(&mut self, n: Node) {
        let t = n.text().trim();
        if !t.starts_with("pub ") {
            return;
        }
        if let Some(arg) = n.get(Field::Arguments) {
            let raw = arg.text().replace("::", ".").replace(' ', "");
            let name = raw.rsplit('.').next().unwrap_or(&raw);
            if !name.is_empty() && name != "*" {
                let (target, name) = (self.names.get(&raw), self.names.get(name));
                self.ir.reexports.push((self.module, target, name));
            }
        }
    }

    fn match_arm(&mut self, n: Node) {
        let is_err = n.get(Field::Pattern).is_some_and(|p| is_err_pattern(p));
        if is_err {
            let how = n.get(Field::Value).map_or("handles", |v| err_arm_how(v));
            self.ir.catches.push(Catch {
                owner: self.owner,
                line: n.line(),
                expr: Expr::Name(self.names.get("Err")),
                scope: self.module,
                how,
            });
        }
        self.children(n);
    }

    fn await_expr(&mut self, n: Node) {
        if let Some(call) = n.first().filter(|c| c.kind() == Kind::Call) {
            let place = (call.line(), self.sites.of(call));
            self.ir.awaited.push(place);
        }
        self.children(n);
    }

    fn expr_stmt(&mut self, n: Node) {
        if let Some(inner) = n.first()
            && inner.kind() == Kind::Call
        {
            let s = self.sites.of(inner);
            self.ir.discarded.push((inner.line(), s));
            self.call_expr_with(inner, s);
            return;
        }
        self.children(n);
    }

    fn derived_from(&mut self, n: Node, out: &mut Vec<(String, &'static str)>) {
        for k in n.children() {
            out.extend(self.sources(k).into_iter().map(|(s, _)| (s, "derived")));
        }
    }

    fn sources(&mut self, n: Node) -> Vec<(String, &'static str)> {
        match n.kind() {
            Kind::Identifier => vec![(self.local(n.text()), "copy")],
            Kind::Call => {
                let s = self.sites.of(n);
                vec![(format!("result({})", self.at(n.line(), s)), "copy")]
            }
            Kind::FieldExpression => {
                let mut out = vec![];
                if let Some(f) = n.get(Field::Field) {
                    out.push((format!("field(\"any\",{})", quote(f.text())), "copy"));
                }
                if let Some(v) = n.get(Field::Value) {
                    out.extend(self.sources(v).into_iter().map(|(s, _)| (s, "derived")));
                }
                out
            }
            Kind::Parenthesized | Kind::Await | Kind::Try | Kind::ReferenceExpression => {
                n.first().map_or_else(Vec::new, |k| self.sources(k))
            }
            Kind::Binary | Kind::Comparison | Kind::Equality => {
                let mut out = vec![];
                self.derived_from(n, &mut out);
                out
            }
            Kind::MacroCall => macro_names(n)
                .into_iter()
                .map(|name| (self.local(name), "derived"))
                .collect(),
            _ => vec![],
        }
    }

    fn let_decl(&mut self, n: Node) {
        if let (Some(p), Some(v)) = (n.get(Field::Pattern), n.get(Field::Value)) {
            if p.kind() == Kind::Identifier {
                self.flow(v, |s| s.local(p.text()));
            }
            self.walk(v);
        }
        if let Some(alt) = n.get(Field::Alternative) {
            self.walk(alt);
        }
    }

    fn ret_expr(&mut self, n: Node) {
        if let Some(v) = n.first() {
            self.flow(v, |s| format!("ret({})", quote(&s.names[s.owner])));
            self.walk(v);
        }
        if let Some(alt) = n.get(Field::Alternative) {
            self.walk(alt);
        }
    }

    fn call_expr(&mut self, n: Node) {
        let s = self.sites.of(n);
        self.call_expr_with(n, s);
    }

    fn call_expr_with(&mut self, n: Node, site: u32) {
        let line = n.line();
        if let Some(f) = n.get(Field::Function) {
            let ft = f.text();
            if ft.ends_with(".route")
                && let Some(args) = n.get(Field::Arguments)
                && let Some(first) = args.first()
                && let Some(raw) = unquote(first.text())
            {
                let handler = args
                    .children()
                    .nth(1)
                    .map(|h| h.text().to_string())
                    .unwrap_or_default();
                let method = ["get", "post", "put", "patch", "delete"]
                    .into_iter()
                    .find(|m| handler.starts_with(&format!("{m}(")))
                    .unwrap_or("get");
                let owner = self.names[self.owner].to_string();
                self.ir
                    .routes
                    .push((owner, method.into(), canonical_path(raw)));
            }
            if [
                "reqwest::get",
                "client.get",
                "client.post",
                "client.put",
                "client.delete",
            ]
            .iter()
            .any(|p| ft.ends_with(p))
                && let Some(args) = n.get(Field::Arguments)
                && let Some(first) = args.first()
                && let Some(raw) = unquote(first.text())
            {
                let method = ft.rsplit(['.', ':']).next().unwrap_or("get");
                self.ir
                    .requests
                    .push((line, site, method.into(), canonical_path(raw)));
            }
            self.walk(f);
        }
        if let Some(args) = n.get(Field::Arguments) {
            for (i, a) in args.children().enumerate() {
                self.flow(a, |s| format!("input({},{i})", s.at(line, site)));
                self.walk(a);
            }
        }
    }
}

pub(crate) fn populate(file: &mut Numbered, sites: Sites, root: Node, source: &[u8], want: Want) {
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
        sites,
    };
    v.walk(root);
}
