//! The accepted subset of the clingo language as a syntax tree: facts, normal rules, integer
//! arithmetic and #count/#sum/#min/#max aggregates in bodies. `read` parses it.

use crate::store::Terms;
use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Ast {
    Var(String),
    Any,
    Int(i64),
    Const(String),
    Str(String),
    Fun(String, Vec<Ast>),
    Pool(Vec<Ast>),
    Arith(Arith, Box<Ast>, Box<Ast>),
}

impl fmt::Display for Ast {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let list = |f: &mut fmt::Formatter, xs: &[Ast], sep: &str| {
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    f.write_str(sep)?;
                }
                write!(f, "{x}")?;
            }
            Ok(())
        };
        match self {
            Ast::Var(v) | Ast::Const(v) => f.write_str(v),
            Ast::Any => f.write_str("_"),
            Ast::Int(n) => write!(f, "{n}"),
            Ast::Str(s) => {
                let mut out = String::new();
                let mut terms = Terms::default();
                let id = terms.intern_str(s);
                terms.show(id, &mut out);
                f.write_str(&out)
            }
            Ast::Fun(name, xs) => {
                if name.is_empty() && xs.len() == 1 {
                    write!(f, "({},)", xs[0])
                } else {
                    write!(f, "{name}(")?;
                    list(f, xs, ",")?;
                    f.write_str(")")
                }
            }
            Ast::Pool(xs) => {
                f.write_str("(")?;
                list(f, xs, ";")?;
                f.write_str(")")
            }
            Ast::Arith(op, a, b) => write!(f, "({a}{}{b})", op.text()),
        }
    }
}

/// clingo's integer operators: `+ - * / \ **`, on 32-bit integers that wrap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arith {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Arith {
    pub fn text(self) -> &'static str {
        match self {
            Arith::Add => "+",
            Arith::Sub => "-",
            Arith::Mul => "*",
            Arith::Div => "/",
            Arith::Mod => "\\",
            Arith::Pow => "**",
        }
    }
}

impl Cmp {
    /// The same comparison with its sides swapped: `a < b` is `b > a`.
    pub fn flip(self) -> Cmp {
        match self {
            Cmp::Lt => Cmp::Gt,
            Cmp::Le => Cmp::Ge,
            Cmp::Gt => Cmp::Lt,
            Cmp::Ge => Cmp::Le,
            c => c,
        }
    }

    /// The opposite comparison: `not (a op b)` is `a negate() b`.
    pub fn negate(self) -> Cmp {
        match self {
            Cmp::Eq => Cmp::Ne,
            Cmp::Ne => Cmp::Eq,
            Cmp::Lt => Cmp::Ge,
            Cmp::Le => Cmp::Gt,
            Cmp::Gt => Cmp::Le,
            Cmp::Ge => Cmp::Lt,
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Cmp::Eq => "=",
            Cmp::Ne => "!=",
            Cmp::Lt => "<",
            Cmp::Le => "<=",
            Cmp::Gt => ">",
            Cmp::Ge => ">=",
        }
    }
}

pub(crate) const CMPS: [(&str, Cmp); 7] = [
    ("!=", Cmp::Ne),
    ("<=", Cmp::Le),
    (">=", Cmp::Ge),
    ("==", Cmp::Eq),
    ("=", Cmp::Eq),
    ("<", Cmp::Lt),
    (">", Cmp::Gt),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AggFun {
    Count,
    Sum,
    Min,
    Max,
}

/// One element of an aggregate: `Tuple : Condition`.
#[derive(Clone, Debug)]
pub struct Elem {
    pub tuple: Vec<Ast>,
    pub cond: Vec<Lit>,
}

#[derive(Clone, Debug)]
pub struct Atom {
    pub name: String,
    pub args: Vec<Ast>,
}

#[derive(Clone, Debug)]
pub enum Lit {
    Atom {
        neg: bool,
        atom: Atom,
    },
    Cmp(Cmp, Ast, Ast),
    /// Each guard `(op, t)` reads `value op t`; a left guard `t < #count{..}` is stored flipped.
    Agg {
        fun: AggFun,
        elems: Vec<Elem>,
        guards: Vec<(Cmp, Ast)>,
    },
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub head: Atom,
    pub body: Vec<Lit>,
    pub line: usize,
}

pub(crate) type Res<T> = Result<T, String>;

/// The name `was(p(..))` is stored under: the same fact in the base revision.
pub fn was(name: &str) -> String {
    format!("was {name}")
}

/// A rule with pools stands for one rule per choice of alternatives (matching clingo,
/// pooling expands at rule level even inside negated atoms). `out` may not grow past `most`.
pub(crate) fn expand(r: Rule, out: &mut Vec<Rule>, most: usize) -> Res<()> {
    fn first(t: &Ast) -> Option<&Vec<Ast>> {
        match t {
            Ast::Pool(xs) => Some(xs),
            Ast::Fun(_, xs) => xs.iter().find_map(first),
            Ast::Arith(_, a, b) => first(a).or_else(|| first(b)),
            _ => None,
        }
    }
    fn set(t: &mut Ast, v: &Ast) -> bool {
        match t {
            Ast::Pool(_) => {
                *t = v.clone();
                true
            }
            Ast::Fun(_, xs) => xs.iter_mut().any(|x| set(x, v)),
            Ast::Arith(_, a, b) => set(a, v) || set(b, v),
            _ => false,
        }
    }
    let mut terms: Vec<&Ast> = r.head.args.iter().collect();
    for l in &r.body {
        match l {
            Lit::Atom { atom, .. } => {
                terms.extend(&atom.args);
            }
            Lit::Cmp(_, a, b) => terms.extend([a, b]),
            Lit::Agg { elems, guards, .. } => {
                let mut inner: Vec<&Ast> = guards.iter().map(|(_, t)| t).collect();
                for e in elems {
                    inner.extend(&e.tuple);
                    for l in &e.cond {
                        match l {
                            Lit::Atom { atom, .. } => inner.extend(&atom.args),
                            Lit::Cmp(_, a, b) => inner.extend([a, b]),
                            Lit::Agg { .. } => {}
                        }
                    }
                }
                if inner.into_iter().any(|a| first(a).is_some()) {
                    return Err(format!(
                        "line {}: a pool or interval inside an aggregate is not supported",
                        r.line
                    ));
                }
            }
        }
    }
    let Some(choices) = terms.into_iter().find_map(first).cloned() else {
        if out.len() == most {
            return Err(format!(
                "line {}: the intervals and pools here stand for too many rules",
                r.line
            ));
        }
        out.push(r);
        return Ok(());
    };
    for c in &choices {
        let mut n = r.clone();
        let mut done = n.head.args.iter_mut().any(|a| set(a, c));
        for l in &mut n.body {
            done = done
                || match l {
                    Lit::Atom { atom, .. } => atom.args.iter_mut().any(|a| set(a, c)),
                    Lit::Cmp(_, a, b) => set(a, c) || set(b, c),
                    Lit::Agg { .. } => false,
                };
        }
        expand(n, out, most)?;
    }
    Ok(())
}
