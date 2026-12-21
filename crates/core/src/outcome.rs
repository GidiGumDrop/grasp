//! Verdicts, rule/advice metadata, and finding extraction from the rule engine.

use crate::source::Files;
use grasp_engine::Engine;
use grasp_engine::store::{Id, Term, Terms};
use std::collections::{BTreeMap, HashMap};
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
    pub scope: BTreeMap<String, usize>,
    pub exemplars: BTreeMap<String, Vec<String>>,
    pub locations: HashMap<String, (String, i64)>,
    pub timings: Vec<(&'static str, f64)>,
    pub n_facts: usize,
    pub parse_errors: Vec<String>,
    pub missing_externals: Vec<String>,
    pub external_warnings: Vec<String>,
}

impl Outcome {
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

    pub fn time(&self, stage: &str) -> f64 {
        self.timings
            .iter()
            .find(|(s, _)| *s == stage)
            .map_or(0.0, |&(_, t)| t)
    }
}

fn show(terms: &Terms, id: Id) -> String {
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
        Term::At(p, l, s) => format!("('at', {}, {l}, {s})", repr(terms, *p)),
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
            let (Term::Str(s) | Term::Const(s)) = terms.get(*p) else {
                return None;
            };
            Some((s.to_string(), i64::from(*l)))
        }
        Term::Fun(_, xs) => {
            let (Term::Str(p) | Term::Const(p)) = terms.get(*xs.first()?) else {
                return None;
            };
            let Term::Int(line) = terms.get(*xs.get(1)?) else {
                return None;
            };
            Some((p.to_string(), *line))
        }
        _ => None,
    }
}

fn lines(text: &str) -> Vec<&str> {
    let mut out = vec![];
    let (mut start, mut it) = (0, text.char_indices().peekable());
    while let Some((i, c)) = it.next() {
        if matches!(
            c,
            '\n' | '\r'
                | '\x0b'
                | '\x0c'
                | '\x1c'
                | '\x1d'
                | '\x1e'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        ) {
            out.push(&text[start..i]);
            start = i + c.len_utf8();
            if c == '\r' && it.peek().is_some_and(|&(_, n)| n == '\n') {
                it.next();
                start += 1;
            }
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// Collect what the rules concluded. `examples` also locates compliant code, for `grasp spec`.
pub fn read(
    e: &Engine,
    errors: Vec<String>,
    root: &Path,
    files: &Files,
    base_rev: Option<&str>,
    base: Option<&Files>,
    examples: bool,
) -> Outcome {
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
        for row in e.rows("def", 4) {
            if let Some(at) = location(t, row[3]) {
                res.locations.insert(s(row[0]), at);
            }
        }
    }
    let mut snippets = Snippets {
        root,
        files,
        base_rev,
        base,
        text: HashMap::new(),
    };
    res.violations = findings(e, "violation", &mut snippets);
    res.unknowns = findings(e, "unknown", &mut snippets);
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

struct Snippets<'a> {
    root: &'a Path,
    files: &'a Files,
    base_rev: Option<&'a str>,
    base: Option<&'a Files>,
    text: HashMap<String, Vec<String>>,
}

impl Snippets<'_> {
    fn get(&mut self, path: &str, line: i64) -> String {
        let (root, files, base_rev, base) = (self.root, self.files, self.base_rev, self.base);
        let ls = self.text.entry(path.to_string()).or_insert_with(|| {
            let owned;
            let bytes: &[u8] = if let Some(b) = files.get(path) {
                b
            } else if let Ok(b) = std::fs::read(root.join(path)) {
                owned = b;
                &owned
            } else if let Some(b) = base.and_then(|m| m.get(path)) {
                b
            } else if let Some(rev) = base_rev
                && let Ok(out) = Command::new("git")
                    .arg("-C")
                    .arg(root)
                    .args(["show", &format!("{rev}:{path}")])
                    .output()
                && out.status.success()
            {
                owned = out.stdout;
                &owned
            } else {
                &[]
            };
            let src = String::from_utf8_lossy(bytes);
            lines(&src).into_iter().map(str::to_string).collect()
        });
        match usize::try_from(line) {
            Ok(n) if n > 0 && n <= ls.len() => {
                ls[n - 1].trim_matches(py_space).chars().take(160).collect()
            }
            _ => String::new(),
        }
    }
}

fn findings(e: &Engine, name: &str, snippets: &mut Snippets) -> Vec<Finding> {
    let s = |id: Id| show(&e.terms, id);
    let mut out: Vec<Finding> = e
        .rows(name, 3)
        .into_iter()
        .map(|row| {
            let (path, line) = location(&e.terms, row[2]).unwrap_or_default();
            Finding {
                rule: s(row[0]),
                subject: s(row[1]),
                snippet: snippets.get(&path, line),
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
