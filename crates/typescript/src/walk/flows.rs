//! Where values come from, and where they go.

use super::*;
use grasp_syntax::flow::{Sources, derived, distinct, push_flows};

/// Whether `n` is `a || b`, `a ?? b` or `a && b`, which give one of the two.
pub(super) fn either(n: Node) -> bool {
    let sides = (n.get(Field::Left), n.get(Field::Right));
    let (Some(l), Some(r)) = sides else {
        return false;
    };
    let (from, to) = (l.end() - n.start(), r.start() - n.start());
    let between = n.text().get(from as usize..to as usize).unwrap_or("");
    ["||", "??", "&&"].iter().any(|op| between.contains(op))
}

/// The field that a pair of an object, or of a pattern, is about, if its name is plain.
fn field_of(pair: Node) -> Option<String> {
    let name = pair.get(Field::Name)?.text();
    let computed = name.starts_with('[');
    (!computed).then(|| format!("field(\"any\",{})", quote(unquote(name))))
}

impl Walk {
    /// What flows from the value `n` to `to`.
    pub(super) fn flow_to(&mut self, to: String, n: Node) {
        if self.want.has(Want::FLOW) {
            let from = self.flow_sources(n);
            push_flows(&mut self.ir, &to, from);
        }
    }

    /// What flows from `value` to what `target` names.
    pub(super) fn flow_from(&mut self, target: Node, value: Node) {
        if self.want.has(Want::FLOW) {
            let from = self.flow_sources(value);
            self.flow_into(target, from);
        }
    }

    /// Lets `from` flow to what is assigned to: a name, a field, or each part of a pattern.
    pub(super) fn flow_into(&mut self, target: Node, from: Sources) {
        match target.kind() {
            Kind::Identifier => {
                let to = self.local(target.text());
                push_flows(&mut self.ir, &to, from);
            }
            Kind::Access => {
                let name = target.get(Field::Field).map_or("", Node::text);
                let to = format!("field(\"any\",{})", quote(name));
                push_flows(&mut self.ir, &to, from);
            }
            // `a[i] = b` changes `a`.
            Kind::Subscript => {
                if let Some(of) = target.first() {
                    self.flow_into(of, derived(from));
                }
            }
            Kind::Property => {}
            Kind::Pair => {
                if let Some(value) = target.get(Field::Value) {
                    let mut from = from;
                    from.extend(field_of(target).map(|field| (field, "copy")));
                    self.flow_into(value, from);
                }
            }
            // `a = b` in a pattern, where `b` stands in for what is missing.
            Kind::Assign => {
                if let (Some(l), Some(r)) = (target.get(Field::Left), target.get(Field::Right)) {
                    self.flow_into(l, from);
                    self.flow_from(l, r);
                }
            }
            _ => self.flow_apart(target, derived(from)),
        }
    }

    /// Lets `from` flow to each part of the pattern `target`, and each field to what takes it.
    fn flow_apart(&mut self, target: Node, from: Sources) {
        let fields = target.text().starts_with('{');
        let mut named = None;
        let mut last = None;
        for k in target.children() {
            if k.kind() == Kind::Property {
                named = Some(k);
                continue;
            }
            if let (true, Some(name)) = (k.is(Field::Value), last) {
                self.flow_from(name, k);
                continue;
            }
            let mut from = from.clone();
            let name = named.take().unwrap_or(k);
            let plain = name.kind() == Kind::Property || name.kind() == Kind::Identifier;
            if fields && plain && !name.text().starts_with('[') {
                let field = format!("field(\"any\",{})", quote(unquote(name.text())));
                from.push((field, "copy"));
            }
            self.flow_into(k, from);
            last = Some(k);
        }
    }

    /// `{ a: b, c }` puts `b` in the field `a`, and `c` in `c`.
    pub(super) fn object(&mut self, n: Node) {
        for k in n.children() {
            match k.kind() {
                Kind::Pair => {
                    if let (Some(to), Some(value)) = (field_of(k), k.get(Field::Value)) {
                        self.flow_to(to, value);
                    }
                }
                Kind::Identifier => {
                    self.flow_to(format!("field(\"any\",{})", quote(k.text())), k);
                }
                _ => {}
            }
        }
        self.children(n);
    }

    /// The same sources, of a value made from them.
    pub(super) fn derived(&mut self, n: Node) -> Sources {
        derived(self.flow_sources(n))
    }

    pub(super) fn flow_sources(&mut self, n: Node) -> Sources {
        distinct(grasp_syntax::deep(|| self.sources(n)))
    }

    fn sources(&mut self, n: Node) -> Sources {
        match n.kind() {
            Kind::Identifier => vec![(self.local(n.text()), "copy")],
            Kind::Call | Kind::New => {
                let s = self.sites.of(n);
                vec![(format!("result({})", self.place(n.line(), s)), "copy")]
            }
            Kind::Access => {
                let mut out = vec![];
                if let Some(prop) = n.get(Field::Field) {
                    out.push((format!("field(\"any\",{})", quote(prop.text())), "copy"));
                }
                if let Some(obj) = n.get(Field::Value) {
                    out.extend(self.derived(obj));
                }
                out
            }
            Kind::Parenthesized | Kind::Await | Kind::As => {
                n.first().map_or_else(Vec::new, |k| self.flow_sources(k))
            }
            Kind::Assign => {
                let right = n.get(Field::Right);
                right.map_or_else(Vec::new, |k| self.flow_sources(k))
            }
            Kind::Choice => self.each(n.children().skip(1)),
            Kind::Binary if either(n) => self.each(n.children()),
            // A function is not what it gives.
            Kind::Arrow
            | Kind::FunctionExpression
            | Kind::ClassExpression
            | Kind::Method
            | Kind::Type => vec![],
            _ => derived(self.each(n.children())),
        }
    }

    fn each<'t>(&mut self, all: impl Iterator<Item = Node<'t>>) -> Sources {
        let mut out = vec![];
        for k in all {
            out.extend(self.flow_sources(k));
        }
        out
    }
}
