//! Call, statement, and error-handling extraction for Go.

use super::*;

fn is_err_not_nil(cond: Node) -> bool {
    let side = |f| cond.get(f).map_or("", Node::text);
    cond.kind() == Kind::NotEqual
        && matches!(
            (side(Field::Left), side(Field::Right)),
            ("err", "nil") | ("nil", "err")
        )
}

fn go_catch_how(body: Node) -> &'static str {
    if body.first().is_none() {
        match body.is_explained() {
            false => "swallows",
            true => "explained",
        }
    } else if has_return_or_panic(body) {
        "reraises"
    } else {
        "handles"
    }
}

fn has_return_or_panic(n: Node) -> bool {
    for k in n.children() {
        match k.kind() {
            Kind::Return => return true,
            Kind::Call => {
                if k.get(Field::Function).is_some_and(|f| f.text() == "panic") {
                    return true;
                }
                if has_return_or_panic(k) {
                    return true;
                }
            }
            Kind::Str | Kind::FuncLiteral => {}
            _ => {
                if has_return_or_panic(k) {
                    return true;
                }
            }
        }
    }
    false
}

fn has_err_ident(n: Node) -> bool {
    if n.kind() == Kind::Identifier && n.text() == "err" {
        return true;
    }
    if matches!(n.kind(), Kind::Str | Kind::FuncLiteral) {
        return false;
    }
    n.children().any(has_err_ident)
}

/// Whether a call of `path`, whose last part is `name`, asserts something, and strongly: that a
/// value is the expected one, rather than merely there. `assert` and `require` are what testify
/// and the packages like it are called.
fn assertion(path: &str, name: &str) -> Option<bool> {
    if matches!(name, "Equal" | "DeepEqual" | "Equalf") {
        return Some(true);
    }
    if path.starts_with("assert.") || path.starts_with("require.") {
        let says = [
            "Eq", "Same", "Contains", "Len", "Match", "ErrorIs", "ErrorAs", "Exactly",
        ];
        return Some(says.iter().any(|s| name.contains(s)));
    }
    let weak = ["Error", "Errorf", "Fatal", "Fatalf", "True", "False"];
    weak.contains(&name).then_some(false)
}

impl Walk {
    pub(super) fn if_stmt(&mut self, n: Node) {
        if self.want.has(Want::CATCHES)
            && let Some(cond) = n.get(Field::Condition)
            && is_err_not_nil(cond)
        {
            let how = n.get(Field::Body).map_or("handles", |b| go_catch_how(b));
            self.ir.catches.push(Catch {
                owner: self.owner,
                line: n.line(),
                expr: Expr::Name(self.names.get("error")),
                scope: self.file,
                how,
            });
        }
        self.children(n);
    }

    fn flow_sources(&mut self, n: Node) -> Vec<(String, &'static str)> {
        match n.kind() {
            Kind::Identifier => vec![(self.local(n.text()), "copy")],
            Kind::Call => {
                let s = self.sites.of(n);
                vec![(format!("result({})", self.at(n.line(), s)), "copy")]
            }
            Kind::Selector => {
                let mut out = vec![];
                if let Some(field) = n.get(Field::Field) {
                    out.push((format!("field(\"any\",{})", quote(field.text())), "copy"));
                }
                if let Some(op) = n.get(Field::Value) {
                    for (src, _) in self.flow_sources(op) {
                        out.push((src, "derived"));
                    }
                }
                out
            }
            Kind::Parenthesized | Kind::TypeAssertion => {
                n.first().map_or_else(Vec::new, |k| self.flow_sources(k))
            }
            Kind::Binary | Kind::NotEqual | Kind::Index => {
                let mut out = vec![];
                for k in n.children() {
                    for (src, _) in self.flow_sources(k) {
                        out.push((src, "derived"));
                    }
                }
                out
            }
            _ => vec![],
        }
    }

    pub(super) fn ret_stmt(&mut self, n: Node) {
        if self.want.has(Want::PROPAGATES) && has_err_ident(n) {
            self.ir.propagates.push((self.owner, n.line()));
        }
        if self.want.has(Want::FLOW)
            && let Some(first) = n.first()
        {
            let dst = format!("ret({})", quote(&self.names[self.owner]));
            let srcs = self.flow_sources(first);
            grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
        }
        self.children(n);
    }

    pub(super) fn assign(&mut self, n: Node) {
        if let (Some(l), Some(r)) = (n.get(Field::Left), n.get(Field::Right)) {
            let pairs = || l.children().zip(r.children());
            if self.want.has(Want::DISCARDED) {
                for (lh, rh) in pairs() {
                    if lh.text() == "_" && rh.kind() == Kind::Call {
                        let s = self.sites.of(rh);
                        self.ir.discarded.push((rh.line(), s));
                    }
                }
            }
            if self.want.has(Want::FLOW) {
                for (lh, rh) in pairs() {
                    if lh.kind() == Kind::Identifier && lh.text() != "_" {
                        let dst = self.local(lh.text());
                        let srcs = self.flow_sources(rh);
                        grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
                    }
                }
            }
        }
        self.children(n);
    }

    pub(super) fn expr_stmt(&mut self, n: Node) {
        if self.want.has(Want::DISCARDED) {
            let call = n.first().filter(|c| c.kind() == Kind::Call);
            if let Some(c) = call {
                let site = self.sites.of(c);
                self.ir.discarded.push((c.line(), site));
            }
        }
        self.children(n);
    }

    pub(super) fn call(&mut self, n: Node) {
        let Some(func) = n.get(Field::Function) else {
            return;
        };
        let ft = func.text();
        let name = ft.rsplit('.').next().unwrap_or(ft);
        let site = self.sites.of(n);
        let line = n.line();
        if self.want.has(Want::RAISES) && ft == "panic" {
            self.ir.raises.push(Raise {
                owner: self.owner,
                line,
                in_handler: false,
                expr: Expr::Name(self.names.get("panic")),
                scope: self.file,
            });
        }
        if self.want.has(Want::DYNAMIC) && ft.starts_with("reflect.") {
            self.ir.dynamic.push((line, site, "reflection"));
        }
        if matches!(name, "Skip" | "Skipf" | "SkipNow") {
            self.skipped = true;
        }
        match assertion(ft, name) {
            Some(true) => self.asserts.0 += 1,
            Some(false) => self.asserts.1 += 1,
            None => {}
        }
        if self.want.0 & (Want::ROUTES | Want::REQUESTS) != 0 {
            self.record_http(n, ft, name, line, site);
        }
        if self.want.has(Want::NAMES) {
            let called = self.names.get(name);
            self.ir.mentioned.insert(called);
            self.ir.names.insert(called);
        }
        self.visit(func);
        if let Some(types) = n.get(Field::TypeArguments) {
            self.visit(types);
        }
        let need_call = self.want.has(Want::CALLS);
        let need_args = self.want.has(Want::ARGS);
        let need_flow = self.want.has(Want::FLOW);
        let mut cargs = vec![];
        if let Some(args) = n.get(Field::Arguments) {
            for (i, a) in args.children().enumerate() {
                if need_args {
                    cargs.push((ArgKey::Pos(i), self.expr(a)));
                }
                if need_flow {
                    let dst = format!("input({},{i})", self.at(line, site));
                    let srcs = self.flow_sources(a);
                    grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
                }
                self.visit(a);
            }
        }
        if need_call {
            let func = self.expr(func);
            self.ir.calls.push(Call {
                site,
                line,
                owner: self.owner,
                ctx: "body",
                param: None,
                name: self.names.get(name),
                func,
                args: cargs,
                scope: self.scope,
            });
        }
    }

    fn record_http(&mut self, n: Node, ft: &str, name: &str, line: u32, site: u32) {
        let Some(args) = n.get(Field::Arguments) else {
            return;
        };
        let Some(first) = args.first() else {
            return;
        };
        if !matches!(first.kind(), Kind::Str) {
            return;
        }
        let raw = unquote(first.text());
        let owner = || self.names[self.owner].to_string();
        if (name == "HandleFunc" || name == "Handle") && raw.starts_with('/') {
            self.ir
                .routes
                .push((owner(), "get".into(), canonical_path(raw)));
        } else if matches!(name, "GET" | "POST" | "PUT" | "PATCH" | "DELETE")
            && raw.starts_with('/')
        {
            self.ir
                .routes
                .push((owner(), name.to_ascii_lowercase(), canonical_path(raw)));
        } else if matches!(ft, "http.Get" | "http.Post")
            && (raw.starts_with('/') || raw.starts_with("http"))
        {
            self.ir
                .requests
                .push((line, site, name.to_ascii_lowercase(), canonical_path(raw)));
        }
    }
}
