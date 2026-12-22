//! Semantic extraction for Python: reexports, field_type, generated, dynamic, discarded, async,
//! awaited, catches,
//! skipped, routes, requests, and intra-procedural data flow. Runs on demand only for the
//! predicates rules read.

use crate::source::Source;
use crate::tree::Node;
use grasp_ir::{Catch, Expr, Flow, Ir, Names, Numbered, Sym, Want, canonical_path, is_generated};
use grasp_syntax::quote;
use ruff_python_ast as ast;
use ruff_python_ast::{ArgOrKeyword, Expr as E, ExprCall, Stmt};
use ruff_text_size::Ranged;

fn unquote(s: &str) -> Option<&str> {
    let s = s.trim_start_matches(['b', 'B', 'r', 'R', 'u', 'U', 'f', 'F', 't', 'T']);
    ['"', '\''].into_iter().find_map(|q| {
        let inner = s.strip_prefix(q)?.strip_suffix(q)?;
        (!inner.contains(q)).then_some(inner)
    })
}

/// Whether a handler raises, functions and classes inside it left out.
fn raises(n: Node) -> bool {
    match n {
        Node::Stmt(Stmt::Raise(_)) => true,
        Node::Stmt(Stmt::FunctionDef(_) | Stmt::ClassDef(_)) | Node::Expr(_) => false,
        n => {
            let mut found = false;
            n.children(&mut |c| found = found || raises(c));
            found
        }
    }
}

fn http_method(name: &str) -> Option<&'static str> {
    let methods = ["get", "post", "put", "patch", "delete", "head", "options"];
    methods.into_iter().find(|m| *m == name)
}

fn skip_kind(dec: &str) -> Option<&'static str> {
    if dec.contains("skipif") {
        Some("skipif")
    } else if dec.contains("xfail") {
        Some("xfail")
    } else if dec.ends_with(".skip") || dec == "skip" {
        Some("skip")
    } else {
        None
    }
}

/// What a call is given, in the order it is written.
fn given(c: &ExprCall) -> impl Iterator<Item = ArgOrKeyword<'_>> {
    c.arguments.iter_source_order()
}

struct Semantics<'a> {
    src: &'a Source<'a>,
    ir: &'a mut Ir<Sym>,
    names: &'a mut Names,
    want: Want,
    /// The function, class or module being read.
    owner: Sym,
}

impl<'a> Semantics<'a> {
    fn at(&self, call: &ExprCall) -> String {
        let (line, site) = self.place(call);
        format!("at({},{line},{site})", quote(&self.ir.path))
    }

    fn place(&self, call: &ExprCall) -> (u32, u32) {
        let range = call.range();
        (self.src.line(range.start()), self.src.site(range))
    }

    fn local(&self, name: &str) -> String {
        format!("local({},{})", quote(&self.names[self.owner]), quote(name))
    }

    fn flow(&mut self, from: &E, to: &str) {
        if self.want.has(Want::FLOW) {
            for (from, kind) in self.sources(from) {
                let to = to.to_string();
                self.ir.flows.push(Flow { from, to, kind });
            }
        }
    }

    fn walk(&mut self, n: Node<'a>) {
        grasp_syntax::deep(|| self.visit(n));
    }

    fn body(&mut self, stmts: &'a [Stmt]) {
        stmts.iter().for_each(|s| self.walk(Node::Stmt(s)));
    }

    fn visit(&mut self, n: Node<'a>) {
        match n {
            Node::Stmt(Stmt::ClassDef(c)) => self.class(c),
            Node::Stmt(Stmt::FunctionDef(d)) => self.function(d),
            Node::Stmt(Stmt::Assign(a)) => self.assignment(&a.targets, &a.value),
            Node::Stmt(Stmt::AnnAssign(a)) => {
                if let Some(value) = &a.value {
                    self.assignment(std::slice::from_ref(&a.target), value);
                }
            }
            Node::Stmt(Stmt::Return(r)) => {
                if let Some(value) = &r.value {
                    let to = format!("ret({})", quote(&self.names[self.owner]));
                    self.flow(value, &to);
                    self.walk(Node::Expr(value));
                }
            }
            Node::Stmt(Stmt::ImportFrom(i)) if self.ir.path.ends_with("__init__.py") => {
                self.reexport(i);
            }
            Node::Handler(h) => self.except_clause(h),
            Node::Stmt(Stmt::Expr(e)) => {
                if let E::Call(c) = &*e.value {
                    self.ir.discarded.push(self.place(c));
                }
                self.walk(Node::Expr(&e.value));
            }
            Node::Expr(E::Await(a)) => {
                if let E::Call(c) = &*a.value {
                    self.ir.awaited.push(self.place(c));
                }
                self.walk(Node::Expr(&a.value));
            }
            Node::Expr(E::Call(c)) => self.call(c),
            n => n.children(&mut |c| self.walk(c)),
        }
    }

    fn class(&mut self, n: &'a ast::StmtClassDef) {
        for d in &n.decorator_list {
            self.walk(Node::Expr(&d.expression));
        }
        let inside = self.names.join(self.owner, '.', &n.name);
        let owner = std::mem::replace(&mut self.owner, inside);
        for s in &n.body {
            if let Stmt::AnnAssign(a) = s
                && let E::Name(field) = &*a.target
            {
                let ty = Expr::Name(self.names.get(self.src.at(&*a.annotation)));
                let (class, field) = (self.owner, self.names.get(&field.id));
                self.ir.field_types.push((class, field, ty, class));
            }
        }
        self.body(&n.body);
        self.owner = owner;
    }

    fn function(&mut self, n: &'a ast::StmtFunctionDef) {
        let sym = self.names.join(self.owner, '.', &n.name);
        if n.is_async {
            self.ir.asyncs.push(sym);
        }
        for d in &n.decorator_list {
            self.walk(Node::Expr(&d.expression));
            let text = self.src.at(&d.expression);
            let head = text.split('(').next().unwrap_or(text).trim();
            if let Some(k) = skip_kind(head) {
                self.ir.skipped.push((sym, k));
            }
            if let E::Call(c) = &d.expression
                && let E::Attribute(f) = &*c.func
                && let Some((method, path)) = self.request(f, c)
            {
                let to = self.names[sym].to_string();
                self.ir.routes.push((to, method, path));
            }
        }
        let owner = std::mem::replace(&mut self.owner, sym);
        let named = n.parameters.iter().filter(|p| !p.is_variadic());
        for (i, p) in named.enumerate() {
            let name = p.name().as_str();
            if self.want.has(Want::FLOW) && name != "self" && name != "cls" {
                self.ir.flows.push(Flow {
                    from: format!("param({},{i})", quote(&self.names[self.owner])),
                    to: self.local(name),
                    kind: "copy",
                });
            }
        }
        self.body(&n.body);
        self.owner = owner;
    }

    /// The method and path of `x.get("/path", ..)`.
    fn request(&self, f: &ast::ExprAttribute, c: &ExprCall) -> Option<(String, String)> {
        let method = http_method(&f.attr)?;
        let path = unquote(self.src.at(given(c).next()?))?;
        Some((method.to_string(), canonical_path(path)))
    }

    /// Where a value comes from, and whether as it is.
    fn sources(&self, n: &E) -> Vec<(String, &'static str)> {
        let derived = |parts: &mut dyn Iterator<Item = &E>| {
            let from = parts.flat_map(|p| self.sources(p));
            from.map(|(from, _)| (from, "derived")).collect()
        };
        match n {
            E::Name(x) => vec![(self.local(&x.id), "copy")],
            E::Call(c) => vec![(format!("result({})", self.at(c)), "copy")],
            E::BinOp(b) => derived(&mut [&*b.left, &*b.right].into_iter()),
            E::Subscript(s) => match &*s.slice {
                E::Tuple(t) if !t.parenthesized => {
                    derived(&mut [&*s.value].into_iter().chain(&t.elts))
                }
                slice => derived(&mut [&*s.value, slice].into_iter()),
            },
            E::Attribute(a) => vec![(format!("field(\"any\",{})", quote(&a.attr)), "copy")],
            _ => vec![],
        }
    }

    fn assignment(&mut self, targets: &'a [E], value: &'a E) {
        for t in targets {
            match t {
                E::Name(x) => self.flow(value, &self.local(&x.id)),
                t => self.walk(Node::Expr(t)),
            }
        }
        self.walk(Node::Expr(value));
    }

    fn except_clause(&mut self, n: &'a ast::ExceptHandlerExceptHandler) {
        let nothing = |s: &Stmt| match s {
            Stmt::Pass(_) => true,
            Stmt::Expr(e) => e.value.is_ellipsis_literal_expr(),
            _ => false,
        };
        let how = if n.body.iter().any(|s| raises(Node::Stmt(s))) {
            "reraises"
        } else if n.body.iter().all(nothing) {
            // Nothing in such a handler but a comment has a `#`.
            let text = &self.src.text[n.start().to_usize()..];
            let to = (n.end() - n.start()).to_usize();
            let line = text[to..].lines().next().map_or(0, str::len);
            match text[..to + line].contains('#') {
                true => "explained",
                false => "swallows",
            }
        } else {
            "handles"
        };
        self.body(&n.body);
        let caught = n
            .type_
            .as_ref()
            .map_or("BaseException", |t| self.src.at(&**t));
        self.ir.catches.push(Catch {
            owner: self.owner,
            line: self.src.line(n.start()),
            expr: Expr::Name(self.names.get(caught)),
            scope: self.owner,
            how,
        });
    }

    fn call(&mut self, n: &'a ExprCall) {
        let (line, site) = self.place(n);
        let kind = match self.src.at(&*n.func) {
            "eval" | "exec" => Some("eval"),
            "getattr" => Some("getattr"),
            "__import__" | "importlib.import_module" => Some("dynamic_import"),
            _ => None,
        };
        self.ir.dynamic.extend(kind.map(|k| (line, site, k)));
        if let E::Attribute(f) = &*n.func
            && let "requests" | "httpx" | "client" | "session" | "async_client" =
                self.src.at(&*f.value)
            && let Some((method, path)) = self.request(f, n)
        {
            self.ir.requests.push((line, site, method, path));
        }
        self.walk(Node::Expr(&n.func));
        for (i, a) in given(n).enumerate() {
            let value = match a.value() {
                E::Generator(g) if !g.parenthesized => &*g.elt,
                v => v,
            };
            if !a.is_variadic() && self.want.has(Want::FLOW) {
                self.flow(value, &format!("input({},{i})", self.at(n)));
            }
            self.walk(Node::Expr(a.value()));
        }
    }

    fn reexport(&mut self, n: &ast::StmtImportFrom) {
        let from = n.module.as_ref().map_or("", |m| m.as_str());
        if from == "__future__" {
            return;
        }
        for a in n.names.iter().filter(|a| a.name.as_str() != "*") {
            let target = match from {
                "" => self.names.get(&a.name),
                from => {
                    let from = self.names.get(from);
                    self.names.join(from, '.', &a.name)
                }
            };
            let alias = self.names.get(a.asname.as_ref().unwrap_or(&a.name));
            self.ir.reexports.push((self.ir.module, target, alias));
        }
    }
}

pub(crate) fn populate(file: &mut Numbered, body: &[Stmt], src: &Source, want: Want) {
    if want.has(Want::GENERATED) {
        file.ir.generated = is_generated(src.text.as_bytes());
    }
    if want.0 & Want::SEMANTIC_MASK & !Want::GENERATED != 0 {
        let mut s = Semantics {
            src,
            want,
            owner: file.ir.module,
            ir: &mut file.ir,
            names: &mut file.names,
        };
        s.body(body);
    }
}
