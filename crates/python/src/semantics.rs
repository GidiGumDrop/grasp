//! Semantic extraction for Python: reexports, field_type, generated, dynamic, discarded, async,
//! awaited, catches,
//! skipped, routes, requests, and intra-procedural data flow. Runs on demand only for the
//! predicates rules read.

use crate::source::Source;
use crate::tree::Node;
use grasp_ir::{Catch, Expr, Ir, Names, Numbered, Sym, Want, canonical_path, is_generated};
use grasp_syntax::quote;
use ruff_python_ast as ast;
use ruff_python_ast::{ArgOrKeyword, Expr as E, ExprCall, Stmt};
use ruff_text_size::Ranged;

#[path = "semantics_flow.rs"]
mod flow;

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
            n => {
                self.binds(n);
                n.children(&mut |c| self.walk(c));
            }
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
                let ty = self.type_of(&a.annotation);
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
        self.parameter_flows();
        for default in n.parameters.iter().filter_map(|p| p.default()) {
            self.walk(Node::Expr(default));
        }
        self.body(&n.body);
        self.owner = owner;
    }

    /// The types an annotation or an `except` names.
    fn type_of(&mut self, n: &E) -> Expr<Sym> {
        crate::extract::conv::conv(self.src, self.names, n, true)
    }

    /// The method and path of `x.get("/path", ..)`.
    fn request(&self, f: &ast::ExprAttribute, c: &ExprCall) -> Option<(String, String)> {
        let method = http_method(&f.attr)?;
        let path = unquote(self.src.at(given(c).next()?))?;
        Some((method.to_string(), canonical_path(path)))
    }

    fn assignment(&mut self, targets: &'a [E], value: &'a E) {
        for t in targets {
            self.assigned(t, value);
            if !t.is_name_expr() {
                self.walk(Node::Expr(t));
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
        let caught = match n.type_.as_deref() {
            Some(E::Tuple(t)) => t.elts.iter().map(|x| self.type_of(x)).collect(),
            Some(x) => vec![self.type_of(x)],
            None => vec![Expr::Name(self.names.get("BaseException"))],
        };
        for expr in caught {
            self.ir.catches.push(Catch {
                owner: self.owner,
                line: self.src.line(n.start()),
                expr,
                scope: self.owner,
                how,
            });
        }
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
        self.argument_flows(n);
        for a in given(n) {
            self.walk(Node::Expr(a.value()));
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
