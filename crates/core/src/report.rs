//! Text and JSON output formatting for `grasp check`.

use crate::check::{Finding, Outcome};
use crate::cli::{Args, Failure};
use crate::json::Json;
use std::io::Write;

/// What a check concluded, beyond the rules' own outcome.
pub struct Verdict {
    pub new: Vec<Finding>,
    pub accepted: usize,
    pub fixed: i64,
    pub vacuous: Vec<String>,
    /// Rules about change, which cannot run without `--base`.
    pub differential: Vec<String>,
    pub missing_externals: Vec<String>,
    pub warnings: Vec<String>,
    pub code: i32,
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn row(f: &Finding) -> Json {
    Json::obj([
        ("rule", Json::from(&f.rule)),
        ("subject", Json::from(&f.subject)),
        ("path", Json::from(&f.path)),
        ("line", Json::Int(f.line)),
        ("snippet", Json::from(&f.snippet)),
    ])
}

pub fn errors<'a>(res: &Outcome, new: &'a [Finding]) -> Vec<&'a Finding> {
    new.iter()
        .filter(|f| res.meta(&f.rule).severity == "error")
        .collect()
}

pub fn blocking(res: &Outcome, block_all: bool) -> Vec<&Finding> {
    res.unknowns
        .iter()
        .filter(|f| block_all || res.meta(&f.rule).on_unknown == "block")
        .collect()
}

fn timings(res: &Outcome) -> Json {
    let mut t: Vec<(String, Json)> = res
        .timings
        .iter()
        .map(|&(k, v)| (k.to_string(), Json::Float(v)))
        .collect();
    t.push(("n_facts".into(), Json::Int(res.n_facts as i64)));
    Json::Obj(t)
}

pub fn write_json(out: &mut dyn Write, res: &Outcome, v: &Verdict) -> Result<(), Failure> {
    let strs = |xs: &[String]| Json::Arr(xs.iter().map(Json::from).collect());
    let doc = Json::obj([
        ("exit", Json::Int(v.code as i64)),
        ("new", Json::Arr(v.new.iter().map(row).collect())),
        ("accepted", Json::Int(v.accepted as i64)),
        ("fixed", Json::Int(v.fixed)),
        ("unknown", Json::Arr(res.unknowns.iter().map(row).collect())),
        ("vacuous", strs(&v.vacuous)),
        ("not_run", strs(&v.differential)),
        ("parse_errors", strs(&res.parse_errors)),
        ("missing_externals", strs(&v.missing_externals)),
        ("warnings", strs(&v.warnings)),
        (
            "scope",
            Json::Obj(
                res.scope
                    .iter()
                    .map(|(k, &v)| (k.clone(), Json::Int(v as i64)))
                    .collect(),
            ),
        ),
        ("timings", timings(res)),
    ]);
    write!(out, "{}", doc.dump())?;
    Ok(())
}

pub fn write_text(
    out: &mut dyn Write,
    a: &Args,
    res: &Outcome,
    v: &Verdict,
    block_all: bool,
) -> Result<(), Failure> {
    let shown: Vec<&Finding> = if a.errors_only {
        errors(res, &v.new)
    } else {
        v.new.iter().collect()
    };
    for f in shown {
        let m = res.meta(&f.rule);
        writeln!(
            out,
            "{}:{}: {} [{}] {}",
            f.path, f.line, m.severity, f.rule, m.title
        )?;
        writeln!(
            out,
            "    {}\n    > {}\n    fix: {}",
            f.subject, f.snippet, m.fix
        )?;
    }
    let unknowns: Vec<&Finding> = if a.verbose {
        res.unknowns.iter().collect()
    } else {
        blocking(res, block_all)
    };
    for f in unknowns {
        writeln!(
            out,
            "{}:{}: unknown [{}] could not be decided\n    {}\n    > {}",
            f.path, f.line, f.rule, f.subject, f.snippet
        )?;
    }
    for r in &v.vacuous {
        writeln!(
            out,
            "error [{r}] matched nothing in this codebase, so it checks nothing"
        )?;
    }
    for e in &res.parse_errors {
        writeln!(out, "error: cannot parse {e}")?;
    }
    for p in &v.missing_externals {
        writeln!(
            out,
            "unknown: external predicate `{p}` is missing or stale (pass --facts FILE)"
        )?;
    }
    for w in &v.warnings {
        writeln!(out, "warning: {w}")?;
    }
    for r in &v.differential {
        writeln!(out, "not run [{r}] needs --base REV")?;
    }
    writeln!(
        out,
        "\n{} new, {} accepted by baseline, {} baseline entries fixed, {} new unknown | {} rules, {} facts | parse {:.1}s link {:.1}s rules {:.1}s",
        v.new.len(),
        v.accepted,
        v.fixed,
        res.unknowns.len(),
        res.meta.len(),
        thousands(res.n_facts),
        res.time("parse"),
        res.time("facts"),
        res.time("rules"),
    )?;
    Ok(())
}
