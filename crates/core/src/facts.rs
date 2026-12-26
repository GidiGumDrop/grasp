//! The facts some rule literal could match, kept in step with a changing program.

use crate::reads::Pattern;
use grasp_ir::Ir;
use grasp_link::{A, Fact, Linker, Path, SCHEMA};
use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeSet;
use std::rc::Rc;

/// Constants an argument can be.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OneOf {
    /// The text of those that are strings and need no escapes.
    names: FxHashSet<Box<str>>,
    rest: Vec<String>,
}

impl OneOf {
    fn add(&mut self, rendered: String) {
        match inner(&rendered) {
            Some(name) if !name.contains('\\') => drop(self.names.insert(name.into())),
            _ => self.rest.push(rendered),
        }
    }

    fn join(&mut self, other: OneOf) {
        self.names.extend(other.names);
        self.rest.extend(other.rest);
        self.rest.sort();
        self.rest.dedup();
    }

    /// Whether an argument with this text is one of them.
    fn has_text(&self, text: &str) -> bool {
        inner(text).is_some_and(|n| self.names.contains(n)) || self.rest.iter().any(|c| c == text)
    }

    fn has(&self, a: &A) -> bool {
        match *a {
            A::Q(s) | A::S(_, s) if self.names.contains(s) => true,
            A::R(s) => self.has_text(s),
            _ => self.rest.iter().any(|c| a.is(c)),
        }
    }
}

impl From<BTreeSet<String>> for OneOf {
    fn from(values: BTreeSet<String>) -> OneOf {
        let mut one = OneOf::default();
        values.into_iter().for_each(|v| one.add(v));
        one
    }
}

/// What is between the quotes of a string.
pub(crate) fn inner(rendered: &str) -> Option<&str> {
    rendered.strip_prefix('"')?.strip_suffix('"')
}

/// What a fact's arguments at some positions have to be.
type Test = Vec<(usize, OneOf)>;

/// For each schema predicate the rules read: the tests of which a fact must pass one, or
/// `None` when any fact will do.
pub type Patterns = FxHashMap<&'static str, Option<Vec<Test>>>;

/// The tests for `uses`. A predicate outside the schema is left out: no fact can match it.
pub fn patterns<'a>(uses: impl IntoIterator<Item = (&'a str, Pattern)>) -> Patterns {
    let mut out: Patterns = FxHashMap::default();
    for (pred, args) in uses {
        let Some(&(pred, _)) = SCHEMA.iter().find(|(p, _)| *p == pred) else {
            continue;
        };
        let mut test = Test::new();
        for (i, values) in args.into_iter().enumerate() {
            if let Some(values) = values {
                test.push((i, OneOf::from(values)));
            }
        }
        let slot = out.entry(pred).or_insert_with(|| Some(vec![]));
        match slot {
            _ if test.is_empty() => *slot = None,
            Some(tests) => join(tests, test),
            None => {}
        }
    }
    out
}

/// Add a test, as part of one that differs from it at one position only if there is one.
fn join(tests: &mut Vec<Test>, new: Test) {
    for t in tests.iter_mut() {
        if !t.iter().map(|x| x.0).eq(new.iter().map(|x| x.0)) {
            continue;
        }
        let mut other = (0..t.len()).filter(|&i| t[i].1 != new[i].1);
        match (other.next(), other.next()) {
            (None, _) => return,
            (Some(i), None) => {
                let more = new.into_iter().nth(i).map(|x| x.1).unwrap_or_default();
                t[i].1.join(more);
                return;
            }
            _ => {}
        }
    }
    tests.push(new);
}

fn matches(tests: &Patterns, f: &Fact) -> bool {
    let pass = |(i, one): &(usize, OneOf)| f.arg(*i).is_some_and(|a| one.has_text(a));
    match tests.get(f.pred) {
        None => false,
        Some(None) => true,
        Some(Some(tests)) => tests.iter().any(|t| t.iter().all(pass)),
    }
}

/// The languages grasp reads, each linked on its own.
pub const LANGUAGES: [&str; 5] = ["python", "rust", "typescript", "go", "bash"];

/// Predicates about names.
const NAME_PREDS: [&str; 5] = ["mentioned", "word", "last_word", "split", "private"];

pub struct Facts {
    tests: Patterns,
    base_tests: Patterns,
    wanted: FxHashSet<&'static str>,
    wants_names: bool,
    /// One linker per language, in the order of LANGUAGES.
    linkers: Vec<Linker>,
    /// Each file's facts. Two files can give the same fact, which then holds until both stop.
    parts: FxHashMap<Path, FxHashSet<Rc<str>>>,
    pub count: FxHashMap<Rc<str>, u32>,
}

pub(crate) fn matches_args(tests: &Patterns, pred: &str, args: &[A]) -> bool {
    let pass = |(i, one): &(usize, OneOf)| args.get(*i).is_some_and(|a| one.has(a));
    match tests.get(pred) {
        None => false,
        Some(None) => true,
        Some(Some(tests)) => tests.iter().any(|t| t.iter().all(pass)),
    }
}

/// Whether some test leaves room for a fact with this argument at `i`.
pub(crate) fn may_match(tests: &Patterns, pred: &str, i: usize, arg: &A) -> bool {
    match tests.get(pred) {
        None => false,
        Some(None) => true,
        Some(Some(tests)) => {
            let fits = |t: &Test| t.iter().all(|(j, one)| *j != i || one.has(arg));
            tests.iter().any(fits)
        }
    }
}

impl Facts {
    pub fn new(tests: Patterns, base_tests: Patterns) -> Facts {
        let wanted: FxHashSet<&'static str> =
            tests.keys().chain(base_tests.keys()).copied().collect();
        let wants_names = NAME_PREDS.iter().any(|p| wanted.contains(p));
        Facts {
            tests,
            base_tests,
            wanted,
            wants_names,
            linkers: LANGUAGES.iter().map(|l| Linker::for_lang(l)).collect(),
            parts: FxHashMap::default(),
            count: FxHashMap::default(),
        }
    }

    /// Load the base revision, returning its facts and the same ones as `was(..)`. Moving on to
    /// the current program is then an ordinary, small, update.
    pub fn start(&mut self, base: Vec<Rc<Ir>>) -> (Vec<Rc<str>>, Vec<String>) {
        let mut was = FxHashSet::default();
        let (add, _) = self.change(base, Some(&mut was));
        (add, was.into_iter().collect())
    }

    /// Facts that became true and facts that stopped being true.
    pub fn update(&mut self, irs: Vec<Rc<Ir>>) -> (Vec<Rc<str>>, Vec<Rc<str>>) {
        self.change(irs, None)
    }

    /// Give each linker its language's files. Returns the paths whose facts must be redone.
    pub fn relink(&mut self, irs: Vec<Rc<Ir>>) -> FxHashSet<Path> {
        let mut by_lang: Vec<Vec<Rc<Ir>>> = LANGUAGES.iter().map(|_| vec![]).collect();
        for ir in irs {
            let i = LANGUAGES.iter().position(|l| *l == ir.lang).unwrap_or(0);
            by_lang[i].push(ir);
        }
        let mut redo = FxHashSet::default();
        for (lk, irs) in self.linkers.iter_mut().zip(by_lang) {
            redo.extend(lk.update(irs));
        }
        redo
    }

    fn change(
        &mut self,
        irs: Vec<Rc<Ir>>,
        mut was: Option<&mut FxHashSet<String>>,
    ) -> (Vec<Rc<str>>, Vec<Rc<str>>) {
        let redo = self.relink(irs);
        let gone: Vec<Path> = self
            .parts
            .keys()
            .filter(|p| !self.linkers.iter().any(|l| l.file(p).is_some()))
            .cloned()
            .collect();
        let mut delta: FxHashMap<Rc<str>, i64> = FxHashMap::default();
        for p in redo.iter().chain(&gone) {
            let old = self.parts.remove(p).unwrap_or_default();
            let mut new = FxHashSet::default();
            if redo.contains(p) {
                let wanted = &self.wanted;
                let wants_names = self.wants_names;
                let lk = self
                    .linkers
                    .iter_mut()
                    .find(|l| l.file(p).is_some())
                    .expect("a file to redo is loaded");
                let mut facts = lk.file_facts(p, wanted);
                if wants_names {
                    lk.stream_file_names(p, wanted, &mut |pred, args| {
                        facts.push(Fact::new(pred, args));
                    });
                }
                for f in &facts {
                    if matches(&self.tests, f) {
                        let s = f.text();
                        new.insert(old.get(s).cloned().unwrap_or_else(|| s.into()));
                    }
                    if let Some(was) = was.as_deref_mut()
                        && matches(&self.base_tests, f)
                    {
                        was.insert(format!("was({})", f.text()));
                    }
                }
            }
            for f in new.difference(&old) {
                *delta.entry(f.clone()).or_default() += 1;
            }
            for f in old.difference(&new) {
                *delta.entry(f.clone()).or_default() -= 1;
            }
            if redo.contains(p) {
                self.parts.insert(p.clone(), new);
            }
        }
        let (mut add, mut remove) = (vec![], vec![]);
        for (f, d) in delta {
            let n = self.count.get(&f).copied().unwrap_or(0);
            let m = (i64::from(n) + d) as u32;
            if m > 0 {
                self.count.insert(f.clone(), m);
            } else {
                self.count.remove(&f);
            }
            if n == 0 && d != 0 {
                add.push(f);
            } else if n > 0 && m == 0 {
                remove.push(f);
            }
        }
        (add, remove)
    }

    pub fn count_len(&self) -> usize {
        self.count.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uses(of: &[(&'static str, &[Option<&[&str]>])]) -> Patterns {
        patterns(of.iter().map(|(pred, args)| {
            let set = |v: &[&str]| v.iter().map(|s| s.to_string()).collect();
            (*pred, args.iter().map(|a| a.map(set)).collect())
        }))
    }

    #[test]
    fn a_fact_passes_when_one_test_does() {
        let t = uses(&[
            ("word", &[None, Some(&["\"a\""])]),
            ("word", &[None, Some(&["\"b\""])]),
            ("call", &[None, None, Some(&["body"]), Some(&["\"x\""])]),
            ("call", &[None, None, Some(&["test"]), Some(&["\"y\""])]),
            ("def", &[None, Some(&["class"]), None, None]),
            ("def", &[None, None, None, None]),
        ]);
        // Tests that differ in one place are one with more to choose from.
        assert_eq!(t["word"].as_ref().map(Vec::len), Some(1));
        assert_eq!(t["call"].as_ref().map(Vec::len), Some(2));
        assert_eq!(t["def"], None);
        let word = |w| matches_args(&t, "word", &[A::Q("n"), A::Q(w)]);
        assert_eq!([word("a"), word("b"), word("c")], [true, true, false]);
        let call = |c, n| matches_args(&t, "call", &[A::Q("s"), A::Q("f"), A::R(c), A::Q(n)]);
        assert_eq!([call("body", "x"), call("body", "y")], [true, false]);
        assert!(!matches_args(&t, "target", &[A::Q("s"), A::Q("t")]));

        // With one argument known, only what that one rules out is out.
        assert!(may_match(&t, "call", 3, &A::Q("y")));
        assert!(may_match(&t, "call", 0, &A::Q("anything")));
        assert!(!may_match(&t, "call", 3, &A::Q("z")));
        assert!(may_match(&t, "def", 0, &A::Q("anything")));
        assert!(!may_match(&t, "target", 0, &A::Q("s")));
    }
}
