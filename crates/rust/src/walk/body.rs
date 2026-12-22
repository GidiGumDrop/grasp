//! Walking a body in source order.

use super::exprs::string_content;
use super::*;

impl Walk {
    /// Everything inside a function body or a value.
    pub(super) fn walk(&mut self, n: Node) {
        grasp_syntax::deep(|| self.walk_now(n))
    }

    pub(super) fn walk_now(&mut self, n: Node) {
        match n.kind() {
            Kind::Let | Kind::Closure | Kind::For | Kind::LetCondition | Kind::MatchArm => {
                self.binder(n)
            }
            Kind::Call => self.call(n),
            Kind::MacroCall => self.macro_call(n),
            Kind::StructExpression => self.struct_literal(n),
            Kind::FieldExpression | Kind::ScopedIdentifier | Kind::Identifier => {
                self.reference(n);
                if n.kind() == Kind::FieldExpression {
                    let mut v = n;
                    while let Some(inner) = v.get(Field::Value) {
                        v = inner;
                        if v.kind() != Kind::FieldExpression {
                            break;
                        }
                    }
                    if !matches!(
                        v.kind(),
                        Kind::Identifier | Kind::SelfValue | Kind::FieldExpression
                    ) {
                        self.walk(v);
                    }
                }
            }
            Kind::Comparison | Kind::Equality => {
                self.compares(n);
                for c in n.children() {
                    self.walk(c);
                }
            }
            Kind::Str | Kind::RawStr => self.string_mentions(n),
            Kind::Function
            | Kind::Struct
            | Kind::Enum
            | Kind::Trait
            | Kind::Impl
            | Kind::Const
            | Kind::Static
            | Kind::Use
            | Kind::TypeAlias
            | Kind::Module => self.item(n, &[]),
            Kind::AttributeItem | Kind::MacroDefinition => {}
            Kind::Cast => {
                if let Some(v) = n.get(Field::Value) {
                    self.walk(v);
                }
                if let Some(t) = n.get(Field::Type) {
                    self.ty(t);
                }
            }
            Kind::GenericFunction => {
                if let Some(f) = n.get(Field::Function) {
                    self.walk(f);
                }
                if let Some(a) = n.get(Field::TypeArguments) {
                    self.walk_types(a);
                }
            }
            _ => {
                for c in n.children() {
                    self.walk(c);
                }
            }
        }
    }

    /// What binds names: `let`, closures, `for`, `if let` and match arms.
    fn binder(&mut self, n: Node) {
        match n.kind() {
            Kind::Let => {
                let value = n.get(Field::Value);
                if let Some(v) = value {
                    self.walk(v);
                }
                if let Some(e) = n.get(Field::Alternative) {
                    self.walk(e);
                }
                let v = value.map_or(Expr::Absent, |v| self.conv(v));
                let ann = n.get(Field::Type).map(|t| self.ty(t));
                if let Some(p) = n.get(Field::Pattern) {
                    self.bind_pattern(p, v, ann);
                }
            }
            Kind::Closure => {
                if let Some(ps) = n.get(Field::Parameters) {
                    for p in ps.children() {
                        let pat = p.get(Field::Pattern).unwrap_or(p);
                        if let Some(t) = p.get(Field::Type) {
                            self.ty(t);
                        }
                        self.bind_pattern(pat, Expr::Unknown, None);
                    }
                }
                if let Some(b) = n.get(Field::Body) {
                    self.walk(b);
                }
            }
            Kind::For => {
                if let Some(p) = n.get(Field::Pattern) {
                    self.bind_pattern(p, Expr::Unknown, None);
                }
                for f in [Field::Value, Field::Body] {
                    if let Some(x) = n.get(f) {
                        self.walk(x);
                    }
                }
            }
            Kind::LetCondition => {
                if let Some(v) = n.get(Field::Value) {
                    self.walk(v);
                }
                if let Some(p) = n.get(Field::Pattern) {
                    self.bind_pattern(p, Expr::Unknown, None);
                }
            }
            Kind::MatchArm => {
                if let Some(p) = n.get(Field::Pattern) {
                    let condition = p.get(Field::Condition);
                    for c in p.children() {
                        if condition == Some(c) {
                            self.walk(c);
                        } else {
                            self.bind_pattern(c, Expr::Unknown, None);
                        }
                    }
                }
                if let Some(v) = n.get(Field::Value) {
                    self.walk(v);
                }
            }
            _ => {}
        }
    }

    /// `f(a, b)`: the call, its arguments, and a panic if it is `.unwrap()` or `.expect()`.
    fn call(&mut self, n: Node) {
        let func = n.get(Field::Function);
        let f = func.map_or(Expr::Unknown, |f| self.conv(f));
        let args: Vec<Node> = n
            .get(Field::Arguments)
            .map(|a| {
                a.children()
                    .filter(|x| x.kind() != Kind::AttributeItem)
                    .collect()
            })
            .unwrap_or_default();
        let conv: Vec<(ArgKey<Sym>, Expr)> = args
            .iter()
            .enumerate()
            .map(|(i, a)| (ArgKey::Pos(i), self.conv(*a)))
            .collect();
        if matches!(&f, Expr::Attr(_, m) if matches!(&self.names[*m], "unwrap" | "expect")) {
            self.raise(n);
        }
        self.record(n, f, conv);
        if let Some(f) = func {
            self.walk(f);
        }
        for a in args {
            self.walk(a);
        }
    }

    /// `S { a: x, b, ..base }`: a call of S with keyword arguments.
    fn struct_literal(&mut self, n: Node) {
        let f = n.get(Field::Name).map_or(Expr::Unknown, |f| self.path(f));
        let mut args = vec![];
        let fields = n.get(Field::Body).into_iter().flat_map(Node::children);
        for x in fields.clone() {
            match x.kind() {
                Kind::FieldInitializer => {
                    let k = x.get(Field::Field).map_or("", Node::text);
                    let k = self.names.get(k);
                    self.ir.names.insert(k);
                    self.mention(k);
                    let v = x.get(Field::Value).map_or(Expr::Unknown, |v| self.conv(v));
                    args.push((ArgKey::Kw(k), v));
                }
                Kind::ShorthandInitializer => {
                    let k = self.names.get(x.text());
                    self.ir.names.insert(k);
                    args.push((ArgKey::Kw(k), Expr::Name(k)));
                }
                Kind::BaseInitializer => {
                    let v = x.children().next().map_or(Expr::Unknown, |v| self.conv(v));
                    args.push((ArgKey::Kw(self.names.get("**")), v));
                }
                _ => {}
            }
        }
        self.record(n, f, args);
        for x in fields {
            for v in x.children() {
                if x.kind() != Kind::FieldInitializer || Some(v) == x.get(Field::Value) {
                    self.walk(v);
                }
            }
        }
    }

    /// A string that reads as a name or path mentions each part.
    fn string_mentions(&mut self, n: Node) {
        let s = string_content(n);
        let reads = |p: &str| {
            let mut cs = p.chars();
            cs.next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && cs.all(|c| c.is_alphanumeric() || c == '_')
        };
        if s.len() < 200 && s.split("::").all(reads) {
            for p in s.split("::") {
                let p = self.names.get(p);
                self.mention(p);
            }
        }
    }
}
