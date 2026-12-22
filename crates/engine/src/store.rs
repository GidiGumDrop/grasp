use crate::rel::shrink;
pub use crate::rel::{NEW, OLD, Rel};

/// Interned terms and their canonical order.
use hashbrown::HashTable;
use rustc_hash::FxHasher;
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

pub type Id = u32;

/// A term, borrowing what it is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Term<'a> {
    /// clingo's `#inf` and `#sup`: below and above every other term. Only aggregates make them.
    Inf,
    Sup,
    Int(i64),
    Const(&'a str),
    Str(&'a str),
    Fun(&'a str, &'a [Id]),
    /// `at(path, line, site)` in a compact form.
    At(Id, u32, u32),
}

impl Term<'_> {
    fn hash(self) -> u64 {
        let mut h = FxHasher::default();
        Hash::hash(&self, &mut h);
        h.finish()
    }
}

/// Where a term's text or arguments are, and how much of them there is.
type Part = (u32, u32);

fn part<T>(from: usize, all: &[T]) -> Part {
    let at = |n: usize| u32::try_from(n).expect("too many terms");
    (at(from), at(all.len() - from))
}

fn within((from, len): Part) -> std::ops::Range<usize> {
    from as usize..from as usize + len as usize
}

/// A term as it is kept.
#[derive(Clone, Copy)]
enum Kept {
    Inf,
    Sup,
    Int(i64),
    Const(Part),
    Str(Part),
    Fun(Part, Part),
    At(Id, u32, u32),
}

/// Every distinct term has one id, so equality is integer equality.
// ponytail: terms are never freed; a very long session should be restarted from scratch now and then.
#[derive(Default)]
pub struct Terms {
    list: Vec<Kept>,
    text: String,
    args: Vec<Id>,
    table: HashTable<Id>,
}

impl Terms {
    pub(crate) fn len(&self) -> usize {
        self.list.len()
    }

    /// Forget every term but the first `n`.
    pub fn truncate(&mut self, n: usize) {
        if n >= self.list.len() {
            return;
        }
        let gone = &self.list[n..];
        let text = gone.iter().find_map(|k| match k {
            Kept::Const(t) | Kept::Str(t) | Kept::Fun(t, _) => Some(t.0 as usize),
            _ => None,
        });
        let args = gone.iter().find_map(|k| match k {
            Kept::Fun(_, a) => Some(a.0 as usize),
            _ => None,
        });
        self.text.truncate(text.unwrap_or(self.text.len()));
        self.args.truncate(args.unwrap_or(self.args.len()));
        self.list.truncate(n);
        shrink(&mut self.table, n, |&id| (id as usize) < n);
    }

    pub fn get(&self, id: Id) -> Term<'_> {
        let text = |t| &self.text[within(t)];
        match self.list[id as usize] {
            Kept::Inf => Term::Inf,
            Kept::Sup => Term::Sup,
            Kept::Int(n) => Term::Int(n),
            Kept::Const(t) => Term::Const(text(t)),
            Kept::Str(t) => Term::Str(text(t)),
            Kept::Fun(f, xs) => Term::Fun(text(f), &self.args[within(xs)]),
            Kept::At(p, l, s) => Term::At(p, l, s),
        }
    }

    fn keep(&mut self, k: Term) -> Kept {
        let mut text = |s: &str| {
            let from = self.text.len();
            self.text.push_str(s);
            part(from, self.text.as_bytes())
        };
        match k {
            Term::Inf => Kept::Inf,
            Term::Sup => Kept::Sup,
            Term::Int(n) => Kept::Int(n),
            Term::Const(s) => Kept::Const(text(s)),
            Term::Str(s) => Kept::Str(text(s)),
            Term::Fun(f, xs) => {
                let from = self.args.len();
                self.args.extend_from_slice(xs);
                Kept::Fun(text(f), part(from, &self.args))
            }
            Term::At(p, l, s) => Kept::At(p, l, s),
        }
    }

    /// `k`, with `at(path, line, site)` in its compact form.
    fn compact<'a>(&self, k: Term<'a>) -> Term<'a> {
        let Term::Fun("at", &[path, line, site]) = k else {
            return k;
        };
        let small = |id: Id| match self.get(id) {
            Term::Int(n) => u32::try_from(n).ok(),
            _ => None,
        };
        match (small(line), small(site)) {
            (Some(l), Some(s)) => Term::At(path, l, s),
            _ => k,
        }
    }

    fn slot(&self, h: u64, k: Term) -> Option<Id> {
        self.table.find(h, |&i| self.get(i) == k).copied()
    }

    pub fn find(&self, k: Term) -> Option<Id> {
        let k = self.compact(k);
        self.slot(k.hash(), k)
    }

    pub fn intern(&mut self, k: Term) -> Id {
        self.intern_as_is(self.compact(k))
    }

    /// Like `find`, for a term that may hold ids which are not from here.
    pub(crate) fn find_as_is(&self, k: Term) -> Option<Id> {
        self.slot(k.hash(), k)
    }

    /// Like `intern`, for a term that may hold ids which are not from here.
    pub(crate) fn intern_as_is(&mut self, k: Term) -> Id {
        let h = k.hash();
        if let Some(id) = self.slot(h, k) {
            return id;
        }
        let id = Id::try_from(self.list.len()).expect("too many terms");
        let kept = self.keep(k);
        self.list.push(kept);
        let mut table = std::mem::take(&mut self.table);
        table.insert_unique(h, id, |&i| self.get(i).hash());
        self.table = table;
        id
    }

    pub fn intern_at(&mut self, path: Id, line: u32, site: u32) -> Id {
        self.intern(Term::At(path, line, site))
    }

    pub fn intern_int(&mut self, n: i64) -> Id {
        self.intern(Term::Int(n))
    }

    pub fn intern_const(&mut self, s: &str) -> Id {
        self.intern(Term::Const(s))
    }

    pub fn intern_str(&mut self, s: &str) -> Id {
        self.intern(Term::Str(s))
    }

    pub fn intern_fun(&mut self, name: &str, args: &[Id]) -> Id {
        self.intern(Term::Fun(name, args))
    }

    /// clingo's order: #inf, integers, constants, strings, compound terms, #sup.
    pub fn cmp(&self, a: Id, b: Id) -> Ordering {
        use Term::*;
        let rank = |t: Term| match t {
            Inf => 0,
            Int(_) => 1,
            Fun(f, xs) if f.is_empty() && xs.is_empty() => 2,
            Const(_) => 3,
            Str(_) => 4,
            Fun(..) | At(..) => 5,
            Sup => 6,
        };
        let cmp_int = |t: Term, n: i64| match t {
            Int(x) => x.cmp(&n),
            x => rank(x).cmp(&1),
        };
        let cmp_at_fun = |p: Id, l: u32, s: u32, g: &str, y: &[Id]| {
            3usize
                .cmp(&y.len())
                .then_with(|| "at".cmp(g))
                .then_with(|| {
                    self.cmp(p, y[0])
                        .then_with(|| cmp_int(self.get(y[1]), i64::from(l)).reverse())
                        .then_with(|| cmp_int(self.get(y[2]), i64::from(s)).reverse())
                })
        };
        match (self.get(a), self.get(b)) {
            (Int(x), Int(y)) => x.cmp(&y),
            (Const(x), Const(y)) | (Str(x), Str(y)) => x.cmp(y),
            (At(p1, l1, s1), At(p2, l2, s2)) => self
                .cmp(p1, p2)
                .then_with(|| l1.cmp(&l2))
                .then_with(|| s1.cmp(&s2)),
            (At(p, l, s), Fun(g, y)) => cmp_at_fun(p, l, s, g, y),
            (Fun(f, x), At(p, l, s)) => cmp_at_fun(p, l, s, f, x).reverse(),
            (Fun(f, x), Fun(g, y)) => {
                x.len().cmp(&y.len()).then_with(|| f.cmp(g)).then_with(|| {
                    x.iter()
                        .zip(y)
                        .map(|(&i, &j)| self.cmp(i, j))
                        .find(|o| o.is_ne())
                        .unwrap_or(Ordering::Equal)
                })
            }
            (x, y) => rank(x).cmp(&rank(y)),
        }
    }

    pub fn show(&self, id: Id, out: &mut String) {
        match self.get(id) {
            Term::Inf => out.push_str("#inf"),
            Term::Sup => out.push_str("#sup"),
            Term::Int(n) => out.push_str(&n.to_string()),
            Term::Const(s) => out.push_str(s),
            Term::Str(s) => {
                out.push('"');
                for c in s.chars() {
                    match c {
                        '\\' => out.push_str("\\\\"),
                        '"' => out.push_str("\\\""),
                        '\n' => out.push_str("\\n"),
                        c => out.push(c),
                    }
                }
                out.push('"');
            }
            Term::At(p, l, s) => {
                out.push_str("at(");
                self.show(p, out);
                out.push(',');
                out.push_str(&l.to_string());
                out.push(',');
                out.push_str(&s.to_string());
                out.push(')');
            }
            Term::Fun(f, args) => {
                if f.is_empty() && args.is_empty() {
                    out.push_str("()");
                } else if f.is_empty() && args.len() == 1 {
                    out.push('(');
                    self.show(args[0], out);
                    out.push_str(",)");
                } else {
                    out.push_str(f);
                    self.show_args(args, out);
                }
            }
        }
    }

    pub fn show_args(&self, args: &[Id], out: &mut String) {
        if args.is_empty() {
            return;
        }
        out.push('(');
        for (i, &a) in args.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            self.show(a, out);
        }
        out.push(')');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgotten_terms_leave_the_others_as_they_were() {
        let mut t = Terms::default();
        let fill = |t: &mut Terms, tag: &str| {
            let s = t.intern_str(tag);
            let (n, c) = (t.intern_int(-1), t.intern_const(tag));
            let f = t.intern_fun(tag, &[s, n, c]);
            let (line, site) = (t.intern_int(3), t.intern_int(4));
            let at = t.intern_fun("at", &[s, line, site]);
            assert_eq!(at, t.intern_at(s, 3, 4));
            assert_eq!(t.get(f), Term::Fun(tag, &[s, n, c]));
            [s, n, c, f, at]
        };
        let kept = fill(&mut t, "a");
        let n = t.len();
        for tag in ["b", "a longer one", "c"] {
            fill(&mut t, tag);
            t.truncate(n);
            assert_eq!((t.len(), t.find(Term::Str(tag))), (n, None));
            assert_eq!(fill(&mut t, "a"), kept);
        }
        assert_eq!((t.text.as_str(), t.args.len()), ("aaa", 3));
    }
}
