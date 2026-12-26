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

/// How a call marks the tests in it, or the one it is: `test.only`, `xdescribe`.
fn mark(ft: &str) -> Option<&'static str> {
    let says = |word: &str| ft.split('.').skip(1).any(|part| part == word);
    if says("only") || matches!(ft, "fit" | "fdescribe") {
        Some("only")
    } else if says("skip") || says("todo") || matches!(ft, "xit" | "xtest" | "xdescribe") {
        Some("skip")
    } else {
        None
    }
}

/// The name by which a call calls `func`: `?` if it has none.
fn called<'t>(func: Node<'t>) -> &'t str {
    let name = match func.kind() {
        Kind::Access => return func.get(Field::Field).map_or("?", Node::text),
        Kind::Parenthesized | Kind::As => return func.first().map_or("?", called),
        // `a!`
        _ => func.text().trim_end_matches('!'),
    };
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '#');
    match name.chars().all(word) {
        true => name,
        false => "?",
    }
}

/// The `a` of `f(x, { key: "a" })`.
fn option<'t>(args: Node<'t>, key: &str) -> Option<&'t str> {
    let options = args.children().nth(1)?;
    let pair = options.children().find(|p| {
        let name = p.get(Field::Name).or(p.first());
        p.kind() == Kind::Pair && name.is_some_and(|n| unquote(n.text()) == key)
    })?;
    let value = pair.last().filter(|v| v.kind() == Kind::Str)?;
    Some(unquote(value.text()))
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
        let Some(ctor) = n.get(Field::Function) else {
            return self.children(n);
        };
        if self.want.has(Want::DYNAMIC)
            && matches!(
                ctor.text(),
                "Function" | "globalThis.Function" | "window.Function"
            )
        {
            let place = (n.line(), self.sites.of(n), "eval");
            self.ir.dynamic.push(place);
        }
        self.visit(ctor);
        self.made(n, ctor, false);
        for k in n.children() {
            if !k.is(Field::Function) && !k.is(Field::Arguments) {
                self.visit(k);
            }
        }
    }

    /// `a.b.c`: a mention of it, and each three names of it in a row.
    pub(super) fn member_expr(&mut self, n: Node) {
        let whole = self.expr(n);
        self.refer(n, whole);
        let mut at = n;
        while at.kind() == Kind::Access {
            let (Some(obj), Some(prop)) = (at.get(Field::Value), at.get(Field::Field)) else {
                return;
            };
            if self.want.has(Want::ACCESS)
                && obj.kind() == Kind::Access
                && let (Some(root), Some(mid)) = (obj.get(Field::Value), obj.get(Field::Field))
                && (root.kind() == Kind::Identifier || root.text() == "import.meta")
            {
                self.ir.access.push(Access {
                    owner: self.at.owner,
                    line: at.line(),
                    names: [prop, mid, root].map(|n| self.names.get(n.text())),
                });
            }
            at = obj;
        }
        if at.kind() != Kind::Identifier {
            self.visit(at);
        }
    }

    pub(super) fn call(&mut self, n: Node) {
        let Some(func) = n.get(Field::Function) else {
            return;
        };
        let ft = func.text();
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
        // Everything in `describe.only(..)` is marked.
        let ft = runner(func);
        let group = matches!(
            ft.split('.').next(),
            Some("describe" | "suite" | "context" | "fdescribe" | "xdescribe")
        );
        let before = self.marked;
        if group {
            self.marked = mark(ft).or(before);
        }
        self.made(n, func, owned_test);
        self.marked = before;
    }

    /// The call or `new` that `n` is, of `func`, with its arguments, which a test has `read`.
    fn made(&mut self, n: Node, func: Node, read: bool) {
        let name = called(func);
        let (line, site) = (n.line(), self.sites.of(n));
        if self.want.has(Want::NAMES) {
            let called = self.names.get(name);
            self.ir.mentioned.insert(called);
            self.ir.names.insert(called);
        }
        let mut args = vec![];
        if let Some(list) = n.get(Field::Arguments) {
            // Before the values in a tagged template comes its text.
            let before = usize::from(list.kind() == Kind::Template);
            for (i, a) in list.children().enumerate().map(|(i, a)| (i + before, a)) {
                if self.want.has(Want::ARGS) {
                    args.push((ArgKey::Pos(i), self.expr(a)));
                }
                if !read {
                    self.flow_to(format!("input({},{i})", self.place(line, site)), a);
                    self.visit(a);
                }
            }
        }
        if self.want.has(Want::CALLS) {
            let func = self.expr(func);
            self.ir.calls.push(Call {
                site,
                line,
                owner: self.at.owner,
                ctx: self.at.ctx,
                param: self.at.param,
                name: self.names.get(name),
                func,
                args,
                scope: self.at.look,
            });
        }
    }

    pub(super) fn assign_expr(&mut self, n: Node) {
        if let (Some(l), Some(r)) = (n.get(Field::Left), n.get(Field::Right)) {
            self.flow_from(l, r);
            if n.kind() == Kind::Assign {
                self.common_export(l, r);
            }
        }
        // `test.only = (name, f) => it.only(name, wrapped(f))` focuses nothing by itself.
        let field = n.get(Field::Left).and_then(|l| l.get(Field::Field));
        let only = field.is_some_and(|f| f.text() == "only");
        let before = self.defines_only;
        self.defines_only |= only;
        for k in n.children() {
            match k.kind() {
                // `{a: b} = c` gives nothing to a field.
                Kind::Object if k.is(Field::Left) => self.children(k),
                _ => self.visit(k),
            }
        }
        self.defines_only = before;
    }

    pub(super) fn comparison(&mut self, n: Node) {
        if self.want.has(Want::COMPARES)
            && let (Some(left), Some(right)) = (n.get(Field::Left), n.get(Field::Right))
        {
            let (left, right) = (vec![self.expr(left)], vec![self.expr(right)]);
            for (left, right) in [(left.clone(), right.clone()), (right, left)] {
                self.ir.compares.push(Compare {
                    owner: self.at.owner,
                    line: n.line(),
                    left,
                    right,
                    scope: self.at.look,
                });
            }
        }
        self.children(n);
    }

    fn record_test(&mut self, n: Node, ft: &str) -> bool {
        let runs = matches!(
            ft.split('.').next(),
            Some("test" | "it" | "xit" | "xtest" | "fit")
        );
        let mut marks = ft.split('.').skip(1);
        let own = |m: &str| {
            matches!(
                m,
                "skip" | "only" | "todo" | "concurrent" | "sequential" | "fails" | "failing"
            )
        };
        if !runs || !marks.all(own) {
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
            match mark(ft).or(self.marked) {
                Some("only") if self.defines_only => {}
                Some(how) => self.ir.skipped.push((tsym, how)),
                None => {}
            }
        }
        let prev = std::mem::replace(&mut self.at.owner, tsym);
        for a in args.children() {
            self.visit(a);
        }
        self.at.owner = prev;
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
                    self.names[self.at.owner].to_string(),
                    method.into(),
                    canonical_path(raw),
                ));
            } else {
                self.ir
                    .requests
                    .push((line, site, method.into(), canonical_path(raw)));
            }
        } else if ft == "fetch" && (raw.starts_with('/') || raw.starts_with("http")) {
            let method = option(args, "method").and_then(http_method);
            let request = (
                line,
                site,
                method.unwrap_or("get").into(),
                canonical_path(raw),
            );
            self.ir.requests.push(request);
        }
    }
}
