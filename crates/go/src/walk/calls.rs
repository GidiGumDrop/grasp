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
    // Those make or log an error.
    let of = path.split('.').next().unwrap_or("");
    if matches!(of, "fmt" | "log" | "slog" | "logger" | "errors") {
        return None;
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

    pub(super) fn ret_stmt(&mut self, n: Node) {
        if self.want.has(Want::PROPAGATES) && has_err_ident(n) {
            self.ir.propagates.push((self.owner, n.line()));
        }
        let to = format!("ret({})", quote(&self.names[self.owner]));
        for value in n.children() {
            self.flow_to(&to, value);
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
        // `t.Skip()`, or a test library's own `Skip()`.
        let tester = ft.split_once('.').is_none_or(|(of, _)| {
            let known = self.testers.iter().any(|t| t == of);
            known || self.testers.is_empty()
        });
        if tester && matches!(name, "Skip" | "Skipf" | "SkipNow") {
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
        let mut cargs = vec![];
        if let Some(args) = n.get(Field::Arguments) {
            for (i, a) in args.children().enumerate() {
                if need_args {
                    cargs.push((ArgKey::Pos(i), self.expr(a)));
                }
                self.flow_to(&format!("input({},{i})", self.at(line, site)), a);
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
                scope: self.look,
            });
        }
    }

    fn record_http(&mut self, n: Node, ft: &str, name: &str, line: u32, site: u32) {
        let Some(args) = n.get(Field::Arguments) else {
            return;
        };
        if matches!(ft, "http.NewRequest" | "http.NewRequestWithContext") {
            let strings = args.children().filter(|a| a.kind() == Kind::Str);
            let strings: Vec<&str> = strings.map(|s| unquote(s.text())).collect();
            if let [verb, url] = strings[..] {
                let verb = verb.to_ascii_lowercase();
                let request = (line, site, verb, canonical_path(url));
                self.ir.requests.push(request);
            }
            return;
        }
        let Some(first) = args.first() else {
            return;
        };
        if !matches!(first.kind(), Kind::Str) {
            return;
        }
        let raw = unquote(first.text());
        let owner = || self.names[self.owner].to_string();
        // `mux.HandleFunc("GET /users/{id}", ..)` says the method too.
        let (verb, raw) = match raw.split_once(' ') {
            Some((verb, path)) if verb.bytes().all(|b| b.is_ascii_uppercase()) => {
                (verb.to_ascii_lowercase(), path.trim_start())
            }
            _ => ("get".into(), raw),
        };
        if (name == "HandleFunc" || name == "Handle") && raw.starts_with('/') {
            self.ir.routes.push((owner(), verb, canonical_path(raw)));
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
