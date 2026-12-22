//! `grasp learn --history` on the command line: the suggestions with what speaks for them, and the
//! files of those that are accepted.

use super::example::holds;
use super::{Lessons, Line, Place, Suggestion, lessons, rule};
use crate::cli::{Failure, find_rules, load, rules_dir};
use crate::options::Args;
use crate::outcome::{Finding, Texts};
use crate::packs;
use crate::rules::{self, RuleSet};
use crate::source::Files;
use crate::style::{Style, count, listed};
use crate::survey::survey;
use crate::text::{cut, short};
use std::io::Write;
use std::path::Path;

/// Commits to look back on, unless it is said how many.
const COMMITS: usize = 200;
/// Suggestions shown.
const SHOWN: usize = 12;
/// Commits shown for each, and places for each of those.
const EVIDENCE: usize = 3;
const PLACES: usize = 2;
/// The directory for accepted rules, in that of all rules.
const DIR: &str = "corrections";

struct Report<'a> {
    a: &'a Args,
    out: &'a mut dyn Write,
    style: Style,
    lessons: &'a Lessons,
    /// The rules there are already.
    rules: Option<&'a RuleSet>,
}

/// `grasp learn`.
pub fn run(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    if !a.history {
        let e = "grasp learn needs --history. To learn from the code as it is, use grasp init.";
        return Err(Failure::Usage(e.into()));
    }
    // Rules that are accepted need a place to go, so say so before the work.
    let dir = match a.accept.is_empty() {
        true => a.rules.clone().or_else(|| find_rules(&a.root)),
        false => Some(rules_dir(a)?),
    };
    let rules = dir.as_deref().map(load).transpose()?;
    let exclude = match &rules {
        Some(r) => r.exclude.clone(),
        None => survey(&a.root, &[]).exclude,
    };
    let commits = a.commits.unwrap_or(COMMITS);
    let mut found = lessons(&a.root, commits, &exclude).map_err(Failure::Other)?;
    let there = |s: &Suggestion| rules.as_ref().is_some_and(|r| has_rule(r, &s.id));
    found.suggestions.retain(|s| !there(s));
    if let (Some(dir), Some(rules), false) = (&dir, &rules, a.accept.is_empty()) {
        return accept(a, out, dir, rules, &found);
    }
    let mut report = Report {
        a,
        out,
        style: Style::of(a),
        lessons: &found,
        rules: rules.as_ref(),
    };
    report.write()
}

fn has_rule(rules: &RuleSet, id: &str) -> bool {
    let mut ids = rules.parsed.iter().filter_map(rules::rule_id);
    rules.off.contains(id) || ids.any(|i| i == id)
}

/// The text of the lines at `places`, as `rev` has them.
fn quoted(root: &Path, rev: &str, places: &[&Line]) -> Vec<String> {
    let each = places.iter().map(|l| Finding {
        rule: String::new(),
        subject: String::new(),
        path: l.path.clone(),
        line: l.line,
        snippet: String::new(),
        old: false,
    });
    let mut found: Vec<Finding> = each.collect();
    let texts = Texts {
        root,
        files: &Files::new(),
        disk: false,
        base: None,
        revs: vec![rev],
    };
    texts.quote(found.iter_mut().collect());
    found.into_iter().map(|f| f.snippet).collect()
}

impl Report<'_> {
    fn write(&mut self) -> Result<i32, Failure> {
        let (s, all) = (self.style, &self.lessons.suggestions);
        let looked = count(self.lessons.commits.len().saturating_sub(1), "commit");
        writeln!(
            self.out,
            "{}",
            s.bold("Rules that past corrections suggest")
        )?;
        if all.is_empty() {
            writeln!(
                self.out,
                "  None: the last {looked} corrected nothing often enough and for good"
            )?;
            return Ok(0);
        }
        writeln!(self.out, "  {} from the last {looked}", all.len())?;
        for one in all.iter().take(SHOWN) {
            self.suggestion(one)?;
        }
        if all.len() > SHOWN {
            let more = format!(
                "\nand {} more, once these are dealt with",
                all.len() - SHOWN
            );
            writeln!(self.out, "{}", s.dim(&more))?;
        }
        let from = match self.a.commits {
            Some(n) => format!(" --commits {n}"),
            None => String::new(),
        };
        let command = format!("grasp learn --history{from} --accept {}", all[0].id);
        writeln!(
            self.out,
            "\nNothing was written. To add a rule and its examples:"
        )?;
        writeln!(self.out, "  {}", s.place(&command))?;
        Ok(0)
    }

    fn suggestion(&mut self, x: &Suggestion) -> Result<(), Failure> {
        let s = self.style;
        let severity = s.severity(if x.is_error() { "error" } else { "warn" });
        writeln!(
            self.out,
            "\n{severity}[{}] {}",
            s.bold(&x.id),
            rule::title(x)
        )?;
        if x.instead.is_some() && !x.only_in.is_empty() {
            writeln!(self.out, "  Allowed   in {}", listed(&x.only_in))?;
        }
        let by = x.commits();
        let (places, commits) = (count(x.places.len(), "place"), count(by.len(), "commit"));
        writeln!(self.out, "  Corrected {places} in {commits}")?;
        for &i in by.iter().take(EVIDENCE) {
            self.commit(x, i)?;
        }
        if by.len() > EVIDENCE {
            let more = format!("and {}", count(by.len() - EVIDENCE, "more commit"));
            writeln!(self.out, "    {}", s.dim(&more))?;
        }
        self.backtest(x)?;
        let name = rule::named(&x.habit);
        if self
            .rules
            .is_some_and(|r| r.text.contains(&grasp_link::q(name)))
        {
            let known = format!("  Your rules name {name} already: see if one of them covers this");
            writeln!(self.out, "{}", s.dim(&known))?;
        }
        Ok(())
    }

    /// What commit `i` corrected: the line before, and what replaced it.
    fn commit(&mut self, x: &Suggestion, i: usize) -> Result<(), Failure> {
        let (s, commits) = (self.style, &self.lessons.commits);
        let at = &commits[i];
        let title = cut(&at.title);
        writeln!(
            self.out,
            "    {} {title} {}",
            s.place(&at.short),
            s.dim(&at.when)
        )?;
        let places: Vec<&Place> = x.places.iter().filter(|p| p.commit == i).collect();
        for p in places.iter().take(PLACES) {
            let before = quoted(&self.a.root, &commits[i + 1].hash, &[&p.before]);
            let place = s.place(&format!("{}:{}", p.before.path, p.before.line));
            writeln!(self.out, "      {place}\n        - {}", cut(&before[0]))?;
            if let Some(after) = &p.after {
                let after = quoted(&self.a.root, &at.hash, &[after]);
                writeln!(self.out, "        + {}", cut(&after[0]))?;
            }
        }
        if places.len() > PLACES {
            let more = format!("and {}", count(places.len() - PLACES, "more place"));
            writeln!(self.out, "      {}", s.dim(&more))?;
        }
        Ok(())
    }

    fn backtest(&mut self, x: &Suggestion) -> Result<(), Failure> {
        let test = &x.backtest;
        let again = match test.again.len() {
            0 => "no commit did it again since".into(),
            n => format!("{} did it again since the first", count(n, "commit")),
        };
        let today = match test.today.as_slice() {
            [] => "nothing breaks it today".into(),
            [first, ..] => {
                let n = count(test.today.len(), "place");
                format!("{n} left today, as {}:{}", first.path, first.line)
            }
        };
        let seen = "finds every place above before its commit and none after";
        writeln!(self.out, "  Backtest  {seen}; {again}; {today}")?;
        Ok(())
    }
}

/// The suggestions that `names` name.
fn chosen<'l>(names: &[String], found: &'l Lessons) -> Result<Vec<&'l Suggestion>, Failure> {
    let all = &found.suggestions;
    if names.iter().any(|n| n == "all") {
        return Ok(all.iter().collect());
    }
    let ids: Vec<String> = all.iter().map(|s| s.id.clone()).collect();
    if let Some(n) = names.iter().find(|n| !ids.contains(n)) {
        let there = match ids.is_empty() {
            true => "nothing is suggested".into(),
            false => format!("only {}", listed(&ids)),
        };
        let e = format!("`{n}` is not suggested here: {there}");
        return Err(Failure::Other(e));
    }
    Ok(all.iter().filter(|s| names.contains(&s.id)).collect())
}

/// Write the rules that `a.accept` names, with their examples, once all of them are known to work
/// beside the rules there are.
fn accept(
    a: &Args,
    out: &mut dyn Write,
    dir: &Path,
    rules: &RuleSet,
    found: &Lessons,
) -> Result<i32, Failure> {
    let chosen = chosen(&a.accept, found)?;
    let mut files = vec![];
    for s in &chosen {
        let text = rule::file(s, &found.commits);
        let all = vec![
            ("rules".into(), rules.text.clone()),
            (s.id.clone(), text.clone()),
        ];
        let all = rules::validate(all).map_err(Failure::Rules)?;
        if !holds(&all, &s.id, &s.examples).map_err(Failure::Other)? {
            let e = format!("{}: its examples do not work beside your rules", s.id);
            return Err(Failure::Other(e));
        }
        files.push((format!("{DIR}/{}.lp", s.id), text));
        let examples = s.examples.iter();
        files.extend(examples.map(|(path, text)| (format!("fixtures/{path}"), text.clone())));
    }
    if let Some((path, _)) = files.iter().find(|(path, _)| dir.join(path).exists()) {
        let e = format!("{} is there already", short(&dir.join(path)));
        return Err(Failure::Other(e));
    }
    for (path, text) in &files {
        packs::put(dir, path, text).map_err(Failure::Other)?;
    }
    let style = Style::of(a);
    for s in &chosen {
        let path = dir.join(format!("{DIR}/{}.lp", s.id));
        writeln!(
            out,
            "{} {}, with a good and a bad example",
            style.good("Added"),
            short(&path)
        )?;
        if !s.is_explained() {
            let why = "It only warns, as the corrections do not say what to do instead";
            writeln!(out, "  {why}")?;
        } else if !s.is_error() {
            let left = count(s.backtest.today.len(), "place");
            writeln!(
                out,
                "  It only warns, as {left} still break it: make it an error once they are gone"
            )?;
        }
    }
    let next = "Read them: they are yours to change. Then run grasp test and grasp check.";
    writeln!(out, "{next}")?;
    Ok(0)
}
