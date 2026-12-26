//! ruff's syntax tree of a file or a string annotation: parsing it within bounds, and walking it.

use ruff_python_ast::token::TokenKind;
use ruff_python_ast::{
    Arguments, ElifElseClause, ExceptHandler, ExceptHandlerExceptHandler, Expr,
    InterpolatedStringElement, MatchCase, ModModule, Parameters, Stmt, TypeParam, TypeParams,
};
use ruff_python_parser::{Mode, ParseOptions, Parsed, parse_unchecked};
use ruff_text_size::{Ranged, TextRange};

/// Statements and expressions nesting deeper than this do not parse.
const MAX_DEPTH: u32 = 3000;
/// CPython's tokenizer refuses the 201st open bracket.
const MAX_BRACKETS: usize = 200;

/// A file that parses, with what a first pass over it finds.
pub struct Tree {
    parsed: Parsed<ModModule>,
    /// Where each call is, by start and end: a call's rank here is its site.
    pub calls: Vec<TextRange>,
}

impl Tree {
    /// `text` as CPython reads it, or why it does not parse.
    pub fn parse(text: &str) -> Result<Tree, String> {
        let options = ParseOptions::from(Mode::Module);
        let parsed = parse_unchecked(text, options)
            .try_into_module()
            .ok_or("not a module")?;
        match check(&parsed, text) {
            Ok(calls) => Ok(Tree { parsed, calls }),
            Err(e) => {
                // Dropping a tree recurses as deep as the source nests, a byte or more a level.
                let stack = (4 << 20) + text.len().min(1 << 22) * 256;
                stacker::maybe_grow(stack, stack, || drop(parsed));
                Err(e)
            }
        }
    }

    pub fn body(&self) -> &[Stmt] {
        self.parsed.suite()
    }

    /// Where comments are, in order.
    pub fn comments(&self) -> Vec<TextRange> {
        let tokens = self.parsed.tokens().iter();
        tokens
            .filter(|t| t.kind() == TokenKind::Comment)
            .map(|t| t.range())
            .collect()
    }
}

/// The calls of a tree that parsed and nests no deeper than it may.
fn check(parsed: &Parsed<ModModule>, text: &str) -> Result<Vec<TextRange>, String> {
    let line = |at: usize| {
        1 + text.as_bytes()[..at]
            .iter()
            .filter(|&&c| c == b'\n')
            .count()
    };
    if let Some(e) = parsed.errors().first() {
        let at = line(e.location.start().to_usize().min(text.len()));
        return Err(format!("SyntaxError: line {at}: {}", e.error));
    }
    let mut open = 0usize;
    for t in parsed.tokens().iter() {
        match t.kind() {
            TokenKind::Lpar | TokenKind::Lsqb | TokenKind::Lbrace => open += 1,
            TokenKind::Rpar | TokenKind::Rsqb | TokenKind::Rbrace => open = open.saturating_sub(1),
            _ => {}
        }
        if open > MAX_BRACKETS {
            let at = line(t.range().start().to_usize());
            return Err(format!(
                "SyntaxError: line {at}: too many nested parentheses"
            ));
        }
    }
    let mut calls = vec![];
    let mut todo: Vec<(Node, u32)> = parsed.suite().iter().map(|s| (Node::Stmt(s), 1)).collect();
    while let Some((n, depth)) = todo.pop() {
        if depth > MAX_DEPTH {
            return Err(format!("RecursionError: nested deeper than {MAX_DEPTH}"));
        }
        if let Node::Expr(Expr::Call(c)) = n {
            calls.push(c.range());
        }
        n.children(&mut |c| {
            let deeper = matches!(c, Node::Stmt(_) | Node::Expr(_));
            todo.push((c, depth + u32::from(deeper)));
        });
    }
    calls.sort_unstable_by_key(|r| (r.start(), r.end()));
    Ok(calls)
}

/// What a walk meets: statements, expressions, and the clauses that hold them.
#[derive(Clone, Copy)]
pub enum Node<'a> {
    Stmt(&'a Stmt),
    Expr(&'a Expr),
    Elif(&'a ElifElseClause),
    Handler(&'a ExceptHandlerExceptHandler),
    Case(&'a MatchCase),
}

type Visit<'v, 'a> = &'v mut dyn FnMut(Node<'a>);

fn exprs<'a>(xs: impl IntoIterator<Item = &'a Expr>, f: Visit<'_, 'a>) {
    xs.into_iter().for_each(|x| f(Node::Expr(x)));
}

fn stmts<'a>(xs: &'a [Stmt], f: Visit<'_, 'a>) {
    xs.iter().for_each(|x| f(Node::Stmt(x)));
}

fn arguments<'a>(a: &'a Arguments, f: Visit<'_, 'a>) {
    exprs(&a.args, f);
    exprs(a.keywords.iter().map(|k| &k.value), f);
}

fn parameters<'a>(ps: &'a Parameters, f: Visit<'_, 'a>) {
    for p in ps.iter() {
        exprs(p.annotation(), f);
        exprs(p.default(), f);
    }
}

/// A type parameter's bound and default.
pub fn type_param_exprs(p: &TypeParam) -> impl Iterator<Item = &Expr> {
    let (bound, default) = match p {
        TypeParam::TypeVar(t) => (t.bound.as_deref(), t.default.as_deref()),
        TypeParam::TypeVarTuple(t) => (None, t.default.as_deref()),
        TypeParam::ParamSpec(t) => (None, t.default.as_deref()),
    };
    bound.into_iter().chain(default)
}

fn type_params<'a>(ps: &'a Option<Box<TypeParams>>, f: Visit<'_, 'a>) {
    for p in ps.iter().flat_map(|ps| &ps.type_params) {
        exprs(type_param_exprs(p), f);
    }
}

/// The expressions an f-string interpolates, those in format specs included.
fn interpolated<'a>(
    elements: impl Iterator<Item = &'a InterpolatedStringElement>,
    f: Visit<'_, 'a>,
) {
    for e in elements {
        if let InterpolatedStringElement::Interpolation(i) = e {
            f(Node::Expr(&i.expression));
            if let Some(spec) = &i.format_spec {
                interpolated(spec.elements.iter(), f);
            }
        }
    }
}

impl<'a> Node<'a> {
    /// The statements and expressions directly below. Pattern internals are left out: nothing
    /// grasp looks for is inside them.
    pub fn children(self, f: Visit<'_, 'a>) {
        match self {
            Node::Expr(e) => below_expr(e, f),
            Node::Stmt(s) => below_stmt(s, f),
            Node::Elif(c) => {
                exprs(&c.test, f);
                stmts(&c.body, f);
            }
            Node::Handler(h) => {
                exprs(h.type_.as_deref(), f);
                stmts(&h.body, f);
            }
            Node::Case(c) => {
                exprs(c.guard.as_deref(), f);
                stmts(&c.body, f);
            }
        }
    }

    /// Every node below and including this one.
    pub fn walk(self, mut f: impl FnMut(Node<'a>)) {
        let mut todo = vec![self];
        while let Some(n) = todo.pop() {
            f(n);
            n.children(&mut |c| todo.push(c));
        }
    }
}

fn below_expr<'a>(e: &'a Expr, f: Visit<'_, 'a>) {
    let mut comprehension =
        |elt: [Option<&'a Expr>; 2], gens: &'a [ruff_python_ast::Comprehension]| {
            exprs(elt.into_iter().flatten(), f);
            for g in gens {
                exprs([&g.target, &g.iter], f);
                exprs(&g.ifs, f);
            }
        };
    match e {
        Expr::ListComp(c) => comprehension([Some(&c.elt), None], &c.generators),
        Expr::SetComp(c) => comprehension([Some(&c.elt), None], &c.generators),
        Expr::Generator(c) => comprehension([Some(&c.elt), None], &c.generators),
        Expr::DictComp(c) => comprehension([c.key.as_deref(), Some(&c.value)], &c.generators),
        Expr::BoolOp(b) => exprs(&b.values, f),
        Expr::Set(s) => exprs(&s.elts, f),
        Expr::List(l) => exprs(&l.elts, f),
        Expr::Tuple(t) => exprs(&t.elts, f),
        Expr::Named(n) => exprs([&*n.target, &n.value], f),
        Expr::BinOp(b) => exprs([&*b.left, &b.right], f),
        Expr::Subscript(s) => exprs([&*s.value, &s.slice], f),
        Expr::UnaryOp(u) => f(Node::Expr(&u.operand)),
        Expr::Await(a) => f(Node::Expr(&a.value)),
        Expr::Yield(y) => exprs(y.value.as_deref(), f),
        Expr::YieldFrom(y) => f(Node::Expr(&y.value)),
        Expr::Starred(s) => f(Node::Expr(&s.value)),
        Expr::Attribute(a) => f(Node::Expr(&a.value)),
        Expr::Lambda(l) => {
            l.parameters.iter().for_each(|p| parameters(p, f));
            f(Node::Expr(&l.body));
        }
        Expr::If(i) => exprs([&*i.test, &i.body, &i.orelse], f),
        Expr::Dict(d) => {
            for item in &d.items {
                exprs(item.key.iter().chain([&item.value]), f);
            }
        }
        Expr::Compare(c) => exprs(&*c.operands, f),
        Expr::Call(c) => {
            f(Node::Expr(&c.func));
            arguments(&c.arguments, f);
        }
        Expr::FString(s) => interpolated(s.value.elements(), f),
        Expr::TString(s) => interpolated(s.value.elements(), f),
        Expr::Slice(s) => {
            let parts = [&s.lower, &s.upper, &s.step];
            exprs(parts.into_iter().filter_map(|p| p.as_deref()), f);
        }
        Expr::StringLiteral(_)
        | Expr::BytesLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::BooleanLiteral(_)
        | Expr::NoneLiteral(_)
        | Expr::EllipsisLiteral(_)
        | Expr::Name(_)
        | Expr::IpyEscapeCommand(_) => {}
    }
}

fn below_stmt<'a>(s: &'a Stmt, f: Visit<'_, 'a>) {
    match s {
        Stmt::FunctionDef(d) => {
            parameters(&d.parameters, f);
            stmts(&d.body, f);
            exprs(d.decorator_list.iter().map(|d| &d.expression), f);
            exprs(d.returns.as_deref(), f);
            type_params(&d.type_params, f);
        }
        Stmt::ClassDef(c) => {
            c.arguments.iter().for_each(|a| arguments(a, f));
            stmts(&c.body, f);
            exprs(c.decorator_list.iter().map(|d| &d.expression), f);
            type_params(&c.type_params, f);
        }
        Stmt::Return(r) => exprs(r.value.as_deref(), f),
        Stmt::Delete(d) => exprs(&d.targets, f),
        Stmt::Assign(a) => exprs(a.targets.iter().chain([&*a.value]), f),
        Stmt::TypeAlias(t) => {
            type_params(&t.type_params, f);
            exprs([&*t.name, &t.value], f);
        }
        Stmt::AugAssign(a) => exprs([&*a.target, &a.value], f),
        Stmt::AnnAssign(a) => {
            exprs([&*a.target, &a.annotation], f);
            exprs(a.value.as_deref(), f);
        }
        Stmt::Raise(r) => exprs(r.exc.as_deref().into_iter().chain(r.cause.as_deref()), f),
        Stmt::Assert(a) => exprs([&*a.test].into_iter().chain(a.msg.as_deref()), f),
        Stmt::Expr(e) => f(Node::Expr(&e.value)),
        _ => below_compound(s, f),
    }
}

/// Below a statement with a body that is no definition. The rest have nothing below.
fn below_compound<'a>(s: &'a Stmt, f: Visit<'_, 'a>) {
    match s {
        Stmt::For(l) => {
            exprs([&*l.target, &l.iter], f);
            stmts(&l.body, f);
            stmts(&l.orelse, f);
        }
        Stmt::While(w) => {
            f(Node::Expr(&w.test));
            stmts(&w.body, f);
            stmts(&w.orelse, f);
        }
        Stmt::If(i) => {
            f(Node::Expr(&i.test));
            stmts(&i.body, f);
            i.elif_else_clauses.iter().for_each(|c| f(Node::Elif(c)));
        }
        Stmt::With(w) => {
            for i in &w.items {
                exprs(
                    [&i.context_expr]
                        .into_iter()
                        .chain(i.optional_vars.as_deref()),
                    f,
                );
            }
            stmts(&w.body, f);
        }
        Stmt::Match(m) => {
            f(Node::Expr(&m.subject));
            m.cases.iter().for_each(|c| f(Node::Case(c)));
        }
        Stmt::Try(t) => {
            stmts(&t.body, f);
            for ExceptHandler::ExceptHandler(h) in &t.handlers {
                f(Node::Handler(h));
            }
            stmts(&t.orelse, f);
            stmts(&t.finalbody, f);
        }
        _ => {}
    }
}
