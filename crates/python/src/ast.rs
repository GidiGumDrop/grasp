//! Python's syntax tree as the `ast` module has it, for the parts grasp reads. Children are
//! listed in `ast`'s field order, so walks visit nodes as `ast.walk` and `ast.iter_child_nodes` do.

/// Where a node is: lines from 1, columns and offsets in bytes.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
    pub end_line: u32,
    pub end_col: u32,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: E,
    pub pos: Pos,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    None,
    Bool(bool),
    Int(i128),
    /// An integer too large for i128, in decimal.
    BigInt(String),
    /// Floats and complex numbers, as written.
    Number(String),
    Str(grasp_ir::PyStr),
    Bytes(Vec<u8>),
    Ellipsis,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp {
    And,
    Or,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    NotEq,
    Lt,
    LtE,
    Gt,
    GtE,
    Is,
    IsNot,
    In,
    NotIn,
}

#[derive(Clone, Debug)]
pub enum E {
    BoolOp(BoolOp, Vec<Expr>),
    NamedExpr(Box<Expr>, Box<Expr>),
    /// The operator as written (`|`, `+`, ..).
    BinOp(Box<Expr>, String, Box<Expr>),
    UnaryOp(String, Box<Expr>),
    Lambda(Box<Arguments>, Box<Expr>),
    /// test, body, orelse: `body if test else orelse`.
    IfExp(Box<Expr>, Box<Expr>, Box<Expr>),
    Dict(Vec<Option<Expr>>, Vec<Expr>),
    Set(Vec<Expr>),
    ListComp(Box<Expr>, Vec<Comprehension>),
    SetComp(Box<Expr>, Vec<Comprehension>),
    DictComp(Box<Expr>, Box<Expr>, Vec<Comprehension>),
    GeneratorExp(Box<Expr>, Vec<Comprehension>),
    Await(Box<Expr>),
    Yield(Option<Box<Expr>>),
    YieldFrom(Box<Expr>),
    Compare(Box<Expr>, Vec<CmpOp>, Vec<Expr>),
    Call(Box<Expr>, Vec<Expr>, Vec<Keyword>),
    /// value, conversion, format spec
    FormattedValue(Box<Expr>, i32, Option<Box<Expr>>),
    JoinedStr(Vec<Expr>),
    /// A template string: constants, and interpolations as formatted values.
    TemplateStr(Vec<Expr>),
    Constant(Const),
    Attribute(Box<Expr>, String),
    Subscript(Box<Expr>, Box<Expr>),
    Starred(Box<Expr>),
    Name(String),
    List(Vec<Expr>),
    Tuple(Vec<Expr>),
    Slice(Option<Box<Expr>>, Option<Box<Expr>>, Option<Box<Expr>>),
}

#[derive(Clone, Debug)]
pub struct Keyword {
    pub arg: Option<String>,
    pub value: Expr,
}

#[derive(Clone, Debug)]
pub struct Comprehension {
    pub target: Expr,
    pub iter: Expr,
    pub ifs: Vec<Expr>,
}

#[derive(Clone, Debug)]
pub struct Arg {
    pub name: String,
    pub annotation: Option<Expr>,
}

#[derive(Clone, Debug, Default)]
pub struct Arguments {
    pub posonly: Vec<Arg>,
    pub args: Vec<Arg>,
    pub vararg: Option<Arg>,
    pub kwonly: Vec<Arg>,
    pub kw_defaults: Vec<Option<Expr>>,
    pub kwarg: Option<Arg>,
    pub defaults: Vec<Expr>,
}

/// A type parameter's bound and default; only their expressions matter here.
#[derive(Clone, Debug)]
pub struct TypeParam {
    pub bound: Option<Expr>,
    pub default: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct Stmt {
    pub kind: S,
    pub pos: Pos,
}

#[derive(Clone, Debug)]
pub struct Def {
    pub name: String,
    pub args: Arguments,
    pub body: Vec<Stmt>,
    pub decorators: Vec<Expr>,
    pub returns: Option<Expr>,
    pub type_params: Vec<TypeParam>,
}

#[derive(Clone, Debug)]
pub struct Class {
    pub name: String,
    pub bases: Vec<Expr>,
    pub keywords: Vec<Keyword>,
    pub body: Vec<Stmt>,
    pub decorators: Vec<Expr>,
    pub type_params: Vec<TypeParam>,
}

#[derive(Clone, Debug)]
pub struct Alias {
    pub name: String,
    pub asname: Option<String>,
}

#[derive(Clone, Debug)]
pub struct WithItem {
    pub context: Expr,
    pub vars: Option<Expr>,
}

#[derive(Clone, Debug)]
pub struct Handler {
    pub kind: Option<Expr>,
    pub name: Option<String>,
    pub body: Vec<Stmt>,
}

/// A pattern, reduced to the names it binds and the order `ast.walk` meets them.
#[derive(Clone, Debug)]
pub enum Pattern {
    /// `MatchAs` (`x`, `_`, `p as x`) or `MatchStar` (`*x`): the name, and a sub-pattern.
    Binds(Option<String>, Option<Box<Pattern>>),
    /// Any other pattern: its sub-patterns in field order.
    Other(Vec<Pattern>),
}

#[derive(Clone, Debug)]
pub struct MatchCase {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug)]
pub enum S {
    FunctionDef(Box<Def>),
    ClassDef(Box<Class>),
    Return(Option<Expr>),
    Delete(Vec<Expr>),
    Assign(Vec<Expr>, Expr),
    /// name, type params, value
    TypeAlias(Expr, Vec<TypeParam>, Expr),
    AugAssign(Expr, Expr),
    AnnAssign(Expr, Expr, Option<Expr>),
    For(Expr, Expr, Vec<Stmt>, Vec<Stmt>),
    While(Expr, Vec<Stmt>, Vec<Stmt>),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    With(Vec<WithItem>, Vec<Stmt>),
    Match(Expr, Vec<MatchCase>),
    Raise(Option<Expr>, Option<Expr>),
    /// body, handlers, orelse, finalbody (`try` and `try*`)
    Try(Vec<Stmt>, Vec<Handler>, Vec<Stmt>, Vec<Stmt>),
    Assert(Expr, Option<Expr>),
    Import(Vec<Alias>),
    /// module, names, level
    ImportFrom(Option<String>, Vec<Alias>, u32),
    Global,
    Nonlocal,
    Expr(Expr),
    Pass,
    Break,
    Continue,
}

/// A node `ast.walk` yields, for what grasp looks for in walks.
#[derive(Clone, Copy)]
pub enum Node<'a> {
    Stmt(&'a Stmt),
    Expr(&'a Expr),
    Handler(&'a Handler),
    Case(&'a MatchCase),
    Arguments(&'a Arguments),
    Arg(&'a Arg),
    Keyword(&'a Keyword),
    Comprehension(&'a Comprehension),
    WithItem(&'a WithItem),
}

fn exprs<'a>(xs: impl IntoIterator<Item = &'a Expr>, out: &mut Vec<Node<'a>>) {
    out.extend(xs.into_iter().map(Node::Expr));
}

fn stmts<'a>(xs: &'a [Stmt], out: &mut Vec<Node<'a>>) {
    out.extend(xs.iter().map(Node::Stmt));
}

fn type_params<'a>(ps: &'a [TypeParam], out: &mut Vec<Node<'a>>) {
    for p in ps {
        exprs(p.bound.iter().chain(&p.default), out);
    }
}

impl<'a> Node<'a> {
    /// Children in field order, as `ast.iter_child_nodes`. Operators, contexts, aliases and
    /// pattern internals are left out: nothing grasp looks for is inside them.
    pub fn children(self) -> Vec<Node<'a>> {
        let mut out = vec![];
        match self {
            Node::Expr(e) => e.children(&mut out),
            Node::Stmt(s) => s.children(&mut out),
            Node::Handler(h) => {
                exprs(&h.kind, &mut out);
                stmts(&h.body, &mut out);
            }
            Node::Case(c) => {
                exprs(&c.guard, &mut out);
                stmts(&c.body, &mut out);
            }
            Node::Arguments(a) => {
                let args = a.posonly.iter().chain(&a.args).chain(&a.vararg);
                out.extend(args.chain(&a.kwonly).map(Node::Arg));
                exprs(a.kw_defaults.iter().flatten(), &mut out);
                out.extend(a.kwarg.iter().map(Node::Arg));
                exprs(&a.defaults, &mut out);
            }
            Node::Arg(a) => exprs(&a.annotation, &mut out),
            Node::Keyword(k) => out.push(Node::Expr(&k.value)),
            Node::Comprehension(c) => {
                exprs([&c.target, &c.iter], &mut out);
                exprs(&c.ifs, &mut out);
            }
            Node::WithItem(w) => exprs(std::iter::once(&w.context).chain(&w.vars), &mut out),
        }
        out
    }

    /// Every node below and including this one, breadth first, as `ast.walk`.
    pub fn walk(self) -> Vec<Node<'a>> {
        let mut out = vec![self];
        let mut i = 0;
        while i < out.len() {
            let more = out[i].children();
            out.extend(more);
            i += 1;
        }
        out
    }
}

impl Expr {
    fn children<'a>(&'a self, out: &mut Vec<Node<'a>>) {
        let gens = |gs: &'a [Comprehension], out: &mut Vec<Node<'a>>| {
            out.extend(gs.iter().map(Node::Comprehension));
        };
        match &self.kind {
            E::BoolOp(_, xs)
            | E::Set(xs)
            | E::JoinedStr(xs)
            | E::TemplateStr(xs)
            | E::List(xs)
            | E::Tuple(xs) => exprs(xs, out),
            E::NamedExpr(a, b) | E::BinOp(a, _, b) | E::Subscript(a, b) => exprs([&**a, b], out),
            E::UnaryOp(_, a)
            | E::Await(a)
            | E::YieldFrom(a)
            | E::Starred(a)
            | E::Attribute(a, _) => out.push(Node::Expr(a)),
            E::Lambda(args, body) => {
                out.push(Node::Arguments(args));
                out.push(Node::Expr(body));
            }
            E::IfExp(t, b, o) => exprs([&**t, b, o], out),
            E::Dict(keys, values) => {
                exprs(keys.iter().flatten(), out);
                exprs(values, out);
            }
            E::ListComp(e, g) | E::SetComp(e, g) | E::GeneratorExp(e, g) => {
                out.push(Node::Expr(e));
                gens(g, out);
            }
            E::DictComp(k, v, g) => {
                exprs([&**k, v], out);
                gens(g, out);
            }
            E::Yield(v) => exprs(v.iter().map(|b| &**b), out),
            E::Compare(l, _, cs) => {
                out.push(Node::Expr(l));
                exprs(cs, out);
            }
            E::Call(f, args, kws) => {
                out.push(Node::Expr(f));
                exprs(args, out);
                out.extend(kws.iter().map(Node::Keyword));
            }
            E::FormattedValue(v, _, spec) => {
                out.push(Node::Expr(v));
                exprs(spec.iter().map(|b| &**b), out);
            }
            E::Slice(a, b, c) => exprs([a, b, c].into_iter().flatten().map(|b| &**b), out),
            E::Constant(_) | E::Name(_) => {}
        }
    }

    /// Equal as `ast.dump` sees it: the same tree, positions aside.
    pub fn same(&self, other: &Expr) -> bool {
        fn all(a: &[Expr], b: &[Expr]) -> bool {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y))
        }
        fn opt(a: &Option<Box<Expr>>, b: &Option<Box<Expr>>) -> bool {
            match (a, b) {
                (Some(x), Some(y)) => x.same(y),
                (None, None) => true,
                _ => false,
            }
        }
        match (&self.kind, &other.kind) {
            (E::Name(a), E::Name(b)) => a == b,
            (E::Constant(a), E::Constant(b)) => a == b,
            (E::Attribute(a, x), E::Attribute(b, y)) => x == y && a.same(b),
            (E::Subscript(a, x), E::Subscript(b, y)) => a.same(b) && x.same(y),
            (E::Call(f, a, ka), E::Call(g, b, kb)) => {
                f.same(g)
                    && all(a, b)
                    && ka.len() == kb.len()
                    && ka
                        .iter()
                        .zip(kb)
                        .all(|(x, y)| x.arg == y.arg && x.value.same(&y.value))
            }
            (E::BinOp(a, o, b), E::BinOp(c, p, d)) => o == p && a.same(c) && b.same(d),
            (E::UnaryOp(o, a), E::UnaryOp(p, b)) => o == p && a.same(b),
            (E::BoolOp(o, a), E::BoolOp(p, b)) => o == p && all(a, b),
            (E::Compare(a, o, x), E::Compare(b, p, y)) => o == p && a.same(b) && all(x, y),
            (E::List(a), E::List(b)) | (E::Tuple(a), E::Tuple(b)) | (E::Set(a), E::Set(b)) => {
                all(a, b)
            }
            (E::JoinedStr(a), E::JoinedStr(b)) | (E::TemplateStr(a), E::TemplateStr(b)) => {
                all(a, b)
            }
            (E::FormattedValue(a, c, s), E::FormattedValue(b, d, t)) => {
                c == d && a.same(b) && opt(s, t)
            }
            (E::Starred(a), E::Starred(b)) | (E::Await(a), E::Await(b)) => a.same(b),
            (E::IfExp(a, b, c), E::IfExp(d, e, f)) => a.same(d) && b.same(e) && c.same(f),
            (E::Slice(a, b, c), E::Slice(d, e, f)) => opt(a, d) && opt(b, e) && opt(c, f),
            (E::Dict(ka, va), E::Dict(kb, vb)) => {
                all(va, vb)
                    && ka.len() == kb.len()
                    && ka.iter().zip(kb).all(|(x, y)| match (x, y) {
                        (Some(x), Some(y)) => x.same(y),
                        (None, None) => true,
                        _ => false,
                    })
            }
            // Rarely compared in an assert: treat as different, as two lambdas are.
            _ => false,
        }
    }
}

impl Stmt {
    fn children<'a>(&'a self, out: &mut Vec<Node<'a>>) {
        match &self.kind {
            S::FunctionDef(d) => {
                out.push(Node::Arguments(&d.args));
                stmts(&d.body, out);
                exprs(&d.decorators, out);
                exprs(&d.returns, out);
                type_params(&d.type_params, out);
            }
            S::ClassDef(c) => {
                exprs(&c.bases, out);
                out.extend(c.keywords.iter().map(Node::Keyword));
                stmts(&c.body, out);
                exprs(&c.decorators, out);
                type_params(&c.type_params, out);
            }
            S::Return(v) => exprs(v, out),
            S::Delete(xs) => exprs(xs, out),
            S::Assign(ts, v) => {
                exprs(ts, out);
                out.push(Node::Expr(v));
            }
            S::TypeAlias(n, ps, v) => {
                out.push(Node::Expr(n));
                type_params(ps, out);
                out.push(Node::Expr(v));
            }
            S::AugAssign(t, v) => exprs([t, v], out),
            S::AnnAssign(t, a, v) => exprs([t, a].into_iter().chain(v), out),
            S::For(t, i, b, o) => {
                exprs([t, i], out);
                stmts(b, out);
                stmts(o, out);
            }
            S::While(t, b, o) | S::If(t, b, o) => {
                out.push(Node::Expr(t));
                stmts(b, out);
                stmts(o, out);
            }
            S::With(items, b) => {
                out.extend(items.iter().map(Node::WithItem));
                stmts(b, out);
            }
            S::Match(subject, cases) => {
                out.push(Node::Expr(subject));
                out.extend(cases.iter().map(Node::Case));
            }
            S::Raise(e, c) => exprs(e.iter().chain(c), out),
            S::Try(b, hs, o, f) => {
                stmts(b, out);
                out.extend(hs.iter().map(Node::Handler));
                stmts(o, out);
                stmts(f, out);
            }
            S::Assert(t, m) => exprs(std::iter::once(t).chain(m), out),
            S::Expr(e) => out.push(Node::Expr(e)),
            S::Import(_)
            | S::ImportFrom(..)
            | S::Global
            | S::Nonlocal
            | S::Pass
            | S::Break
            | S::Continue => {}
        }
    }
}

impl Pattern {
    /// Names bound by `MatchAs` and `MatchStar`, in the order `ast.walk` meets them.
    pub fn names(&self) -> Vec<&str> {
        let (mut out, mut todo) = (vec![], std::collections::VecDeque::from([self]));
        while let Some(p) = todo.pop_front() {
            match p {
                Pattern::Binds(name, sub) => {
                    out.extend(name.as_deref());
                    todo.extend(sub.iter().map(|b| &**b));
                }
                Pattern::Other(subs) => todo.extend(subs),
            }
        }
        out
    }
}
