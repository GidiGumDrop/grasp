//! grasp command line. Exit codes: 0 pass, 1 violation, 2 bad rules or usage, 3 blocked on
//! unknown. Output goes to a writer, so a server can run commands for its clients.

use crate::baseline::{self, Counter};
use crate::check::{Finding, Outcome, Session};
use crate::guard::{self, BaselineMode, Profile};
use crate::once::{self, Cache, Request};
pub use crate::options::{Args, parse};
use crate::outcome::Texts;
use crate::reads::finding_change;
use crate::report::{self, Verdict};
use crate::rules::{self, RuleSet};
use crate::show;
use crate::source::Files;
use crate::style::{Style, count};
use crate::text;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const RULES_DIR: &str = ".grasp";

pub enum Failure {
    /// Not one: how to use grasp was asked for.
    Help(Option<String>),
    /// Nor is this: which version it is.
    Version,
    /// Whoever read the output stopped, as `head` does.
    Closed,
    Usage(String),
    Rules(String),
    Other(String),
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::BrokenPipe => Failure::Closed,
            _ => Failure::Other(e.to_string()),
        }
    }
}

pub fn find_rules(start: &Path) -> Option<PathBuf> {
    let start = std::fs::canonicalize(start).ok()?;
    start
        .ancestors()
        .map(|d| d.join(RULES_DIR))
        .find(|d| d.is_dir())
}

pub fn rules_dir(a: &Args) -> Result<PathBuf, Failure> {
    match &a.rules {
        Some(r) => Ok(r.clone()),
        None => find_rules(&a.root).ok_or_else(|| {
            Failure::Other(format!(
                "there is no {RULES_DIR}/ here or above. Create one with grasp init, or pass --rules DIR."
            ))
        }),
    }
}

pub fn load(dir: &Path) -> Result<RuleSet, Failure> {
    rules::load(dir).map_err(Failure::Rules)
}

pub fn run(a: &Args, out: &mut dyn Write, session: Option<&mut Session>) -> Result<i32, Failure> {
    match a.cmd.as_str() {
        "check" => check(a, out, session),
        "status" => show::status(a, out),
        "rules" => show::rules(a, out),
        "facts" => show::facts(a, out),
        "connect" => crate::connect::run(a, out),
        "spec" => crate::spec::spec(a, out, session),
        "baseline" => write_baseline(a, out),
        "test" => crate::spec::test(a, out),
        "rule" => crate::author::run(a, None, out),
        "query" => crate::query::run(a, out),
        "lint" => lint(a, out),
        "explain" => explain(a, out),
        "scan" => crate::init::scan(a, out),
        "init" => crate::init::run(a, out),
        "history" => crate::init::history(a, out),
        "learn" => crate::learn::history::run(a, out),
        "lock" => run_lock(a, out),
        "scip" => run_scip(a, out),
        "osv" => run_osv(a, out),
        "pack" => crate::external_packs::run(a, out),
        _ => Err(Failure::Usage(format!("{} is not run here", a.cmd))),
    }
}

fn lint(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let dir = rules_dir(a)?;
    if a.verify_rules || a.rules_hash.is_some() {
        guard::verify_lock(&dir, a.rules_hash.as_deref()).map_err(Failure::Rules)?;
    }
    let r = load(&dir)?;
    let files = count(r.files.len(), "file");
    writeln!(out, "{}: {files}", Style::of(a).good("Valid"))?;
    if a.verbose {
        let used: Vec<&str> = r.used.keys().map(String::as_str).collect();
        writeln!(out, "facts used: {}", used.join(", "))?;
    }
    Ok(0)
}

fn explain(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    match a.names.as_slice() {
        [] if a.trace => {
            let e = "which rule? grasp explain RULE --trace";
            return Err(Failure::Usage(e.into()));
        }
        [] => {}
        [id] if a.trace => return crate::trace::run(a, id, out),
        [id] => return show::rule(a, id, out),
        [_, more, ..] => {
            let e = format!("one rule at a time: what is `{more}`?");
            return Err(Failure::Usage(e));
        }
    }
    let dir = rules_dir(a)?;
    let rules = load(&dir)?;
    let mut s = Session::new(rules, &a.root, a.base.as_deref()).map_err(Failure::Other)?;
    s.set_external(&a.facts, &a.scip).map_err(Failure::Other)?;
    s.check(false).map_err(Failure::Other)?;
    let text = s.explain();
    let mut rendered = String::new();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("line ") {
        let digits: String = rest[i + 5..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        rendered.push_str(&rest[..i]);
        if digits.is_empty() {
            rendered.push_str("line ");
        } else if let Ok(n) = digits.parse::<usize>() {
            rendered.push_str(&s.rules.place(n));
        } else {
            rendered.push_str("line ");
            rendered.push_str(&digits);
        }
        rest = &rest[i + 5 + digits.len()..];
    }
    rendered.push_str(rest);
    write!(out, "{rendered}")?;
    Ok(0)
}

fn run_lock(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let dir = rules_dir(a)?;
    let (path, digest) = guard::write_lock(&dir).map_err(Failure::Other)?;
    let done = Style::of(a).good("Locked");
    writeln!(out, "{done} the rules in {}\n{digest}", text::short(&path))?;
    Ok(0)
}

fn run_scip(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let occs = crate::scip::load(&a.root).map_err(Failure::Other)?;
    let jsonl = crate::scip::to_jsonl(&occs, &crate::scip::PREDICATES, a.base.as_deref());
    write_export(a, out, &jsonl, occs.len(), "occurrences")
}

fn run_osv(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let vulns = crate::osv::load(&a.root).map_err(Failure::Other)?;
    let jsonl = crate::osv::to_jsonl(&vulns, a.base.as_deref());
    write_export(a, out, &jsonl, vulns.len(), "vulnerabilities")
}

fn write_export(
    a: &Args,
    out: &mut dyn Write,
    jsonl: &str,
    count: usize,
    label: &str,
) -> Result<i32, Failure> {
    match &a.out_path {
        Some(p) => {
            std::fs::write(p, jsonl)?;
            writeln!(out, "wrote {count} {label} to {}", p.display())?;
        }
        None => write!(out, "{jsonl}")?,
    }
    Ok(0)
}

pub fn outcome(
    a: &Args,
    session: Option<&mut Session>,
    examples: bool,
) -> Result<(Outcome, PathBuf), Failure> {
    let dir = rules_dir(a)?;
    let profile = a.profile.unwrap_or(Profile::Balanced);
    if a.verify_rules || a.rules_hash.is_some() || profile.verify_lock() {
        guard::verify_lock(&dir, a.rules_hash.as_deref()).map_err(Failure::Rules)?;
    }
    let limit = a.max_memory_mb.or_else(|| profile.default_memory_mb());
    let out = match session {
        Some(s) => {
            if !a.facts.is_empty() || !a.scip.is_empty() {
                s.set_external(&a.facts, &a.scip).map_err(Failure::Other)?;
            }
            let r = s.check(examples).map_err(Failure::Other)?;
            guard::check_memory(limit).map_err(Failure::Other)?;
            r
        }
        None => {
            let rules = load(&dir)?;
            let request = Request {
                root: &a.root,
                head: None,
                base: a.base.as_deref(),
                facts: &a.facts,
                scip: &a.scip,
                examples,
                // Whoever can write there can change what a check finds.
                cache: (!a.no_cache && profile != Profile::Strict)
                    .then(|| Cache::find(&a.root, &dir))
                    .flatten(),
            };
            let r = once::check(&rules, &request).map_err(Failure::Other)?;
            guard::check_memory(limit).map_err(Failure::Other)?;
            r
        }
    };
    Ok((out, dir))
}

fn check(a: &Args, out: &mut dyn Write, session: Option<&mut Session>) -> Result<i32, Failure> {
    let profile = a.profile.unwrap_or(Profile::Balanced);
    let mode = a
        .baseline_mode
        .unwrap_or_else(|| profile.default_baseline());
    let (mut res, dir) = outcome(a, session, false)?;
    let v = verdict(a, &mut res, &dir, mode, profile.block_on_unknown())?;
    if a.format.as_deref() == Some("gcc") {
        report::write_gcc(out, &res, &v, a.errors_only, profile.block_on_unknown())?;
    } else if a.format.as_deref() == Some("sarif") {
        report::write_sarif(out, &res, &v, a.errors_only, profile.block_on_unknown())?;
    } else if a.json {
        report::write_json(out, &res, &v, a.errors_only)?;
    } else {
        text::write_text(out, a, &res, &v, profile.block_on_unknown())?;
    }
    Ok(v.code)
}

/// What the rules find in revision `rev`.
fn found_at(a: &Args, dir: &Path, rev: &str) -> Result<Counter, Failure> {
    let request = Request {
        root: &a.root,
        head: Some(rev),
        base: None,
        facts: &a.facts,
        scip: &a.scip,
        examples: false,
        // Apart from the state of the working tree, which this must not replace.
        cache: Cache::find(&a.root, dir).map(|c| Cache {
            name: format!("{}-before", c.name),
            ..c
        }),
    };
    let mut res = once::check(&load(dir)?, &request).map_err(Failure::Other)?;
    res.quote(&Texts {
        root: &a.root,
        files: &Files::new(),
        disk: false,
        base: None,
        revs: vec![rev],
    });
    Ok(baseline::count(&res.violations))
}

fn verdict(
    a: &Args,
    res: &mut Outcome,
    dir: &Path,
    mode: BaselineMode,
    block_all: bool,
) -> Result<Verdict, Failure> {
    let (known, known_unknown) = match mode {
        BaselineMode::Ignore => Default::default(),
        _ => baseline::load(&baseline_file(a, dir), a.baseline.is_some())?,
    };
    // A test removed on purpose stays removed: hearing of it after each edit elsewhere helps nobody.
    let elsewhere = match &a.edited {
        Some(_) => finding_change(&load(dir)?.parsed),
        None => Default::default(),
    };
    let here = |f: &Finding| a.edited.as_ref() == Some(&f.path) || !elsewhere.contains(&f.rule);
    let (mut new, accepted, fixed) = match mode {
        BaselineMode::Error | BaselineMode::Ignore => (res.violations.clone(), 0, 0),
        BaselineMode::Warn | BaselineMode::Ratchet => baseline::ratchet(&res.violations, &known),
    };
    new.retain(here);
    if let Some(rev) = a.base.as_deref().filter(|_| a.accept_base)
        && !report::errors(res, &new).is_empty()
    {
        let known = baseline::either(known, &found_at(a, dir, rev)?);
        new = baseline::ratchet(&res.violations, &known).0;
        new.retain(here);
    }
    res.unknowns = match mode {
        BaselineMode::Error | BaselineMode::Ignore => res.unknowns.clone(),
        _ => baseline::ratchet(&res.unknowns, &known_unknown).0,
    };
    res.unknowns.retain(here);
    let mut vacuous = res.vacuous();
    // Nothing to compare is not a rule that matches nothing: a first test cannot be deleted.
    vacuous.retain(|r| !res.about_change.contains(r));
    let differential = match a.base {
        Some(_) => vec![],
        None => res.about_change.iter().cloned().collect(),
    };
    let code = if !vacuous.is_empty() || !res.parse_errors.is_empty() {
        2
    } else if !res.missing_externals.is_empty() {
        3
    } else if !report::errors(res, &new).is_empty() {
        1
    } else if !report::blocking(res, block_all).is_empty() {
        3
    } else {
        0
    };
    Ok(Verdict {
        new,
        accepted,
        fixed,
        vacuous,
        differential,
        missing_externals: res.missing_externals.clone(),
        warnings: res.external_warnings.clone(),
        code,
    })
}

fn baseline_file(a: &Args, dir: &Path) -> PathBuf {
    let own = || dir.join("baseline.lp");
    a.baseline.clone().unwrap_or_else(own)
}

fn write_baseline(a: &Args, out: &mut dyn Write) -> Result<i32, Failure> {
    let (res, dir) = outcome(a, None, false)?;
    // What those rules had found would be gone from the baseline, and new with the next check.
    if !res.missing_externals.is_empty() {
        let names = res.missing_externals.join(", ");
        let e = format!("no current facts for {names}: pass them with --facts FILE");
        return Err(Failure::Other(e));
    }
    for e in &res.parse_errors {
        let label = Style::of(a).caution("warning");
        writeln!(
            out,
            "{label}: cannot parse {e}, so nothing in it is accepted"
        )?;
    }
    let path = baseline_file(a, &dir);
    std::fs::write(&path, baseline::to_baseline(&res.violations, &res.unknowns))?;
    writeln!(
        out,
        "{} {} and {} in {}",
        Style::of(a).good("Accepted"),
        count(res.violations.len(), "finding"),
        count(res.unknowns.len(), "undecided place"),
        text::short(&path)
    )?;
    Ok(0)
}
