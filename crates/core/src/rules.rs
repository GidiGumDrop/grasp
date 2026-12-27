//! Load and statically validate .lp rule files before anything is solved.

use crate::declared::Declared;
use crate::reads::{Uses, constant, reads};
use crate::source::rule_files;
use grasp_engine::read;
use grasp_engine::syntax::{Ast, Lit, Rule};
use grasp_link::SCHEMA;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Predicates rules define for grasp to read. was/1 wraps any fact from the base revision.
pub(crate) const INTERFACE: [(&str, usize); 15] = [
    ("rule", 2),
    ("advice", 1),
    ("external", 2),
    ("title", 2),
    ("why", 2),
    ("fix", 2),
    ("applies", 2),
    ("on_unknown", 2),
    ("scope", 2),
    ("violation", 3),
    ("unknown", 3),
    ("exemplar", 2),
    ("exclude", 1),
    ("off", 1),
    ("base_branch", 1),
];
const META: [&str; 4] = ["title", "why", "fix", "applies"];

/// A fact's arguments: a rendered constant each, or None for anything else.
type Row = Vec<Option<String>>;

#[derive(Clone)]
pub struct RuleSet {
    pub text: String,
    /// The same, parsed. Lines count from the start of `text`.
    pub parsed: Vec<Rule>,
    pub files: Vec<String>,
    pub used: Uses,
    pub used_base: Uses,
    /// Path globs that are not part of the codebase.
    pub exclude: Vec<String>,
    /// Rules that `off(Rule).` turns off. `parsed` is without them.
    pub off: BTreeSet<String>,
    /// The branch that work is merged into, where `base_branch(Name).` says it.
    pub base_branch: Option<String>,
    /// External predicates declared with `external(Pred, Arity).`
    pub external: BTreeMap<String, usize>,
    /// External predicates actually read by a rule body.
    pub external_used: BTreeSet<String>,
    /// Lines of each file in `text`.
    pub sizes: Vec<usize>,
}

impl RuleSet {
    /// Line `line` of the joined text as `file:line`.
    pub fn place(&self, line: usize) -> String {
        place(&self.files, &self.sizes, line)
    }

    /// What the engine says, with the file its line is in.
    pub(crate) fn told(&self, e: String) -> String {
        told(&self.files, &self.sizes, e)
    }
}

fn told(files: &[String], sizes: &[usize], e: String) -> String {
    let said = e.strip_prefix("line ").and_then(|r| r.split_once(": "));
    match said.map(|(n, rest)| (n.parse(), rest)) {
        Some((Ok(n), rest)) => format!("{}: {rest}", place(files, sizes, n)),
        _ => e,
    }
}

fn place(files: &[String], sizes: &[usize], mut line: usize) -> String {
    for (name, &size) in files.iter().zip(sizes) {
        if line <= size {
            return format!("{name}:{line}");
        }
        line -= size;
    }
    format!("line {line} past the end of the rules")
}

fn arity(name: &str) -> Option<usize> {
    SCHEMA.iter().find(|(p, _)| *p == name).map(|&(_, n)| n)
}

pub fn load(dir: &Path) -> Result<RuleSet, String> {
    load_with(Some(dir), vec![])
}

/// The rules of a directory, if there is one, and `more` as further files: name and text.
pub fn load_with(dir: Option<&Path>, more: Vec<(String, String)>) -> Result<RuleSet, String> {
    let mut all = dir.map_or(Ok(vec![]), rule_files)?;
    all.extend(more);
    match dir {
        Some(dir) if all.is_empty() => Err(format!("no .lp files in {}", dir.display())),
        _ => validate(all),
    }
}

/// A simple constant as facts render it, else None.
fn vars(args: &[Ast], out: &mut BTreeSet<String>) {
    for t in args {
        match t {
            Ast::Var(v) => {
                out.insert(v.clone());
            }
            Ast::Fun(_, xs) | Ast::Pool(xs) => vars(xs, out),
            Ast::Arith(_, a, b) => {
                vars(std::slice::from_ref(a), out);
                vars(std::slice::from_ref(b), out);
            }
            _ => {}
        }
    }
}

fn vars_of(args: &[Ast]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    vars(args, &mut out);
    out
}

/// The terms a literal's variables come from: an atom's arguments, both sides of a
/// comparison, an aggregate's guards.
fn terms(l: &Lit) -> Vec<&Ast> {
    match l {
        Lit::Atom { atom, .. } => atom.args.iter().collect(),
        Lit::Cmp(_, a, b) => vec![a, b],
        Lit::Agg { guards, .. } => guards.iter().map(|(_, t)| t).collect(),
    }
}

fn vars_in(ts: &[&Ast]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for t in ts {
        vars(std::slice::from_ref(*t), &mut out);
    }
    out
}

/// An atom read by a rule: (predicate, args).
type Read = (String, Vec<Ast>);

/// Each literal's variables shared with the rest of the rule, and every atom read, aggregate
/// conditions included, as (predicate, args).
fn lits(body: &[Lit]) -> (Vec<BTreeSet<String>>, Vec<Read>) {
    let outer: BTreeSet<String> = body.iter().flat_map(|l| vars_in(&terms(l))).collect();
    let (mut out, mut atoms, mut single) = (vec![], vec![], BTreeSet::new());
    for l in body {
        match l {
            Lit::Atom { atom, .. } => {
                out.push(vars_of(&atom.args));
                atoms.push((atom.name.clone(), atom.args.clone()));
            }
            Lit::Cmp(..) => out.push(vars_in(&terms(l))),
            Lit::Agg { elems, .. } => {
                let mut inner = BTreeSet::new();
                for e in elems {
                    vars(&e.tuple, &mut inner);
                    for c in &e.cond {
                        inner.extend(vars_in(&terms(c)));
                        if let Lit::Atom { atom, .. } = c {
                            atoms.push((atom.name.clone(), atom.args.clone()));
                        }
                    }
                }
                // An aggregate's result follows from its group; with no group it is one value.
                let group: BTreeSet<String> = inner.intersection(&outer).cloned().collect();
                let guards = vars_in(&terms(l));
                if group.is_empty() {
                    single.extend(guards);
                    out.push(BTreeSet::new());
                } else {
                    out.push(guards.union(&group).cloned().collect());
                }
            }
        }
    }
    let out = out
        .into_iter()
        .map(|v| v.difference(&single).cloned().collect())
        .collect();
    (out, atoms)
}

/// Body literals sharing no variables multiply: a 50k x 50k cross product.
fn cross_product(errors: &mut Vec<String>, place: &str, lits: Vec<BTreeSet<String>>) {
    let mut groups: Vec<BTreeSet<String>> = vec![];
    for v in lits.into_iter().filter(|v| !v.is_empty()) {
        let (hit, mut rest): (Vec<_>, Vec<_>) =
            groups.into_iter().partition(|g| !g.is_disjoint(&v));
        let mut merged = v;
        for g in hit {
            merged.extend(g);
        }
        rest.push(merged);
        groups = rest;
    }
    if groups.len() > 1 {
        let shown: Vec<String> = groups
            .iter()
            .map(|g| py_list(g.iter().map(|v| py_repr(v))))
            .collect();
        errors.push(format!(
            "{place}: body is a cross product; no variable links {}",
            shown.join(" and ")
        ));
    }
}

/// Python's repr of a str.
pub fn py_repr(s: &str) -> String {
    let quote = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn py_list(items: impl Iterator<Item = String>) -> String {
    format!("[{}]", items.collect::<Vec<_>>().join(", "))
}

fn py_opt(x: &Option<String>) -> String {
    x.as_deref().map_or("None".into(), py_repr)
}

/// What reading every statement of every file collected.
#[derive(Default)]
struct Program {
    errors: Vec<String>,
    heads: BTreeSet<(String, usize)>,
    /// (place, predicate, args) of body literals
    uses: Vec<(String, String, Vec<Ast>)>,
    /// predicate -> constant arguments of plain facts
    facts: BTreeMap<String, Vec<Row>>,
    exclude: Vec<String>,
    off: BTreeSet<String>,
    external: BTreeMap<String, usize>,
    external_used: BTreeSet<String>,
}

pub fn validate(sources: Vec<(String, String)>) -> Result<RuleSet, String> {
    let mut prog = Program::default();
    let (mut parsed, mut sizes) = (vec![], vec![]);
    // Editors on Windows can begin a file with a mark that is no part of it.
    let own = |(name, text): (String, String)| match text.strip_prefix('\u{feff}') {
        Some(text) => (name, text.to_string()),
        None => (name, text),
    };
    let sources: Vec<(String, String)> = sources.into_iter().map(own).collect();
    for (name, text) in &sources {
        let before: usize = sizes.iter().sum();
        sizes.push(text.matches('\n').count() + 1);
        match read::parse(text) {
            Err(e) => prog.errors.push(told(
                std::slice::from_ref(name),
                &sizes[sizes.len() - 1..],
                e,
            )),
            Ok(rules) => {
                for r in &rules {
                    statement(&mut prog, &format!("{name}:{}", r.line), r);
                }
                parsed.extend(rules.into_iter().map(|r| Rule {
                    line: r.line + before,
                    ..r
                }));
            }
        }
    }
    known_uses(&mut prog);
    let files: Vec<String> = sources.iter().map(|(n, _)| n.clone()).collect();
    let mut declared = Declared::default();
    for r in &parsed {
        declared.note(r, &place(&files, &sizes, r.line), &mut prog.errors);
    }
    for r in &parsed {
        declared.check(r, &place(&files, &sizes, r.line), &mut prog.errors);
    }
    let base_branch = declared.base_branch.map(str::to_string);
    parsed.retain(|r| !turned_off(&prog.off, r));
    let [used, used_base] = reads(&parsed, &prog.external);
    check_meta(&mut prog);
    let text = sources
        .iter()
        .map(|(_, t)| t.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if prog.errors.is_empty()
        && let Err(e) = grasp_engine::Engine::from_rules(parsed.clone())
    {
        // unsafe variables and unstratified negation, across files
        prog.errors.push(told(&files, &sizes, e));
    }
    if !prog.errors.is_empty() {
        return Err(prog.errors.join("\n"));
    }
    prog.exclude.sort();
    Ok(RuleSet {
        text,
        parsed,
        files,
        used,
        used_base,
        exclude: prog.exclude,
        off: prog.off,
        base_branch,
        external: prog.external,
        external_used: prog.external_used,
        sizes,
    })
}

/// The id that `rule(Id, Severity).` gives.
pub fn rule_id(r: &Rule) -> Option<&str> {
    match r.head.args.first() {
        Some(Ast::Str(id)) if r.head.name == "rule" => Some(id),
        _ => None,
    }
}

/// Whether `r` says something about a rule that is turned off.
fn turned_off(off: &BTreeSet<String>, r: &Rule) -> bool {
    const NOT_ABOUT_RULES: [&str; 4] = ["external", "exclude", "off", "base_branch"];
    let mut about = INTERFACE
        .iter()
        .filter(|(p, _)| !NOT_ABOUT_RULES.contains(p));
    let id = match r.head.args.first() {
        Some(Ast::Str(id)) => id,
        _ => return false,
    };
    off.contains(id) && about.any(|(p, _)| *p == r.head.name)
}

fn statement(prog: &mut Program, place: &str, r: &Rule) {
    let (head, args) = (&r.head.name, &r.head.args);
    if arity(head) == Some(args.len()) || head.starts_with("was ") {
        prog.errors.push(format!(
            "{place}: rules may not derive `{head}`: facts come only from source code"
        ));
    }
    if let Some(&(_, n)) = INTERFACE.iter().find(|(p, _)| p == head)
        && n != args.len()
    {
        prog.errors.push(format!(
            "{place}: {head} takes {n} arguments, got {}",
            args.len()
        ));
    }
    prog.heads.insert((head.clone(), args.len()));
    if head == "exclude" {
        match args.first() {
            Some(Ast::Str(g)) if r.body.is_empty() => prog.exclude.push(g.clone()),
            _ => prog.errors.push(format!(
                "{place}: exclude takes one quoted path glob and no body"
            )),
        }
    }
    if head == "off" {
        match args.first() {
            Some(Ast::Str(id)) if r.body.is_empty() => drop(prog.off.insert(id.clone())),
            _ => prog
                .errors
                .push(format!("{place}: off takes one quoted rule id and no body")),
        }
    }
    if head == "external" {
        match args.as_slice() {
            [Ast::Const(p) | Ast::Str(p), Ast::Int(n)] if r.body.is_empty() && *n >= 0 => {
                if arity(p).is_some() {
                    prog.errors
                        .push(format!("{place}: `{p}` is already in the schema"));
                } else {
                    prog.external.insert(p.clone(), *n as usize);
                }
            }
            _ => prog.errors.push(format!(
                "{place}: external takes (predicate, arity) and no body"
            )),
        }
    }
    if r.body.is_empty() {
        prog.facts
            .entry(head.clone())
            .or_default()
            .push(args.iter().map(constant).collect());
    }
    let (ls, atoms) = lits(&r.body);
    prog.uses
        .extend(atoms.into_iter().map(|(p, a)| (place.to_string(), p, a)));
    cross_product(&mut prog.errors, place, ls);
    for l in &r.body {
        if let Lit::Agg { elems, .. } = l {
            for e in elems {
                cross_product(
                    &mut prog.errors,
                    place,
                    e.cond.iter().map(|c| vars_in(&terms(c))).collect(),
                );
            }
        }
    }
}

/// Every predicate a body uses must be in the schema, external, or defined by some rule.
fn known_uses(prog: &mut Program) {
    for (place, pred, args) in &prog.uses {
        let old = pred.starts_with("was ");
        let name = pred.strip_prefix("was ").unwrap_or(pred);
        if arity(name) == Some(args.len()) {
            continue;
        }
        if old {
            prog.errors.push(format!(
                "{place}: was(...) must wrap a schema fact, got {name}/{}",
                args.len()
            ));
        } else if prog.external.get(name) == Some(&args.len()) {
            prog.external_used.insert(name.to_string());
        } else if !prog.heads.contains(&(name.to_string(), args.len())) {
            let hint = arity(name)
                .map(|n| format!(" (schema has {name}/{n})"))
                .unwrap_or_default();
            prog.errors.push(format!(
                "{place}: nothing defines {name}/{}{hint}",
                args.len()
            ));
        }
    }
}

fn check_meta(prog: &mut Program) {
    let rules = prog.facts.get("rule").cloned().unwrap_or_default();
    for a in &rules {
        let sev = &a[1.min(a.len())..];
        if sev != [Some("error".to_string())] && sev != [Some("warn".to_string())] {
            let id = a
                .first()
                .map(|x| x.clone().unwrap_or("None".into()))
                .unwrap_or_default();
            prog.errors.push(format!(
                "rule {id}: severity must be error or warn, got {}",
                py_list(sev.iter().map(py_opt))
            ));
        }
    }
    let mut ids: BTreeSet<Option<String>> =
        rules.iter().filter_map(|a| a.first().cloned()).collect();
    for id in &prog.off {
        if !ids.contains(&Some(grasp_link::q(id))) {
            prog.errors
                .push(format!("off(\"{id}\"): there is no such rule"));
        }
    }
    if let Some(adv) = prog.facts.get("advice") {
        ids.extend(adv.iter().filter_map(|a| a.first().cloned()));
    }
    for m in META {
        let have: BTreeSet<Option<String>> = prog
            .facts
            .get(m)
            .map(|fs| fs.iter().filter_map(|a| a.first().cloned()).collect())
            .unwrap_or_default();
        for i in ids.difference(&have) {
            prog.errors.push(format!(
                "rule {}: missing {m}/2",
                i.as_deref().unwrap_or("None")
            ));
        }
    }
}
