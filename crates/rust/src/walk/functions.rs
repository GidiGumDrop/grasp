//! Functions: parameters, bodies, tests, and the patterns that bind names.

use super::*;

pub(super) struct FnSpec<'a, 't> {
    pub sym: Sym,
    pub name: Sym,
    pub kind: &'static str,
    pub cls: Option<Sym>,
    pub member: Sym,
    pub attrs: &'a [Node<'t>],
    pub vis: &'static str,
}

/// What an attribute's path ends in.
fn attribute<'t>(a: &Node<'t>) -> &'t str {
    let t = a.text().trim_start_matches("#[");
    let path = t.split(['(', ']']).next().unwrap_or("");
    path.rsplit("::").next().unwrap_or("").trim()
}

impl Walk {
    pub(super) fn function(&mut self, n: Node, spec: FnSpec<'_, '_>) {
        let (m, sym, member) = (self.module, spec.sym, spec.member);
        self.def(n, sym, spec.kind, member);
        self.bind(member, spec.name, Binding::Def(sym));
        self.ir.visibility.push((sym, spec.vis));
        self.decorate(sym, spec.attrs);
        self.ir.new_scope(sym, ScopeKind::Function, Some(m));
        let params = self.params(n, sym);
        let ret = self.returns(n, sym);
        let func = Func {
            params,
            scope: m,
            cls: spec.cls,
            ret,
            prop: false,
        };
        self.ir.funcs.insert(sym, func);
        self.symbols.insert(n.start(), sym);
        if let Some(body) = n.get(Field::Body) {
            self.function_body(body, sym, spec.attrs);
        }
    }

    /// The parameters of function `sym`, each bound in its scope; their types are refs.
    fn params(&mut self, n: Node, sym: Sym) -> Vec<Param<Sym>> {
        let (m, line) = (self.module, n.line());
        let mut params = vec![];
        for p in n
            .get(Field::Parameters)
            .into_iter()
            .flat_map(Node::children)
        {
            let (pattern, ann, role) = match p.kind() {
                Kind::SelfParameter => (None, None, Some("self")),
                Kind::Parameter => {
                    let ann = p.get(Field::Type).map(|t| self.ty(t));
                    (p.get(Field::Pattern), ann, None)
                }
                _ => continue,
            };
            let names = pattern.map_or(vec!["self"], pattern_names);
            let whole = pattern.is_none_or(is_name);
            // One parameter for callers, whatever the names it is taken apart into.
            let name = match names[..] {
                [one] if whole => self.names.get(one),
                _ => self.names.get(pattern.map_or("", Node::text)),
            };
            if let Some(x) = ann.as_ref().filter(|_| role.is_none()) {
                self.ref_of(sym, line, "param", Some(name), x.clone(), m);
            }
            for one in names {
                let one = self.names.get(one);
                let to = Binding::Param {
                    sym: self.within(sym, one),
                    ann: ann.clone().filter(|_| whole),
                    outer: m,
                    role,
                };
                self.bind(sym, one, to);
            }
            params.push(Param {
                name,
                ann,
                role,
                has_default: false,
            });
        }
        params
    }

    pub(super) fn ref_of(
        &mut self,
        owner: Sym,
        line: u32,
        ctx: &'static str,
        param: Option<Sym>,
        expr: Expr,
        scope: Sym,
    ) {
        if self.want.has(Want::REFS) {
            self.ir.refs.push(Ref {
                owner,
                line,
                ctx,
                param,
                expr,
                scope,
            });
        }
    }

    /// The return type, a ref of the header. `Self` stays a name: the linker reads it as the
    /// receiver's type.
    fn returns(&mut self, n: Node, sym: Sym) -> Option<Expr> {
        let r = n.get(Field::Result)?;
        let ret = match r.text() {
            "Self" => Expr::Name(self.names.get("Self")),
            _ => self.ty(r),
        };
        self.ref_of(sym, n.line(), "header", None, ret.clone(), self.module);
        Some(ret)
    }

    /// The body: what it does, its digest and size, and the test it may be.
    fn function_body(&mut self, body: Node, sym: Sym, attrs: &[Node]) {
        let saved = (self.owner, self.scope, self.ctx, self.asserts);
        (self.owner, self.scope, self.ctx, self.asserts) = (sym, sym, "body", (0, 0));
        self.walk(body);
        let (strong, weak) = self.asserts;
        (self.owner, self.scope, self.ctx, self.asserts) = saved;
        if self.want.has(Want::BODIES) {
            let (hash, size) = (digest(body), size(body));
            self.ir.bodies.push(Body { sym, hash, size });
        }
        let collected = attrs.iter().any(|a| attribute(a) == "test");
        let panics = attrs.iter().any(|a| attribute(a) == "should_panic");
        if collected || self.in_tests {
            self.ir.tests.push(Test {
                sym,
                collected,
                strong: strong + u32::from(panics),
                weak,
            });
        }
    }

    pub(super) fn bind_pattern(&mut self, p: Node, value: Expr, ann: Option<Expr>) {
        let names = pattern_names(p);
        let simple = is_name(p);
        let scope = self.scope;
        let mut given = (simple && names.len() == 1).then_some((value, ann));
        for name in names {
            let name = self.names.get(name);
            let (value, ann) = given.take().unwrap_or((Expr::Unknown, None));
            let to = Binding::Var {
                kind: VarKind::Var,
                sym: self.within(scope, name),
                value,
                ann,
                scope,
            };
            self.bind(scope, name, to);
        }
    }
}

/// Whether a pattern gives a name to the whole value.
pub(crate) fn is_name(p: Node) -> bool {
    match p.kind() {
        Kind::Identifier | Kind::CapturedPattern => true,
        Kind::MutPattern | Kind::RefPattern => p.first().is_some_and(is_name),
        _ => false,
    }
}

/// The names a pattern binds.
pub(crate) fn pattern_names(p: Node<'_>) -> Vec<&str> {
    let mut out = vec![];
    let mut todo = vec![p];
    while let Some(n) = todo.pop() {
        match n.kind() {
            Kind::Identifier | Kind::ShorthandField => {
                let t = n.text();
                // `None` or `Red` in a pattern is a variant, not a new name.
                if t.chars()
                    .next()
                    .is_some_and(|c| c.is_lowercase() || c == '_')
                {
                    out.push(t);
                }
            }
            Kind::ScopedIdentifier | Kind::ScopedTypeIdentifier | Kind::TypeIdentifier => {}
            Kind::TupleStructPattern | Kind::StructPattern => {
                let from = todo.len();
                todo.extend(n.children().skip(1));
                todo[from..].reverse();
            }
            Kind::FieldPattern => match n.get(Field::Pattern) {
                Some(x) => todo.push(x),
                None => todo.extend(n.children()),
            },
            _ => push_children(&mut todo, n),
        }
    }
    out
}

/// A body's text without comments, every run of whitespace one space, hashed.
fn digest(block: Node) -> String {
    let text = block.text();
    let inside = text.get(1..text.len().saturating_sub(1)).unwrap_or("");
    let base = block.start() + 1;
    let mut words = Vec::with_capacity(inside.len());
    let mut space = false;
    let mut add = |part: &str| {
        for &b in part.as_bytes() {
            if b.is_ascii_whitespace() {
                space = !words.is_empty();
                continue;
            }
            if std::mem::take(&mut space) {
                words.push(b' ');
            }
            words.push(b);
        }
    };
    let mut at = 0;
    for &(from, to) in block.comments() {
        add(inside.get(at..(from - base) as usize).unwrap_or(""));
        at = (to - base) as usize;
    }
    add(inside.get(at..).unwrap_or(""));
    grasp_syntax::hex8(&Sha256::digest(&words))
}

/// Statements and calls, as a body's size is counted in every language.
fn size(block: Node) -> u32 {
    let mut n = 0;
    let mut todo = vec![block];
    while let Some(x) = todo.pop() {
        match x.kind() {
            // What a macro is given is not the body's own.
            Kind::MacroCall => {
                n += 1;
                continue;
            }
            Kind::Let | Kind::ExpressionStatement | Kind::Call | Kind::Function => n += 1,
            Kind::Block => n += u32::from(x.last().is_some_and(|tail| !tail.kind().stands())),
            _ => {}
        }
        todo.extend(x.children());
    }
    n
}
