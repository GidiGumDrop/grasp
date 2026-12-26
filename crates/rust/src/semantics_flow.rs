//! Data flow inside a function: where values come from, and where they go.

use super::Semantics;
use crate::parse::{Kind, Node, inline_names, macro_names};
use crate::walk::functions::pattern_names;
use grasp_ir::Want;
use grasp_syntax::flow::{Sources, derived, distinct, push_flows};
use grasp_syntax::{quote, tree::Field};

fn field(name: &str) -> String {
    format!("field(\"any\",{})", quote(name))
}

/// Whether what a call names is a variant or a type, which holds what it is given.
fn makes(f: Node) -> bool {
    let name = match f.kind() {
        Kind::ScopedIdentifier => f.get(Field::Name),
        Kind::Identifier => Some(f),
        _ => None,
    };
    name.is_some_and(|n| n.text().starts_with(char::is_uppercase))
}

fn given<'t>(call: Node<'t>) -> impl Iterator<Item = Node<'t>> {
    let args = call.get(Field::Arguments).into_iter();
    let args = args.flat_map(Node::children);
    args.filter(|a| a.kind() != Kind::AttributeItem)
}

impl Semantics<'_> {
    /// What flows from the value `n` to where `to` says.
    pub(super) fn flow(&mut self, n: Node, to: impl FnOnce(&Self) -> String) {
        if self.want.has(Want::FLOW) {
            let (from, to) = (self.sources(n), to(self));
            push_flows(self.ir, &to, from);
        }
    }

    pub(super) fn ret(&self) -> String {
        format!("ret({})", quote(&self.names[self.owner]))
    }

    /// The parameters of the function `n`, by the places callers pass them in.
    pub(super) fn parameter_flows(&mut self, n: Node) {
        if !self.want.has(Want::FLOW) {
            return;
        }
        let params = n.get(Field::Parameters).into_iter();
        let params = params.flat_map(Node::children);
        let passed = params.filter(|p| p.kind() == Kind::Parameter);
        for (i, p) in passed.enumerate() {
            if let Some(pattern) = p.get(Field::Pattern) {
                let from = format!("param({},{i})", quote(&self.names[self.owner]));
                self.into(pattern, vec![(from, "copy")]);
            }
        }
    }

    /// Each argument of a call or a macro, by its place.
    pub(super) fn argument_flows(&mut self, n: Node) {
        if !self.want.has(Want::FLOW) {
            return;
        }
        let site = self.found.sites.of(n);
        for (i, a) in given(n).enumerate() {
            let from = match n.kind() {
                Kind::MacroCall => self.macro_argument(a),
                _ => self.sources(a),
            };
            let to = format!("input({},{i})", self.at(n.line(), site));
            push_flows(self.ir, &to, from);
        }
    }

    /// `"{a}"` holds `a`, in a macro.
    fn macro_argument(&mut self, a: Node) -> Sources {
        match a.kind() {
            Kind::Str | Kind::RawStr => {
                let names = inline_names(a.text()).into_iter();
                names.map(|name| (self.local(name), "derived")).collect()
            }
            _ => self.sources(a),
        }
    }

    /// Lets `from` flow to every name of the pattern `p`.
    fn into(&mut self, p: Node, from: Sources) {
        match p.kind() {
            Kind::Identifier | Kind::ShorthandField => {
                if !pattern_names(p).is_empty() {
                    let to = self.local(p.text());
                    push_flows(self.ir, &to, from);
                }
            }
            Kind::MutPattern
            | Kind::RefPattern
            | Kind::CapturedPattern
            | Kind::OrPattern
            | Kind::MatchPattern => {
                let condition = p.get(Field::Condition);
                for k in p.children().filter(|k| Some(*k) != condition) {
                    self.into(k, from.clone());
                }
            }
            Kind::FieldPattern => {
                let name = p.get(Field::Name).or(p.first());
                if let (Some(name), Some(inner)) = (name, p.last()) {
                    let mut from = derived(from);
                    from.push((field(name.text()), "copy"));
                    self.into(inner, from);
                }
            }
            Kind::TupleStructPattern | Kind::StructPattern => {
                for k in p.children().skip(1) {
                    self.into(k, derived(from.clone()));
                }
            }
            Kind::Other => {
                for k in p.children() {
                    self.into(k, derived(from.clone()));
                }
            }
            _ => {}
        }
    }

    fn derived_from<'t>(&mut self, from: impl Iterator<Item = Node<'t>>) -> Sources {
        let mut out = vec![];
        for n in from {
            out.extend(derived(self.sources(n)));
        }
        out
    }

    fn sources(&mut self, n: Node) -> Sources {
        distinct(grasp_syntax::deep(|| self.sources_of(n)))
    }

    fn sources_of(&mut self, n: Node) -> Sources {
        match n.kind() {
            Kind::Identifier | Kind::ShorthandInitializer => {
                vec![(self.local(n.text()), "copy")]
            }
            Kind::Call => {
                let s = self.found.sites.of(n);
                let mut out = vec![(format!("result({})", self.at(n.line(), s)), "copy")];
                if n.get(Field::Function).is_some_and(makes) {
                    out.extend(self.derived_from(given(n)));
                }
                out
            }
            Kind::FieldExpression => {
                let name = n.get(Field::Field).map_or("", Node::text);
                let mut out = vec![(field(name), "copy")];
                out.extend(self.derived_from(n.get(Field::Value).into_iter()));
                out
            }
            Kind::Parenthesized
            | Kind::Await
            | Kind::Try
            | Kind::ReferenceExpression
            | Kind::UnsafeBlock => n.first().map_or_else(Vec::new, |k| self.sources(k)),
            // `*a`
            Kind::Other if n.text().starts_with('*') => {
                n.first().map_or_else(Vec::new, |k| self.sources(k))
            }
            Kind::Cast => n
                .get(Field::Value)
                .map_or_else(Vec::new, |v| self.sources(v)),
            Kind::Block => match n.last() {
                Some(tail) if !tail.kind().stands() => self.sources(tail),
                _ => vec![],
            },
            Kind::If => {
                let parts = [Field::Body, Field::Alternative].map(|f| n.get(f));
                let parts = parts.into_iter().flatten();
                parts.flat_map(|b| self.sources(b)).collect()
            }
            Kind::Match => {
                let arms = n.children().filter_map(|a| match a.kind() {
                    Kind::MatchArm => a.get(Field::Value),
                    _ => None,
                });
                arms.flat_map(|v| self.sources(v)).collect()
            }
            Kind::MacroCall => self.macro_sources(n),
            Kind::StructExpression => {
                let fields = n.get(Field::Body).into_iter().flat_map(Node::children);
                self.derived_from(fields.filter_map(|f| f.get(Field::Value).or(Some(f))))
            }
            // What these are is not what they hold.
            Kind::Closure
            | Kind::Loop
            | Kind::For
            | Kind::Return
            | Kind::Assign
            | Kind::Update
            | Kind::ScopedIdentifier
            | Kind::GenericFunction => vec![],
            _ => self.derived_from(n.children()),
        }
    }

    fn macro_sources(&mut self, n: Node) -> Sources {
        let mut out = vec![];
        if n.get(Field::Arguments).is_some() {
            for a in given(n) {
                out.extend(derived(self.macro_argument(a)));
            }
        } else {
            let names = macro_names(n).into_iter().chain(inline_names(n.text()));
            out.extend(names.map(|name| (self.local(name), "derived")));
        }
        out
    }

    pub(super) fn let_decl(&mut self, n: Node) {
        let value = n.get(Field::Value);
        if let (Some(p), Some(v)) = (n.get(Field::Pattern), value) {
            // `let _ = f();`
            if p.text() == "_" && v.kind() == Kind::Call {
                let s = self.found.sites.of(v);
                self.ir.discarded.push((v.line(), s));
            }
            self.bind(p, v);
        }
        for part in [value, n.get(Field::Alternative)].into_iter().flatten() {
            self.walk(part);
        }
    }

    /// Lets the value `v` flow to the pattern `p`.
    fn bind(&mut self, p: Node, v: Node) {
        if self.want.has(Want::FLOW) {
            let from = self.sources(v);
            self.into(p, from);
        }
    }

    /// `let P = x` in a condition.
    pub(super) fn let_condition(&mut self, n: Node) {
        if let (Some(p), Some(v)) = (n.get(Field::Pattern), n.get(Field::Value)) {
            self.bind(p, v);
            self.walk(v);
        }
    }

    pub(super) fn match_expr(&mut self, n: Node) {
        if let (true, Some(v)) = (self.want.has(Want::FLOW), n.get(Field::Value)) {
            let from = self.sources(v);
            for arm in n.children().filter(|a| a.kind() == Kind::MatchArm) {
                if let Some(p) = arm.get(Field::Pattern) {
                    self.into(p, from.clone());
                }
            }
        }
        self.children(n);
    }

    pub(super) fn for_loop(&mut self, n: Node) {
        if let (true, Some(p), Some(v)) = (
            self.want.has(Want::FLOW),
            n.get(Field::Pattern),
            n.get(Field::Value),
        ) {
            let from = derived(self.sources(v));
            self.into(p, from);
        }
        for part in [Field::Value, Field::Body] {
            if let Some(part) = n.get(part) {
                self.walk(part);
            }
        }
    }

    /// `a = b`, `a.b = c`, `a[i] = b`, `(a, b) = c` and `a += b`.
    pub(super) fn assignment(&mut self, n: Node) {
        if let (true, Some(l), Some(r)) = (
            self.want.has(Want::FLOW),
            n.get(Field::Left),
            n.get(Field::Right),
        ) {
            let from = self.sources(r);
            let from = match n.kind() {
                Kind::Update => derived(from),
                _ => from,
            };
            self.assign(l, from);
        }
        if n.get(Field::Left).is_some_and(|l| l.text() == "_")
            && let Some(r) = n.get(Field::Right).filter(|r| r.kind() == Kind::Call)
        {
            let s = self.found.sites.of(r);
            self.ir.discarded.push((r.line(), s));
        }
        self.children(n);
    }

    fn assign(&mut self, target: Node, from: Sources) {
        match target.kind() {
            Kind::Identifier if target.text() == "_" => {}
            Kind::Identifier => {
                let to = self.local(target.text());
                push_flows(self.ir, &to, from);
            }
            Kind::FieldExpression => {
                let to = field(target.get(Field::Field).map_or("", Node::text));
                push_flows(self.ir, &to, from);
            }
            Kind::Tuple | Kind::Array => {
                for k in target.children() {
                    self.assign(k, derived(from.clone()));
                }
            }
            // `a[i] = b` and `*a = b` change `a`.
            Kind::Index | Kind::Parenthesized | Kind::Other => {
                if let Some(of) = target.first() {
                    self.assign(of, derived(from));
                }
            }
            _ => {}
        }
    }

    /// `S { a: x }` puts `x` in the field `a`.
    pub(super) fn struct_expr(&mut self, n: Node) {
        for f in n.get(Field::Body).into_iter().flat_map(Node::children) {
            match f.kind() {
                Kind::FieldInitializer => {
                    if let (Some(name), Some(v)) = (f.get(Field::Field), f.get(Field::Value)) {
                        self.flow(v, |_| field(name.text()));
                    }
                }
                Kind::ShorthandInitializer => self.flow(f, |_| field(f.text())),
                _ => {}
            }
        }
        self.children(n);
    }

    pub(super) fn ret_expr(&mut self, n: Node) {
        if let Some(v) = n.first().filter(|_| !self.apart) {
            self.flow(v, |s| s.ret());
        }
        self.children(n);
    }
}
