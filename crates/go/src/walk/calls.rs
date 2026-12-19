//! Call, statement, and error-handling extraction for Go.

use super::*;

impl Walk<'_> {
    pub(super) fn if_stmt(&mut self, n: Node) {
        if let Some(cond) = n.child_by_field_name("condition")
            && self.text(cond).replace(' ', "") == "err!=nil"
        {
            let body = n
                .child_by_field_name("consequence")
                .map(|b| self.text(b).trim())
                .unwrap_or("");
            let how = if body.contains("return") || body.contains("panic(") {
                "reraises"
            } else if body == "{}" {
                "swallows"
            } else {
                "handles"
            };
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

    pub(super) fn ret_stmt(&mut self, n: Node) {
        let t = self.text(n);
        if t.contains("err") {
            self.ir.propagates.push((self.owner.clone(), self.line(n)));
        }
        if let Some(list) = n.named_child(0)
            && let Some(first) = list.named_child(0)
            && first.kind() == "identifier"
        {
            self.ir.flows.push(Flow {
                from: format!("local({},{})", quote(&self.owner), quote(self.text(first))),
                to: format!("ret({})", quote(&self.owner)),
                kind: "copy",
            });
        }
        self.children(n);
    }

    pub(super) fn assign(&mut self, n: Node) {
        if let (Some(l), Some(r)) = (
            n.child_by_field_name("left"),
            n.child_by_field_name("right"),
        ) {
            let lt = self.text(l).trim();
            if lt == "_" && self.text(r).contains('(') {
                let s = grasp_syntax::site(&mut self.sites, r);
                self.ir.discarded.push((self.line(r), s));
            } else if let (Some(lh), Some(rh)) = (l.named_child(0), r.named_child(0))
                && lh.kind() == "identifier"
                && rh.kind() == "identifier"
            {
                self.ir.flows.push(Flow {
                    from: format!("local({},{})", quote(&self.owner), quote(self.text(rh))),
                    to: format!("local({},{})", quote(&self.owner), quote(self.text(lh))),
                    kind: "copy",
                });
            }
        }
        self.children(n);
    }

    pub(super) fn expr_stmt(&mut self, n: Node) {
        grasp_syntax::record_discarded(&mut self.ir, &mut self.sites, n, "call_expression");
        self.children(n);
    }

    pub(super) fn call(&mut self, n: Node) {
        let site = grasp_syntax::site(&mut self.sites, n);
        let line = self.line(n);
        let Some(func) = n.child_by_field_name("function") else {
            return;
        };
        let ft = self.text(func).to_string();
        let name = ft.rsplit('.').next().unwrap_or(&ft).to_string();
        if ft == "panic" {
            self.ir.raises.push(Raise {
                owner: self.owner.clone(),
                line,
                in_handler: false,
                expr: Expr::Name("panic".into()),
                scope: self.module.clone(),
            });
        }
        if ft.starts_with("reflect.") {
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
        self.record_http(n, &ft, &name, line, site);
        self.ir.mentioned.insert(name.clone());
        let mut cargs = vec![];
        if let Some(args) = n.child_by_field_name("arguments") {
            let mut c = args.walk();
            for (i, a) in args.named_children(&mut c).enumerate() {
                cargs.push((ArgKey::Pos(i), self.expr(a)));
                if a.kind() == "identifier" {
                    self.ir.flows.push(Flow {
                        from: format!("local({},{})", quote(&self.owner), quote(self.text(a))),
                        to: format!("input({},{i})", self.at(line, site)),
                        kind: "copy",
                    });
                }
                self.visit(a);
            }
        }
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

    fn record_http(&mut self, n: Node, ft: &str, name: &str, line: u32, site: u32) {
        let Some(args) = n.child_by_field_name("arguments") else {
            return;
        };
        let Some(first) = args.named_child(0) else {
            return;
        };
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
        } else if matches!(ft, "http.Get" | "http.Post") {
            self.ir
                .requests
                .push((line, site, name.to_ascii_lowercase(), canonical_path(raw)));
        }
    }
}
