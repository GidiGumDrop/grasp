//! The engine's terms for the arguments of facts.

use grasp_engine::read;
use grasp_engine::store::{Id, Terms};
use grasp_ir::Names;
use grasp_link::{A, Value, clean_str};

/// Interns the arguments of one file's facts after another's.
#[derive(Default)]
pub(crate) struct Interner {
    /// The file's path as a term.
    path: Id,
    /// The term of each name the linker numbered, and the file it was made for: terms last for
    /// one file, and so may the linker.
    names: Vec<(u32, Id)>,
    file: u32,
}

impl Interner {
    pub fn start(&mut self, path: &str, terms: &mut Terms) {
        self.path = terms.intern_str(&clean_str(path));
        self.file += 1;
    }

    pub fn id(&mut self, a: &A, terms: &mut Terms) -> Result<Id, String> {
        Ok(match *a {
            A::Q(s) => terms.intern_str(&clean_str(s)),
            A::S(sym, s) => self.name(sym.0, s, terms),
            A::R(s) => return raw(s, terms),
            A::N(n) => terms.intern_int(n.into()),
            A::At(_, line, site) => terms.intern_at(self.path, line, site),
            A::V(_, names, v) => self.value(v, names, terms),
        })
    }

    fn name(&mut self, sym: u32, text: &str, terms: &mut Terms) -> Id {
        let at = sym as usize;
        if at >= self.names.len() {
            self.names.resize(at + 1, (0, 0));
        }
        if self.names[at].0 != self.file {
            self.names[at] = (self.file, terms.intern_str(&clean_str(text)));
        }
        self.names[at].1
    }

    fn value(&mut self, v: &Value, names: &Names, terms: &mut Terms) -> Id {
        let (name, id) = match v {
            Value::Word(w) => return terms.intern_const(w),
            Value::Str(s) => ("str", terms.intern_str(&clean_str(s))),
            Value::Int(n) => ("int", terms.intern_int(*n)),
            Value::Attr(s) => ("attr", self.name(s.0, &names[*s], terms)),
            Value::Ref(s) => ("ref", self.name(s.0, &names[*s], terms)),
            Value::Result(line, site) => ("result", terms.intern_at(self.path, *line, *site)),
            Value::Key(k, None) => ("key", self.value(k, names, terms)),
            Value::Key(k, Some(inner)) => {
                let both = [k, inner].map(|v| self.value(v, names, terms));
                return terms.intern_fun("key", &both);
            }
        };
        terms.intern_fun(name, &[id])
    }
}

fn raw(s: &str, terms: &mut Terms) -> Result<Id, String> {
    let word = s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'');
    match word && s.starts_with(|c: char| c.is_ascii_lowercase()) {
        true => Ok(terms.intern_const(s)),
        false => read::ground_term(s, terms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grasp_ir::Sym;
    use std::rc::Rc;

    #[test]
    fn every_argument_is_the_term_its_text_reads_as() {
        let mut terms = Terms::default();
        let mut interner = Interner::default();
        let path = "\"a b.py\"";
        interner.start("a b.py", &mut terms);
        let mut names = Names::default();
        let (x, dotted) = (names.get("n"), names.get("m.n"));
        let key = Rc::new(Value::Str("x\ty \"z\"".into()));
        let values = [
            Value::Int(-7),
            Value::Word("unknown"),
            Value::Attr(x),
            Value::Ref(dotted),
            Value::Result(3, 9),
            Value::Key(key.clone(), Some(Rc::new(Value::Word("none")))),
            Value::Key(key, None),
        ];
        let mut args: Vec<A> = values.iter().map(|v| A::V(path, &names, v)).collect();
        args.extend([
            A::Q("é\n"),
            A::S(x, "n"),
            A::R("body"),
            A::R("result(at(\"p\",1,2))"),
            A::N(5),
            A::At(path, 1, 2),
        ]);
        for a in args {
            let id = interner.id(&a, &mut terms).unwrap();
            assert_eq!(read::ground_term(&a.render(), &mut terms), Ok(id));
        }
    }

    #[test]
    fn a_number_can_mean_another_name_in_another_file() {
        let mut terms = Terms::default();
        let mut interner = Interner::default();
        interner.start("a.py", &mut terms);
        let a = interner.id(&A::S(Sym(1), "x"), &mut terms).unwrap();
        interner.start("b.py", &mut terms);
        let b = interner.id(&A::S(Sym(1), "y"), &mut terms).unwrap();
        assert!(a != b && b == terms.intern_str("y"));
    }
}
