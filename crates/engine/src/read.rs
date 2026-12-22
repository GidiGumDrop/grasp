//! Parser for the language in `syntax`. Anything outside it is an error; nothing is skipped
//! or approximated.

use crate::store::{Id, Terms};
use crate::syntax::{AggFun, Arith, Ast, Atom, CMPS, Cmp, Elem, Lit, Res, Rule, expand, was};

struct P<'a> {
    s: &'a [u8],
    i: usize,
    seen: (usize, usize), // the last rule's place and line
}

impl<'a> P<'a> {
    fn new(text: &'a str) -> Self {
        P {
            s: text.as_bytes(),
            i: 0,
            seen: (0, 1),
        }
    }

    fn line(&self) -> usize {
        let (at, line) = self.seen;
        let end = self.i.min(self.s.len());
        line + self.s[at..end].iter().filter(|&&c| c == b'\n').count()
    }

    fn err<T>(&self, m: &str) -> Res<T> {
        Err(format!("line {}: {m}", self.line()))
    }

    fn ws(&mut self) -> Res<()> {
        loop {
            while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
                self.i += 1;
            }
            if self.s[self.i..].starts_with(b"%*") {
                match self.s[self.i + 2..].windows(2).position(|w| w == b"*%") {
                    Some(n) => self.i += n + 4,
                    None => return self.err("unterminated comment"),
                }
            } else if self.s.get(self.i) == Some(&b'%') {
                while self.s.get(self.i).is_some_and(|&c| c != b'\n') {
                    self.i += 1;
                }
            } else {
                return Ok(());
            }
        }
    }

    fn eat(&mut self, t: &str) -> Res<bool> {
        self.ws()?;
        let hit = self.s[self.i..].starts_with(t.as_bytes());
        if hit {
            self.i += t.len();
        }
        Ok(hit)
    }

    fn word(&mut self) -> &'a str {
        let a = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'\'')
        {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[a..self.i]).expect("ascii")
    }

    fn string(&mut self) -> Res<String> {
        let mut out = vec![];
        loop {
            let Some(&c) = self.s.get(self.i) else {
                return self.err("unterminated string");
            };
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).map_err(|e| e.to_string()),
                b'\\' => {
                    let e = self.s.get(self.i).copied();
                    self.i += 1;
                    out.push(match e {
                        Some(b'n') => b'\n',
                        Some(c @ (b'\\' | b'"')) => c,
                        _ => return self.err("invalid escape in string"),
                    });
                }
                c => out.push(c),
            }
        }
    }

    fn int(&mut self) -> Res<i64> {
        let neg = self.eat("-")?;
        self.ws()?;
        let w = self.word();
        match w.parse::<i64>() {
            Ok(n) if w.bytes().all(|c| c.is_ascii_digit()) => {
                let n = if neg { -n } else { n };
                if i32::try_from(n).is_err() {
                    return self.err(&format!("{n} does not fit in 32 bits (clingo's integers)"));
                }
                Ok(n)
            }
            _ if neg && !w.bytes().next().is_some_and(|c| c.is_ascii_digit()) => {
                self.err("unary minus is only supported on numbers (write `0-X`)")
            }
            _ => self.err(&format!("expected an integer, got `{w}`")),
        }
    }

    /// A term with arithmetic: `+ -` bind loosest, then `* / \\`, then `**` (to the right).
    fn term(&mut self) -> Res<Ast> {
        let mut a = self.product()?;
        loop {
            self.ws()?;
            let op = match self.s.get(self.i) {
                Some(b'+') => Arith::Add,
                Some(b'-') => Arith::Sub,
                _ => break,
            };
            self.i += 1;
            a = Ast::Arith(op, Box::new(a), Box::new(self.product()?));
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
            a = Ast::Arith(op, Box::new(a), Box::new(self.power()?));
        }
        Ok(a)
    }

    fn power(&mut self) -> Res<Ast> {
        let a = self.primary()?;
        if self.eat("**")? {
            return Ok(Ast::Arith(Arith::Pow, Box::new(a), Box::new(self.power()?)));
        }
        Ok(a)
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
                    if b.saturating_sub(a) > 1000 {
                        return self.err("interval is too large");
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
        expand(r, &mut out)?;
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
