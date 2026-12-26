//! Where values come from, where they go, and what the names they go to are.

use super::*;
use grasp_syntax::flow::{Sources, derived, distinct, push_flows};

/// What stands between two nodes in `n`.
fn between<'t>(n: Node<'t>, a: Node, b: Node) -> &'t str {
    let at = (a.end() - n.start()) as usize..(b.start() - n.start()) as usize;
    n.text().get(at).map_or("", str::trim)
}

impl Walk {
    pub(super) fn flow_to(&mut self, to: &str, n: Node) {
        if self.want.has(Want::FLOW) {
            let from = self.flow_sources(n);
            push_flows(&mut self.ir, to, from);
        }
    }

    /// Lets `from` flow to what is assigned to.
    fn flow_into(&mut self, target: Node, from: Sources) {
        match target.kind() {
            Kind::Identifier if target.text() == "_" => {}
            Kind::Identifier => {
                let to = self.local(target.text());
                push_flows(&mut self.ir, &to, from);
            }
            Kind::Selector => {
                let name = target.get(Field::Field).map_or("", Node::text);
                let to = format!("field(\"any\",{})", quote(name));
                push_flows(&mut self.ir, &to, from);
            }
            // `a[i] = b` and `*a = b` change `a`.
            Kind::Index | Kind::Parenthesized | Kind::Other => {
                if let Some(of) = target.first() {
                    self.flow_into(of, derived(from));
                }
            }
            _ => {}
        }
    }

    fn derived(&mut self, n: Node) -> Sources {
        derived(self.flow_sources(n))
    }

    pub(super) fn flow_sources(&mut self, n: Node) -> Sources {
        distinct(grasp_syntax::deep(|| self.sources(n)))
    }

    fn sources(&mut self, n: Node) -> Sources {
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
                if let Some(of) = n.get(Field::Value) {
                    out.extend(self.derived(of));
                }
                out
            }
            Kind::Parenthesized | Kind::TypeAssertion => {
                n.first().map_or_else(Vec::new, |k| self.flow_sources(k))
            }
            // `&a`, `*a`, `<-a`
            Kind::Other if n.text().starts_with(['&', '*', '<']) => {
                n.first().map_or_else(Vec::new, |k| self.flow_sources(k))
            }
            Kind::Composite => n
                .get(Field::Body)
                .map_or_else(Vec::new, |b| self.derived(b)),
            Kind::KeyValue => {
                // The key may be the name of a field.
                let key = n.get(Field::Left).filter(|k| k.kind() != Kind::Identifier);
                let both = key.into_iter().chain(n.get(Field::Right));
                both.flat_map(|k| self.derived(k)).collect()
            }
            // A function is not what it gives.
            Kind::FuncLiteral => vec![],
            _ => n.children().flat_map(|k| self.derived(k)).collect(),
        }
    }

    /// `T{A: b}` puts `b` in the field `A`.
    pub(super) fn composite(&mut self, n: Node) {
        for x in n.get(Field::Body).into_iter().flat_map(Node::children) {
            if let (Some(key), Some(value)) = (x.get(Field::Left), x.get(Field::Right))
                && key.kind() == Kind::Identifier
            {
                self.flow_to(&format!("field(\"any\",{})", quote(key.text())), value);
                self.visit(value);
            } else {
                self.visit(x);
            }
        }
    }

    pub(super) fn assign(&mut self, n: Node) {
        let (Some(l), Some(r)) = (n.get(Field::Left), n.get(Field::Right)) else {
            return self.children(n);
        };
        let op = between(n, l, r);
        for (lh, rh) in l.children().zip(r.children()) {
            if self.want.has(Want::DISCARDED) && lh.text() == "_" && rh.kind() == Kind::Call {
                let s = self.sites.of(rh);
                self.ir.discarded.push((rh.line(), s));
            }
        }
        self.give(l, r, op != "=" && op != ":=");
        if op == ":=" {
            let names: Vec<Node> = l.children().collect();
            self.bind_names(&names, r, None);
        } else {
            self.children(l);
        }
        self.children(r);
    }

    /// Lets each value of `r` flow to its place in `l`, or the only one to every place.
    fn give(&mut self, l: Node, r: Node, partly: bool) {
        if !self.want.has(Want::FLOW) {
            return;
        }
        let one = r.children().count() == 1;
        for (i, target) in l.children().enumerate() {
            if let Some(value) = r.children().nth(if one { 0 } else { i }) {
                let from = match partly {
                    true => self.derived(value),
                    false => self.flow_sources(value),
                };
                self.flow_into(target, from);
            }
        }
    }

    /// Binds names to the values that stand opposite, or to the parts of the only one.
    fn bind_names(&mut self, names: &[Node], values: Node, ann: Option<&Expr>) {
        let values: Vec<Node> = values.children().collect();
        for (i, name) in names.iter().enumerate() {
            if name.kind() != Kind::Identifier {
                continue;
            }
            let value = match values[..] {
                [one] if names.len() > 1 => match (one.kind(), i) {
                    (Kind::Call, _) => {
                        let call = self.expr(one);
                        Expr::Sub(Box::new(call), Box::new(Expr::Int(i as i128)))
                    }
                    // `a, ok := b.(T)`
                    (Kind::TypeAssertion, 0) => self.expr(one),
                    _ => Expr::Unknown,
                },
                _ => values.get(i).map_or(Expr::Absent, |v| self.expr(*v)),
            };
            self.bind_local(name.text(), value, ann.cloned());
        }
    }

    /// `for a, b := range c`: both come from `c`.
    pub(super) fn range(&mut self, n: Node) {
        let (Some(l), Some(r)) = (n.get(Field::Left), n.get(Field::Right)) else {
            return self.children(n);
        };
        let from = self.derived(r);
        for target in l.children() {
            if self.want.has(Want::FLOW) {
                self.flow_into(target, from.clone());
            }
            if between(n, l, r).starts_with(":=") {
                self.bind_local(target.text(), Expr::Unknown, None);
            }
        }
        self.visit(r);
    }

    pub(super) fn val_spec(&mut self, n: Node, kind: &'static str) {
        let ty = n.get(Field::Type);
        let ann = ty.map(|t| self.ty(t));
        let names: Vec<Node> = n.children().filter(|c| c.is(Field::Name)).collect();
        let value = n.get(Field::Value);
        if self.scope == self.file {
            let values: Vec<Node> = value.into_iter().flat_map(Node::children).collect();
            for (i, name) in names.iter().enumerate() {
                let sym = self.def(n, name.text(), kind, self.module);
                let is = match values.len() == names.len() {
                    true => self.expr(values[i]),
                    false => Expr::Absent,
                };
                self.bind_var(self.module, name.text(), sym, is, ann.clone());
            }
        } else if let Some(value) = value {
            self.bind_names(&names, value, ann.as_ref());
        } else {
            for name in &names {
                self.bind_local(name.text(), Expr::Absent, ann.clone());
            }
        }
        if let Some(value) = value {
            if self.want.has(Want::FLOW) {
                let one = value.children().count() == 1;
                for (i, name) in names.iter().enumerate() {
                    if let Some(v) = value.children().nth(if one { 0 } else { i }) {
                        let from = self.flow_sources(v);
                        self.flow_into(*name, from);
                    }
                }
            }
            self.visit(value);
        }
    }
}
