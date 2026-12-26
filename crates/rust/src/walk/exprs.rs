//! Expressions: paths, calls, macros and their arguments, references and comparisons.

use super::*;
use grasp_syntax::{Nested, unescape};

/// What a string says.
pub(crate) fn string_content(n: Node<'_>) -> Cow<'_, str> {
    let t = n.text();
    let inner = |q: char| {
        let (from, to) = (t.find(q)? + 1, t.rfind(q)?);
        t.get(from..to)
    };
    let s = inner('"').unwrap_or("");
    if n.kind() == Kind::RawStr || !s.contains('\\') {
        return s.into();
    }
    match s.contains("\\\n") {
        true => Cow::Owned(unescape(&joined(s)).into_owned()),
        false => unescape(s),
    }
}

/// A string whose lines end in `\`: the next begins at its first word.
fn joined(s: &str) -> String {
    let mut parts = s.split("\\\n");
    let mut out = parts.next().unwrap_or("").to_string();
    for p in parts {
        // `\\` before the line's end is a backslash of its own.
        let slashes = out.bytes().rev().take_while(|b| *b == b'\\').count();
        if slashes % 2 == 1 {
            out.push_str("\\\n");
            out.push_str(p);
        } else {
            out.push_str(p.trim_start());
        }
    }
    out
}

impl Walk {
    /// A path: `a::b::c` is `c` of `b` of `a`; `crate`, `self` and `super` begin at the module
    /// they name.
    pub(super) fn path(&mut self, n: Node) -> Expr {
        match n.kind() {
            Kind::Identifier | Kind::TypeIdentifier => self.plain(n, false),
            Kind::SelfValue => Expr::Name(self.names.get("self")),
            Kind::Crate | Kind::Super => self.start(n.text()),
            Kind::ScopedIdentifier | Kind::ScopedTypeIdentifier => {
                let name = self.name_of(n);
                self.mention(name);
                let base = match n.get(Field::Path) {
                    None => {
                        self.uses(name, true);
                        return Expr::Name(name);
                    }
                    Some(p) if p.kind() == Kind::SelfValue => self.start("self"),
                    Some(p) if p.kind() == Kind::Identifier => self.plain(p, true),
                    Some(p) => self.path(p),
                };
                Expr::Attr(Box::new(base), name)
            }
            Kind::GenericType => n.get(Field::Type).map_or(Expr::Unknown, |x| self.path(x)),
            Kind::GenericFunction => n
                .get(Field::Function)
                .map_or(Expr::Unknown, |x| self.conv(x)),
            _ => self.conv(n),
        }
    }

    /// One name, `root` if it begins a path. `Self` is the type it stands for.
    pub(super) fn plain(&mut self, n: Node, root: bool) -> Expr {
        let name = self.names.get(n.text());
        self.mention(name);
        if n.text() == "Self" {
            return self.self_ty.clone().unwrap_or(Expr::Name(name));
        }
        self.uses(name, root);
        Expr::Name(name)
    }

    /// The module `crate`, `self` or `super` is at the start of a path.
    fn start(&mut self, word: &str) -> Expr {
        let name = self.names.get(word);
        let name = self.names.join(name, ':', ":");
        self.uses(name, false);
        Expr::Name(name)
    }

    /// An expression's value, as the linker evaluates it.
    pub(super) fn conv(&mut self, n: Node) -> Expr {
        let x = Nested::down(self, |w| &w.nested, |w| w.value(n));
        x.unwrap_or(Expr::Unknown)
    }

    fn value(&mut self, n: Node) -> Expr {
        match n.kind() {
            Kind::Identifier
            | Kind::ScopedIdentifier
            | Kind::SelfValue
            | Kind::Crate
            | Kind::Super
            | Kind::GenericFunction => self.path(n),
            Kind::FieldExpression => {
                let v = n.get(Field::Value).map_or(Expr::Unknown, |v| self.conv(v));
                let f = self.names.get(n.get(Field::Field).map_or("", Node::text));
                self.mention(f);
                Expr::Attr(Box::new(v), f)
            }
            Kind::Call | Kind::MacroCall | Kind::StructExpression => {
                let f = match n.kind() {
                    Kind::Call => n
                        .get(Field::Function)
                        .map_or(Expr::Unknown, |f| self.conv(f)),
                    Kind::MacroCall => self.macro_name(n),
                    _ => n.get(Field::Name).map_or(Expr::Unknown, |f| self.path(f)),
                };
                let (site, line) = (self.sites.of(n), n.line());
                Expr::Call(Box::new(f), site, line)
            }
            Kind::Parenthesized | Kind::ReferenceExpression => {
                n.children().last().map_or(Expr::Unknown, |x| self.conv(x))
            }
            Kind::Str | Kind::RawStr | Kind::Integer | Kind::Boolean | Kind::Unit => {
                self.literal(n)
            }
            Kind::Array | Kind::Tuple => {
                let xs = n
                    .children()
                    .filter(|x| x.kind() != Kind::AttributeItem)
                    .map(|x| self.conv(x))
                    .collect();
                Expr::List(xs)
            }
            Kind::Index => {
                let mut kids = n.children();
                match (kids.next(), kids.next(), kids.next()) {
                    (Some(a), Some(b), None) => {
                        Expr::Sub(Box::new(self.conv(a)), Box::new(self.conv(b)))
                    }
                    _ => Expr::Unknown,
                }
            }
            Kind::Block => match n.last() {
                Some(t) if !t.kind().stands() => self.conv(t),
                _ => Expr::Unknown,
            },
            Kind::If => {
                let a = n.get(Field::Body).map_or(Expr::Unknown, |x| self.conv(x));
                let b = n
                    .get(Field::Alternative)
                    .map_or(Expr::Unknown, |x| self.conv(x));
                Expr::Union(vec![a, b])
            }
            _ => Expr::Unknown,
        }
    }

    /// A string, integer, boolean or `()`.
    fn literal(&self, n: Node) -> Expr {
        match n.kind() {
            Kind::Str | Kind::RawStr => {
                Expr::Str(PyStr::from(string_content(n).into_owned()).prefix(200))
            }
            Kind::Integer => {
                let t: String = n.text().chars().filter(|c| *c != '_').collect();
                let (digits, radix) = match t.get(..2) {
                    Some("0x") => (&t[2..], 16),
                    Some("0o") => (&t[2..], 8),
                    Some("0b") => (&t[2..], 2),
                    _ => (t.as_str(), 10),
                };
                // Without a type suffix: `7u8` is 7.
                let end = digits
                    .find(|c: char| !c.is_digit(radix))
                    .unwrap_or(digits.len());
                i128::from_str_radix(&digits[..end], radix).map_or(Expr::Unknown, Expr::Int)
            }
            Kind::Boolean => Expr::Int(i128::from(n.text() == "true")),
            _ => Expr::None, // ()
        }
    }

    pub(super) fn macro_name(&mut self, n: Node) -> Expr {
        let Some(m) = n.get(Field::Name) else {
            return Expr::Unknown;
        };
        match m.kind() {
            Kind::ScopedIdentifier => {
                let name = m.get(Field::Name).map_or("", Node::text);
                let bang = self.called(name);
                let base = m.get(Field::Path).map_or(Expr::Unknown, |p| self.path(p));
                Expr::Attr(Box::new(base), bang)
            }
            _ => {
                let bang = self.called(m.text());
                self.uses(bang, false);
                Expr::Name(bang)
            }
        }
    }

    /// Mention a macro, and give the name it is called by.
    fn called(&mut self, name: &str) -> Sym {
        let bare = self.names.get(name);
        self.mention(bare);
        self.bang(name)
    }

    fn call_name(&mut self, f: &Expr) -> Sym {
        match f {
            Expr::Attr(_, a) | Expr::Name(a) => *a,
            _ => self.names.get("?"),
        }
    }

    pub(super) fn record(&mut self, n: Node, func: Expr, args: Vec<(ArgKey<Sym>, Expr)>) {
        let site = self.sites.of(n);
        if self.want.has(Want::CALLS) {
            let call = Call {
                site,
                line: n.line(),
                owner: self.owner,
                ctx: self.ctx,
                param: None,
                name: self.call_name(&func),
                func,
                args,
                scope: self.scope,
            };
            self.ir.calls.push(call);
        }
    }

    pub(super) fn raise(&mut self, n: Node) {
        let panic = self.names.get("panic!");
        self.uses(panic, false);
        self.ir.raises.push(Raise {
            owner: self.owner,
            line: n.line(),
            in_handler: false,
            expr: Expr::Name(panic),
            scope: self.scope,
        });
    }

    pub(super) fn macro_call(&mut self, n: Node) {
        let func = self.macro_name(n);
        let name = n.get(Field::Name).map_or("", |m| match m.kind() {
            Kind::ScopedIdentifier => m.get(Field::Name).map_or("", Node::text),
            _ => m.text(),
        });
        // A macro of the project or a test library, such as insta's, that is named for it.
        let says = name.starts_with("assert_") || name.ends_with("snapshot");
        let Some(list) = n.get(Field::Arguments) else {
            self.record(n, func, vec![]);
            self.asserts.0 += u32::from(says);
            if matches!(name, "panic" | "todo" | "unimplemented" | "unreachable") {
                self.raise(n);
            }
            return;
        };
        let few = if name == "matches" { 1 } else { usize::MAX };
        let elems = list.children().take(few);
        let args: Vec<(ArgKey<Sym>, Expr)> = elems
            .clone()
            .enumerate()
            .map(|(i, x)| (ArgKey::Pos(i), self.conv(x)))
            .collect();
        let strength = match name {
            "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => Some(true),
            "assert" | "debug_assert" => Some(elems.clone().next().is_some_and(|c| {
                c.kind() == Kind::Equality
                    || c.kind() == Kind::MacroCall
                        && c.get(Field::Name).is_some_and(|m| m.text() == "matches")
            })),
            _ => says.then_some(true),
        };
        for x in elems {
            self.walk(x);
            if matches!(x.kind(), Kind::Str | Kind::RawStr) {
                self.inline(x);
            }
        }
        self.record(n, func, args);
        match strength {
            Some(true) => self.asserts.0 += 1,
            Some(false) => self.asserts.1 += 1,
            None => {}
        }
        if matches!(name, "panic" | "todo" | "unimplemented" | "unreachable") {
            self.raise(n);
        }
    }

    /// `"{a}"` reads `a`, in a macro.
    fn inline(&mut self, n: Node) {
        for name in inline_names(n.text()) {
            let name = self.names.get(name);
            self.mention(name);
            self.uses(name, false);
            let line = n.line();
            self.ref_of(
                self.owner,
                line,
                self.ctx,
                None,
                Expr::Name(name),
                self.scope,
            );
        }
    }

    /// Names, attributes and paths read in an expression: a reference, the names mentioned,
    /// and every three consecutive names of a field chain.
    pub(super) fn reference(&mut self, n: Node) {
        let expr = self.conv(n);
        let line = n.line();
        if self.want.has(Want::ACCESS) && n.kind() == Kind::FieldExpression {
            let (mut chain, mut x) = (vec![], &expr);
            while let Expr::Attr(v, a) = x {
                chain.push(*a);
                x = v;
            }
            chain.push(match x {
                Expr::Name(r) => *r,
                _ => self.names.get("?"),
            });
            for w in chain.windows(3) {
                self.ir.access.push(grasp_ir::Access {
                    owner: self.owner,
                    line,
                    names: [w[0], w[1], w[2]],
                });
            }
        }
        self.ref_of(self.owner, line, self.ctx, None, expr, self.scope);
    }

    pub(super) fn compares(&mut self, n: Node) {
        let (Some(l), Some(r)) = (n.get(Field::Left), n.get(Field::Right)) else {
            return;
        };
        let sides = [self.names_in(l), self.names_in(r)];
        let line = n.line();
        for i in 0..2 {
            if !sides[i].is_empty() && !sides[1 - i].is_empty() {
                self.ir.compares.push(Compare {
                    owner: self.owner,
                    line,
                    left: sides[i].clone(),
                    right: sides[1 - i].clone(),
                    scope: self.scope,
                });
            }
        }
    }

    pub(super) fn names_in(&mut self, n: Node) -> Vec<Expr> {
        let mut out = vec![];
        let mut todo = vec![n];
        while let Some(x) = todo.pop() {
            if matches!(
                x.kind(),
                Kind::Identifier | Kind::ScopedIdentifier | Kind::FieldExpression
            ) {
                out.push(self.conv(x));
            }
            if !matches!(x.kind(), Kind::Call | Kind::MacroCall) {
                push_children(&mut todo, x);
            }
        }
        out
    }
}
