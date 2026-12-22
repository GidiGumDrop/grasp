//! What there is to look at besides a check: the rules, one of them, the facts they can read,
//! and where things stand.

use crate::baseline;
use crate::check::{Finding, Outcome};
use crate::cli::{Failure, find_rules, load, outcome};
use crate::connect;
use crate::facts::LANGUAGES;
use crate::options::Args;
use crate::outcome::Meta;
use crate::program::{Program, language};
use crate::reads;
use crate::rules::{self, RuleSet};
use crate::source;
use crate::style::{Style, count, listed};
use crate::text::{cut, readable, short};
use grasp_engine::syntax::{Ast, Rule};
use grasp_link::{Linker, SCHEMA};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;

/// What rules can read, for people and agents.
const FACTS: &str = include_str!("../../../FACTS.md");
/// How wide text is set.
const WIDTH: usize = 92;
/// Statements shown of a rule.
const STATEMENTS: usize = 20;
/// Places shown of one rule's findings.
const SHOWN: usize = 5;

/// `text` in lines that fit, each behind `indent`.
fn wrapped(text: &str, indent: &str) -> String {
    let mut out = String::from(indent);
    let mut used = indent.len();
    for word in text.split_whitespace() {
        if used + word.len() > WIDTH && used > indent.len() {
            out.push('\n');
            out.push_str(indent);
            used = indent.len();
        }
        if used > indent.len() {
            out.push(' ');
        }
        out.push_str(word);
        used += word.len() + 1;
    }
    out
}

/// `grasp` alone.
pub fn status(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let s = Style::of(a);
    let command = |name: &str, what: &str| format!("  {}{what}", s.place(&format!("{name:<20}")));
    let Some(dir) = find_rules(&a.root) else {
        writeln!(
            out,
            "grasp checks code against rules that live in the repository.\n"
        )?;
        writeln!(out, "There are none here yet. Start with")?;
        writeln!(
            out,
            "{}",
            command("grasp init", "make rules from what this code does already")
        )?;
        writeln!(out, "{}", command("grasp --help", "see every command"))?;
        return Ok(0);
    };
    let rules = load(&dir)?;
    let ids = rules.parsed.iter().filter_map(rules::rule_id).count();
    let known = std::fs::read_to_string(dir.join("baseline.lp")).unwrap_or_default();
    let known = baseline::read_baseline(&known).map_err(Failure::Rules)?.0;
    let known = known.values().sum::<i64>().unsigned_abs() as usize;
    let (ids, known) = (count(ids, "rule"), count(known, "accepted finding"));
    writeln!(out, "{} in {}, {known}", s.bold(&ids), short(&dir))?;
    let root = dir.parent().unwrap_or(&a.root);
    let on: Vec<String> = connect::on(root).map(str::to_string).collect();
    match on.is_empty() {
        true => writeln!(out, "Nothing runs them by itself yet: see grasp connect")?,
        false => writeln!(out, "Connected to {}", listed(&on))?,
    }
    writeln!(out)?;
    for (name, what) in [
        ("grasp check", "check the code"),
        ("grasp rules", "see every rule and what it finds"),
        ("grasp --help", "see every command"),
    ] {
        writeln!(out, "{}", command(name, what))?;
    }
    Ok(0)
}

/// How often each rule is broken: all, and by what is not in the baseline.
fn tally(res: &Outcome, dir: &Path) -> Result<BTreeMap<String, (usize, usize)>, Failure> {
    let known = std::fs::read_to_string(dir.join("baseline.lp")).unwrap_or_default();
    let known = baseline::read_baseline(&known).map_err(Failure::Rules)?.0;
    let mut out: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for f in &res.violations {
        out.entry(f.rule.clone()).or_default().0 += 1;
    }
    for f in baseline::ratchet(&res.violations, &known).0 {
        out.entry(f.rule).or_default().1 += 1;
    }
    Ok(out)
}

/// The file each rule is in, and the line it starts at.
fn places(rules: &RuleSet) -> BTreeMap<&str, String> {
    let ids = rules
        .parsed
        .iter()
        .filter_map(|r| Some((rules::rule_id(r)?, r.line)));
    ids.map(|(id, line)| (id, rules.place(line))).collect()
}

/// `grasp rules`.
pub fn rules(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let s = Style::of(a);
    let (res, dir) = outcome(a, None, false)?;
    let rules = load(&dir)?;
    let (found, places) = (tally(&res, &dir)?, places(&rules));
    let mut files: BTreeMap<&str, Vec<&(String, Meta)>> = BTreeMap::new();
    for rule in &res.meta {
        let place = places.get(&*rule.0).map_or("", |p| p.as_str());
        let file = place.rsplit_once(':').map_or(place, |(file, _)| file);
        files.entry(file).or_default().push(rule);
    }
    let width = res.meta.iter().map(|(id, _)| id.len()).max().unwrap_or(0);
    for (file, mut rules) in files {
        writeln!(out, "{}", s.bold(file))?;
        rules.sort_by_key(|(id, m)| (m.severity != "error", id.clone()));
        for (id, m) in rules {
            let gap = if m.severity == "error" { "    " } else { "  " };
            let says = match found.get(id) {
                Some((all, 0)) => s.dim(&format!("  ({} accepted)", count(*all, "finding"))),
                Some((_, new)) => format!("  {}", s.bad(&count(*new, "new finding"))),
                None if a.base.is_none() && res.about_change.contains(id) => {
                    s.dim("  (needs --base)")
                }
                None => String::new(),
            };
            let severity = s.severity(&m.severity);
            writeln!(
                out,
                "  {severity}{gap}{}  {}{says}",
                s.place(&format!("{id:<width$}")),
                m.title
            )?;
        }
        writeln!(out)?;
    }
    if !rules.off.is_empty() {
        let off: Vec<String> = rules.off.iter().cloned().collect();
        writeln!(
            out,
            "{}",
            s.dim(&wrapped(&format!("Turned off: {}", listed(&off)), ""))
        )?;
    }
    writeln!(out, "{}", s.dim("grasp explain RULE shows one of them."))?;
    Ok(0)
}

/// How rule `id` decides, as it is written: what it says itself, then what that is made of.
fn logic(rules: &RuleSet, id: &str) -> Vec<String> {
    let of_rule = |r: &Rule| {
        let names = matches!(&*r.head.name, "scope" | "violation" | "unknown");
        names && matches!(r.head.args.first(), Some(Ast::Str(x)) if x == id)
    };
    let mut wanted: Vec<&Rule> = rules.parsed.iter().filter(|r| of_rule(r)).collect();
    let mut i = 0;
    while let Some(r) = wanted.get(i) {
        let read = reads::literals(&r.body);
        let made_of = |r: &&Rule| read.contains(&(&*r.head.name, r.head.args.len()));
        for r in rules.parsed.iter().filter(made_of) {
            if !wanted.iter().any(|w| std::ptr::eq(*w, r)) {
                wanted.push(r);
            }
        }
        i += 1;
    }
    let mut lines: Vec<usize> = wanted.iter().map(|r| r.line).collect();
    let mut seen = BTreeSet::new();
    lines.retain(|l| seen.insert(*l));
    let starts: BTreeSet<usize> = rules.parsed.iter().map(|r| r.line).collect();
    let text: Vec<&str> = rules.text.lines().collect();
    let statement = |&line: &usize| {
        let end = starts
            .range(line + 1..)
            .next()
            .map_or(text.len(), |n| n - 1);
        let own = text[line - 1..end].iter();
        // What follows a statement is about the next one.
        let own = own.take_while(|l| !l.is_empty() && !l.starts_with('%'));
        own.copied().collect::<Vec<_>>().join("\n")
    };
    lines.iter().map(statement).collect()
}

/// `grasp explain RULE`.
pub fn rule(a: &Args, id: &str, out: &mut dyn Write) -> Result<i32, Failure> {
    let s = Style::of(a);
    let (res, dir) = outcome(a, None, false)?;
    let rules = load(&dir)?;
    let Some((_, m)) = res.meta.iter().find(|(r, _)| r == id) else {
        let why = match rules.off.contains(id) {
            true => format!("rule {id} is turned off: remove off(\"{id}\"). to use it"),
            false => format!("there is no rule `{id}`: see grasp rules"),
        };
        return Err(Failure::Other(why));
    };
    let place = places(&rules).remove(id).unwrap_or_default();
    let shown = short(&dir.join(place));
    let severity = s.severity(&m.severity);
    writeln!(out, "{severity}[{}]: {}", s.bold(id), s.bold(&m.title))?;
    writeln!(out, "{}\n", s.place(&shown))?;
    for (label, text) in [
        ("Why", &m.why),
        ("Fix", &m.fix),
        ("In", &m.applies.join(", ")),
    ] {
        let text = wrapped(text, "     ");
        writeln!(
            out,
            "{} {}",
            s.dim(&format!("{label:<4}")),
            text.trim_start()
        )?;
    }
    writeln!(out, "\n{}", s.bold("The rule"))?;
    let logic = logic(&rules, id);
    for line in logic.iter().take(STATEMENTS).flat_map(|l| l.lines()) {
        writeln!(out, "  {line}")?;
    }
    if logic.len() > STATEMENTS {
        let more = format!("and {} more", count(logic.len() - STATEMENTS, "definition"));
        writeln!(out, "  {}", s.dim(&more))?;
    }
    let examples = dir.join("fixtures").join(id);
    if examples.is_dir() {
        writeln!(
            out,
            "\n{} {}",
            s.bold("Examples"),
            s.place(&short(&examples))
        )?;
    }
    let found: Vec<&Finding> = res.violations.iter().filter(|f| f.rule == id).collect();
    let (all, new) = tally(&res, &dir)?.remove(id).unwrap_or_default();
    let known = match all - new {
        0 => String::new(),
        n => format!(" ({n} accepted)"),
    };
    writeln!(
        out,
        "\n{}{known}",
        s.bold(&format!("Finds {}", count(all, "place")))
    )?;
    for f in found.iter().take(SHOWN) {
        let place = s.place(&format!("{}:{}", f.path, f.line));
        let code = match f.snippet.is_empty() {
            true => readable(&f.subject),
            false => cut(&f.snippet),
        };
        writeln!(out, "  {place}  {code}")?;
    }
    if found.len() > SHOWN {
        let more = format!("and {} more", found.len() - SHOWN);
        writeln!(out, "  {}", s.dim(&more))?;
    }
    if a.base.is_none() && res.about_change.contains(id) {
        let note = "It is about change, so it needs a revision to compare with: --base REV";
        writeln!(out, "  {}", s.dim(note))?;
    }
    Ok(0)
}

/// `grasp facts`.
pub fn facts(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    for name in &a.names {
        if !SCHEMA.iter().any(|(p, _)| p == name) {
            return Err(Failure::Usage(format!(
                "there is no fact `{name}`: see grasp facts"
            )));
        }
    }
    match &a.path {
        Some(path) => facts_of(a, path, out),
        None => all_facts(a, out),
    }
}

/// The documentation, or the part that is about some facts.
fn all_facts(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let s = Style::of(a);
    for line in FACTS.lines() {
        let row = line.strip_prefix("| ").and_then(|l| l.strip_suffix(" |"));
        // A cell can have an escaped `|` in it.
        let row = row.and_then(|r| r.split_once(" | "));
        if let Some((fact, meaning)) = row.filter(|(fact, _)| *fact != "Fact") {
            let about = |n: &String| fact.contains(&format!("`{n}("));
            if a.names.is_empty() || a.names.iter().any(about) {
                let fact = fact.replace("\\|", "|").replace('`', "");
                let meaning = meaning.replace("\\|", "|");
                writeln!(out, "{}\n{}", s.place(&fact), wrapped(&meaning, "    "))?;
            }
        } else if a.names.is_empty() && !line.starts_with('|') {
            match line.trim_start_matches('#').trim_start() {
                title if line.starts_with('#') => writeln!(out, "{}", s.bold(title))?,
                _ => writeln!(out, "{line}")?,
            }
        }
    }
    Ok(0)
}

/// The facts of one file, as rules see them.
fn facts_of(a: &Args, path: &str, out: &mut dyn Write) -> Result<i32, Failure> {
    let exclude = match find_rules(&a.root) {
        Some(dir) => load(&dir)?.exclude,
        None => vec![],
    };
    let path = path.strip_prefix("./").unwrap_or(path);
    let lang = language(path);
    let files = source::from_dir(&a.root, &exclude);
    if !files.contains_key(path) {
        let e = format!(
            "{path} is not a source file that grasp reads in {}",
            a.root.display()
        );
        return Err(Failure::Other(e));
    }
    // What a name stands for depends on every file of the language.
    let of_lang = |p: &str| crate::program::is_manifest(p) || language(p) == lang;
    let files = files.into_iter().filter(|(p, _)| of_lang(p)).collect();
    let irs = Program::default().irs(files);
    let known = LANGUAGES
        .iter()
        .find(|l| **l == lang)
        .unwrap_or(&LANGUAGES[0]);
    let mut linker = Linker::for_lang(known);
    linker.update(irs);
    let asked = |p: &str| a.names.is_empty() || a.names.iter().any(|n| n == p);
    let wanted = SCHEMA
        .iter()
        .map(|(p, _)| *p)
        .filter(|p| asked(p))
        .collect();
    let mut rows: Vec<(usize, usize, String)> = vec![];
    let mut add = |pred: &str, text: String| {
        let order = SCHEMA.iter().position(|(p, _)| *p == pred).unwrap_or(0);
        let line = text
            .split_once("at(\"")
            .and_then(|(_, at)| at.split(',').nth(1));
        rows.push((order, line.and_then(|l| l.parse().ok()).unwrap_or(0), text));
    };
    for f in linker.file_facts(path, &wanted) {
        add(f.pred, f.text().to_string());
    }
    linker.stream_file_names(path, &wanted, &mut |pred, args| {
        let f = grasp_link::Fact::new(pred, args);
        add(f.pred, f.text().to_string());
    });
    rows.sort();
    rows.dedup();
    for (_, _, text) in rows {
        writeln!(out, "{text}.")?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_set_in_lines_that_fit() {
        let text = "word ".repeat(40);
        let set = wrapped(&text, "  ");
        assert!(
            set.lines()
                .all(|l| l.len() <= WIDTH && l.starts_with("  word"))
        );
        assert_eq!(set.split_whitespace().count(), 40);
        assert_eq!(wrapped("a b", ""), "a b");
    }
}
