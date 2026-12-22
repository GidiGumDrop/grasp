//! Verdicts, rule/advice metadata, and finding extraction from the rule engine.

use crate::pipeline::threads;
use crate::source::Files;
use grasp_engine::Engine;
use grasp_engine::store::{Id, Term, Terms};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub severity: String,
    pub title: String,
    pub why: String,
    pub fix: String,
    pub applies: Vec<String>,
    pub on_unknown: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Finding {
    pub rule: String,
    pub subject: String,
    pub path: String,
    pub line: i64,
    pub snippet: String,
    /// The place is in the base revision, for what is gone since: `was(At)` in a rule.
    pub old: bool,
}

impl Finding {
    /// Identity that survives edits elsewhere in the file: no line numbers.
    pub fn key(&self) -> (String, String, String) {
        (
            self.rule.clone(),
            self.subject.clone(),
            self.snippet.clone(),
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// Rules in the order the engine lists them.
    pub meta: Vec<(String, Meta)>,
    /// Advice entries (shown by `grasp spec`, never checked).
    pub advice: Vec<(String, Meta)>,
    pub violations: Vec<Finding>,
    pub unknowns: Vec<Finding>,
    /// Rules that need a base revision.
    pub about_change: BTreeSet<String>,
    pub scope: BTreeMap<String, usize>,
    pub exemplars: BTreeMap<String, Vec<String>>,
    pub locations: HashMap<String, (String, i64)>,
    pub timings: Vec<(&'static str, f64)>,
    pub n_facts: usize,
    /// Files that had to be parsed, where the check keeps count: the rest had not changed.
    pub n_parsed: usize,
    pub parse_errors: Vec<String>,
    pub missing_externals: Vec<String>,
    pub external_warnings: Vec<String>,
}

impl Outcome {
    /// Fill in the lines that its findings are about.
    pub fn quote(&mut self, texts: &Texts) {
        let found = self.violations.iter_mut().chain(&mut self.unknowns);
        texts.quote(found.collect());
    }

    pub fn meta(&self, rule: &str) -> &Meta {
        &self
            .meta
            .iter()
            .find(|(r, _)| r == rule)
            .expect("a finding's rule has metadata")
            .1
    }

    pub fn vacuous(&self) -> Vec<String> {
        self.meta
            .iter()
            .filter(|(r, _)| !self.scope.contains_key(r))
            .map(|(r, _)| r.clone())
            .collect()
    }
}

pub fn show(terms: &Terms, id: Id) -> String {
    match terms.get(id) {
        Term::Fun(..) | Term::At(..) => repr(terms, id),
        Term::Str(s) | Term::Const(s) => s.to_string(),
        Term::Int(n) => n.to_string(),
        Term::Inf => "#inf".into(),
        Term::Sup => "#sup".into(),
    }
}

fn repr(terms: &Terms, id: Id) -> String {
    match terms.get(id) {
        Term::At(p, l, s) => format!("('at', {}, {l}, {s})", repr(terms, p)),
        Term::Fun(f, xs) => {
            let mut parts = vec![crate::rules::py_repr(f)];
            parts.extend(xs.iter().map(|&x| repr(terms, x)));
            if parts.len() == 1 {
                format!("({},)", parts[0])
            } else {
                format!("({})", parts.join(", "))
            }
        }
        Term::Str(s) | Term::Const(s) => crate::rules::py_repr(s),
        Term::Inf => crate::rules::py_repr("#inf"),
        Term::Sup => crate::rules::py_repr("#sup"),
        Term::Int(n) => n.to_string(),
    }
}

fn location(terms: &Terms, id: Id) -> Option<(String, i64)> {
    match terms.get(id) {
        Term::At(p, l, _) => {
            let (Term::Str(s) | Term::Const(s)) = terms.get(p) else {
                return None;
            };
            Some((s.to_string(), i64::from(l)))
        }
        Term::Fun("was", xs) => location(terms, *xs.first()?),
        Term::Fun(_, xs) => {
            let (Term::Str(p) | Term::Const(p)) = terms.get(*xs.first()?) else {
                return None;
            };
            let Term::Int(line) = terms.get(*xs.get(1)?) else {
                return None;
            };
            Some((p.to_string(), line))
        }
        _ => None,
    }
}

/// The lines of a text, ending where Python's `str.splitlines` ends them.
struct Lines<'t>(&'t str);

impl<'t> Iterator for Lines<'t> {
    type Item = &'t str;

    fn next(&mut self) -> Option<&'t str> {
        let b = self.0.as_bytes();
        if b.is_empty() {
            return None;
        }
        // The length of what ends a line at `i`, where few bytes can.
        let end = |i: usize| match b[i] {
            b'\r' if b.get(i + 1) == Some(&b'\n') => 2,
            b'\n'..=b'\r' | 0x1c..=0x1e => 1,
            0xc2 if b.get(i + 1) == Some(&0x85) => 2,
            0xe2 if matches!(b.get(i + 1..i + 3), Some([0x80, 0xa8 | 0xa9])) => 3,
            _ => 0,
        };
        let at = (0..b.len()).find(|&i| (b[i] < 0x20 || b[i] >= 0x80) && end(i) > 0);
        let at = at.unwrap_or(b.len());
        let skip = if at < b.len() { end(at) } else { 0 };
        let line = &self.0[..at];
        self.0 = &self.0[at + skip..];
        Some(line)
    }
}

fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Collect what the rules concluded. `examples` also locates compliant code, for `grasp spec`.
/// Findings do not quote their lines yet: see `Texts`.
pub fn read(e: &Engine, errors: Vec<String>, examples: bool) -> Outcome {
    let t = &e.terms;
    let s = |id: Id| show(t, id);
    let (meta, advice) = rule_meta(e);
    let mut res = Outcome {
        meta,
        advice,
        parse_errors: errors,
        ..Default::default()
    };
    for row in e.rows("scope", 2) {
        *res.scope.entry(s(row[0])).or_default() += 1;
    }
    if examples {
        for row in e.rows("exemplar", 2) {
            res.exemplars.entry(s(row[0])).or_default().push(s(row[1]));
        }
        // In the order evaluation found them, which one is shown would depend on it.
        res.exemplars.values_mut().for_each(|found| found.sort());
        for row in e.rows("def", 4) {
            if let Some(at) = location(t, row[3]) {
                res.locations.insert(s(row[0]), at);
            }
        }
    }
    res.violations = findings(e, "violation");
    res.unknowns = findings(e, "unknown");
    res
}

type MetaList = Vec<(String, Meta)>;

fn rule_meta(e: &Engine) -> (MetaList, MetaList) {
    let s = |id: Id| show(&e.terms, id);
    let mut out: MetaList = vec![];
    let mut adv: MetaList = vec![];
    let mut index: HashMap<String, (bool, usize)> = HashMap::new();
    for row in e.rows("rule", 2) {
        let r = s(row[0]);
        if let Some(&(false, i)) = index.get(&r) {
            out[i].1.severity = s(row[1]);
        } else {
            index.insert(r.clone(), (false, out.len()));
            out.push((
                r,
                Meta {
                    severity: s(row[1]),
                    on_unknown: "report".into(),
                    ..Default::default()
                },
            ));
        }
    }
    for row in e.rows("advice", 1) {
        let r = s(row[0]);
        if !matches!(index.get(&r), Some(&(true, _))) {
            index.insert(r.clone(), (true, adv.len()));
            adv.push((r, Meta::default()));
        }
    }
    let mut meta = |name: &str, f: &mut dyn FnMut(&mut Meta, String)| {
        for row in e.rows(name, 2) {
            if let Some(&(is_adv, i)) = index.get(&s(row[0])) {
                let target = if is_adv { &mut adv[i].1 } else { &mut out[i].1 };
                f(target, s(row[1]));
            }
        }
    };
    meta("title", &mut |m, v| m.title = v);
    meta("why", &mut |m, v| m.why = v);
    meta("fix", &mut |m, v| m.fix = v);
    meta("applies", &mut |m, v| m.applies.push(v));
    meta("on_unknown", &mut |m, v| m.on_unknown = v);
    (out, adv)
}

/// Where the text of files is found, in the order they are tried.
pub struct Texts<'a> {
    pub root: &'a Path,
    pub files: &'a Files,
    /// Whether to look in the working tree.
    pub disk: bool,
    pub base: Option<&'a Files>,
    pub revs: Vec<&'a str>,
}

impl Texts<'_> {
    /// Where an old revision's text is found.
    fn before(&self) -> Texts<'_> {
        Texts {
            root: self.root,
            files: self.base.unwrap_or(self.files),
            disk: false,
            base: None,
            revs: self.revs.last().copied().into_iter().collect(),
        }
    }

    fn bytes(&self, path: &str) -> Cow<'_, [u8]> {
        if let Some(b) = self.files.get(path) {
            return Cow::Borrowed(b);
        }
        if self.disk
            && let Ok(b) = std::fs::read(self.root.join(path))
        {
            return Cow::Owned(b);
        }
        if let Some(b) = self.base.and_then(|m| m.get(path)) {
            return Cow::Borrowed(b);
        }
        for rev in &self.revs {
            // `./`: paths are relative to the root, which need not be the repository's.
            if let Ok(out) = Command::new("git")
                .arg("-C")
                .arg(self.root)
                .args(["show", &format!("{rev}:./{path}")])
                .output()
                && out.status.success()
            {
                return Cow::Owned(out.stdout);
            }
        }
        Cow::Borrowed(&[])
    }

    /// Fill in what the lines found look like, each thread holding one file's text at a time.
    pub fn quote(&self, mut found: Vec<&mut Finding>) {
        found.sort_by(|a, b| (&a.path, a.old, a.line).cmp(&(&b.path, b.old, b.line)));
        let same = |a: &&mut Finding, b: &&mut Finding| (&a.path, a.old) == (&b.path, b.old);
        let mut files: Vec<_> = found.chunk_by_mut(same).collect();
        let share = files.len().div_ceil(threads(files.len())).max(1);
        std::thread::scope(|s| {
            let mut parts = files.chunks_mut(share);
            let mine = parts.next();
            for part in parts {
                s.spawn(|| part.iter_mut().for_each(|f| self.quote_file(f)));
            }
            mine.into_iter().flatten().for_each(|f| self.quote_file(f));
        });
    }

    /// The same for one file's lines, which are in order.
    fn quote_file(&self, found: &mut [&mut Finding]) {
        let texts = if found[0].old { &self.before() } else { self };
        let bytes = texts.bytes(&found[0].path);
        let text = String::from_utf8_lossy(&bytes);
        let mut lines = Lines(&text);
        let (mut line, mut n) = (None, 0);
        for f in found {
            while n < f.line {
                line = lines.next();
                n = if line.is_some() { n + 1 } else { i64::MAX };
            }
            let here = line.filter(|_| f.line > 0);
            f.snippet = here.map_or(String::new(), |l| {
                l.trim_matches(py_space).chars().take(160).collect()
            });
        }
    }
}

fn findings(e: &Engine, name: &str) -> Vec<Finding> {
    let s = |id: Id| show(&e.terms, id);
    let mut out: Vec<Finding> = e
        .rows(name, 3)
        .into_iter()
        .map(|row| {
            let (path, line) = location(&e.terms, row[2]).unwrap_or_default();
            Finding {
                old: matches!(e.terms.get(row[2]), Term::Fun("was", _)),
                rule: s(row[0]),
                subject: s(row[1]),
                snippet: String::new(),
                path,
                line,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        (&a.rule, &a.path, a.line, &a.subject).cmp(&(&b.rule, &b.path, b.line, &b.subject))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_end_where_python_ends_them() {
        let split = |t| Lines(t).collect::<Vec<_>>();
        assert_eq!(split(""), [""; 0]);
        assert_eq!(split("a\n\nb"), ["a", "", "b"]);
        assert_eq!(split("a\r\nb\rc\n"), ["a", "b", "c"]);
        assert_eq!(
            split("\u{e9}\u{85}b\u{2028}c\u{2029}d\x0be\x0cf"),
            ["\u{e9}", "b", "c", "d", "e", "f"]
        );
        assert_eq!(
            split("a\x1cb\x1dc\x1ed\x1fe\tf"),
            ["a", "b", "c", "d\x1fe\tf"]
        );
        assert_eq!(split("\u{2026}\u{c5}"), ["\u{2026}\u{c5}"]);
    }

    #[test]
    fn findings_quote_their_lines() {
        let files = Files::from([("a".to_string(), b"one\n  two\nthree".to_vec())]);
        let at = |path: &str, line| Finding {
            rule: "r".into(),
            subject: "s".into(),
            path: path.into(),
            line,
            snippet: String::new(),
            old: false,
        };
        let mut found = [
            at("a", 3),
            at("a", 0),
            at("a", 2),
            at("a", 2),
            at("a", 4),
            at("b", 1),
        ];
        let texts = Texts {
            root: Path::new("nowhere"),
            files: &files,
            disk: true,
            base: None,
            revs: vec![],
        };
        texts.quote(found.iter_mut().collect());
        assert_eq!(
            found.map(|f| f.snippet),
            ["three", "", "two", "two", "", ""]
        );
    }
}
