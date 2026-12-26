//! Call, test, route, and request extraction for TypeScript/JavaScript.

use super::*;

pub(super) fn parse_int(raw: &str) -> Option<i128> {
    let s = raw.trim_end_matches('n').replace('_', "");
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

/// Whether a function says `async` before its name or its parameters.
pub(super) fn is_async(n: Node) -> bool {
    let named = match n.kind() {
        Kind::Function | Kind::Method => n.get(Field::Name),
        Kind::Arrow => None,
        _ => return false,
    };
    let before = named.map_or("async".len(), |name| (name.start() - n.start()) as usize);
    let head = n.text().get(..before).unwrap_or("");
    head.split(|c: char| !c.is_alphanumeric())
        .any(|word| word == "async")
}

/// How a test says what it checks, and whether that is a value or only that there is one. Types
/// are checked by the compiler, which then knows the exact one.
const CHECKS: [(&str, bool); 12] = [
    (".toBe(", true),
    (".toEqual(", true),
    (".toStrictEqual(", true),
    ("assert.strictEqual(", true),
    ("assert.deepStrictEqual(", true),
    ("assert.equal(", true),
    ("assert.deepEqual(", true),
    ("Expect<", true),
    ("expectTypeOf<", false),
    ("assertType<", false),
    ("assertType(", false),
    ("@ts-expect-error", false),
];

pub(super) fn count_asserts(body: &str) -> (u32, u32) {
    let all = |what: &str| -> usize {
        let at = body.match_indices(what);
        // Not the end of a longer name.
        let whole = |i: usize| !body[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_');
        let name = what.starts_with(char::is_alphabetic);
        at.filter(|(i, _)| !name || whole(*i)).count()
    };
    let of = |strong: bool| CHECKS.iter().filter(move |(_, s)| *s == strong);
    let strong: usize = of(true).map(|(what, _)| all(what)).sum();
    let matched: usize = CHECKS[..3].iter().map(|(what, _)| all(what)).sum();
    let expected = ["expect(", "expectTypeOf("].map(all).iter().sum::<usize>();
    // `assert(x)`, and all that hangs on `assert`, such as `assert.throws(`.
    let asserted = all("assert(") + all("assert.");
    let equal: usize = CHECKS[3..7].iter().map(|(what, _)| all(what)).sum();
    let weak: usize = of(false).map(|(what, _)| all(what)).sum();
    let weak = weak + expected.saturating_sub(matched) + asserted.saturating_sub(equal);
    (strong as u32, weak as u32)
}

/// Whether a test is given `done`, and so fails unless it is called, and called without an error.
fn waits_for_done(callback: Node) -> bool {
    let params = callback.get(Field::Parameters);
    let first = params.map_or(callback.first(), |ps| {
        ps.first().map(|p| p.get(Field::Name).unwrap_or(p))
    });
    first.is_some_and(|p| p.text() == "done")
}

/// What a call names: for `it.each(cases)("adds", ..)`, `it`.
fn runner<'a>(func: Node<'a>) -> &'a str {
    let each = func.get(Field::Function).map(Node::text);
    let each = each.and_then(|f| f.strip_suffix(".each"));
    each.unwrap_or(func.text())
}

pub(super) fn catch_how(body: Node) -> &'static str {
    if body.first().is_none() {
        match body.is_explained() {
            false => "swallows",
            true => "explained",
        }
    } else if has_throw_stmt(body) {
        "reraises"
    } else {
        "handles"
    }
}

fn has_throw_stmt(n: Node) -> bool {
    n.children().any(|k| match k.kind() {
        Kind::Throw => true,
        Kind::Template | Kind::Function | Kind::Arrow | Kind::FunctionExpression | Kind::Method => {
            false
        }
        _ => has_throw_stmt(k),
    })
}

pub(super) fn body_of(sym: Sym, text: &str) -> Body<Sym> {
    let digest = Sha256::digest(text.as_bytes());
    let hash = hex8(&digest);
    let size = text.lines().count() as u32;
    Body { sym, hash, size }
}

impl Walk {
    pub(super) fn new_expr(&mut self, n: Node) {
        if self.want.has(Want::DYNAMIC)
            && let Some(ctor) = n.get(Field::Function)
            && matches!(
                ctor.text(),
                "Function" | "globalThis.Function" | "window.Function"
            )
        {
            let site = self.sites.of(n);
            let line = n.line();
            self.ir.dynamic.push((line, site, "eval"));
        }
        self.children(n);
    }

    pub(super) fn member_expr(&mut self, n: Node) {
        if self.want.has(Want::ACCESS)
            && let (Some(obj), Some(prop)) = (n.get(Field::Value), n.get(Field::Field))
            && obj.kind() == Kind::Access
            && let (Some(root), Some(mid)) = (obj.get(Field::Value), obj.get(Field::Field))
            && (root.kind() == Kind::Identifier || root.text() == "import.meta")
        {
            self.ir.access.push(Access {
                owner: self.owner,
                line: n.line(),
                names: [prop, mid, root].map(|n| self.names.get(n.text())),
            });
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
        if self.want.has(Want::DYNAMIC) {
            if matches!(
                ft,
                "eval"
                    | "Function"
                    | "globalThis.eval"
                    | "window.eval"
                    | "globalThis.Function"
                    | "window.Function"
            ) {
                self.ir.dynamic.push((line, site, "eval"));
            } else if func.kind() == Kind::ImportWord {
                self.ir.dynamic.push((line, site, "dynamic_import"));
            }
        }
        self.visit(func);
        let owned_test =
            if self.want.0 & (Want::TESTS | Want::SKIPPED | Want::BODIES | Want::DEFS) != 0 {
                self.record_test(n, runner(func))
            } else {
                false
            };
        if self.want.0 & (Want::ROUTES | Want::REQUESTS) != 0 {
            self.record_http(n, ft, line, site);
        }
        if self.want.has(Want::NAMES) {
            let called = self.names.get(name);
            self.ir.mentioned.insert(called);
            self.ir.names.insert(called);
        }
        let need_call = self.want.has(Want::CALLS);
        let need_args = self.want.has(Want::ARGS);
        let need_flow = self.want.has(Want::FLOW);
        let mut cargs = vec![];
        if let Some(args) = n.get(Field::Arguments) {
            // Before the values in a tagged template comes its text.
            let before = usize::from(args.kind() == Kind::Template);
            for (i, a) in args.children().enumerate().map(|(i, a)| (i + before, a)) {
                if need_args {
                    cargs.push((ArgKey::Pos(i), self.expr(a)));
                }
                if !owned_test {
                    if need_flow {
                        let dst = format!("input({},{i})", self.at(line, site));
                        let srcs = self.flow_sources(a);
                        grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
                    }
                    self.visit(a);
                }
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

    pub(super) fn flow_sources(&mut self, n: Node) -> Vec<(String, &'static str)> {
        match n.kind() {
            Kind::Identifier => vec![(self.local(n.text()), "copy")],
            Kind::Call => {
                let s = self.sites.of(n);
                vec![(format!("result({})", self.at(n.line(), s)), "copy")]
            }
            Kind::Access => {
                let mut out = vec![];
                if let Some(prop) = n.get(Field::Field) {
                    out.push((format!("field(\"any\",{})", quote(prop.text())), "copy"));
                }
                if let Some(obj) = n.get(Field::Value) {
                    for (src, _) in self.flow_sources(obj) {
                        out.push((src, "derived"));
                    }
                }
                out
            }
            Kind::Parenthesized | Kind::Await | Kind::As => {
                n.first().map_or_else(Vec::new, |k| self.flow_sources(k))
            }
            Kind::Compare | Kind::Binary | Kind::Template | Kind::Subscript => {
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

    pub(super) fn assign_expr(&mut self, n: Node) {
        if self.want.has(Want::FLOW)
            && let (Some(l), Some(r)) = (n.get(Field::Left), n.get(Field::Right))
            && l.kind() == Kind::Identifier
        {
            let dst = self.local(l.text());
            let srcs = self.flow_sources(r);
            grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
        }
        // `test.only = (name, f) => it.only(name, wrapped(f))` focuses nothing by itself.
        let field = n.get(Field::Left).and_then(|l| l.get(Field::Field));
        let only = field.is_some_and(|f| f.text() == "only");
        let before = self.defines_only;
        self.defines_only |= only;
        self.children(n);
        self.defines_only = before;
    }

    pub(super) fn comparison(&mut self, n: Node) {
        if self.want.has(Want::COMPARES)
            && let (Some(left), Some(right)) = (n.get(Field::Left), n.get(Field::Right))
        {
            let (left, right) = (vec![self.expr(left)], vec![self.expr(right)]);
            self.ir.compares.push(Compare {
                owner: self.owner,
                line: n.line(),
                left,
                right,
                scope: self.scope,
            });
        }
        self.children(n);
    }

    fn record_test(&mut self, n: Node, ft: &str) -> bool {
        if !matches!(
            ft,
            "test" | "it" | "test.skip" | "it.skip" | "xit" | "test.only" | "it.only" | "test.todo"
        ) {
            return false;
        }
        let Some(args) = n.get(Field::Arguments) else {
            return false;
        };
        let Some(first) = args.first() else {
            return false;
        };
        let tname = unquote(first.text()).replace(' ', "_");
        let tsym = self.names.join(self.module, '.', &format!("test_{tname}"));
        let cb = args.children().nth(1);
        let cb_body = cb.and_then(|cb| cb.get(Field::Body));
        let cb_text = cb_body.map_or("", Node::text);
        let line = n.line();
        if self.want.has(Want::TESTS) {
            let (strong, mut weak) = count_asserts(cb_text);
            // The compiler checks all there is in a file of tests about types.
            weak += u32::from(cb.is_some_and(waits_for_done) || self.ir.path.contains(".test-d."));
            self.ir.tests.push(Test {
                sym: tsym,
                collected: true,
                strong,
                weak,
            });
        }
        self.ir.defs.push(Def {
            sym: tsym,
            kind: "function",
            line,
            scope: self.module,
        });
        if self.want.has(Want::BODIES) {
            self.ir.bodies.push(body_of(tsym, cb_text));
        }
        if self.want.has(Want::SKIPPED) {
            if ft.contains("only") && !self.defines_only {
                self.ir.skipped.push((tsym, "only"));
            } else if ft.contains("skip") || ft == "xit" || ft == "test.todo" {
                self.ir.skipped.push((tsym, "skip"));
            }
        }
        let prev = std::mem::replace(&mut self.owner, tsym);
        for a in args.children() {
            self.visit(a);
        }
        self.owner = prev;
        true
    }

    fn record_http(&mut self, n: Node, ft: &str, line: u32, site: u32) {
        let Some(args) = n.get(Field::Arguments) else {
            return;
        };
        let Some(first) = args.first() else {
            return;
        };
        if !matches!(first.kind(), Kind::Str | Kind::Template) {
            return;
        }
        let raw = unquote(first.text());
        if let Some(method) = ft.rsplit('.').next().and_then(http_method)
            && (raw.starts_with('/') || raw.starts_with("http"))
        {
            if ft.starts_with("app.") || ft.starts_with("router.") {
                self.ir.routes.push((
                    self.names[self.owner].to_string(),
                    method.into(),
                    canonical_path(raw),
                ));
            } else {
                self.ir
                    .requests
                    .push((line, site, method.into(), canonical_path(raw)));
            }
        } else if ft == "fetch" && (raw.starts_with('/') || raw.starts_with("http")) {
            self.ir
                .requests
                .push((line, site, "get".into(), canonical_path(raw)));
        }
    }
}
