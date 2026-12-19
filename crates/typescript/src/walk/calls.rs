//! Call, test, route, and request extraction for TypeScript/JavaScript.

use super::*;

impl Walk<'_> {
    pub(super) fn call(&mut self, n: Node) {
        let site = self.site(n);
        let line = self.line(n);
        let Some(func) = n.child_by_field_name("function") else {
            return;
        };
        let ft = self.text(func).to_string();
        let name = ft.rsplit('.').next().unwrap_or(&ft).to_string();
        if ft == "eval" || ft == "Function" {
            self.ir.dynamic.push((line, site, "eval"));
        } else if func.kind() == "import" {
            self.ir.dynamic.push((line, site, "dynamic_import"));
        }
        let owned_test = self.record_test(n, &ft);
        self.record_http(n, &ft, line, site);
        self.ir.mentioned.insert(name.clone());
        let mut cargs = vec![];
        if let Some(args) = n.child_by_field_name("arguments") {
            let mut c = args.walk();
            for (i, a) in args.named_children(&mut c).enumerate() {
                cargs.push((ArgKey::Pos(i), self.expr(a)));
                if !owned_test {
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

    pub(super) fn binary_expr(&mut self, n: Node) {
        if let (Some(left), Some(op), Some(right)) = (
            n.child_by_field_name("left"),
            n.child_by_field_name("operator"),
            n.child_by_field_name("right"),
        ) && matches!(
            self.text(op),
            "===" | "!==" | "==" | "!=" | "<" | "<=" | ">" | ">="
        ) {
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
        if !matches!(ft, "test" | "it" | "test.skip" | "it.skip" | "xit") {
            return false;
        }
        let Some(args) = n.child_by_field_name("arguments") else {
            return false;
        };
        let Some(first) = args.named_child(0) else {
            return false;
        };
        let tname = unquote(self.text(first)).replace(' ', "_");
        let tsym = format!("{}.test_{tname}", self.module);
        let skipped = ft.contains("skip") || ft == "xit";
        let body_text = self.text(args);
        let strong = body_text.matches(".toBe(").count()
            + body_text.matches(".toEqual(").count()
            + body_text.matches(".toStrictEqual(").count();
        let weak = (body_text.matches("expect(").count()
            + body_text.matches("expectTypeOf(").count())
        .saturating_sub(strong);
        let line = self.line(n);
        self.ir.tests.push(Test {
            sym: tsym.clone(),
            collected: true,
            strong: strong as u32,
            weak: weak as u32,
        });
        self.ir.defs.push(Def {
            sym: tsym.clone(),
            kind: "function",
            line,
            scope: self.module.clone(),
        });
        if skipped {
            self.ir.skipped.push((tsym.clone(), "skip"));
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
        let Some(first) = args.named_child(0) else {
            return;
        };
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
        } else if ft == "fetch" {
            self.ir
                .requests
                .push((line, site, "get".into(), canonical_path(raw)));
        }
    }
}
