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

pub(super) fn count_asserts(body_text: &str) -> (u32, u32) {
    let b = body_text.as_bytes();
    let (mut expect_strong, mut assert_strong, mut expect_all, mut assert_ok) =
        (0usize, 0usize, 0usize, 0usize);
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'.' if b[i..].starts_with(b".toBe(") => {
                expect_strong += 1;
                i += 6;
            }
            b'.' if b[i..].starts_with(b".toEqual(") => {
                expect_strong += 1;
                i += 9;
            }
            b'.' if b[i..].starts_with(b".toStrictEqual(") => {
                expect_strong += 1;
                i += 15;
            }
            b'e' if b[i..].starts_with(b"expect(") => {
                expect_all += 1;
                i += 7;
            }
            b'e' if b[i..].starts_with(b"expectTypeOf(") => {
                expect_all += 1;
                i += 13;
            }
            b'a' if b[i..].starts_with(b"assert.") => {
                let r = &b[i + 7..];
                if r.starts_with(b"strictEqual(") {
                    assert_strong += 1;
                    i += 19;
                } else if r.starts_with(b"deepStrictEqual(") {
                    assert_strong += 1;
                    i += 23;
                } else if r.starts_with(b"equal(") {
                    assert_strong += 1;
                    i += 13;
                } else if r.starts_with(b"deepEqual(") {
                    assert_strong += 1;
                    i += 17;
                } else if r.starts_with(b"ok(") {
                    assert_ok += 1;
                    i += 10;
                } else {
                    i += 7;
                }
            }
            _ => i += 1,
        }
    }
    let weak = expect_all.saturating_sub(expect_strong) + assert_ok;
    ((expect_strong + assert_strong) as u32, weak as u32)
}

pub(super) fn catch_how(body: Node) -> &'static str {
    let mut c = body.walk();
    let mut has_code = false;
    for k in body.named_children(&mut c) {
        if k.kind() != "comment" {
            has_code = true;
            break;
        }
    }
    if !has_code {
        "swallows"
    } else if has_throw_stmt(body) {
        "reraises"
    } else {
        "handles"
    }
}

fn has_throw_stmt(n: Node) -> bool {
    let mut c = n.walk();
    for k in n.named_children(&mut c) {
        match k.kind() {
            "throw_statement" => return true,
            "comment"
            | "string"
            | "template_string"
            | "function_declaration"
            | "arrow_function"
            | "function_expression"
            | "method_definition" => {}
            _ => {
                if has_throw_stmt(k) {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) fn body_of(sym: &str, text: &str) -> Body {
    let digest = Sha256::digest(text.as_bytes());
    let hash = hex8(&digest);
    let size = text.lines().count() as u32;
    Body {
        sym: sym.into(),
        hash,
        size,
    }
}

impl Walk<'_> {
    pub(super) fn new_expr(&mut self, n: Node) {
        if self.want.has(Want::DYNAMIC)
            && let Some(ctor) = n.child_by_field_name("constructor")
        {
            let ct = self.text(ctor);
            if matches!(ct, "Function" | "globalThis.Function" | "window.Function") {
                let site = self.site(n);
                let line = self.line(n);
                self.ir.dynamic.push((line, site, "eval"));
            }
        }
        self.children(n);
    }

    pub(super) fn member_expr(&mut self, n: Node) {
        if self.want.has(Want::ACCESS)
            && let (Some(obj), Some(prop)) = (
                n.child_by_field_name("object"),
                n.child_by_field_name("property"),
            )
            && obj.kind() == "member_expression"
            && let (Some(root), Some(mid)) = (
                obj.child_by_field_name("object"),
                obj.child_by_field_name("property"),
            )
            && matches!(root.kind(), "identifier" | "type_identifier")
        {
            self.ir.access.push(Access {
                owner: self.owner.clone(),
                line: self.line(n),
                names: [
                    self.text(prop).into(),
                    self.text(mid).into(),
                    self.text(root).into(),
                ],
            });
        }
        self.children(n);
    }

    pub(super) fn call(&mut self, n: Node) {
        let Some(func) = n.child_by_field_name("function") else {
            return;
        };
        let ft = &self.src[func.byte_range()];
        let name = ft.rsplit('.').next().unwrap_or(ft);
        let site = self.site(n);
        let line = self.line(n);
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
            } else if func.kind() == "import" {
                self.ir.dynamic.push((line, site, "dynamic_import"));
            }
        }
        self.visit(func);
        let owned_test =
            if self.want.0 & (Want::TESTS | Want::SKIPPED | Want::BODIES | Want::DEFS) != 0 {
                self.record_test(n, ft)
            } else {
                false
            };
        if self.want.0 & (Want::ROUTES | Want::REQUESTS) != 0 {
            self.record_http(n, ft, line, site);
        }
        if self.want.has(Want::NAMES) {
            self.ir.mentioned.insert(name.to_string());
        }
        let need_call = self.want.has(Want::CALLS);
        let need_args = self.want.has(Want::ARGS);
        let need_flow = self.want.has(Want::FLOW);
        let mut cargs = vec![];
        if let Some(args) = n.child_by_field_name("arguments") {
            let mut c = args.walk();
            for (i, a) in args.named_children(&mut c).enumerate() {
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
            self.ir.calls.push(Call {
                site,
                line,
                owner: self.owner.clone(),
                ctx: "body",
                param: None,
                name: name.to_string(),
                func: self.expr(func),
                args: cargs,
                scope: self.scope.clone(),
            });
        }
    }

    pub(super) fn flow_sources(&mut self, n: Node) -> Vec<(String, &'static str)> {
        match n.kind() {
            "identifier" => vec![(
                format!("local({},{})", quote(&self.owner), quote(self.text(n))),
                "copy",
            )],
            "call_expression" => {
                let s = grasp_syntax::site(&mut self.sites, n);
                vec![(format!("result({})", self.at(self.line(n), s)), "copy")]
            }
            "member_expression" => {
                let mut out = vec![];
                if let Some(prop) = n.child_by_field_name("property") {
                    out.push((format!("field(\"any\",{})", quote(self.text(prop))), "copy"));
                }
                if let Some(obj) = n.child_by_field_name("object") {
                    for (src, _) in self.flow_sources(obj) {
                        out.push((src, "derived"));
                    }
                }
                out
            }
            "parenthesized_expression" | "await_expression" | "as_expression" => n
                .named_child(0)
                .map_or_else(Vec::new, |k| self.flow_sources(k)),
            "binary_expression"
            | "template_string"
            | "template_substitution"
            | "subscript_expression" => {
                let mut out = vec![];
                let mut c = n.walk();
                for k in n.named_children(&mut c) {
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
            && let (Some(l), Some(r)) = (
                n.child_by_field_name("left"),
                n.child_by_field_name("right"),
            )
            && l.kind() == "identifier"
        {
            let dst = format!("local({},{})", quote(&self.owner), quote(self.text(l)));
            let srcs = self.flow_sources(r);
            grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
        }
        self.children(n);
    }

    pub(super) fn binary_expr(&mut self, n: Node) {
        if self.want.has(Want::COMPARES)
            && let (Some(left), Some(op), Some(right)) = (
                n.child_by_field_name("left"),
                n.child_by_field_name("operator"),
                n.child_by_field_name("right"),
            )
            && matches!(
                self.text(op),
                "===" | "!==" | "==" | "!=" | "<" | "<=" | ">" | ">="
            )
        {
            self.ir.compares.push(Compare {
                owner: self.owner.clone(),
                line: self.line(n),
                left: vec![self.expr(left)],
                right: vec![self.expr(right)],
                scope: self.scope.clone(),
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
        let Some(args) = n.child_by_field_name("arguments") else {
            return false;
        };
        let Some(first) = first_non_comment(args) else {
            return false;
        };
        let tname = unquote(self.text(first)).replace(' ', "_");
        let tsym = format!("{}.test_{tname}", self.module);
        let cb_body = nth_non_comment(args, 1).and_then(|cb| cb.child_by_field_name("body"));
        let cb_text = cb_body.map_or("", |b| &self.src[b.byte_range()]);
        let line = self.line(n);
        if self.want.has(Want::TESTS) {
            let (strong, weak) = count_asserts(cb_text);
            self.ir.tests.push(Test {
                sym: tsym.clone(),
                collected: true,
                strong,
                weak,
            });
        }
        self.ir.defs.push(Def {
            sym: tsym.clone(),
            kind: "function",
            line,
            scope: self.module.clone(),
        });
        if self.want.has(Want::BODIES) {
            self.ir.bodies.push(body_of(&tsym, cb_text));
        }
        if self.want.has(Want::SKIPPED) {
            if ft.contains("only") {
                self.ir.skipped.push((tsym.clone(), "only"));
            } else if ft.contains("skip") || ft == "xit" || ft == "test.todo" {
                self.ir.skipped.push((tsym.clone(), "skip"));
            }
        }
        let prev = std::mem::replace(&mut self.owner, tsym);
        let mut c = args.walk();
        for a in args.named_children(&mut c) {
            self.visit(a);
        }
        self.owner = prev;
        true
    }

    fn record_http(&mut self, n: Node, ft: &str, line: u32, site: u32) {
        let Some(args) = n.child_by_field_name("arguments") else {
            return;
        };
        let Some(first) = first_non_comment(args) else {
            return;
        };
        if !matches!(first.kind(), "string" | "template_string") {
            return;
        }
        let raw = unquote(self.text(first));
        if let Some(method) = ft.rsplit('.').next().and_then(http_method)
            && (raw.starts_with('/') || raw.starts_with("http"))
        {
            if ft.starts_with("app.") || ft.starts_with("router.") {
                self.ir
                    .routes
                    .push((self.owner.clone(), method.into(), canonical_path(raw)));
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
