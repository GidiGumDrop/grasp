//! Call, statement, and error-handling extraction for Go.

use super::*;

fn is_err_not_nil(cond: Node, src: &str) -> bool {
    if cond.kind() != "binary_expression" {
        return false;
    }
    let (Some(l), Some(op), Some(r)) = (
        cond.child_by_field_name("left"),
        cond.child_by_field_name("operator"),
        cond.child_by_field_name("right"),
    ) else {
        return false;
    };
    if &src[op.byte_range()] != "!=" {
        return false;
    }
    let (lt, rt) = (&src[l.byte_range()], &src[r.byte_range()]);
    (lt == "err" && rt == "nil") || (lt == "nil" && rt == "err")
}

fn go_catch_how(body: Node, src: &str) -> &'static str {
    let mut c = body.walk();
    let has_code = body.named_children(&mut c).any(|k| k.kind() != "comment");
    if !has_code {
        "swallows"
    } else if has_return_or_panic(body, src) {
        "reraises"
    } else {
        "handles"
    }
}

fn has_return_or_panic(n: Node, src: &str) -> bool {
    let mut c = n.walk();
    for k in n.named_children(&mut c) {
        match k.kind() {
            "return_statement" => return true,
            "call_expression" => {
                if k.child_by_field_name("function")
                    .is_some_and(|f| &src[f.byte_range()] == "panic")
                {
                    return true;
                }
                if has_return_or_panic(k, src) {
                    return true;
                }
            }
            "comment" | "interpreted_string_literal" | "raw_string_literal" | "func_literal" => {}
            _ => {
                if has_return_or_panic(k, src) {
                    return true;
                }
            }
        }
    }
    false
}

fn has_err_ident(n: Node, src: &str) -> bool {
    if n.kind() == "identifier" && &src[n.byte_range()] == "err" {
        return true;
    }
    if matches!(
        n.kind(),
        "comment" | "interpreted_string_literal" | "raw_string_literal" | "func_literal"
    ) {
        return false;
    }
    let mut c = n.walk();
    n.named_children(&mut c).any(|k| has_err_ident(k, src))
}

impl Walk<'_> {
    pub(super) fn if_stmt(&mut self, n: Node) {
        if self.want.has(Want::CATCHES)
            && let Some(cond) = n.child_by_field_name("condition")
            && is_err_not_nil(cond, self.src)
        {
            let how = n
                .child_by_field_name("consequence")
                .map_or("handles", |b| go_catch_how(b, self.src));
            self.ir.catches.push(Catch {
                owner: self.owner.clone(),
                line: self.line(n),
                expr: Expr::Name("error".into()),
                scope: self.module.clone(),
                how,
            });
        }
        self.children(n);
    }

    fn flow_sources(&mut self, n: Node) -> Vec<(String, &'static str)> {
        match n.kind() {
            "identifier" => vec![(
                format!("local({},{})", quote(&self.owner), quote(self.text(n))),
                "copy",
            )],
            "call_expression" => {
                let s = grasp_syntax::site(&mut self.sites, n);
                vec![(format!("result({})", self.at(self.line(n), s)), "copy")]
            }
            "selector_expression" => {
                let mut out = vec![];
                if let Some(field) = n.child_by_field_name("field") {
                    out.push((
                        format!("field(\"any\",{})", quote(self.text(field))),
                        "copy",
                    ));
                }
                if let Some(op) = n.child_by_field_name("operand") {
                    for (src, _) in self.flow_sources(op) {
                        out.push((src, "derived"));
                    }
                }
                out
            }
            "parenthesized_expression" | "type_assertion_expression" => n
                .named_child(0)
                .map_or_else(Vec::new, |k| self.flow_sources(k)),
            "binary_expression" | "index_expression" => {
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

    pub(super) fn ret_stmt(&mut self, n: Node) {
        if self.want.has(Want::PROPAGATES) && has_err_ident(n, self.src) {
            self.ir.propagates.push((self.owner.clone(), self.line(n)));
        }
        if self.want.has(Want::FLOW)
            && let Some(list) = first_non_comment(n)
            && let Some(first) = first_non_comment(list)
        {
            let dst = format!("ret({})", quote(&self.owner));
            let srcs = self.flow_sources(first);
            grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
        }
        self.children(n);
    }

    pub(super) fn assign(&mut self, n: Node) {
        if let (Some(l), Some(r)) = (
            n.child_by_field_name("left"),
            n.child_by_field_name("right"),
        ) {
            let mut lc = l.walk();
            let mut rc = r.walk();
            let ls: Vec<Node> = l
                .named_children(&mut lc)
                .filter(|k| k.kind() != "comment")
                .collect();
            let rs: Vec<Node> = r
                .named_children(&mut rc)
                .filter(|k| k.kind() != "comment")
                .collect();
            if self.want.has(Want::DISCARDED) {
                for (lh, rh) in ls.iter().zip(rs.iter()) {
                    if self.text(*lh) == "_" && rh.kind() == "call_expression" {
                        let s = grasp_syntax::site(&mut self.sites, *rh);
                        self.ir.discarded.push((self.line(*rh), s));
                    }
                }
            }
            if self.want.has(Want::FLOW) {
                for (lh, rh) in ls.iter().zip(rs.iter()) {
                    if lh.kind() == "identifier" && self.text(*lh) != "_" {
                        let dst =
                            format!("local({},{})", quote(&self.owner), quote(self.text(*lh)));
                        let srcs = self.flow_sources(*rh);
                        grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
                    }
                }
            }
        }
        self.children(n);
    }

    pub(super) fn expr_stmt(&mut self, n: Node) {
        if self.want.has(Want::DISCARDED) {
            grasp_syntax::record_discarded(&mut self.ir, &mut self.sites, n, "call_expression");
        }
        self.children(n);
    }

    pub(super) fn call(&mut self, n: Node) {
        let Some(func) = n.child_by_field_name("function") else {
            return;
        };
        let ft = self.text(func).to_string();
        let name = ft.rsplit('.').next().unwrap_or(&ft).to_string();
        let site = grasp_syntax::site(&mut self.sites, n);
        let line = self.line(n);
        if self.want.has(Want::RAISES) && ft == "panic" {
            self.ir.raises.push(Raise {
                owner: self.owner.clone(),
                line,
                in_handler: false,
                expr: Expr::Name("panic".into()),
                scope: self.module.clone(),
            });
        }
        if self.want.has(Want::DYNAMIC) && ft.starts_with("reflect.") {
            self.ir.dynamic.push((line, site, "reflection"));
        }
        if matches!(name.as_str(), "Skip" | "Skipf" | "SkipNow") {
            self.skipped = true;
        }
        if matches!(name.as_str(), "Equal" | "DeepEqual" | "Equalf") {
            self.asserts.0 += 1;
        } else if matches!(
            name.as_str(),
            "Error" | "Errorf" | "Fatal" | "Fatalf" | "True" | "False"
        ) {
            self.asserts.1 += 1;
        }
        if self.want.0 & (Want::ROUTES | Want::REQUESTS) != 0 {
            self.record_http(n, &ft, &name, line, site);
        }
        if self.want.has(Want::NAMES) {
            self.ir.mentioned.insert(name.clone());
        }
        self.visit(func);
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
                if need_flow {
                    let dst = format!("input({},{i})", self.at(line, site));
                    let srcs = self.flow_sources(a);
                    grasp_syntax::push_flows(&mut self.ir, &dst, srcs);
                }
                self.visit(a);
            }
        }
        if need_call {
            self.ir.calls.push(Call {
                site,
                line,
                owner: self.owner.clone(),
                ctx: "body",
                param: None,
                name,
                func: self.expr(func),
                args: cargs,
                scope: self.scope.clone(),
            });
        }
    }

    fn record_http(&mut self, n: Node, ft: &str, name: &str, line: u32, site: u32) {
        let Some(args) = n.child_by_field_name("arguments") else {
            return;
        };
        let Some(first) = first_non_comment(args) else {
            return;
        };
        if !matches!(
            first.kind(),
            "interpreted_string_literal" | "raw_string_literal"
        ) {
            return;
        }
        let raw = unquote(self.text(first));
        if (name == "HandleFunc" || name == "Handle") && raw.starts_with('/') {
            self.ir
                .routes
                .push((self.owner.clone(), "get".into(), canonical_path(raw)));
        } else if matches!(name, "GET" | "POST" | "PUT" | "PATCH" | "DELETE")
            && raw.starts_with('/')
        {
            self.ir.routes.push((
                self.owner.clone(),
                name.to_ascii_lowercase(),
                canonical_path(raw),
            ));
        } else if matches!(ft, "http.Get" | "http.Post")
            && (raw.starts_with('/') || raw.starts_with("http"))
        {
            self.ir
                .requests
                .push((line, site, name.to_ascii_lowercase(), canonical_path(raw)));
        }
    }
}
