pub use crate::rel::{NEW, OLD, Rel};

/// Interned terms and their canonical order.
use hashbrown::HashTable;
use rustc_hash::FxHasher;
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

pub type Id = u32;

#[derive(Clone, PartialEq, Eq)]
pub enum Term {
    /// clingo's `#inf` and `#sup`: below and above every other term. Only aggregates make them.
    Inf,
    Sup,
    Int(i64),
    Const(Box<str>),
    Str(Box<str>),
    Fun(Box<str>, Box<[Id]>),
    /// Compact `at(path_id, line, site)` term, avoiding heap allocations per source site.
    At(Id, u32, u32),
}

impl Hash for Term {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match self {
            Term::Inf => state.write_u8(0),
            Term::Sup => state.write_u8(1),
            Term::Int(n) => {
                state.write_u8(2);
                n.hash(state);
            }
            Term::Const(s) => {
                state.write_u8(3);
                s.hash(state);
            }
            Term::Str(s) => {
                state.write_u8(4);
                s.hash(state);
            }
            Term::Fun(f, xs) => {
                state.write_u8(5);
                f.hash(state);
                xs.hash(state);
            }
            Term::At(p, l, s) => {
                state.write_u8(6);
                p.hash(state);
                l.hash(state);
                s.hash(state);
            }
        }
    }
}

fn at_hash(path: Id, line: u32, site: u32) -> u64 {
    let mut h = FxHasher::default();
    h.write_u8(6);
    path.hash(&mut h);
    line.hash(&mut h);
    site.hash(&mut h);
    h.finish()
}

fn tag_hash<T: Hash + ?Sized>(tag: u8, x: &T) -> u64 {
    let mut h = FxHasher::default();
    h.write_u8(tag);
    x.hash(&mut h);
    h.finish()
}

fn fun_hash(name: &str, args: &[Id]) -> u64 {
    let mut h = FxHasher::default();
    h.write_u8(5);
    name.hash(&mut h);
    args.hash(&mut h);
    h.finish()
}

/// Every distinct term has one id, so equality is integer equality.
// ponytail: terms are never freed; a very long session should be restarted from scratch now and then.
#[derive(Default)]
pub struct Terms {
    list: Vec<Term>,
    table: HashTable<Id>,
}

fn hash(x: &(impl Hash + ?Sized)) -> u64 {
    let mut h = FxHasher::default();
    x.hash(&mut h);
    h.finish()
}

impl Terms {
    pub fn get(&self, id: Id) -> &Term {
        &self.list[id as usize]
    }

    fn as_at(&self, name: &str, args: &[Id]) -> Option<(Id, u32, u32)> {
        if name != "at" || args.len() != 3 {
            return None;
        }
        let Term::Int(l) = self.list[args[1] as usize] else {
            return None;
        };
        let Term::Int(s) = self.list[args[2] as usize] else {
            return None;
        };
        Some((args[0], u32::try_from(l).ok()?, u32::try_from(s).ok()?))
    }

    pub fn find(&self, t: &Term) -> Option<Id> {
        if let Term::Fun(f, xs) = t
            && let Some((p, l, s)) = self.as_at(f, xs)
        {
            return self.find_at(p, l, s);
        }
        self.table
            .find(hash(t), |&i| self.list[i as usize] == *t)
            .copied()
    }

    pub fn find_at(&self, path: Id, line: u32, site: u32) -> Option<Id> {
        let h = at_hash(path, line, site);
        self.table
            .find(h, |&i| matches!(self.list[i as usize], Term::At(p, l, s) if p == path && l == line && s == site))
            .copied()
    }

    pub fn intern(&mut self, t: Term) -> Id {
        if let Term::Fun(f, xs) = &t
            && let Some((p, l, s)) = self.as_at(f, xs)
        {
            return self.intern_at(p, l, s);
        }
        let h = hash(&t);
        if let Some(&id) = self.table.find(h, |&i| self.list[i as usize] == t) {
            return id;
        }
        let id = Id::try_from(self.list.len()).expect("too many terms");
        self.list.push(t);
        let list = &self.list;
        self.table
            .insert_unique(h, id, |&i| hash(&list[i as usize]));
        id
    }

    pub fn intern_at(&mut self, path: Id, line: u32, site: u32) -> Id {
        let h = at_hash(path, line, site);
        if let Some(&id) = self.table.find(h, |&i| {
            matches!(self.list[i as usize], Term::At(p, l, s) if p == path && l == line && s == site)
        }) {
            return id;
        }
        let id = Id::try_from(self.list.len()).expect("too many terms");
        self.list.push(Term::At(path, line, site));
        let list = &self.list;
        self.table
            .insert_unique(h, id, |&i| hash(&list[i as usize]));
        id
    }

    pub fn intern_int(&mut self, n: i64) -> Id {
        let h = tag_hash(2, &n);
        if let Some(&id) = self.table.find(
            h,
            |&i| matches!(self.list[i as usize], Term::Int(x) if x == n),
        ) {
            return id;
        }
        let id = Id::try_from(self.list.len()).expect("too many terms");
        self.list.push(Term::Int(n));
        let list = &self.list;
        self.table
            .insert_unique(h, id, |&i| hash(&list[i as usize]));
        id
    }

    pub fn intern_const(&mut self, s: &str) -> Id {
        let h = tag_hash(3, s);
        if let Some(&id) = self.table.find(
            h,
            |&i| matches!(&self.list[i as usize], Term::Const(x) if x.as_ref() == s),
        ) {
            return id;
        }
        let id = Id::try_from(self.list.len()).expect("too many terms");
        self.list.push(Term::Const(s.into()));
        let list = &self.list;
        self.table
            .insert_unique(h, id, |&i| hash(&list[i as usize]));
        id
    }

    pub fn intern_str(&mut self, s: &str) -> Id {
        let h = tag_hash(4, s);
        if let Some(&id) = self.table.find(
            h,
            |&i| matches!(&self.list[i as usize], Term::Str(x) if x.as_ref() == s),
        ) {
            return id;
        }
        let id = Id::try_from(self.list.len()).expect("too many terms");
        self.list.push(Term::Str(s.into()));
        let list = &self.list;
        self.table
            .insert_unique(h, id, |&i| hash(&list[i as usize]));
        id
    }

    pub fn intern_fun(&mut self, name: &str, args: &[Id]) -> Id {
        if let Some((p, l, s)) = self.as_at(name, args) {
            return self.intern_at(p, l, s);
        }
        let h = fun_hash(name, args);
        if let Some(&id) = self.table.find(h, |&i| {
            matches!(&self.list[i as usize], Term::Fun(f, xs) if f.as_ref() == name && xs.as_ref() == args)
        }) {
            return id;
        }
        let id = Id::try_from(self.list.len()).expect("too many terms");
        self.list.push(Term::Fun(name.into(), args.into()));
        let list = &self.list;
        self.table
            .insert_unique(h, id, |&i| hash(&list[i as usize]));
        id
    }

    /// clingo's order: #inf, integers, constants, strings, compound terms, #sup.
    pub fn cmp(&self, a: Id, b: Id) -> Ordering {
        use Term::*;
        let rank = |t: &Term| match t {
            Inf => 0,
            Int(_) => 1,
            Fun(f, xs) if f.is_empty() && xs.is_empty() => 2,
            Const(_) => 3,
            Str(_) => 4,
            Fun(..) | At(..) => 5,
            Sup => 6,
        };
        let cmp_int = |t: &Term, n: i64| match t {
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
            (Int(x), Int(y)) => x.cmp(y),
            (Const(x), Const(y)) | (Str(x), Str(y)) => x.cmp(y),
            (At(p1, l1, s1), At(p2, l2, s2)) => self
                .cmp(*p1, *p2)
                .then_with(|| l1.cmp(l2))
                .then_with(|| s1.cmp(s2)),
            (At(p, l, s), Fun(g, y)) => cmp_at_fun(*p, *l, *s, g, y),
            (Fun(f, x), At(p, l, s)) => cmp_at_fun(*p, *l, *s, f, x).reverse(),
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
                self.show(*p, out);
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
