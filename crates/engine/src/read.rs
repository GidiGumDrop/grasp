//! Parser for the language in `syntax`. Anything outside it is an error; nothing is skipped
//! or approximated.

use crate::lex::P;
use crate::store::{Id, Terms};
use crate::syntax::{AggFun, Arith, Ast, Atom, CMPS, Cmp, Elem, Lit, Res, Rule, expand, was};

/// The deepest brackets and the most arithmetic of one statement: many times what a rule needs.
/// Both take stack, and running out of it would end grasp without a word.
const OPEN: usize = 100;
/// Rules one statement with pools or intervals may stand for.
const CHOICES: usize = 100_000;
const OPERATORS: usize = 500;

impl P<'_> {
    /// A term with arithmetic: `+ -` bind loosest, then `* / \\`, then `**` (to the right).
    fn term(&mut self) -> Res<Ast> {
        self.open += 1;
        if self.open > OPEN {
            return self.err("this statement goes too deep");
        }
        let a = self.sum()?;
        self.open -= 1;
        Ok(a)
    }

    fn operator(&mut self, op: Arith, a: Ast, b: Ast) -> Res<Ast> {
        self.operators += 1;
        if self.operators > OPERATORS {
            return self.err("this statement goes too deep");
        }
        Ok(Ast::Arith(op, Box::new(a), Box::new(b)))
    }

    fn sum(&mut self) -> Res<Ast> {
        let mut a = self.product()?;
        loop {
            self.ws()?;
            let op = match self.s.get(self.i) {
                Some(b'+') => Arith::Add,
                Some(b'-') => Arith::Sub,
                _ => break,
            };
            self.i += 1;
            let b = self.product()?;
            a = self.operator(op, a, b)?;
        }
        if let Some(c @ (b'&' | b'?' | b'^' | b'|' | b'~')) = self.s.get(self.i) {
            return self.err(&format!("`{}` is not supported", *c as char));
        }
        Ok(a)
    }

    fn product(&mut self) -> Res<Ast> {
        let mut a = self.power()?;
        loop {
            self.ws()?;
            let op = match self.s.get(self.i) {
                Some(b'*') => Arith::Mul,
                Some(b'/') => Arith::Div,
                Some(b'\\') => Arith::Mod,
                _ => break,
            };
            self.i += 1;
            let b = self.power()?;
            a = self.operator(op, a, b)?;
        }
        Ok(a)
    }

    fn power(&mut self) -> Res<Ast> {
        // Before the rest is read: this one goes deeper to the right.
        let mut all = vec![self.primary()?];
        while self.eat("**")? {
            all.push(self.primary()?);
        }
        let last = all.pop().map_or_else(|| self.err("expected a term"), Ok)?;
        let right = |b, a| self.operator(Arith::Pow, a, b);
        all.into_iter().rev().try_fold(last, right)
    }

    fn primary(&mut self) -> Res<Ast> {
        self.ws()?;
        let t = match self.s.get(self.i) {
            Some(b'"') => {
                self.i += 1;
                Ast::Str(self.string()?)
            }
            Some(b'(') => {
                self.i += 1;
                if self.eat(")")? {
                    return Ok(Ast::Fun(String::new(), vec![]));
                }
                let first = self.term()?;
                if self.eat(";")? {
                    let mut xs = vec![first, self.term()?];
                    while self.eat(";")? {
                        xs.push(self.term()?);
                    }
                    if !self.eat(")")? {
                        return self.err("expected `)`");
                    }
                    Ast::Pool(xs)
                } else if self.eat(",")? {
                    let mut xs = vec![first];
                    while !self.eat(")")? {
                        xs.push(self.term()?);
                        if self.eat(")")? {
                            break;
                        }
                        if !self.eat(",")? {
                            return self.err("expected `,` or `)`");
                        }
                    }
                    Ast::Fun(String::new(), xs)
                } else if self.eat(")")? {
                    first
                } else {
                    return self.err("expected `)`, `,` or `;`");
                }
            }
            Some(b'-' | b'0'..=b'9') => {
                let a = self.int()?;
                if self.eat("..")? {
                    let b = self.int()?;
                    if b.saturating_sub(a) >= 1000 {
                        return self.err("this interval has more than 1000 numbers");
                    }
                    Ast::Pool((a..=b).map(Ast::Int).collect())
                } else {
                    Ast::Int(a)
                }
            }
            Some(c) if c.is_ascii_alphabetic() || *c == b'_' => {
                let w = self.word();
                let first = w.trim_start_matches('_').bytes().next();
                match first {
                    None if w == "_" => Ast::Any,
                    Some(c) if c.is_ascii_uppercase() => Ast::Var(w.into()),
                    Some(c) if c.is_ascii_lowercase() => {
                        let args = self.args()?;
                        if args.is_empty() {
                            Ast::Const(w.into())
                        } else {
                            Ast::Fun(w.into(), args)
                        }
                    }
                    _ => return self.err(&format!("unsupported name `{w}`")),
                }
            }
            _ => return self.err("expected a term"),
        };
        Ok(t)
    }

    /// `(a, b)` directly after a name; empty if there is none.
    fn args(&mut self) -> Res<Vec<Ast>> {
        let mut xs = vec![];
        if self.s.get(self.i) != Some(&b'(') {
            return Ok(xs);
        }
        self.i += 1;
        loop {
            xs.push(self.term()?);
            if self.eat(")")? {
                return Ok(xs);
            }
            if !self.eat(",")? {
                return self.err("expected `,` or `)` (write pools as `(a;b)`)");
            }
        }
    }

    fn atom(&mut self) -> Res<Atom> {
        match self.term()? {
            Ast::Const(name) => Ok(Atom { name, args: vec![] }),
            Ast::Fun(name, mut args) if name == "was" && args.len() == 1 => match args.remove(0) {
                Ast::Fun(inner, args) => Ok(Atom {
                    name: was(&inner),
                    args,
                }),
                _ => self.err("was(..) must wrap a fact"),
            },
            Ast::Fun(name, args) => Ok(Atom { name, args }),
            _ => self.err("expected an atom"),
        }
    }

    fn lit(&mut self) -> Res<Lit> {
        self.ws()?;
        let start = self.i;
        if self.word() == "not" {
            self.ws()?;
            if self.s.get(self.i) == Some(&b'#') {
                return match self.aggregate(vec![])? {
                    Lit::Agg { fun, elems, guards } => Ok(Lit::Agg {
                        fun,
                        elems,
                        guards: guards.into_iter().map(|(op, t)| (op.negate(), t)).collect(),
                    }),
                    other => Ok(other),
                };
            }
            let atom = self.atom()?;
            if atom.name == "not" {
                return self.err("double negation is not supported");
            }
            return Ok(Lit::Atom { neg: true, atom });
        }
        self.i = start;
        match self.s.get(self.i) {
            Some(b'#') => return self.aggregate(vec![]),
            Some(b'{') => return self.err("`{..}` in a body is not supported (write #count{..})"),
            _ => {}
        }
        let a = self.term()?;
        for (t, op) in CMPS {
            if self.eat(t)? {
                self.ws()?;
                if self.s.get(self.i) == Some(&b'#') {
                    return self.aggregate(vec![(op.flip(), a)]);
                }
                return Ok(Lit::Cmp(op, a, self.term()?));
            }
        }
        self.i = start;
        Ok(Lit::Atom {
            neg: false,
            atom: self.atom()?,
        })
    }

    /// `#fun{ Tuple : Condition ; .. }` with its guards; `left` is a guard already read.
    fn aggregate(&mut self, mut guards: Vec<(Cmp, Ast)>) -> Res<Lit> {
        self.i += 1; // `#`
        let fun = match self.word() {
            "count" => AggFun::Count,
            "sum" => AggFun::Sum,
            "min" => AggFun::Min,
            "max" => AggFun::Max,
            w => {
                return self.err(&format!(
                    "`#{w}` is not supported (only #count, #sum, #min, #max)"
                ));
            }
        };
        if self.s.get(self.i) == Some(&b'+') {
            return self.err("`#sum+` is not supported");
        }
        if !self.eat("{")? {
            return self.err("expected `{` after the aggregate's name");
        }
        let mut elems = vec![];
        while !self.eat("}")? {
            let (mut tuple, mut cond) = (vec![], vec![]);
            self.ws()?;
            if !matches!(self.s.get(self.i), Some(b':' | b';' | b'}')) {
                tuple.push(self.term()?);
                while self.eat(",")? {
                    tuple.push(self.term()?);
                }
            }
            if self.eat(":")? {
                loop {
                    match self.lit()? {
                        Lit::Agg { .. } => return self.err("aggregates cannot be nested"),
                        l => cond.push(l),
                    }
                    if !self.eat(",")? {
                        break;
                    }
                }
            }
            if fun != AggFun::Count && tuple.is_empty() {
                return self.err("#sum, #min and #max need a value first in every element");
            }
            elems.push(Elem { tuple, cond });
            if !self.eat(";")? && !matches!(self.s.get(self.i), Some(b'}')) {
                return self.err("expected `;` or `}` in an aggregate");
            }
        }
        for (t, op) in CMPS {
            if self.eat(t)? {
                guards.push((op, self.term()?));
                break;
            }
        }
        if guards.is_empty() {
            return self.err("an aggregate needs a comparison, such as `#count{..} > 0`");
        }
        Ok(Lit::Agg { fun, elems, guards })
    }

    fn rule(&mut self) -> Res<Rule> {
        const ONE: &str =
            "only a single atom may be derived (no choice, disjunction or constraint)";
        let line = self.line();
        self.seen = (self.i, line);
        (self.open, self.operators) = (0, 0);
        match self.s.get(self.i) {
            Some(b'#') => return self.err("directives are not allowed (only facts and rules)"),
            Some(b'{' | b':' | b'-' | b'&') => return self.err(ONE),
            _ => {}
        }
        let (head, mut body) = (self.atom()?, vec![]);
        self.ws()?;
        if head.name == "not" || matches!(self.s.get(self.i), Some(b';' | b'|' | b',' | b'{')) {
            return self.err(ONE);
        }
        if self.eat(":-")? {
            loop {
                body.push(self.lit()?);
                if !self.eat(",")? && !self.eat(";")? {
                    break;
                }
            }
        }
        if !self.eat(".")? {
            return self.err("expected `.`");
        }
        Ok(Rule { head, body, line })
    }
}

pub fn parse(text: &str) -> Res<Vec<Rule>> {
    let mut p = P::new(text);
    let mut out = vec![];
    loop {
        p.ws()?;
        if p.i >= p.s.len() {
            return Ok(out);
        }
        let r = p.rule()?;
        let most = out.len() + CHOICES;
        expand(r, &mut out, most)?;
    }
}

/// Parse one ground fact straight into interned ids: `name(args)`, without a final dot.
pub fn fact(text: &str, terms: &mut Terms, args: &mut Vec<Id>) -> Res<String> {
    let mut p = P::new(text);
    args.clear();
    let mut name = p.word().to_string();
    let base = name == "was" && p.s.get(p.i) == Some(&b'(');
    if base {
        p.i += 1;
        name = was(p.word());
    }
    if p.s.get(p.i) == Some(&b'(') {
        ground_args(&mut p, terms, args)?;
    }
    if base && p.s.get(p.i) == Some(&b')') {
        p.i += 1;
    } else if base {
        return Err(format!("not a ground fact: {text}"));
    }
    if p.i != p.s.len() || name.is_empty() {
        return Err(format!("not a ground fact: {text}"));
    }
    Ok(name)
}

/// Parse one ground term (e.g. a compound fact argument) straight into an interned id.
pub fn ground_term(text: &str, terms: &mut Terms) -> Res<Id> {
    let mut p = P::new(text);
    let id = ground_one(&mut p, terms)?;
    if p.i != p.s.len() {
        return Err(format!("not a ground term: {text}"));
    }
    Ok(id)
}

fn ground_one(p: &mut P, terms: &mut Terms) -> Res<Id> {
    let bad = |p: &P| format!("not a ground fact: {}", String::from_utf8_lossy(p.s));
    p.open += 1;
    if p.open > OPEN {
        return p.err("this fact goes too deep");
    }
    let id = match p.s.get(p.i) {
        Some(b'"') => {
            p.i += 1;
            let s = p.string()?;
            terms.intern_str(&s)
        }
        Some(b'(') => {
            let mut xs = vec![];
            ground_args(p, terms, &mut xs)?;
            terms.intern_fun("", &xs)
        }
        Some(b'-' | b'0'..=b'9') => terms.intern_int(p.int()?),
        Some(c) if c.is_ascii_lowercase() => {
            let w = p.word();
            if p.s.get(p.i) == Some(&b'(') {
                let mut xs = vec![];
                ground_args(p, terms, &mut xs)?;
                terms.intern_fun(w, &xs)
            } else {
                terms.intern_const(w)
            }
        }
        _ => return Err(bad(p)),
    };
    p.open -= 1;
    Ok(id)
}

fn ground_args(p: &mut P, terms: &mut Terms, out: &mut Vec<Id>) -> Res<()> {
    let bad = |p: &P| format!("not a ground fact: {}", String::from_utf8_lossy(p.s));
    p.i += 1; // `(`
    if p.s.get(p.i) == Some(&b')') {
        p.i += 1;
        return Ok(());
    }
    loop {
        out.push(ground_one(p, terms)?);
        match p.s.get(p.i) {
            Some(b',') => {
                p.i += 1;
                if p.s.get(p.i) == Some(&b')') {
                    p.i += 1;
                    return Ok(());
                }
            }
            Some(b')') => {
                p.i += 1;
                return Ok(());
            }
            _ => return Err(bad(p)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing but reading it says whether a text is nested too deep.
    fn check_depth(text: &str) -> Result<(), String> {
        parse(text).map(drop)
    }

    #[test]
    fn a_statement_cannot_use_up_the_stack() {
        for (open, one, close) in [("(", "1", ")"), ("-", "1", ""), ("1+", "1", "")] {
            let deep = |n| format!("p_x({}{one}{}).", open.repeat(n), close.repeat(n));
            assert!(check_depth(&deep(20).repeat(100)).is_ok(), "{open}");
            let text = format!("% (\n\n{}", deep(100_000));
            let e = check_depth(&text).expect_err(open);
            assert!(e.starts_with("line 3: "), "{e}");
        }
        let quoted = "(-\\\"".repeat(1000);
        for text in [format!("p_x(\"{quoted}\")."), format!("%* {quoted}\n *%")] {
            assert!(check_depth(&text).is_ok());
        }
    }

    #[test]
    fn whatever_nests_is_bounded() {
        for (open, close) in [
            ("(", ")"),
            ("f(1..2,", ")"),
            ("1+", ""),
            ("2**", ""),
            ("2*", ""),
        ] {
            let deep = |n| format!("p_x({}1{}).", open.repeat(n), close.repeat(n));
            assert!(parse(&deep(6).repeat(100)).is_ok(), "{open}");
            let text = format!("% (\n\n{}", deep(100_000));
            let e = parse(&text).expect_err(open);
            assert!(e.starts_with("line 3: "), "{e}");
        }
        assert!(parse(&format!("p({}1).", "-".repeat(100_000))).is_err());
        let signs = |text| format!("{:?}", parse(text).map(|r| r[0].head.args.clone()));
        assert_eq!(signs("p(--1, - -1, 2--1)."), signs("p(1, 1, 2-(-1))."));
        let quoted = "(-\\\"".repeat(1000);
        for text in [format!("p_x(\"{quoted}\")."), format!("%* {quoted}\n *%")] {
            assert!(parse(&text).is_ok(), "{text}");
        }
        let fact = |n: usize| format!("p({}1{})", "f(".repeat(n), ")".repeat(n));
        let mut terms = Terms::default();
        assert!(super::fact(&fact(20), &mut terms, &mut vec![]).is_ok());
        assert!(super::fact(&fact(100_000), &mut terms, &mut vec![]).is_err());
    }
}
