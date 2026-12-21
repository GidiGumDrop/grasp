//! Text, JSON, and SARIF 2.1.0 output formatting for `grasp check`.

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

fn row(res: &Outcome, f: &Finding) -> Json {
    let m = res.meta(&f.rule);
    Json::obj([
        ("rule", Json::from(&f.rule)),
        ("severity", Json::from(&m.severity)),
        ("title", Json::from(&m.title)),
        ("why", Json::from(&m.why)),
        ("fix", Json::from(&m.fix)),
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
        (
            "new",
            Json::Arr(v.new.iter().map(|f| row(res, f)).collect()),
        ),
        ("accepted", Json::Int(v.accepted as i64)),
        ("fixed", Json::Int(v.fixed)),
        (
            "unknown",
            Json::Arr(res.unknowns.iter().map(|f| row(res, f)).collect()),
        ),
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

fn sarif_level(severity: &str) -> &'static str {
    match severity {
        "error" => "error",
        "warn" | "warning" => "warning",
        _ => "note",
    }
}

fn sarif_uri(path: &str) -> String {
    let p = path.replace('\\', "/");
    p.strip_prefix("./").unwrap_or(&p).to_string()
}

fn sarif_result(f: &Finding, level: &str, msg: String) -> Json {
    let uri = sarif_uri(&f.path);
    let line = f.line.max(1);
    Json::obj([
        ("ruleId", Json::from(&f.rule)),
        ("level", Json::Str(level.into())),
        ("message", Json::obj([("text", Json::Str(msg))])),
        (
            "locations",
            Json::Arr(vec![Json::obj([(
                "physicalLocation",
                Json::obj([
                    ("artifactLocation", Json::obj([("uri", Json::Str(uri))])),
                    (
                        "region",
                        Json::obj([
                            ("startLine", Json::Int(line)),
                            ("snippet", Json::obj([("text", Json::from(&f.snippet))])),
                        ]),
                    ),
                ]),
            )])]),
        ),
    ])
}

/// Emit SARIF 2.1.0 for GitHub Code Scanning and editor integrations.
pub fn write_sarif(out: &mut dyn Write, res: &Outcome, v: &Verdict) -> Result<(), Failure> {
    let rules: Vec<Json> = res
        .meta
        .iter()
        .map(|(id, m)| {
            Json::obj([
                ("id", Json::from(id)),
                (
                    "shortDescription",
                    Json::obj([("text", Json::from(&m.title))]),
                ),
                ("fullDescription", Json::obj([("text", Json::from(&m.why))])),
                ("help", Json::obj([("text", Json::from(&m.fix))])),
                (
                    "defaultConfiguration",
                    Json::obj([("level", Json::Str(sarif_level(&m.severity).into()))]),
                ),
            ])
        })
        .collect();
    let mut results = Vec::with_capacity(v.new.len() + res.unknowns.len());
    for f in &v.new {
        let m = res.meta(&f.rule);
        let msg = format!("{} ({})\nFix: {}", m.title, f.subject, m.fix);
        results.push(sarif_result(f, sarif_level(&m.severity), msg));
    }
    for f in &res.unknowns {
        let msg = format!("Could not decide rule `{}` for {}", f.rule, f.subject);
        results.push(sarif_result(f, "note", msg));
    }
    let doc = Json::obj([
        ("version", Json::Str("2.1.0".into())),
        (
            "$schema",
            Json::Str("https://json.schemastore.org/sarif-2.1.0.json".into()),
        ),
        (
            "runs",
            Json::Arr(vec![Json::obj([
                (
                    "tool",
                    Json::obj([(
                        "driver",
                        Json::obj([
                            ("name", Json::Str("grasp".into())),
                            ("version", Json::Str(env!("CARGO_PKG_VERSION").into())),
                            (
                                "informationUri",
                                Json::Str("https://github.com/GidiGumDrop/grasp".into()),
                            ),
                            ("rules", Json::Arr(rules)),
                        ]),
                    )]),
                ),
                ("results", Json::Arr(results)),
            ])]),
        ),
    ]);
    writeln!(out, "{}", doc.dump())?;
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
