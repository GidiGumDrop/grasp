//! The facts some rule literal could match, kept in step with a changing program.

use grasp_engine::store::Id;
use grasp_engine::{Engine, read};
use grasp_ir::{Ir, Want};
use grasp_link::{A, Fact, Linker, Path, SCHEMA, clean_str, name_facts, name_facts_into, q};
use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;

/// For each schema predicate the rules read: the (position, rendered constant) combinations a
/// fact must match one of, or `None` when any fact will do.
pub type Patterns = FxHashMap<&'static str, Option<Vec<Vec<(usize, String)>>>>;

/// Patterns from argument lists in which `None` is a variable. A predicate outside the schema
/// is left out: no fact can match it.
pub fn patterns<'a>(uses: impl IntoIterator<Item = (&'a str, Vec<Option<String>>)>) -> Patterns {
    let mut out: Patterns = FxHashMap::default();
    for (pred, args) in uses {
        let Some(&(pred, _)) = SCHEMA.iter().find(|(p, _)| *p == pred) else {
            continue;
        };
        let pat: Vec<(usize, String)> = args
            .into_iter()
            .enumerate()
            .filter_map(|(i, c)| Some((i, c?)))
            .collect();
        let slot = out.entry(pred).or_insert_with(|| Some(vec![]));
        match (pat.is_empty(), slot.as_mut()) {
            (true, _) => *slot = None,
            (false, Some(pats)) if !pats.contains(&pat) => pats.push(pat),
            _ => {}
        }
    }
    out
}

fn matches(tests: &Patterns, f: &Fact) -> bool {
    match tests.get(f.pred) {
        None => false,
        Some(None) => true,
        Some(Some(pats)) => pats
            .iter()
            .any(|p| p.iter().all(|(i, c)| f.arg(*i) == Some(c.as_str()))),
    }
}

/// The languages grasp reads, each linked on its own.
pub const LANGUAGES: [&str; 4] = ["python", "rust", "typescript", "go"];

/// Name predicates emitted by `name_facts`.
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

fn arg_eq(a: &A, expected: &str) -> bool {
    match *a {
        A::R(s) => s == expected,
        A::Q(s) => {
            if s.bytes()
                .all(|b| (0x20..0x7f).contains(&b) && b != b'\\' && b != b'"')
            {
                let eb = expected.as_bytes();
                eb.len() == s.len() + 2
                    && eb.first() == Some(&b'"')
                    && eb.last() == Some(&b'"')
                    && &eb[1..eb.len() - 1] == s.as_bytes()
            } else {
                q(s) == expected
            }
        }
        A::At(p, line, n) => format!("at({p},{line},{n})") == expected,
    }
}

fn matches_args(tests: &Patterns, pred: &str, args: &[A]) -> bool {
    match tests.get(pred) {
        None => false,
        Some(None) => true,
        Some(Some(pats)) => pats.iter().any(|p| {
            p.iter()
                .all(|(i, c)| args.get(*i).is_some_and(|a| arg_eq(a, c)))
        }),
    }
}

fn intern_raw(terms: &mut grasp_engine::store::Terms, s: &str) -> Result<Id, String> {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\'')
        && s.as_bytes()[0].is_ascii_lowercase()
    {
        return Ok(terms.intern_const(s));
    }
    if let Ok(n) = s.parse::<i64>()
        && i32::try_from(n).is_ok()
    {
        return Ok(terms.intern_int(n));
    }
    read::ground_term(s, terms)
}

fn intern_arg(terms: &mut grasp_engine::store::Terms, a: &A, path_id: Id) -> Result<Id, String> {
    match *a {
        A::Q(s) => {
            let clean = clean_str(s);
            Ok(terms.intern_str(&clean))
        }
        A::R(s) => intern_raw(terms, s),
        A::At(_, line, site) => Ok(terms.intern_at(path_id, line, site)),
    }
}

struct Stream<'a> {
    tests: &'a Patterns,
    wanted: FxHashSet<&'static str>,
    wants_names: bool,
    is_was: bool,
    engine: &'a mut Engine,
    rels: FxHashMap<(&'static str, usize), usize>,
    ids: Vec<Id>,
}

impl Stream<'_> {
    fn emit(&mut self, lk: &mut Linker, ir: &Ir) -> Result<(), String> {
        let path_id = self.engine.terms.intern_str(&clean_str(&ir.path));
        let mut err: Option<String> = None;
        let tests = self.tests;
        let is_was = self.is_was;
        let engine = &mut *self.engine;
        let rels = &mut self.rels;
        let ids = &mut self.ids;
        let mut push = |pred: &'static str, args: &[A]| {
            if err.is_some() || !matches_args(tests, pred, args) {
                return;
            }
            let rel = match rels.get(&(pred, args.len())) {
                Some(&r) => r,
                None => match engine.source_rel(pred, is_was, args.len()) {
                    Ok(r) => {
                        rels.insert((pred, args.len()), r);
                        r
                    }
                    Err(e) => {
                        err = Some(e);
                        return;
                    }
                },
            };
            ids.clear();
            for a in args {
                match intern_arg(&mut engine.terms, a, path_id) {
                    Ok(id) => ids.push(id),
                    Err(e) => {
                        err = Some(e);
                        return;
                    }
                }
            }
            engine.insert_rel(rel, ids);
        };
        lk.stream_ir_facts(ir, &self.wanted, &mut push);
        if self.wants_names {
            name_facts_into(ir, &self.wanted, &mut push);
        }
        match err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// Stream one revision's facts straight from each language's linker into `engine`, moving
/// link-time maps out of each `Ir` and dropping each `Ir` and linker as soon as it finishes.
pub fn stage_into(
    irs: Vec<Ir>,
    tests: &Patterns,
    is_was: bool,
    engine: &mut Engine,
) -> Result<(), String> {
    let wanted: FxHashSet<&'static str> = tests.keys().copied().collect();
    if wanted.is_empty() {
        return Ok(());
    }
    let wants_names = NAME_PREDS.iter().any(|p| wanted.contains(p));
    let mut by_lang: Vec<Vec<Ir>> = LANGUAGES.iter().map(|_| vec![]).collect();
    for ir in irs {
        let i = LANGUAGES.iter().position(|l| *l == ir.lang).unwrap_or(0);
        by_lang[i].push(ir);
    }
    let mut st = Stream {
        tests,
        wanted,
        wants_names,
        is_was,
        engine,
        rels: FxHashMap::default(),
        ids: Vec::with_capacity(6),
    };
    for (lang, mut lang_irs) in LANGUAGES.iter().zip(by_lang) {
        if lang_irs.is_empty() {
            continue;
        }
        let mut lk = Linker::one_shot(lang);
        if grasp_link::needs_link(&st.wanted) {
            lk.load_one_shot(&mut lang_irs, &st.wanted);
        }
        for ir in lang_irs {
            st.emit(&mut lk, &ir)?;
        }
    }
    Ok(())
}

/// Two-phase streaming for large repos: builds `Index` in small batches with `Want::LINK`
/// (dropping every chunk immediately), then re-parses in small batches without `Want::LINK`
/// to stream facts straight into `engine`.
pub fn stage_streamed(
    files: Vec<(String, Vec<u8>)>,
    want: Want,
    tests: &Patterns,
    is_was: bool,
    engine: &mut Engine,
) -> Result<(Vec<String>, f64, f64), String> {
    const CHUNK: usize = 256;
    let manifests = crate::program::Manifests::from_files(&files);
    let wanted: FxHashSet<&'static str> = tests.keys().copied().collect();
    let wants_names = NAME_PREDS.iter().any(|p| wanted.contains(p));
    let do_link = grasp_link::needs_link(&wanted);
    let mut by_lang: Vec<Vec<(String, Vec<u8>)>> = LANGUAGES.iter().map(|_| vec![]).collect();
    for (p, s) in files {
        if crate::program::is_manifest(&p) {
            continue;
        }
        let lang = manifests.lang_of(&p);
        let i = LANGUAGES.iter().position(|l| *l == lang).unwrap_or(0);
        by_lang[i].push((p, s));
    }
    let mut st = Stream {
        tests,
        wanted,
        wants_names,
        is_was,
        engine,
        rels: FxHashMap::default(),
        ids: Vec::with_capacity(6),
    };
    let mut broken = vec![];
    let (mut parse_t, mut link_t) = (0.0f64, 0.0f64);
    let empty_wanted: FxHashSet<&'static str> = FxHashSet::default();
    let emit_want = Want(want.0 & !Want::LINK);
    for (lang, mut lang_files) in LANGUAGES.iter().zip(by_lang) {
        if lang_files.is_empty() {
            continue;
        }
        lang_files.sort_by(|a, b| a.0.cmp(&b.0));
        let mut lk = Linker::one_shot(lang);
        if do_link {
            let index_want = if *lang == "rust" {
                Want(Want::LINK | Want::DEFS)
            } else {
                Want(Want::LINK)
            };
            for chunk in lang_files.chunks(CHUNK) {
                let t = std::time::Instant::now();
                let mut irs = manifests.parse_batch(lang, chunk, index_want);
                parse_t += t.elapsed().as_secs_f64();
                let t = std::time::Instant::now();
                for ir in &irs {
                    if let Some(e) = &ir.error {
                        broken.push(format!("{}: {e}", ir.path));
                    }
                }
                lk.add_one_shot(&mut irs, &empty_wanted);
                link_t += t.elapsed().as_secs_f64();
            }
        }
        for chunk in lang_files.chunks(CHUNK) {
            let t = std::time::Instant::now();
            let irs = manifests.parse_batch(lang, chunk, emit_want);
            parse_t += t.elapsed().as_secs_f64();
            let t = std::time::Instant::now();
            for ir in &irs {
                if !do_link && let Some(e) = &ir.error {
                    broken.push(format!("{}: {e}", ir.path));
                }
                st.emit(&mut lk, ir)?;
            }
            link_t += t.elapsed().as_secs_f64();
        }
    }
    Ok((broken, parse_t, link_t))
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

    fn linker_of(&mut self, path: &str) -> Option<&mut Linker> {
        self.linkers.iter_mut().find(|l| l.file(path).is_some())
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
                let wanted = self.wanted.clone();
                let wants_names = self.wants_names;
                let lk = self.linker_of(p).expect("a file to redo is loaded");
                let mut facts = lk.file_facts(p, &wanted);
                if wants_names {
                    let ir = lk.file(p).expect("a file to redo is loaded").clone();
                    facts.extend(name_facts(&ir));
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
