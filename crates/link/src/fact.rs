//! A fact's arguments as the linker hands them over, and a fact as text.

use crate::names;
use grasp_ir::{Names, Sym};
use std::borrow::Cow;
use std::fmt::Write;
use std::rc::Rc;

/// An argument of a fact.
#[derive(Clone, Copy)]
pub enum A<'a> {
    /// Text to quote.
    Q(&'a str),
    /// The same, for a name the linker has numbered. Within one file's facts a number always
    /// stands for the same text, so what was made of it once can be kept.
    S(Sym, &'a str),
    /// Text as it is.
    R(&'a str),
    N(u32),
    /// A position `at(path,line,n)`, whose path is already quoted.
    At(&'a str, u32, u32),
    /// A value in the file with that quoted path, and what its names are.
    V(&'a str, &'a Names, &'a Value<'a>),
}

/// What an argument or a variable is set to.
#[derive(Debug)]
pub enum Value<'a> {
    Str(Cow<'a, str>),
    Int(i64),
    /// `none`, `ellipsis`, `unknown` or `other`.
    Word(&'static str),
    Attr(Sym),
    Ref(Sym),
    /// What the call at this line and site gives.
    Result(u32, u32),
    /// A key of a dictionary, and one of a dictionary under it.
    Key(Rc<Value<'a>>, Option<Rc<Value<'a>>>),
}

impl Value<'_> {
    /// What its text starts with.
    fn head(&self) -> &'static str {
        match self {
            Value::Str(_) => "str(",
            Value::Int(_) => "int(",
            Value::Word(w) => w,
            Value::Attr(..) => "attr(",
            Value::Ref(..) => "ref(",
            Value::Result(..) => "result(",
            Value::Key(..) => "key(",
        }
    }

    /// Whether its text is `expected`, without making that text where it can be told.
    fn is(&self, path: &str, names: &Names, expected: &str) -> bool {
        let Some(rest) = expected.strip_prefix(self.head()) else {
            return false;
        };
        let inner = || rest.strip_suffix(')');
        match self {
            Value::Word(_) => rest.is_empty(),
            Value::Str(s) => inner().is_some_and(|e| quotes(s, e)),
            Value::Attr(s) | Value::Ref(s) => inner().is_some_and(|e| quotes(&names[*s], e)),
            Value::Int(n) => inner().is_some_and(|e| e.parse() == Ok(*n)),
            Value::Result(..) | Value::Key(..) => {
                let mut text = String::new();
                self.write(path, names, &mut text);
                text == expected
            }
        }
    }

    fn write(&self, path: &str, names: &Names, out: &mut String) {
        out.push_str(self.head());
        match self {
            Value::Word(_) => return,
            Value::Str(s) => names::q_into(out, s),
            Value::Attr(s) | Value::Ref(s) => names::q_into(out, &names[*s]),
            Value::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Value::Result(line, site) => A::At(path, *line, *site).write(out),
            Value::Key(k, inner) => {
                k.write(path, names, out);
                if let Some(k) = inner {
                    out.push(',');
                    k.write(path, names, out);
                }
            }
        }
        out.push(')');
    }
}

/// Whether `expected` is `s` in quotes.
fn quotes(s: &str, expected: &str) -> bool {
    let inner = expected.strip_prefix('"').and_then(|e| e.strip_suffix('"'));
    match inner {
        None => false,
        Some(e) if names::plain(s) => e == s,
        Some(_) => names::q(s) == expected,
    }
}

impl A<'_> {
    /// Its text, as the engine reads it.
    pub fn write(&self, out: &mut String) {
        match *self {
            A::Q(s) | A::S(_, s) => names::q_into(out, s),
            A::R(s) => out.push_str(s),
            A::N(n) => {
                let _ = write!(out, "{n}");
            }
            A::At(p, line, n) => {
                let _ = write!(out, "at({p},{line},{n})");
            }
            A::V(p, names, v) => v.write(p, names, out),
        }
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        self.write(&mut out);
        out
    }

    /// Whether its text is `expected`.
    pub fn is(&self, expected: &str) -> bool {
        match *self {
            A::R(s) => s == expected,
            A::Q(s) | A::S(_, s) => quotes(s, expected),
            A::N(n) => expected.parse() == Ok(n),
            A::V(path, names, v) => v.is(path, names, expected),
            A::At(..) => self.render() == expected,
        }
    }
}

/// A fact as the engine reads it, `pred(a,b)`, knowing where each argument starts.
#[derive(Clone, Debug)]
pub struct Fact {
    pub pred: &'static str,
    text: String,
    cuts: [u32; 6],
    n: u8,
}

impl Fact {
    pub fn new(pred: &'static str, args: &[A]) -> Fact {
        let mut text = String::with_capacity(pred.len() + 2 + 32 * args.len());
        let mut cuts = [0; 6];
        text.push_str(pred);
        for (i, a) in args.iter().enumerate() {
            text.push(if i == 0 { '(' } else { ',' });
            cuts[i] = text.len() as u32;
            a.write(&mut text);
        }
        cuts[args.len()] = text.len() as u32 + 1;
        text.push(')');
        Fact {
            pred,
            text,
            cuts,
            n: args.len() as u8,
        }
    }

    /// The i-th argument, as rendered.
    pub fn arg(&self, i: usize) -> Option<&str> {
        (i < self.n as usize)
            .then(|| &self.text[self.cuts[i] as usize..self.cuts[i + 1] as usize - 1])
    }

    /// `pred(a,b)`, as the engine reads it.
    pub fn text(&self) -> &str {
        &self.text
    }
}

impl PartialEq for Fact {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for Fact {}

impl std::hash::Hash for Fact {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.text.hash(h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_argument_is_its_text() {
        let mut names = Names::default();
        let x = names.get("x");
        let key = Rc::new(Value::Str("a\"b".into()));
        let values = [
            Value::Int(-3),
            Value::Word("none"),
            Value::Attr(x),
            Value::Ref(x),
            Value::Str("a\"b".into()),
            Value::Result(4, 2),
            Value::Key(key.clone(), Some(Rc::new(Value::Word("unknown")))),
            Value::Key(key, None),
        ];
        let texts = [
            "int(-3)",
            "none",
            "attr(\"x\")",
            "ref(\"x\")",
            "str(\"a\\\"b\")",
            "result(at(\"p\",4,2))",
            "key(str(\"a\\\"b\"),unknown)",
            "key(str(\"a\\\"b\"))",
        ];
        for (v, text) in values.iter().zip(texts) {
            let a = A::V("\"p\"", &names, v);
            assert_eq!(a.render(), text);
            assert!(texts.iter().all(|t| a.is(t) == (*t == text)), "{text}");
        }
        for a in [A::Q("a\nb"), A::S(Sym(3), "a\nb")] {
            assert!(a.is("\"a\\nb\"") && !a.is("\"a\nb\"") && !a.is("\""));
        }
        let x = A::V("\"p\"", &names, &values[3]);
        assert!(!x.is("ref(\"x") && !x.is("ref(x)") && !x.is("ref(") && !x.is("ref(\"xy\")"));
        assert!(A::N(7).is("7") && !A::N(7).is("70") && A::R("body").is("body"));
    }
}
